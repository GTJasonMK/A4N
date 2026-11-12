use a4n_config_read_worker_contract::{
    BootstrapImageCommand, BootstrapVideoCommand, CONFIG_MUTATION_BASELINE_EMBEDDING_OPERATION,
    CONFIG_MUTATION_BASELINE_IMAGE_OPERATION, CONFIG_MUTATION_BASELINE_VIDEO_OPERATION,
    CONFIG_MUTATION_CREATE_EMBEDDING_OPERATION, CONFIG_MUTATION_CREATE_IMAGE_OPERATION,
    CONFIG_MUTATION_CREATE_VIDEO_OPERATION, CONFIG_MUTATION_DELETE_EMBEDDING_OPERATION,
    CONFIG_MUTATION_DELETE_IMAGE_OPERATION, CONFIG_MUTATION_DELETE_VIDEO_OPERATION,
    CONFIG_MUTATION_SET_DEFAULT_EMBEDDING_OPERATION, CONFIG_MUTATION_SET_DEFAULT_IMAGE_OPERATION,
    CONFIG_MUTATION_SET_DEFAULT_VIDEO_OPERATION, CONFIG_MUTATION_UPDATE_EMBEDDING_OPERATION,
    CONFIG_MUTATION_UPDATE_IMAGE_OPERATION, CONFIG_MUTATION_UPDATE_VIDEO_OPERATION,
};
use a4n_db::config::{EmbeddingConfigRecordInput, ImageConfigRecordInput, VideoConfigRecordInput};

impl WorkerState {
    async fn baseline_embedding(
        &self,
        request: WorkerEnvelope<EmptyInput>,
    ) -> Result<bool, WorkerFailure> {
        let input = CreateEmbeddingInput {
            name: "基础本地哈希向量".into(),
            binding: ModelConfigBinding {
                provider_id: "local-hash".into(),
                service_id: "embedding".into(),
                connection_id: None,
                scope: ConfigScope::System,
            },
            model: "local-sha256-hash".into(),
            dimension: 384,
            batch_size: 100,
            pricing: Default::default(),
        };
        self.bootstrap_model(
            &request,
            CONFIG_MUTATION_BASELINE_EMBEDDING_OPERATION,
            ModelDraft::Embedding(input),
            None,
            None,
        )
        .await
    }
    async fn baseline_image(
        &self,
        request: WorkerEnvelope<BootstrapImageCommand>,
    ) -> Result<bool, WorkerFailure> {
        let input = request.payload.0.clone();
        self.bootstrap_model(
            &request,
            CONFIG_MUTATION_BASELINE_IMAGE_OPERATION,
            ModelDraft::Image(input.config),
            input.base_url,
            input.api_key,
        )
        .await
    }
    async fn baseline_video(
        &self,
        request: WorkerEnvelope<BootstrapVideoCommand>,
    ) -> Result<bool, WorkerFailure> {
        let input = request.payload.0.clone();
        self.bootstrap_model(
            &request,
            CONFIG_MUTATION_BASELINE_VIDEO_OPERATION,
            ModelDraft::Video(input.config),
            input.base_url,
            input.api_key,
        )
        .await
    }

    async fn create_image(
        &self,
        request: WorkerEnvelope<CreateImageCommand>,
    ) -> Result<ImageConfigSummary, WorkerFailure> {
        let draft = ModelDraft::Image(request.payload.0.clone());
        summarize_image(
            self.write_model(
                &request,
                CONFIG_MUTATION_CREATE_IMAGE_OPERATION,
                draft,
                None,
            )
            .await?,
        )
    }
    async fn update_image(
        &self,
        request: WorkerEnvelope<UpdateImageCommand>,
    ) -> Result<ImageConfigSummary, WorkerFailure> {
        let draft = ModelDraft::Image(request.payload.input.config.clone());
        summarize_image(
            self.write_model(
                &request,
                CONFIG_MUTATION_UPDATE_IMAGE_OPERATION,
                draft,
                Some((
                    request.payload.config_id,
                    request.payload.input.expected_revision,
                )),
            )
            .await?,
        )
    }
    async fn set_default_image(
        &self,
        request: WorkerEnvelope<ConfigIdInput>,
    ) -> Result<(), WorkerFailure> {
        self.select_default_model(
            request,
            CONFIG_MUTATION_SET_DEFAULT_IMAGE_OPERATION,
            ModelModality::Image,
        )
        .await
    }
    async fn delete_image(
        &self,
        request: WorkerEnvelope<ConfigIdInput>,
    ) -> Result<(), WorkerFailure> {
        self.delete_owned_model(
            request,
            CONFIG_MUTATION_DELETE_IMAGE_OPERATION,
            ModelModality::Image,
        )
        .await
    }

