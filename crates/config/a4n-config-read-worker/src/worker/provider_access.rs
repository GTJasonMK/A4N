use a4n_api_contract::config::{
    CreateEmbeddingInput, CreateLlmInput, ImageConfigInput, VideoConfigInput,
};
use a4n_config::provider_credentials::CredentialCipher;
use a4n_config_read_core::provider_access::ResolvedModelBinding;
use a4n_db::config::provider_access::{self as access_records, ConnectionWrite};
use a4n_domain::config::{ModelConfigRecord, StoredProviderModel};

use a4n_config_read_core::settings::ModelDraft;

fn normalize_model_draft(
    draft: ModelDraft,
    bound: ResolvedModelBinding,
) -> Result<access_records::ModelWrite, WorkerFailure> {
    Ok(match draft {
        ModelDraft::Llm(input) => access_records::ModelWrite::Llm(llm_record_input(input, bound)?),
        ModelDraft::Image(input) => {
            access_records::ModelWrite::Image(image_record_input(input, bound)?)
        }
        ModelDraft::Video(input) => {
            access_records::ModelWrite::Video(video_record_input(input, bound)?)
        }
        ModelDraft::Embedding(input) => {
            access_records::ModelWrite::Embedding(embedding_record_input(input, bound)?)
        }
    })
}

impl WorkerState {
    async fn write_model<T: serde::Serialize>(
        &self,
        request: &WorkerEnvelope<T>,
        operation: &str,
        draft: ModelDraft,
        update: Option<(i64, i64)>,
    ) -> Result<StoredProviderModel, WorkerFailure> {
        let kind = draft.kind();
        if !a4n_domain::provider_access::is_model_manufacturer(&draft.binding().provider_id) {
            return Err(WorkerFailure::invalid_request("请选择模型所属厂家；调用地址可填写官方或中转地址"));
        }
        let owner = self
            .request_owner(request, operation, draft.binding().scope)
            .await?;
        let transaction = self.database.begin().await.map_err(app_error)?;
        let revision = match update {
            Some((id, revision)) => {
                access_records::lock_model_record(
                    &transaction,
                    owner,
                    kind,
                    positive_id(id)?,
                    revision,
                )
                .await
                .map_err(app_error)?;
                next_model_revision(revision)?
            }
            None => 1,
        };
        let bound = self
            .resolve_model_binding(&transaction, owner, draft.binding(), kind, revision)
            .await?;
        let normalized = normalize_model_draft(draft, bound)?;
        let id =
            access_records::save_model_record(&transaction, normalized, update.map(|(id, _)| id))
                .await
                .map_err(app_error)?;
        if update.is_none() {
            access_records::assign_first_account_default(&transaction, owner, kind, id)
                .await
                .map_err(app_error)?;
        }
        let result = access_records::model_record(&transaction, owner, kind, id)
            .await
            .map_err(app_error)?;
        transaction
            .commit()
            .await
            .map_err(|error| app_error(error.into()))?;
        Ok(result)
    }

    async fn bootstrap_model<T: serde::Serialize>(
        &self,
        request: &WorkerEnvelope<T>,
        operation: &str,
        mut draft: ModelDraft,
        base_url: Option<String>,
        api_key: Option<String>,
    ) -> Result<bool, WorkerFailure> {
        validate_service_request(request, operation)?;
        let kind = draft.kind();
        let transaction = self.database.begin().await.map_err(app_error)?;
        access_records::lock_system_config(&transaction, kind)
            .await
            .map_err(app_error)?;
        if !access_records::model_records(&transaction, None, kind, None)
            .await
            .map_err(app_error)?
            .is_empty()
        {
            return Ok(false);
        }
        let binding = a4n_config_read_core::provider_access::manufacturer_binding_for_import(&transaction, draft.binding(), draft.model()).await.map_err(app_error)?;
        *draft.binding_mut() = binding;
        self.bootstrap_connection(
            &transaction,
            draft.binding_mut(),
            "系统初始连接",
            base_url,
            api_key,
        )
        .await?;
        let bound = self
            .resolve_model_binding(&transaction, None, draft.binding(), kind, 1)
            .await?;
        let id = access_records::save_model_record(
            &transaction,
            normalize_model_draft(draft, bound)?,
            None,
        )
        .await
        .map_err(app_error)?;
        access_records::set_system_default(&transaction, kind, id)
            .await
            .map_err(app_error)?;
        transaction
            .commit()
            .await
            .map_err(|error| app_error(error.into()))?;
        Ok(true)
    }

