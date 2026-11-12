use a4n_config_read_core::settings::{
    AllConfigsExport, SETTINGS_ALL_FORMAT_VERSION, SystemConnectionBackup, SystemModelBackup,
    import_details_from_counts, validate_all_configs_export,
};
use a4n_config_read_worker_contract::{
    CONFIG_SETTINGS_EXPORT_OPERATION, CONFIG_SETTINGS_IMPORT_OPERATION,
    CONFIG_SETTINGS_PREPARE_IMPORT_OPERATION,
};

impl WorkerState {
    async fn settings_export(
        &self,
        request: WorkerEnvelope<SettingsExportInput>,
    ) -> Result<String, WorkerFailure> {
        validate_admin_request(&request, CONFIG_SETTINGS_EXPORT_OPERATION, &self.database).await?;
        let transaction = self.database.begin().await.map_err(app_error)?;
        a4n_db::ConnectionTrait::execute_unprepared(
            &transaction,
            "SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY",
        )
        .await
        .map_err(|error| app_error(error.into()))?;
        let providers = access_records::list_providers(&transaction)
            .await
            .map_err(app_error)?;
        let mut connections = Vec::new();
        for summary in access_records::list_connections(&transaction, None)
            .await
            .map_err(app_error)?
        {
            let record = access_records::connection_version(&transaction, None, summary.id, None)
                .await
                .map_err(app_error)?;
            connections.push(SystemConnectionBackup {
                id: summary.id,
                version: summary.revision,
                provider_id: summary.provider_id,
                name: summary.name,
                base_url: summary.base_url,
                credential_ciphertext: record.credential_ciphertext,
            });
        }
        let mut models = Vec::new();
        for kind in [
            ModelModality::Llm,
            ModelModality::Image,
            ModelModality::Video,
            ModelModality::Embedding,
        ] {
            for stored in access_records::model_records(&transaction, None, kind, None)
                .await
                .map_err(app_error)?
            {
                models.push(SystemModelBackup {
                    is_default: stored.record.is_default(),
                    config: ModelDraft::from_record(stored.record).map_err(app_error)?,
                });
            }
        }
        let settings = a4n_db::config::settings_all_config_rows(&transaction)
            .await
            .map_err(app_error)?;
        transaction
            .commit()
            .await
            .map_err(|error| app_error(error.into()))?;
        serde_json::to_string_pretty(&AllConfigsExport {
            version: SETTINGS_ALL_FORMAT_VERSION.into(),
            export_time: chrono::Utc::now().to_rfc3339(),
            providers,
            connections,
            models,
            prompts_modified: request.payload.prompts_modified,
            settings,
        })
        .map_err(|error| WorkerFailure::unavailable(format!("配置导出序列化失败: {error}")))
    }

    async fn settings_prepare_import(
        &self,
        request: WorkerEnvelope<a4n_api_contract::config::ImportAllConfigsInput>,
    ) -> Result<SettingsPrepareImportResult, WorkerFailure> {
        validate_admin_request(
            &request,
            CONFIG_SETTINGS_PREPARE_IMPORT_OPERATION,
            &self.database,
        )
        .await?;
        let incoming = parse_settings_export(&request.payload.settings_json)?;
        // Run the same writes inside a rolled back transaction before Host prompt effects.
        let transaction = self.database.begin().await.map_err(app_error)?;
        self.import_settings_in(&transaction, &incoming, request.payload.overwrite)
            .await?;
        a4n_db::config::import_settings_all_configs_in(
            &transaction,
            incoming.settings.clone(),
            request.payload.overwrite,
        )
        .await
        .map_err(settings_import_error)?;
        transaction
            .rollback()
            .await
            .map_err(|error| app_error(error.into()))?;
        Ok(SettingsPrepareImportResult {
            settings_json: request.payload.settings_json,
            prompts_modified: incoming.prompts_modified,
        })
    }

    async fn settings_import(
        &self,
        request: WorkerEnvelope<SettingsImportCommand>,
    ) -> Result<Vec<String>, WorkerFailure> {
        validate_admin_request(&request, CONFIG_SETTINGS_IMPORT_OPERATION, &self.database).await?;
        let incoming = parse_settings_export(&request.payload.settings_json)?;
        if request.payload.prompt_imported > incoming.prompts_modified.len() {
            return Err(WorkerFailure::invalid_request(
                "导入提示词数量不能超过备份内容",
            ));
        }
        let transaction = self.database.begin().await.map_err(app_error)?;
        let mut details = self
            .import_settings_in(&transaction, &incoming, request.payload.overwrite)
            .await?;
        let counts = a4n_db::config::import_settings_all_configs_in(
            &transaction,
            incoming.settings,
            request.payload.overwrite,
        )
        .await
        .map_err(settings_import_error)?;
        details.extend(import_details_from_counts(
            counts,
            request.payload.prompt_imported,
        ));
        transaction
            .commit()
            .await
            .map_err(|error| app_error(error.into()))?;
        Ok(details)
    }

