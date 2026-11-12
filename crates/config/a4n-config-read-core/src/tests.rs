use super::{
    embedding_provider_config, image_connectivity_config, llm_provider_config, pricing_from_json,
};
use a4n_domain::config::{EmbeddingConfigReadRecord, ImageConfigReadRecord, LlmConfigReadRecord};
use serde_json::json;

fn execution(
    kind: a4n_domain::provider_access::ModelModality,
    backend: &str,
) -> (
    a4n_domain::provider_access::ModelRecordAccess,
    a4n_domain::provider_access::ProviderExecutionIdentity,
) {
    use a4n_domain::provider_access::*;
    let (provider_id, service_id) = legacy_provider_service(kind, backend).unwrap();
    let provider = builtin_providers()
        .into_iter()
        .find(|provider| provider.id == provider_id)
        .unwrap();
    let service = provider.service(service_id).unwrap();
    (
        ModelRecordAccess {
            owner_user_id: Some(1),
            provider_id: provider_id.into(),
            service_id: service_id.into(),
            connection_id: Some(1),
            revision: 1,
        },
        ProviderExecutionIdentity {
            owner_user_id: Some(1),
            provider_id: provider_id.into(),
            service_id: service_id.into(),
            provider_revision: 1,
            adapter: service.adapter,
            api_key_required: service.api_key_required,
            connection_id: Some(1),
            connection_version: Some(1),
            limits: super::provider_access::effective_service_limits(service),
            text_options: service.text_options.clone(),
            trusted_internal_origin: None,
        },
    )
}

#[test]
fn invalid_pricing_json_is_rejected_instead_of_defaulting() {
    assert!(pricing_from_json(&json!({"currency": "US"})).is_err());
}

#[test]
fn connectivity_config_mapping_preserves_provider_fields() {
    use a4n_domain::provider_access::ModelModality;
    let (access, identity) = execution(ModelModality::Llm, "openai");
    let llm = llm_provider_config(
        LlmConfigReadRecord {
            access,
            id: 7,
            name: "llm".into(),
            provider: "openai".into(),
            base_url: "https://example.test/v1".into(),
            api_key_encrypted: Some("secret".into()),
            model: "test-model".into(),
            max_concurrent: 2,
            timeout_secs: 30,
            max_context_tokens: 128_000,
            max_output_tokens: 8_192,
            agent_protocol: "native_tool_calling".into(),
            extra_body_json: Some(json!({"reasoning": {"effort": "low"}})),
            pricing_json: json!({}),
            is_default: true,
        },
        identity,
    )
    .unwrap();
    assert_eq!(llm.id, 7);
    assert_eq!(llm.api_key.as_deref(), Some("secret"));
    assert_eq!(
        llm.extra_body_json,
        Some(json!({"reasoning": {"effort": "low"}}))
    );

    let (access, identity) = execution(ModelModality::Embedding, "api");
    let embedding = embedding_provider_config(
        EmbeddingConfigReadRecord {
            access,
            id: 9,
            name: "embedding".into(),
            backend: "api".into(),
            base_url: Some("https://example.test".into()),
            api_key_encrypted: Some("embedding-secret".into()),
            model: "embedding-model".into(),
            dimension: 768,
            batch_size: 16,
            local_model_path: Some("/tmp/model".into()),
            pricing_json: json!({}),
            is_default: false,
        },
        identity,
    )
    .unwrap();
    assert_eq!(embedding.id, 9);
    assert_eq!(embedding.api_key.as_deref(), Some("embedding-secret"));
    assert_eq!(embedding.local_model_path.as_deref(), Some("/tmp/model"));

    let (access, identity) = execution(ModelModality::Image, "openai-compatible-image");
    let image = image_connectivity_config(
        ImageConfigReadRecord {
            access,
            id: 11,
            name: "image".into(),
            backend: "openai-compatible-image".into(),
            base_url: Some("https://example.test/v1".into()),
            api_key_encrypted: Some("image-secret".into()),
            model: "image-model".into(),
            max_concurrent: 1,
            supported_sizes_json: json!([{"width": 1024, "height": 1024}]),
            pricing_json: json!({}),
            is_default: true,
        },
        identity,
    )
    .unwrap();
    assert_eq!(image.id, 11);
    assert_eq!(image.api_key.as_deref(), Some("image-secret"));
    assert_eq!(image.base_url.as_deref(), Some("https://example.test/v1"));
    assert_eq!(
        image.supported_sizes_json,
        json!([{"width": 1024, "height": 1024}])
    );
}

#[test]
fn service_limits_only_reduce_adapter_capabilities() {
    use a4n_domain::provider_access::*;
    let mut provider = builtin_providers()
        .into_iter()
        .find(|provider| provider.id == "custom")
        .unwrap();
    let service = provider
        .services
        .iter_mut()
        .find(|service| service.adapter == ModelAdapter::OpenaiCompatibleVideo)
        .unwrap();
    service.limits.max_duration_secs = Some(8);
    service.limits.max_reference_images = Some(0);
    service.limits.last_frame = Some(false);
    let limits = super::provider_access::effective_service_limits(service);
    assert_eq!(limits.max_duration_secs, Some(8));
    assert_eq!(limits.max_reference_images, Some(0));
    assert_eq!(limits.last_frame, Some(false));
    service.limits.max_duration_secs = Some(9999);
    assert!(super::provider_access::validate_provider_capabilities(&provider).is_err());
}