    async fn bootstrap_connection(
        &self,
        db: &impl a4n_db::ConnectionTrait,
        binding: &mut ModelConfigBinding,
        name: &str,
        base_url: Option<String>,
        api_key: Option<String>,
    ) -> Result<(), WorkerFailure> {
        if binding.scope != ConfigScope::System || binding.connection_id.is_some() {
            return Err(WorkerFailure::invalid_request("初始化配置必须新建系统连接"));
        }
        let provider = access_records::provider_by_id(db, &binding.provider_id)
            .await
            .map_err(app_error)?;
        let service = provider
            .service(&binding.service_id)
            .map_err(WorkerFailure::invalid_request)?;
        if !service.adapter.requires_connection() {
            if base_url.is_some() || api_key.is_some() {
                return Err(WorkerFailure::invalid_request("本地算法不接受连接参数"));
            }
            return Ok(());
        }
        let key = normalize_connection_key(api_key)?;
        let base_url = validate_connection_address(
            base_url
                .as_deref()
                .ok_or_else(|| WorkerFailure::invalid_request("初始化模型缺少 API 地址"))?,
            key.as_deref(),
        )?;
        let id = access_records::allocate_connection_id(db)
            .await
            .map_err(app_error)?;
        let ciphertext = key
            .as_deref()
            .map(|key| CredentialCipher::from_env()?.encrypt(None, id, 1, key))
            .transpose()
            .map_err(app_error)?;
        access_records::insert_connection(
            db,
            ConnectionWrite {
                id,
                owner_user_id: None,
                provider_id: &binding.provider_id,
                name: &format!("{name} #{id}"),
                base_url: &base_url,
                credential_ciphertext: ciphertext,
                version: 1,
            },
        )
        .await
        .map_err(app_error)?;
        binding.connection_id = Some(id);
        Ok(())
    }

    async fn select_default_model(
        &self,
        request: WorkerEnvelope<ConfigIdInput>,
        operation: &str,
        kind: ModelModality,
    ) -> Result<(), WorkerFailure> {
        let owner = self
            .request_owner(&request, operation, request.payload.scope)
            .await?;
        if request.payload.config_id == -1 {
            let owner =
                owner.ok_or_else(|| WorkerFailure::invalid_request("系统配置不能选择模板别名"))?;
            let transaction = self.database.begin().await.map_err(app_error)?;
            let template = self
                .template_binding(&transaction, owner, kind, None)
                .await?;
            let bound = self
                .resolve_model_binding(&transaction, Some(owner), &template, kind, 1)
                .await?;
            bound
                .identity
                .validate_api_key(bound.api_key.as_deref())
                .map_err(WorkerFailure::invalid_request)?;
            access_records::select_account_template(&transaction, owner, kind)
                .await
                .map_err(app_error)?;
            return transaction
                .commit()
                .await
                .map_err(|error| app_error(error.into()));
        }
        let id = positive_id(request.payload.config_id)?;
        let transaction = self.database.begin().await.map_err(app_error)?;
        let model = access_records::model_record(&transaction, owner, kind, id)
            .await
            .map_err(app_error)?;
        if !model.provider_enabled || !model.service.enabled {
            return Err(WorkerFailure::invalid_request("厂家或接入服务已停用"));
        }
        let bound = self
            .resolve_model_binding(
                &transaction,
                owner,
                &model.record.access().binding(),
                kind,
                model.record.access().revision,
            )
            .await?;
        bound
            .identity
            .validate_api_key(bound.api_key.as_deref())
            .map_err(WorkerFailure::invalid_request)?;
        match owner {
            Some(owner) => access_records::set_account_default(&transaction, owner, kind, id)
                .await
                .map_err(app_error)?,
            None => access_records::set_system_default(&transaction, kind, id)
                .await
                .map_err(app_error)?,
        }
        transaction
            .commit()
            .await
            .map_err(|error| app_error(error.into()))
    }