    async fn import_settings_in(
        &self,
        db: &impl a4n_db::ConnectionTrait,
        incoming: &AllConfigsExport,
        overwrite: bool,
    ) -> Result<Vec<String>, WorkerFailure> {
        let existing = access_records::list_providers(db)
            .await
            .map_err(app_error)?;
        for provider in &incoming.providers {
            match existing.iter().find(|current| current.id == provider.id) {
                None => access_records::insert_provider(db, provider)
                    .await
                    .map_err(app_error)?,
                Some(current) if overwrite => {
                    let mut provider = provider.clone();
                    provider.revision = current.revision;
                    access_records::update_provider(db, &provider)
                        .await
                        .map_err(app_error)?;
                }
                Some(_) => {}
            }
        }
        let existing_connections = access_records::list_connections(db, None)
            .await
            .map_err(app_error)?;
        let mut connection_ids = HashMap::new();
        for connection in &incoming.connections {
            let matches = existing_connections
                .iter()
                .filter(|row| {
                    row.provider_id == connection.provider_id && row.name == connection.name
                })
                .collect::<Vec<_>>();
            if matches.len() > 1 {
                return Err(WorkerFailure::conflict(
                    "系统连接同名，请先为连接设置唯一名称",
                ));
            }
            let previous = matches.first().copied();
            // AAD binds ciphertext to its original ID/version. Always authenticate before remapping.
            let secret = connection
                .credential_ciphertext
                .as_deref()
                .map(|ciphertext| {
                    CredentialCipher::from_env()?.decrypt(
                        None,
                        connection.id,
                        connection.version,
                        ciphertext,
                    )
                })
                .transpose()
                .map_err(app_error)?;
            let base_url = validate_connection_address(&connection.base_url, secret.as_deref())?;
            let id = match previous {
                Some(row) => row.id,
                None => access_records::allocate_connection_id(db)
                    .await
                    .map_err(app_error)?,
            };
            connection_ids.insert(connection.id, id);
            if previous.is_some() && !overwrite {
                continue;
            }
            let version = match previous {
                Some(row) => next_model_revision(row.revision)?,
                None => 1,
            };
            let ciphertext = secret
                .as_deref()
                .map(|secret| CredentialCipher::from_env()?.encrypt(None, id, version, secret))
                .transpose()
                .map_err(app_error)?;
            let write = ConnectionWrite {
                id,
                owner_user_id: None,
                provider_id: &connection.provider_id,
                name: &connection.name,
                base_url: &base_url,
                credential_ciphertext: ciphertext,
                version,
            };
            match previous {
                Some(row) => access_records::update_connection(db, write, row.revision)
                    .await
                    .map_err(app_error)?,
                None => access_records::insert_connection(db, write)
                    .await
                    .map_err(app_error)?,
            }
        }
        let mut imported = 0;
        let mut skipped = 0;
        for kind in [
            ModelModality::Llm,
            ModelModality::Image,
            ModelModality::Video,
            ModelModality::Embedding,
        ] {
            access_records::lock_system_config(db, kind)
                .await
                .map_err(app_error)?;
            let current = access_records::model_records(db, None, kind, None)
                .await
                .map_err(app_error)?;
            for model in incoming
                .models
                .iter()
                .filter(|model| model.config.kind() == kind)
            {
                let mut draft = model.config.clone();
                let previous = current
                    .iter()
                    .find(|row| model_record_name(&row.record) == draft.name().trim());
                if previous.is_some() && !overwrite {
                    skipped += 1;
                    continue;
                }
                let id = previous.map(|row| row.record.id());
                let revision = match previous {
                    Some(row) => next_model_revision(row.record.access().revision)?,
                    None => 1,
                };
                if let Some(previous) = previous {
                    access_records::lock_model_record(
                        db,
                        None,
                        kind,
                        previous.record.id(),
                        previous.record.access().revision,
                    )
                    .await
                    .map_err(app_error)?;
                }
                let binding = draft.binding_mut();
                if let Some(source) = binding.connection_id {
                    binding.connection_id =
                        Some(*connection_ids.get(&source).ok_or_else(|| {
                            WorkerFailure::invalid_request("模型连接未包含在备份中")
                        })?);
                }
                let bound = a4n_config_read_core::provider_access::resolve_model_binding(
                    db,
                    None,
                    draft.binding(),
                    kind,
                    revision,
                    false,
                )
                .await
                .map_err(app_error)?;
                let id =
                    access_records::save_model_record(db, normalize_model_draft(draft, bound)?, id)
                        .await
                        .map_err(app_error)?;
                if model.is_default {
                    access_records::set_system_default(db, kind, id)
                        .await
                        .map_err(app_error)?;
                }
                imported += 1;
            }
        }
        Ok(vec![format!("系统模型：导入 {imported}，跳过 {skipped}")])
    }
}

fn model_record_name(record: &ModelConfigRecord) -> &str {
    match record {
        ModelConfigRecord::Llm(row) => &row.name,
        ModelConfigRecord::Image(row) => &row.name,
        ModelConfigRecord::Video(row) => &row.name,
        ModelConfigRecord::Embedding(row) => &row.name,
    }
}

fn parse_settings_export(settings_json: &str) -> Result<AllConfigsExport, WorkerFailure> {
    let incoming = serde_json::from_str(settings_json)
        .map_err(|error| WorkerFailure::invalid_request(format!("JSON 解析失败：{error}")))?;
    validate_all_configs_export(&incoming).map_err(WorkerFailure::invalid_request)?;
    Ok(incoming)
}

fn settings_import_error(error: a4n_db::config::SettingsAllConfigImportError) -> WorkerFailure {
    match error {
        a4n_db::config::SettingsAllConfigImportError::InvalidArgument(message) => {
            WorkerFailure::invalid_request(message)
        }
        a4n_db::config::SettingsAllConfigImportError::Database { source, .. } => {
            a4n_worker_db_adapter::map_database_error(source)
        }
    }
}
