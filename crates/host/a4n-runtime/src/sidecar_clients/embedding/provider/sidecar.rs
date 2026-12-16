use std::sync::Arc;

use a4n_api_contract::package::PackageId;
use a4n_domain::ProviderError;
use a4n_domain::cost::{
    ModelCapability, ModelUsageMeter, ModelUsageRecordCompletion, ModelUsageRecordStart,
};
use a4n_embedding_client::EmbeddingClient;
use a4n_embedding_provider_contract::{
    EmbeddingBackend, EmbeddingModelIdentity, EmbeddingProvider,
};
use a4n_error::AppError;
use a4n_provider_contract::EmbeddingProviderConfig;
use a4n_queue::priority::{TaskKind, TaskPriority};
use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use crate::provider_error::from_app_error;
use crate::provider_runtime::DynamicProviderFacade;
use crate::{dynamic_embedding, runtime_config};

use super::super::super::{service_app_error, service_error_app_error, typed_response_payload};
use super::super::contracts::{
    EmbedTextsOutput, embedding_package, embedding_request, embedding_texts_payload,
};

pub(in crate::sidecar_clients::embedding) struct SidecarEmbeddingProvider {
    metadata_dimension: usize,
    metadata_batch_size: usize,
    facade: DynamicProviderFacade,
    client: Arc<dyn EmbeddingClient>,
    local_client: Arc<dyn EmbeddingClient>,
}

impl SidecarEmbeddingProvider {
    pub(super) fn new(
        metadata_dimension: usize,
        metadata_batch_size: usize,
        facade: DynamicProviderFacade,
        client: Arc<dyn EmbeddingClient>,
        local_client: Arc<dyn EmbeddingClient>,
    ) -> Self {
        Self {
            metadata_dimension,
            metadata_batch_size,
            facade,
            client,
            local_client,
        }
    }

    async fn resolve_default_model(&self) -> Result<EmbeddingProviderConfig, AppError> {
        self.facade.default_embedding_config().await
    }

    async fn embed_via_sidecar(
        &self,
        model: EmbeddingProviderConfig,
        texts: Vec<String>,
    ) -> Result<(Vec<Vec<f32>>, EmbeddingModelIdentity), AppError> {
        let estimated_tokens = texts
            .iter()
            .map(|text| (text.chars().count() as u64 / 4).max(1))
            .sum();
        let payload = embedding_texts_payload(&model, texts)?;
        let expected_count = payload.texts.len();
        let expected_identity = dynamic_embedding::model_identity_from_config(&model)?;
        let cost_record = self
            .facade
            .start_model_usage(ModelUsageRecordStart {
                request_id: uuid::Uuid::new_v4().to_string(),
                user_id: runtime_config::current_user_id(),
                project_id: None,
                root_project_id: None,
                workflow_run_id: None,
                generation_run_id: None,
                workflow: "embedding".to_string(),
                step_key: "embed".to_string(),
                call_key: None,
                source: Some("embedding_call".to_string()),
                capability: ModelCapability::Embedding,
                provider_config_id: Some(model.id),
                provider: Some(model.backend.clone()),
                model: Some(model.model.clone()),
                pricing: model.pricing.clone(),
                request_json: crate::dynamic_embedding::embedding_request_snapshot(
                    &model.model,
                    &payload.texts,
                    payload.batch_size,
                ),
            })
            .await?;
        let package = embedding_package(payload.identity.adapter);
        let client = if package == PackageId::EmbeddingLocal {
            &self.local_client
        } else {
            &self.client
        };
        let response = self
            .facade
            .queue_run_tracked_for_package(
                TaskKind::EmbeddingCall,
                TaskPriority::Low,
                package,
                CancellationToken::new(),
                || async move {
                    let request = embedding_request(payload)?;
                    client.embed(request).await.map_err(service_error_app_error)
                },
            )
            .await;
        let response = response.and_then(|response| {
            let output: EmbedTextsOutput =
                typed_response_payload(response, "embedding").map_err(service_app_error)?;
            a4n_embedding_provider_contract::validate_embedding_output(
                &output.embeddings,
                &output.identity,
                &expected_identity,
                expected_count,
            )
            .map_err(AppError::from)?;
            Ok((output.embeddings, output.identity))
        });
        let status = if response.is_ok() {
            "completed"
        } else {
            "failed"
        };
        self.facade
            .finish_model_usage(
                cost_record,
                ModelUsageRecordCompletion {
                    status: status.to_string(),
                    meter: ModelUsageMeter {
                        input_tokens: Some(estimated_tokens),
                        estimated: true,
                        ..Default::default()
                    },
                    error_kind: response.as_ref().err().map(|_| "provider".to_string()),
                    error_message: response.as_ref().err().map(ToString::to_string),
                },
            )
            .await?;
        response
    }
}

#[async_trait]
impl EmbeddingProvider for SidecarEmbeddingProvider {
    async fn embed(&self, texts: Vec<String>) -> Result<Vec<Vec<f32>>, ProviderError> {
        self.embed_with_identity(texts)
            .await
            .map(|(embeddings, _)| embeddings)
    }

    fn dimension(&self) -> usize {
        self.metadata_dimension
    }

    fn model_name(&self) -> &str {
        "sidecar-dynamic-embedding"
    }

    fn backend(&self) -> EmbeddingBackend {
        EmbeddingBackend::Dynamic
    }

    fn batch_size(&self) -> usize {
        self.metadata_batch_size
    }

    async fn model_identity(&self) -> Result<EmbeddingModelIdentity, ProviderError> {
        let model = self.resolve_default_model().await.map_err(from_app_error)?;
        dynamic_embedding::model_identity_from_config(&model).map_err(from_app_error)
    }

    async fn embed_with_identity(
        &self,
        texts: Vec<String>,
    ) -> Result<(Vec<Vec<f32>>, EmbeddingModelIdentity), ProviderError> {
        let model = self.resolve_default_model().await.map_err(from_app_error)?;
        self.embed_via_sidecar(model, texts)
            .await
            .map_err(from_app_error)
    }
}
