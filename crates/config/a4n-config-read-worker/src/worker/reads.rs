impl WorkerState {
    async fn llm_exists(&self, request: WorkerEnvelope<EmptyInput>) -> Result<bool, WorkerFailure> {
        validate_service_request(&request, CONFIG_READ_LLM_EXISTS_OPERATION)?;
        Ok(
            !access_records::model_records(
                self.database.executor(),
                None,
                ModelModality::Llm,
                None,
            )
            .await
            .map_err(app_error)?
            .is_empty(),
        )
    }
    async fn image_exists(
        &self,
        request: WorkerEnvelope<EmptyInput>,
    ) -> Result<bool, WorkerFailure> {
        validate_service_request(&request, CONFIG_READ_IMAGE_EXISTS_OPERATION)?;
        Ok(!access_records::model_records(
            self.database.executor(),
            None,
            ModelModality::Image,
            None,
        )
        .await
        .map_err(app_error)?
        .is_empty())
    }
    async fn video_exists(
        &self,
        request: WorkerEnvelope<EmptyInput>,
    ) -> Result<bool, WorkerFailure> {
        validate_service_request(&request, CONFIG_READ_VIDEO_EXISTS_OPERATION)?;
        Ok(!access_records::model_records(
            self.database.executor(),
            None,
            ModelModality::Video,
            None,
        )
        .await
        .map_err(app_error)?
        .is_empty())
    }

    async fn read_models(
        &self,
        request: &WorkerEnvelope<ConnectionListInput>,
        operation: &str,
        kind: ModelModality,
    ) -> Result<Vec<StoredProviderModel>, WorkerFailure> {
        validate_user_request(request, operation)?;
        let user_id = request.principal.parse_user_id()?;
        let role = active_user_role(&self.database, user_id).await?;
        let owner = match request.payload.scope {
            ConfigScope::Personal => Some(user_id),
            ConfigScope::System => None,
        };
        let mut records =
            access_records::model_records(self.database.executor(), owner, kind, None)
                .await
                .map_err(app_error)?;
        if request.payload.scope == ConfigScope::System && role != UserRole::Admin {
            records.retain(|record| record.record.is_default());
        }
        if owner.is_some() && kind != ModelModality::Embedding {
            if let Some(mut template) =
                access_records::model_records(self.database.executor(), None, kind, None)
                    .await
                    .map_err(app_error)?
                    .into_iter()
                    .find(|record| record.record.is_default())
            {
                let connection_id = access_records::account_template_connection_id(
                    self.database.executor(),
                    user_id,
                    kind,
                )
                .await
                .map_err(app_error)?;
                let connection = match connection_id {
                    Some(id) => Some(
                        access_records::connection_version(
                            self.database.executor(),
                            Some(user_id),
                            id,
                            None,
                        )
                        .await
                        .map_err(app_error)?
                        .summary,
                    ),
                    None => None,
                };
                let is_default = access_records::account_default_selection(
                    self.database.executor(),
                    user_id,
                    kind,
                )
                .await
                .map_err(app_error)?
                .is_some_and(|(_, system)| system);
                template.has_api_key = connection
                    .as_ref()
                    .is_some_and(|connection| connection.has_api_key);
                template.base_url = connection
                    .as_ref()
                    .map(|connection| connection.base_url.clone());
                macro_rules! template_record {
                    ($record:expr, $url:expr) => {{
                        $record.id = -1;
                        $record.is_default = is_default;
                        $record.access.owner_user_id = Some(user_id);
                        $record.access.connection_id = connection_id;
                        $record.base_url = $url;
                    }};
                }
                match &mut template.record {
                    ModelConfigRecord::Llm(record) => {
                        template_record!(record, template.base_url.clone().unwrap_or_default())
                    }
                    ModelConfigRecord::Image(record) => template_record!(
                        record,
                        Some(template.base_url.clone().unwrap_or_default())
                    ),
                    ModelConfigRecord::Video(record) => template_record!(
                        record,
                        Some(template.base_url.clone().unwrap_or_default())
                    ),
                    ModelConfigRecord::Embedding(_) => unreachable!("embedding templates excluded"),
                }
                records.insert(0, template);
            }
        }
        Ok(records)
    }

    async fn configuration_caller(
        &self,
        request: &WorkerEnvelope<ConfigIdInput>,
        operation: &str,
    ) -> Result<a4n_config_read_core::provider_access::ConfigurationCaller, WorkerFailure> {
        use a4n_config_read_core::provider_access::ConfigurationCaller;
        validate_user_request(request, operation)?;
        let user_id = request.principal.parse_user_id()?;
        match request.payload.scope {
            ConfigScope::Personal => Ok(ConfigurationCaller::User(user_id)),
            ConfigScope::System => {
                a4n_config_read_core::provider_access::authorize_scope(
                    self.database.executor(),
                    user_id,
                    ConfigScope::System,
                )
                .await
                .map_err(app_error)?;
                Ok(ConfigurationCaller::System)
            }
        }
    }

    async fn discovery_connection(
        &self,
        request: WorkerEnvelope<ModelDiscoveryInput>,
    ) -> Result<a4n_provider_contract::ProviderConnectionConfig, WorkerFailure> {
        let owner = self
            .request_owner(
                &request,
                CONFIG_READ_DISCOVERY_CONNECTION_OPERATION,
                request.payload.binding.scope,
            )
            .await?;
        let transaction = self.database.begin().await.map_err(app_error)?;
        let provider =
            access_records::provider_by_id(&transaction, &request.payload.binding.provider_id)
                .await
                .map_err(app_error)?;
        let kind = provider
            .service(&request.payload.binding.service_id)
            .map_err(WorkerFailure::invalid_request)?
            .adapter
            .modality();
        let bound = self
            .resolve_model_binding(&transaction, owner, &request.payload.binding, kind, 1)
            .await?;
        let base_url = bound.required_base_url().map_err(app_error)?.to_string();
        bound
            .identity
            .validate_api_key(bound.api_key.as_deref())
            .map_err(WorkerFailure::invalid_request)?;
        transaction
            .commit()
            .await
            .map_err(|error| app_error(error.into()))?;
        Ok(a4n_provider_contract::ProviderConnectionConfig {
            identity: bound.identity,
            base_url,
            api_key: bound.api_key,
        })
    }

    async fn llm_connectivity(
        &self,
        request: WorkerEnvelope<ConfigIdInput>,
    ) -> Result<LlmProviderConfig, WorkerFailure> {
        let caller = self
            .configuration_caller(&request, CONFIG_READ_LLM_CONNECTIVITY_OPERATION)
            .await?;
        a4n_config_read_core::provider_access::resolve_llm_config(
            self.database.executor(),
            caller,
            Some(request.payload.config_id),
        )
        .await
        .map_err(app_error)
    }

    async fn embedding_connectivity(
        &self,
        request: WorkerEnvelope<ConfigIdInput>,
    ) -> Result<EmbeddingProviderConfig, WorkerFailure> {
        let caller = self
            .configuration_caller(&request, CONFIG_READ_EMBEDDING_CONNECTIVITY_OPERATION)
            .await?;
        a4n_config_read_core::provider_access::resolve_embedding_config(
            self.database.executor(),
            caller,
            Some(request.payload.config_id),
        )
        .await
        .map_err(app_error)
    }

    async fn image_connectivity(
        &self,
        request: WorkerEnvelope<ConfigIdInput>,
    ) -> Result<ImageConfigForConnectivityTest, WorkerFailure> {
        let caller = self
            .configuration_caller(&request, CONFIG_READ_IMAGE_CONNECTIVITY_OPERATION)
            .await?;
        a4n_config_read_core::provider_access::resolve_image_config(
            self.database.executor(),
            caller,
            Some(request.payload.config_id),
        )
        .await
        .map_err(app_error)
    }

    async fn llm_list(
        &self,
        request: WorkerEnvelope<ConnectionListInput>,
    ) -> Result<Vec<LlmConfigSummary>, WorkerFailure> {
        self.read_models(&request, CONFIG_READ_LLM_LIST_OPERATION, ModelModality::Llm)
            .await?
            .into_iter()
            .map(summarize_llm)
            .collect()
    }
    async fn image_list(
        &self,
        request: WorkerEnvelope<ConnectionListInput>,
    ) -> Result<Vec<ImageConfigSummary>, WorkerFailure> {
        self.read_models(
            &request,
            CONFIG_READ_IMAGE_LIST_OPERATION,
            ModelModality::Image,
        )
        .await?
        .into_iter()
        .map(summarize_image)
        .collect()
    }
    async fn video_list(
        &self,
        request: WorkerEnvelope<ConnectionListInput>,
    ) -> Result<Vec<VideoConfigSummary>, WorkerFailure> {
        self.read_models(
            &request,
            CONFIG_READ_VIDEO_LIST_OPERATION,
            ModelModality::Video,
        )
        .await?
        .into_iter()
        .map(summarize_video)
        .collect()
    }
    async fn embedding_list(
        &self,
        request: WorkerEnvelope<ConnectionListInput>,
    ) -> Result<Vec<EmbeddingConfigSummary>, WorkerFailure> {
        self.read_models(
            &request,
            CONFIG_READ_EMBEDDING_LIST_OPERATION,
            ModelModality::Embedding,
        )
        .await?
        .into_iter()
        .map(summarize_embedding)
        .collect()
    }
}