    async fn create_video(
        &self,
        request: WorkerEnvelope<CreateVideoCommand>,
    ) -> Result<VideoConfigSummary, WorkerFailure> {
        let draft = ModelDraft::Video(request.payload.0.clone());
        summarize_video(
            self.write_model(
                &request,
                CONFIG_MUTATION_CREATE_VIDEO_OPERATION,
                draft,
                None,
            )
            .await?,
        )
    }
    async fn update_video(
        &self,
        request: WorkerEnvelope<UpdateVideoCommand>,
    ) -> Result<VideoConfigSummary, WorkerFailure> {
        let draft = ModelDraft::Video(request.payload.input.config.clone());
        summarize_video(
            self.write_model(
                &request,
                CONFIG_MUTATION_UPDATE_VIDEO_OPERATION,
                draft,
                Some((
                    request.payload.config_id,
                    request.payload.input.expected_revision,
                )),
            )
            .await?,
        )
    }
    async fn set_default_video(
        &self,
        request: WorkerEnvelope<ConfigIdInput>,
    ) -> Result<(), WorkerFailure> {
        self.select_default_model(
            request,
            CONFIG_MUTATION_SET_DEFAULT_VIDEO_OPERATION,
            ModelModality::Video,
        )
        .await
    }
    async fn delete_video(
        &self,
        request: WorkerEnvelope<ConfigIdInput>,
    ) -> Result<(), WorkerFailure> {
        self.delete_owned_model(
            request,
            CONFIG_MUTATION_DELETE_VIDEO_OPERATION,
            ModelModality::Video,
        )
        .await
    }

    async fn create_embedding(
        &self,
        request: WorkerEnvelope<CreateEmbeddingCommand>,
    ) -> Result<EmbeddingConfigSummary, WorkerFailure> {
        let draft = ModelDraft::Embedding(request.payload.0.clone());
        summarize_embedding(
            self.write_model(
                &request,
                CONFIG_MUTATION_CREATE_EMBEDDING_OPERATION,
                draft,
                None,
            )
            .await?,
        )
    }
    async fn update_embedding(
        &self,
        request: WorkerEnvelope<UpdateEmbeddingCommand>,
    ) -> Result<EmbeddingConfigSummary, WorkerFailure> {
        let draft = ModelDraft::Embedding(request.payload.input.config.clone());
        summarize_embedding(
            self.write_model(
                &request,
                CONFIG_MUTATION_UPDATE_EMBEDDING_OPERATION,
                draft,
                Some((
                    request.payload.config_id,
                    request.payload.input.expected_revision,
                )),
            )
            .await?,
        )
    }
    async fn set_default_embedding(
        &self,
        request: WorkerEnvelope<ConfigIdInput>,
    ) -> Result<(), WorkerFailure> {
        self.select_default_model(
            request,
            CONFIG_MUTATION_SET_DEFAULT_EMBEDDING_OPERATION,
            ModelModality::Embedding,
        )
        .await
    }
    async fn delete_embedding(
        &self,
        request: WorkerEnvelope<ConfigIdInput>,
    ) -> Result<(), WorkerFailure> {
        self.delete_owned_model(
            request,
            CONFIG_MUTATION_DELETE_EMBEDDING_OPERATION,
            ModelModality::Embedding,
        )
        .await
    }
}