    async fn delete_owned_model(
        &self,
        request: WorkerEnvelope<ConfigIdInput>,
        operation: &str,
        kind: ModelModality,
    ) -> Result<(), WorkerFailure> {
        let owner = self
            .request_owner(&request, operation, request.payload.scope)
            .await?;
        let id = positive_id(request.payload.config_id)?;
        let transaction = self.database.begin().await.map_err(app_error)?;
        let model = access_records::model_record(&transaction, owner, kind, id)
            .await
            .map_err(app_error)?;
        access_records::lock_model_record(
            &transaction,
            owner,
            kind,
            id,
            model.record.access().revision,
        )
        .await
        .map_err(app_error)?;
        ensure_default_config_delete_allowed("模型配置", model.record.is_default())
            .map_err(app_error)?;
        if kind == ModelModality::Video
            && !a4n_db::config::active_generated_video_ids_for_config(&transaction, id)
                .await
                .map_err(app_error)?
                .is_empty()
        {
            return Err(WorkerFailure::conflict("该模型仍有关联的生成中视频"));
        }
        match kind {
            ModelModality::Llm => a4n_db::config::delete_llm_config_record(&transaction, id).await,
            ModelModality::Image => {
                a4n_db::config::delete_image_config_record(&transaction, id).await
            }
            ModelModality::Video => {
                a4n_db::config::delete_video_config_record(&transaction, id).await
            }
            ModelModality::Embedding => {
                a4n_db::config::delete_embedding_config_record(&transaction, id).await
            }
        }
        .map_err(app_error)?;
        transaction
            .commit()
            .await
            .map_err(|error| app_error(error.into()))
    }

    async fn template_binding(
        &self,
        db: &impl a4n_db::ConnectionTrait,
        owner: i64,
        kind: ModelModality,
        connection: Option<i64>,
    ) -> Result<ModelConfigBinding, WorkerFailure> {
        if kind == ModelModality::Embedding {
            return Err(WorkerFailure::invalid_request("Embedding 不使用系统模板"));
        }
        let id = access_records::system_default_model_id(db, kind)
            .await
            .map_err(app_error)?;
        let model = access_records::model_record(db, None, kind, id)
            .await
            .map_err(app_error)?;
        let mut binding = model.record.access().binding();
        binding.scope = ConfigScope::Personal;
        binding.connection_id = match connection {
            Some(id) => Some(positive_id(id)?),
            None => access_records::account_template_connection_id(db, owner, kind)
                .await
                .map_err(app_error)?,
        };
        Ok(binding)
    }

    async fn select_system_model(
        &self,
        request: WorkerEnvelope<SelectSystemModelInput>,
    ) -> Result<(), WorkerFailure> {
        let owner = self
            .request_owner(
                &request,
                CONFIG_SELECT_SYSTEM_MODEL_OPERATION,
                ConfigScope::Personal,
            )
            .await?
            .expect("personal owner");
        let transaction = self.database.begin().await.map_err(app_error)?;
        let binding = self
            .template_binding(
                &transaction,
                owner,
                request.payload.modality,
                Some(request.payload.connection_id),
            )
            .await?;
        let bound = self
            .resolve_model_binding(
                &transaction,
                Some(owner),
                &binding,
                request.payload.modality,
                1,
            )
            .await?;
        bound
            .identity
            .validate_api_key(bound.api_key.as_deref())
            .map_err(WorkerFailure::invalid_request)?;
        access_records::bind_account_template_connection(
            &transaction,
            owner,
            request.payload.modality,
            request.payload.connection_id,
        )
        .await
        .map_err(app_error)?;
        access_records::select_account_template(&transaction, owner, request.payload.modality)
            .await
            .map_err(app_error)?;
        transaction
            .commit()
            .await
            .map_err(|error| app_error(error.into()))
    }

