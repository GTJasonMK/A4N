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
        a4n_config_read_core::provider_access::visible_models(
            self.database.executor(),
            user_id,
            request.payload.scope,
            kind,
        )
        .await
        .map_err(app_error)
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
