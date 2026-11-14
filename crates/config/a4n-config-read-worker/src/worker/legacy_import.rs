use a4n_api_contract::config::{ImportedModelId, LegacyModelImportInput, LegacyModelImportReceipt};
use std::collections::{HashMap, HashSet};

impl WorkerState {
    async fn import_legacy_models(
        &self,
        request: WorkerEnvelope<LegacyModelImportInput>,
    ) -> Result<LegacyModelImportReceipt, WorkerFailure> {
        let owner = self
            .request_owner(
                &request,
                a4n_config_read_worker_contract::CONFIG_IMPORT_LEGACY_MODELS_OPERATION,
                ConfigScope::Personal,
            )
            .await?
            .expect("personal owner");
        let input = request.payload;
        if uuid::Uuid::parse_str(&input.source_id).is_err()
            || input.models.len() > 500
            || input.defaults.len() > 4
            || input.system_keys.len() > 3
        {
            return Err(WorkerFailure::invalid_request("迁移来源或配置数量无效"));
        }
        let fingerprint = a4n_db::generation::canonical_json_sha256(
            &serde_json::to_value(&input)
                .map_err(|error| WorkerFailure::invalid_request(error.to_string()))?,
        )
        .map_err(|error| WorkerFailure::invalid_request(error.to_string()))?;
        let transaction = self.database.begin().await.map_err(app_error)?;
        access_records::lock_import_source(&transaction, &input.source_id)
            .await
            .map_err(app_error)?;
        if let Some(receipt) =
            access_records::import_receipt(&transaction, owner, &input.source_id, &fingerprint)
                .await
                .map_err(app_error)?
        {
            return serde_json::from_value(receipt)
                .map_err(|error| WorkerFailure::unavailable(error.to_string()));
        }
        let mut receipt = LegacyModelImportReceipt {
            source_id: input.source_id.clone(),
            fingerprint: fingerprint.clone(),
            models: Vec::new(),
        };
        let mut model_ids = HashSet::new();
        let mut connections = HashMap::new();
        let mut names = HashSet::new();
        for kind in [
            ModelModality::Llm,
            ModelModality::Image,
            ModelModality::Video,
            ModelModality::Embedding,
        ] {
            for model in access_records::model_records(&transaction, Some(owner), kind, None)
                .await
                .map_err(app_error)?
            {
                let name = match model.record {
                    ModelConfigRecord::Llm(record) => record.name,
                    ModelConfigRecord::Image(record) => record.name,
                    ModelConfigRecord::Video(record) => record.name,
                    ModelConfigRecord::Embedding(record) => record.name,
                };
                names.insert((kind, name));
            }
        }
        for model in input.models {
            if model.local_id <= 0 || !model_ids.insert((model.modality, model.local_id)) {
                return Err(WorkerFailure::invalid_request("迁移模型 ID 无效或重复"));
            }
            let (provider_id, service_id) = a4n_domain::provider_access::legacy_provider_service(
                model.modality,
                &model.backend,
            )
            .map_err(WorkerFailure::invalid_request)?;
            let mut binding = ModelConfigBinding {
                provider_id: provider_id.into(),
                service_id: service_id.into(),
                connection_id: None,
                scope: ConfigScope::Personal,
            };
            let model_id = model.parameters.get("model").and_then(Value::as_str)
                .ok_or_else(|| WorkerFailure::invalid_request("迁移模型缺少模型 ID"))?;
            binding = a4n_config_read_core::provider_access::manufacturer_binding_for_import(&transaction, &binding, model_id).await.map_err(app_error)?;
            let name = model
                .parameters
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| WorkerFailure::invalid_request("迁移模型缺少名称"))?;
            let connection_fingerprint = a4n_db::generation::canonical_json_sha256(&serde_json::json!({"provider": binding.provider_id, "base_url": model.base_url, "api_key": model.api_key})).map_err(|error| WorkerFailure::invalid_request(error.to_string()))?;
            match connections.get(&connection_fingerprint) {
                Some(id) => binding.connection_id = *id,
                None => {
                    self.import_connection(
                        &transaction,
                        owner,
                        &mut binding,
                        name,
                        model.base_url,
                        model.api_key,
                    )
                    .await?;
                    connections.insert(connection_fingerprint, binding.connection_id);
                }
            }
            let mut parameters = model
                .parameters
                .as_object()
                .cloned()
                .ok_or_else(|| WorkerFailure::invalid_request("迁移模型参数必须是对象"))?;
            let mut imported_name = name.to_string();
            let mut suffix = 1;
            while !names.insert((model.modality, imported_name.clone())) {
                imported_name = format!("{name}（导入{suffix}）");
                suffix += 1;
            }
            parameters.insert("name".into(), Value::String(imported_name));
            if parameters.contains_key("binding")
                || parameters.contains_key("api_key")
                || parameters.contains_key("api_key_encrypted")
                || parameters.contains_key("base_url")
            {
                return Err(WorkerFailure::invalid_request(
                    "迁移模型参数中不能重复指定连接",
                ));
            }
            parameters.insert(
                "binding".into(),
                serde_json::to_value(&binding)
                    .map_err(|error| WorkerFailure::invalid_request(error.to_string()))?,
            );
            let parameters = Value::Object(parameters);
            let draft = match model.modality {
                ModelModality::Llm => ModelDraft::Llm(
                    serde_json::from_value(parameters)
                        .map_err(|error| WorkerFailure::invalid_request(error.to_string()))?,
                ),
                ModelModality::Image => ModelDraft::Image(
                    serde_json::from_value(parameters)
                        .map_err(|error| WorkerFailure::invalid_request(error.to_string()))?,
                ),
                ModelModality::Video => ModelDraft::Video(
                    serde_json::from_value(parameters)
                        .map_err(|error| WorkerFailure::invalid_request(error.to_string()))?,
                ),
                ModelModality::Embedding => ModelDraft::Embedding(
                    serde_json::from_value(parameters)
                        .map_err(|error| WorkerFailure::invalid_request(error.to_string()))?,
                ),
            };
            let bound = self
                .resolve_model_binding(&transaction, Some(owner), &binding, model.modality, 1)
                .await?;
            let id = access_records::save_model_record(
                &transaction,
                normalize_model_draft(draft, bound)?,
                None,
            )
            .await
            .map_err(app_error)?;
            receipt.models.push(ImportedModelId {
                modality: model.modality,
                local_id: model.local_id,
                config_id: id,
                connection_id: binding.connection_id,
            });
        }
        let mut system_kinds = HashSet::new();
        for system in input.system_keys {
            if !system_kinds.insert(system.modality) || system.modality == ModelModality::Embedding
            {
                return Err(WorkerFailure::invalid_request("系统模板密钥模态无效或重复"));
            }
            let id = access_records::system_default_model_id(&transaction, system.modality)
                .await
                .map_err(app_error)?;
            let template = access_records::model_record(&transaction, None, system.modality, id)
                .await
                .map_err(app_error)?;
            let mut binding = template.record.access().binding();
            binding.scope = ConfigScope::Personal;
            binding.connection_id = None;
            self.import_connection(
                &transaction,
                owner,
                &mut binding,
                "导入的系统模板连接",
                template.base_url,
                Some(system.api_key),
            )
            .await?;
            self.resolve_model_binding(&transaction, Some(owner), &binding, system.modality, 1)
                .await?;
            access_records::import_template_connection(
                &transaction,
                owner,
                system.modality,
                binding
                    .connection_id
                    .ok_or_else(|| WorkerFailure::invalid_request("系统模板缺少连接"))?,
            )
            .await
            .map_err(app_error)?;
        }
        let mut default_kinds = HashSet::new();
        for selection in input.defaults {
            if !default_kinds.insert(selection.modality) {
                return Err(WorkerFailure::invalid_request(
                    "同一模态不能指定多个默认模型",
                ));
            }
            if selection.local_id == -1 {
                if !system_kinds.contains(&selection.modality) {
                    return Err(WorkerFailure::invalid_request(
                        "选择系统模板必须同时迁移个人密钥",
                    ));
                }
                access_records::import_account_default(
                    &transaction,
                    owner,
                    selection.modality,
                    None,
                )
                .await
                .map_err(app_error)?;
            } else {
                let model = receipt
                    .models
                    .iter()
                    .find(|model| {
                        model.modality == selection.modality && model.local_id == selection.local_id
                    })
                    .ok_or_else(|| WorkerFailure::invalid_request("旧默认模型不在迁移列表中"))?;
                access_records::import_account_default(
                    &transaction,
                    owner,
                    selection.modality,
                    Some(model.config_id),
                )
                .await
                .map_err(app_error)?;
            }
        }
        access_records::save_import_receipt(
            &transaction,
            owner,
            &input.source_id,
            &fingerprint,
            serde_json::to_value(&receipt)
                .map_err(|error| WorkerFailure::unavailable(error.to_string()))?,
        )
        .await
        .map_err(app_error)?;
        transaction
            .commit()
            .await
            .map_err(|error| app_error(error.into()))?;
        Ok(receipt)
    }

    async fn import_connection(
        &self,
        db: &impl a4n_db::ConnectionTrait,
        owner: i64,
        binding: &mut ModelConfigBinding,
        name: &str,
        base_url: Option<String>,
        key: Option<String>,
    ) -> Result<(), WorkerFailure> {
        let provider = access_records::provider_by_id(db, &binding.provider_id)
            .await
            .map_err(app_error)?;
        let service = provider
            .service(&binding.service_id)
            .map_err(WorkerFailure::invalid_request)?;
        if !service.adapter.requires_connection() {
            if base_url.is_some() || key.is_some() {
                return Err(WorkerFailure::invalid_request("本地算法不能导入 API 连接"));
            }
            return Ok(());
        }
        let key = normalize_connection_key(key)?;
        let base_url = validate_connection_address(
            base_url
                .as_deref()
                .ok_or_else(|| WorkerFailure::invalid_request("旧配置缺少接口地址"))?,
            key.as_deref(),
        )?;
        let id = access_records::allocate_connection_id(db)
            .await
            .map_err(app_error)?;
        let credential_ciphertext = key
            .as_deref()
            .map(|key| CredentialCipher::from_env()?.encrypt(Some(owner), id, 1, key))
            .transpose()
            .map_err(app_error)?;
        let name = format!(
            "{}（导入 #{id}）",
            name.chars().take(48).collect::<String>()
        );
        access_records::insert_connection(
            db,
            ConnectionWrite {
                id,
                owner_user_id: Some(owner),
                provider_id: &binding.provider_id,
                name: &name,
                base_url: &base_url,
                credential_ciphertext,
                version: 1,
            },
        )
        .await
        .map_err(app_error)?;
        binding.connection_id = Some(id);
        Ok(())
    }
}