    async fn resolve_model_binding(
        &self,
        db: &impl a4n_db::ConnectionTrait,
        owner: Option<i64>,
        binding: &ModelConfigBinding,
        kind: ModelModality,
        revision: i64,
    ) -> Result<ResolvedModelBinding, WorkerFailure> {
        a4n_config_read_core::provider_access::resolve_model_binding(
            db, owner, binding, kind, revision, true,
        )
        .await
        .map_err(app_error)
    }

    async fn request_owner<T: serde::Serialize>(
        &self,
        request: &WorkerEnvelope<T>,
        operation: &str,
        scope: ConfigScope,
    ) -> Result<Option<i64>, WorkerFailure> {
        validate_user_request(request, operation)?;
        let user_id = request.principal.parse_user_id()?;
        a4n_config_read_core::provider_access::authorize_scope(
            self.database.executor(),
            user_id,
            scope,
        )
        .await
        .map_err(app_error)
    }

    async fn provider_catalog(
        &self,
        request: WorkerEnvelope<EmptyInput>,
    ) -> Result<ModelProviderCatalog, WorkerFailure> {
        self.request_owner(
            &request,
            CONFIG_PROVIDER_CATALOG_OPERATION,
            ConfigScope::Personal,
        )
        .await?;
        let mut providers: Vec<_> = access_records::list_providers(self.database.executor())
                .await
                .map_err(app_error)?
                .into_iter()
                .filter(|provider| a4n_domain::provider_access::is_model_manufacturer(&provider.id))
                .collect();
        let official = a4n_domain::provider_access::builtin_providers();
        for provider in &mut providers {
            if let Some(defaults) = official.iter().find(|defaults| defaults.id == provider.id) {
                provider.services.sort_by_key(|service| defaults.services.iter().position(|default| default.id == service.id).unwrap_or(usize::MAX));
            }
        }
        Ok(ModelProviderCatalog {
            providers,
            adapters: a4n_config_read_core::provider_access::adapter_descriptors(),
        })
    }

    async fn create_model_provider(
        &self,
        request: WorkerEnvelope<ModelProvider>,
    ) -> Result<ModelProvider, WorkerFailure> {
        self.request_owner(
            &request,
            CONFIG_PROVIDER_CREATE_OPERATION,
            ConfigScope::System,
        )
        .await?;
        validate_provider_capabilities(&request.payload)?;
        if request.payload.revision != 1 {
            return Err(WorkerFailure::invalid_request("新厂家版本必须为 1"));
        }
        let transaction = self.database.begin().await.map_err(app_error)?;
        access_records::insert_provider(&transaction, &request.payload)
            .await
            .map_err(app_error)?;
        let result = access_records::provider_by_id(&transaction, &request.payload.id)
            .await
            .map_err(app_error)?;
        transaction
            .commit()
            .await
            .map_err(|error| app_error(error.into()))?;
        Ok(result)
    }

    async fn update_model_provider(
        &self,
        request: WorkerEnvelope<ModelProvider>,
    ) -> Result<ModelProvider, WorkerFailure> {
        self.request_owner(
            &request,
            CONFIG_PROVIDER_UPDATE_OPERATION,
            ConfigScope::System,
        )
        .await?;
        validate_provider_capabilities(&request.payload)?;
        let transaction = self.database.begin().await.map_err(app_error)?;
        let result = access_records::update_provider(&transaction, &request.payload)
            .await
            .map_err(app_error)?;
        transaction
            .commit()
            .await
            .map_err(|error| app_error(error.into()))?;
        Ok(result)
    }

    async fn delete_model_provider(
        &self,
        request: WorkerEnvelope<DeleteModelProvider>,
    ) -> Result<(), WorkerFailure> {
        self.request_owner(
            &request,
            CONFIG_PROVIDER_DELETE_OPERATION,
            ConfigScope::System,
        )
        .await?;
        access_records::delete_provider(
            self.database.executor(),
            &request.payload.id,
            request.payload.expected_revision,
        )
        .await
        .map_err(app_error)
    }