fn image_record_input(
    input: ImageConfigInput,
    bound: ResolvedModelBinding,
) -> Result<ImageConfigRecordInput, WorkerFailure> {
    let params =
        a4n_config::validate_image_config_params(a4n_domain::image::CreateImageConfigParams {
            name: input.name,
            backend: bound.service.adapter.backend_id().into(),
            base_url: bound.required_base_url().map_err(app_error)?.into(),
            api_key_encrypted: bound.api_key.clone(),
            model: input.model,
            max_concurrent: input.max_concurrent,
            supported_sizes: input.supported_sizes,
        })
        .map_err(app_error)?;
    Ok(ImageConfigRecordInput {
        access: bound.access,
        name: params.name,
        backend: params.backend,
        base_url: params.base_url,
        api_key_encrypted: None,
        model: params.model,
        max_concurrent: params.max_concurrent,
        supported_sizes_json: a4n_config::image_sizes_to_json(&params.supported_sizes)
            .map_err(app_error)?,
        pricing_json: pricing_json(input.pricing).map_err(app_error)?,
    })
}

fn video_record_input(
    input: VideoConfigInput,
    bound: ResolvedModelBinding,
) -> Result<VideoConfigRecordInput, WorkerFailure> {
    if bound
        .service
        .limits
        .max_duration_secs
        .is_some_and(|max| input.max_duration_secs as i64 > max as i64)
    {
        return Err(WorkerFailure::invalid_request(
            "模型时长上限超出接入服务限制",
        ));
    }
    let params = a4n_video::validate_video_config_params(a4n_video::VideoConfigParams {
        name: input.name,
        backend: bound.service.adapter.backend_id().into(),
        base_url: bound.required_base_url().map_err(app_error)?.into(),
        api_key_encrypted: bound.api_key.clone(),
        model: input.model,
        max_concurrent: input.max_concurrent,
        default_width: input.default_width,
        default_height: input.default_height,
        default_duration_secs: input.default_duration_secs,
        min_duration_secs: input.min_duration_secs,
        max_duration_secs: input.max_duration_secs,
        duration_mode: input.duration_mode.to_string(),
        supported_durations_json: input.supported_durations_json,
        default_fps: input.default_fps,
    })
    .map_err(WorkerFailure::invalid_request)?;
    Ok(VideoConfigRecordInput {
        access: bound.access,
        name: params.name,
        backend: params.backend,
        base_url: params.base_url,
        api_key_encrypted: None,
        model: params.model,
        max_concurrent: params.max_concurrent,
        default_width: params.default_width,
        default_height: params.default_height,
        default_duration_secs: params.default_duration_secs,
        min_duration_secs: params.min_duration_secs,
        max_duration_secs: params.max_duration_secs,
        duration_mode: params.duration_mode,
        supported_durations_json: params.supported_durations_json,
        default_fps: params.default_fps,
        pricing_json: pricing_json(input.pricing).map_err(app_error)?,
    })
}

fn embedding_record_input(
    input: CreateEmbeddingInput,
    bound: ResolvedModelBinding,
) -> Result<EmbeddingConfigRecordInput, WorkerFailure> {
    let params = a4n_config::validate_embedding_config_params(
        a4n_domain::embedding::CreateEmbeddingConfigParams {
            name: input.name,
            backend: bound.service.adapter.backend_id().into(),
            base_url: bound.base_url.clone(),
            api_key_encrypted: bound.api_key.clone(),
            model: input.model,
            dimension: input.dimension,
            batch_size: input.batch_size,
            local_model_path: None,
        },
    )
    .map_err(app_error)?;
    Ok(EmbeddingConfigRecordInput {
        access: bound.access,
        name: params.name,
        backend: params.backend,
        base_url: params.base_url,
        api_key_encrypted: None,
        model: params.model,
        dimension: params.dimension,
        batch_size: params.batch_size,
        local_model_path: params.local_model_path,
        pricing_json: pricing_json(input.pricing).map_err(app_error)?,
    })
}
