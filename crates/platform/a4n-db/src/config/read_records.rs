use a4n_db_models::models::ai::{embedding_config, image_gen_config, llm_config, video_gen_config};
use a4n_domain::config::{
    EmbeddingConfigReadRecord, ImageConfigReadRecord, LlmConfigReadRecord, VideoConfigReadRecord,
};
use a4n_error::AppError;

pub fn llm_config_read_record(model: &llm_config::Model) -> Result<LlmConfigReadRecord, AppError> {
    Ok(LlmConfigReadRecord {
        access: a4n_domain::provider_access::ModelRecordAccess::from_storage(
            model.owner_user_id,
            model.provider_id.as_deref(),
            model.service_id.as_deref(),
            model.connection_id,
            model.config_revision,
        )
        .map_err(AppError::ConfigError)?,
        id: model.id,
        name: model.name.clone(),
        provider: model.provider.clone(),
        base_url: model.base_url.clone(),
        api_key_encrypted: model.api_key_encrypted.clone(),
        model: model.model.clone(),
        max_concurrent: model.max_concurrent,
        timeout_secs: model.timeout_secs,
        max_context_tokens: model.max_context_tokens,
        max_output_tokens: model.max_output_tokens,
        extra_body_json: model.extra_body_json.clone(),
        agent_protocol: model.agent_protocol.clone(),
        pricing_json: model.pricing_json.clone(),
        is_default: model.is_default,
    })
}

pub fn embedding_config_read_record(
    model: &embedding_config::Model,
) -> Result<EmbeddingConfigReadRecord, AppError> {
    Ok(EmbeddingConfigReadRecord {
        access: a4n_domain::provider_access::ModelRecordAccess::from_storage(
            model.owner_user_id,
            model.provider_id.as_deref(),
            model.service_id.as_deref(),
            model.connection_id,
            model.config_revision,
        )
        .map_err(AppError::ConfigError)?,
        id: model.id,
        name: model.name.clone(),
        backend: model.backend.clone(),
        base_url: model.base_url.clone(),
        api_key_encrypted: model.api_key_encrypted.clone(),
        model: model.model.clone(),
        dimension: model.dimension,
        batch_size: model.batch_size,
        local_model_path: model.local_model_path.clone(),
        pricing_json: model.pricing_json.clone(),
        is_default: model.is_default,
    })
}

pub fn image_config_read_record(
    model: &image_gen_config::Model,
) -> Result<ImageConfigReadRecord, AppError> {
    Ok(ImageConfigReadRecord {
        access: a4n_domain::provider_access::ModelRecordAccess::from_storage(
            model.owner_user_id,
            model.provider_id.as_deref(),
            model.service_id.as_deref(),
            model.connection_id,
            model.config_revision,
        )
        .map_err(AppError::ConfigError)?,
        id: model.id,
        name: model.name.clone(),
        backend: model.backend.clone(),
        base_url: model.base_url.clone(),
        api_key_encrypted: model.api_key_encrypted.clone(),
        model: model.model.clone(),
        max_concurrent: model.max_concurrent,
        supported_sizes_json: model.supported_sizes_json.clone(),
        pricing_json: model.pricing_json.clone(),
        is_default: model.is_default,
    })
}

pub fn video_config_read_record(
    model: &video_gen_config::Model,
) -> Result<VideoConfigReadRecord, AppError> {
    Ok(VideoConfigReadRecord {
        access: a4n_domain::provider_access::ModelRecordAccess::from_storage(
            model.owner_user_id,
            model.provider_id.as_deref(),
            model.service_id.as_deref(),
            model.connection_id,
            model.config_revision,
        )
        .map_err(AppError::ConfigError)?,
        id: model.id,
        name: model.name.clone(),
        backend: model.backend.clone(),
        base_url: model.base_url.clone(),
        api_key_encrypted: model.api_key_encrypted.clone(),
        model: model.model.clone(),
        max_concurrent: model.max_concurrent,
        default_width: model.default_width,
        default_height: model.default_height,
        default_duration_secs: model.default_duration_secs,
        min_duration_secs: model.min_duration_secs,
        max_duration_secs: model.max_duration_secs,
        duration_mode: model.duration_mode.clone(),
        supported_durations_json: model.supported_durations_json.clone(),
        default_fps: model.default_fps,
        is_default: model.is_default,
        pricing_json: model.pricing_json.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn image_record_keeps_provider_fields_used_by_host() {
        let model = image_gen_config::Model {
            owner_user_id: None,
            provider_id: Some("custom".into()),
            service_id: Some("image".into()),
            connection_id: Some(1),
            config_revision: 1,
            id: 7,
            name: "image".into(),
            backend: "openai-compatible-image".into(),
            base_url: Some("https://example.test/v1".into()),
            api_key_encrypted: Some("secret".into()),
            model: "image-model".into(),
            max_concurrent: 3,
            supported_sizes_json: json!([[1024, 1024]]),
            pricing_json: json!({}),
            is_default: true,
            created_at: Default::default(),
            updated_at: Default::default(),
        };

        assert_eq!(
            image_config_read_record(&model).unwrap(),
            ImageConfigReadRecord {
                access: a4n_domain::provider_access::ModelRecordAccess {
                    owner_user_id: None,
                    provider_id: "custom".into(),
                    service_id: "image".into(),
                    connection_id: Some(1),
                    revision: 1
                },
                id: 7,
                name: "image".into(),
                backend: "openai-compatible-image".into(),
                base_url: Some("https://example.test/v1".into()),
                api_key_encrypted: Some("secret".into()),
                model: "image-model".into(),
                max_concurrent: 3,
                supported_sizes_json: json!([[1024, 1024]]),
                pricing_json: json!({}),
                is_default: true,
            }
        );
    }
}