    async fn provider_connections(
        &self,
        request: WorkerEnvelope<ConnectionListInput>,
    ) -> Result<Vec<ProviderConnectionSummary>, WorkerFailure> {
        let owner = self
            .request_owner(
                &request,
                CONFIG_CONNECTION_LIST_OPERATION,
                request.payload.scope,
            )
            .await?;
        access_records::list_connections(self.database.executor(), owner)
            .await
            .map_err(app_error)
    }

    async fn create_provider_connection(
        &self,
        request: WorkerEnvelope<CreateProviderConnection>,
    ) -> Result<ProviderConnectionSummary, WorkerFailure> {
        let owner = self
            .request_owner(
                &request,
                CONFIG_CONNECTION_CREATE_OPERATION,
                request.payload.scope,
            )
            .await?;
        let input = request.payload;
        if !a4n_domain::provider_access::is_model_manufacturer(&input.provider_id) {
            return Err(WorkerFailure::invalid_request("连接应绑定模型厂家，不能绑定中转平台"));
        }
        let name = connection_name(&input.name)?;
        let key = normalize_connection_key(input.api_key)?;
        let base_url = validate_connection_address(&input.base_url, key.as_deref())?;
        let transaction = self.database.begin().await.map_err(app_error)?;
        let provider = access_records::provider_by_id(&transaction, &input.provider_id)
            .await
            .map_err(app_error)?;
        if !provider.enabled {
            return Err(WorkerFailure::invalid_request("该厂家已停用"));
        }
        let id = access_records::allocate_connection_id(&transaction)
            .await
            .map_err(app_error)?;
        let ciphertext = key
            .as_deref()
            .map(|key| CredentialCipher::from_env()?.encrypt(owner, id, 1, key))
            .transpose()
            .map_err(app_error)?;
        access_records::insert_connection(
            &transaction,
            ConnectionWrite {
                id,
                owner_user_id: owner,
                provider_id: &input.provider_id,
                name: &name,
                base_url: &base_url,
                credential_ciphertext: ciphertext,
                version: 1,
            },
        )
        .await
        .map_err(app_error)?;
        let result = access_records::connection_version(&transaction, owner, id, None)
            .await
            .map_err(app_error)?
            .summary;
        transaction
            .commit()
            .await
            .map_err(|error| app_error(error.into()))?;
        Ok(result)
    }

    async fn update_provider_connection(
        &self,
        request: WorkerEnvelope<UpdateProviderConnection>,
    ) -> Result<ProviderConnectionSummary, WorkerFailure> {
        let owner = self
            .request_owner(
                &request,
                CONFIG_CONNECTION_UPDATE_OPERATION,
                request.payload.scope,
            )
            .await?;
        let input = request.payload;
        let transaction = self.database.begin().await.map_err(app_error)?;
        let previous = access_records::connection_version(
            &transaction,
            owner,
            positive_id(input.connection_id)?,
            None,
        )
        .await
        .map_err(app_error)?;
        if input.expected_revision != previous.summary.revision {
            return Err(WorkerFailure::conflict("连接版本已变化，请重新读取"));
        }
        let key = match input.credential {
            CredentialChange::Keep {} => previous
                .credential_ciphertext
                .as_deref()
                .map(|ciphertext| {
                    CredentialCipher::from_env()?.decrypt(
                        owner,
                        input.connection_id,
                        previous.summary.revision,
                        ciphertext,
                    )
                })
                .transpose()
                .map_err(app_error)?,
            CredentialChange::Replace { api_key } => normalize_connection_key(Some(api_key))?,
            CredentialChange::Clear {} => None,
        };
        let name = connection_name(&input.name)?;
        let base_url = validate_connection_address(&input.base_url, key.as_deref())?;
        let version = input
            .expected_revision
            .checked_add(1)
            .ok_or_else(|| WorkerFailure::invalid_request("连接版本溢出"))?;
        let ciphertext = key
            .as_deref()
            .map(|key| {
                CredentialCipher::from_env()?.encrypt(owner, input.connection_id, version, key)
            })
            .transpose()
            .map_err(app_error)?;
        access_records::update_connection(
            &transaction,
            ConnectionWrite {
                id: input.connection_id,
                owner_user_id: owner,
                provider_id: &previous.summary.provider_id,
                name: &name,
                base_url: &base_url,
                credential_ciphertext: ciphertext,
                version,
            },
            input.expected_revision,
        )
        .await
        .map_err(app_error)?;
        let result =
            access_records::connection_version(&transaction, owner, input.connection_id, None)
                .await
                .map_err(app_error)?
                .summary;
        transaction
            .commit()
            .await
            .map_err(|error| app_error(error.into()))?;
        Ok(result)
    }

