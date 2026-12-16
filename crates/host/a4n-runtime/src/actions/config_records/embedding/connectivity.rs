use crate::actions::request_preview::{
    ModelRequestPreview, model_request_preview, provider_request_step,
};
use crate::{AppState, actions::app_error_message};
use a4n_api_contract::provider_catalog::ConfigScope;
use a4n_domain::cost::{
    ModelCapability, ModelUsageMeter, ModelUsageRecordCompletion, ModelUsageRecordStart,
};
use a4n_embedding_provider_contract::EMBEDDING_CONNECTIVITY_TEST_TEXT;
use a4n_provider_contract::EmbeddingProviderConfig;
use a4n_queue::priority::{TaskKind as QueueTaskKind, TaskPriority};
use serde::Serialize;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize)]
struct EmbeddingConnectivityPreviewRequest {
    backend: String,
    model: String,
    dimension: i32,
    input: Vec<String>,
}

pub async fn test_embedding_config(
    state: &AppState,
    user_id: i64,
    config_id: i64,
    scope: ConfigScope,
) -> Result<(), String> {
    let config =
        resolve_embedding_config_for_connectivity_test(state, user_id, config_id, scope).await?;
    let uses_sidecars = state.runtime_profile().uses_sidecars();
    #[cfg(not(feature = "embedded-embedding"))]
    if !uses_sidecars {
        return Err("当前运行环境未提供 Embedding 服务".to_string());
    }
    let sidecar_prepared = if uses_sidecars {
        Some(
            crate::sidecar_clients::prepare_embedding_connectivity_test(
                state.capabilities().embedding.clone(),
                state.capabilities().embedding_local.clone(),
                &config,
            )
            .map_err(|error| error.to_string())?,
        )
    } else {
        None
    };
    #[cfg(feature = "embedded-embedding")]
    let embedded_provider = if uses_sidecars {
        None
    } else {
        Some(
            crate::dynamic_embedding::make_provider_from_model(
                &config,
                state.embedding_models_dir(),
            )
            .map_err(|error| error.to_string())?,
        )
    };
    let cost_record = state
        .provider_runtime()
        .start_model_usage(ModelUsageRecordStart {
            request_id: uuid::Uuid::new_v4().to_string(),
            user_id: Some(user_id),
            project_id: None,
            root_project_id: None,
            workflow_run_id: None,
            generation_run_id: None,
            workflow: "embedding_connectivity_test".to_string(),
            step_key: "connectivity".to_string(),
            call_key: None,
            source: Some("connection_test".to_string()),
            capability: ModelCapability::Embedding,
            provider_config_id: Some(config.id),
            provider: Some(config.backend.clone()),
            model: Some(config.model.clone()),
            pricing: config.pricing.clone(),
            request_json: Some(serde_json::json!({
                "model": config.model,
                "input": [EMBEDDING_CONNECTIVITY_TEST_TEXT],
            })),
        })
        .await
        .map_err(|error| error.to_string())?;
    let result = if uses_sidecars {
        let (client, payload, package) =
            sidecar_prepared.ok_or_else(|| "Embedding sidecar 预检状态缺失".to_string())?;
        state
            .provider_runtime()
            .queue_run_tracked_for_package(
                QueueTaskKind::EmbeddingCall,
                TaskPriority::High,
                package,
                CancellationToken::new(),
                || async move {
                    crate::sidecar_clients::test_embedding_config_via_sidecar(client, payload).await
                },
            )
            .await
    } else {
        #[cfg(feature = "embedded-embedding")]
        {
            let provider = embedded_provider
                .ok_or_else(|| "Embedding embedded Provider 预检状态缺失".to_string())?;
            state
                .provider_runtime()
                .queue_run_tracked(
                    QueueTaskKind::EmbeddingCall,
                    TaskPriority::High,
                    None,
                    || async move {
                        provider
                            .test_connection()
                            .await
                            .map_err(a4n_error::AppError::from)
                    },
                )
                .await
        }
        #[cfg(not(feature = "embedded-embedding"))]
        unreachable!("embedded profiles were rejected before starting the connectivity test");
    };
    let status = if result.is_ok() {
        "completed"
    } else {
        "failed"
    };
    state
        .provider_runtime()
        .finish_model_usage(
            cost_record,
            ModelUsageRecordCompletion {
                status: status.to_string(),
                meter: ModelUsageMeter {
                    input_tokens: Some(1),
                    estimated: true,
                    ..Default::default()
                },
                error_kind: result.as_ref().err().map(|_| "provider".to_string()),
                error_message: result.as_ref().err().map(ToString::to_string),
            },
        )
        .await
        .map_err(|error| error.to_string())?;
    result.map_err(|error| error.to_string())
}

pub async fn preview_test_embedding_config_request(
    state: &AppState,
    user_id: i64,
    config_id: i64,
    scope: ConfigScope,
) -> Result<ModelRequestPreview, String> {
    let config =
        resolve_embedding_config_for_connectivity_test(state, user_id, config_id, scope).await?;
    let request = build_embedding_connectivity_test_request(&config);
    Ok(model_request_preview(
        "embedding_config_connectivity_test",
        "Embedding 配置测试请求预览",
        vec![provider_request_step(
            "embedding_connectivity_test",
            "Embedding 连接测试请求",
            "embedding",
            None,
            "ready",
            Some("固定连接测试输入：test".to_string()),
            &request,
        )?],
    ))
}

async fn resolve_embedding_config_for_connectivity_test(
    state: &AppState,
    user_id: i64,
    config_id: i64,
    scope: ConfigScope,
) -> Result<EmbeddingProviderConfig, String> {
    state
        .config_read_application()
        .embedding_config_for_connectivity_test(user_id, config_id, scope)
        .await
        .map_err(app_error_message)
}

fn build_embedding_connectivity_test_request(
    config: &a4n_provider_contract::EmbeddingProviderConfig,
) -> EmbeddingConnectivityPreviewRequest {
    EmbeddingConnectivityPreviewRequest {
        backend: config.backend.clone(),
        model: config.model.clone(),
        dimension: config.dimension,
        input: vec![EMBEDDING_CONNECTIVITY_TEST_TEXT.to_string()],
    }
}