    async fn delete_provider_connection(
        &self,
        request: WorkerEnvelope<DeleteProviderConnection>,
    ) -> Result<(), WorkerFailure> {
        let owner = self
            .request_owner(
                &request,
                CONFIG_CONNECTION_DELETE_OPERATION,
                request.payload.scope,
            )
            .await?;
        let transaction = self.database.begin().await.map_err(app_error)?;
        access_records::lock_video_connection(
            &transaction,
            owner,
            positive_id(request.payload.connection_id)?,
        )
        .await
        .map_err(app_error)?;
        access_records::delete_connection(
            &transaction,
            owner,
            request.payload.connection_id,
            request.payload.expected_revision,
        )
        .await
        .map_err(app_error)?;
        transaction
            .commit()
            .await
            .map_err(|error| app_error(error.into()))
    }
}

fn connection_name(value: &str) -> Result<String, WorkerFailure> {
    let value = value.trim();
    if value.is_empty() || value.len() > 256 {
        return Err(WorkerFailure::invalid_request(
            "连接名称必须为 1 至 256 个 UTF-8 字节",
        ));
    }
    Ok(value.into())
}

fn next_model_revision(revision: i64) -> Result<i64, WorkerFailure> {
    if revision <= 0 {
        return Err(WorkerFailure::invalid_request("模型版本无效"));
    }
    revision
        .checked_add(1)
        .ok_or_else(|| WorkerFailure::invalid_request("模型版本溢出"))
}

fn summarize_llm(stored: StoredProviderModel) -> Result<LlmConfigSummary, WorkerFailure> {
    llm_summary(stored).map_err(app_error)
}

fn summarize_image(stored: StoredProviderModel) -> Result<ImageConfigSummary, WorkerFailure> {
    image_summary(stored).map_err(app_error)
}

fn summarize_video(stored: StoredProviderModel) -> Result<VideoConfigSummary, WorkerFailure> {
    video_summary(stored).map_err(app_error)
}

fn summarize_embedding(
    stored: StoredProviderModel,
) -> Result<EmbeddingConfigSummary, WorkerFailure> {
    embedding_summary(stored).map_err(app_error)
}

fn normalize_connection_key(value: Option<String>) -> Result<Option<String>, WorkerFailure> {
    value
        .map(|value| {
            let value = value.trim();
            if value.is_empty() {
                return Err(WorkerFailure::invalid_request(
                    "API Key 不能为空，请使用清除操作",
                ));
            }
            Ok(value.to_string())
        })
        .transpose()
}

fn validate_connection_address(value: &str, key: Option<&str>) -> Result<String, WorkerFailure> {
    let value = a4n_domain::provider_access::validate_connection_url(value)
        .map_err(WorkerFailure::invalid_request)?;
    a4n_domain::config::validate_http_base_url(&value, "模型连接", key)
        .map_err(WorkerFailure::invalid_request)
}

fn validate_provider_capabilities(provider: &ModelProvider) -> Result<(), WorkerFailure> {
    a4n_config_read_core::provider_access::validate_provider_capabilities(provider)
        .map_err(app_error)
}
