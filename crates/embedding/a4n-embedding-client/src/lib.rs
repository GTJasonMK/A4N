//! Typed client for the embedding sidecar service.

use a4n_embedding_contract::{
    EmbedTextsOutput, EmbedTextsPayload, EmbeddingModelDownloadInfoSummary, EmbeddingModelPayload,
    LocalEmbeddingModelSummary,
};
use a4n_service_client::{
    HttpClientFactory, HttpSidecarTransport, ServiceClient, ServiceClientConfig,
    ServiceClientResult,
};
use a4n_service_protocol::{
    CapabilityTaskEvent, EMBEDDING_EMBED_TEXTS_PATH, EMBEDDING_LOCAL_SERVICE_NAME,
    EMBEDDING_MODEL_DELETE_PATH, EMBEDDING_MODEL_DOWNLOAD_EVENTS_PATH,
    EMBEDDING_MODEL_DOWNLOAD_INFO_PATH, EMBEDDING_MODELS_PATH, EMBEDDING_SERVICE_NAME,
    ServiceHealth, ServiceRequest, ServiceResponse, expected_capability_version_for_service,
    sidecar_resource_policy,
};
use async_trait::async_trait;
#[cfg(any(test, feature = "test-support"))]
use std::time::Duration;

pub struct HttpEmbeddingClient {
    transport: HttpSidecarTransport,
}

impl HttpEmbeddingClient {
    pub fn new(base_url: impl Into<String>) -> Self {
        Self::for_service(base_url, EMBEDDING_SERVICE_NAME)
    }

    pub fn local(base_url: impl Into<String>) -> Self {
        Self::for_service(base_url, EMBEDDING_LOCAL_SERVICE_NAME)
    }

    pub fn new_with_auth_token(base_url: impl Into<String>, token: impl Into<String>) -> Self {
        Self::new(base_url).with_auth_token(token)
    }

    pub fn with_auth_token(mut self, token: impl Into<String>) -> Self {
        self.transport = self.transport.with_auth_token(token);
        self
    }

    fn for_service(base_url: impl Into<String>, service: &'static str) -> Self {
        let config = ServiceClientConfig::new(
            service,
            expected_capability_version_for_service(service).expect("registered embedding service"),
            sidecar_resource_policy(service)
                .expect("embedding service must have a resource policy"),
        );
        Self {
            transport: HttpSidecarTransport::new(base_url, config),
        }
    }

    pub fn with_http_client_factory(mut self, factory: HttpClientFactory) -> Self {
        self.transport = self.transport.with_http_client_factory(factory);
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_test_timeouts(
        mut self,
        connect_timeout: Duration,
        request_timeout: Duration,
        stream_idle_timeout: Duration,
        health_timeout: Duration,
    ) -> Self {
        self.transport = self.transport.with_test_timeouts(
            connect_timeout,
            request_timeout,
            stream_idle_timeout,
            health_timeout,
        );
        self
    }
}

#[async_trait]
impl ServiceClient for HttpEmbeddingClient {
    async fn health(&self) -> ServiceClientResult<ServiceHealth> {
        self.transport.health().await
    }
}

#[async_trait]
pub trait EmbeddingClient: ServiceClient {
    async fn embed(
        &self,
        request: ServiceRequest<EmbedTextsPayload>,
    ) -> ServiceClientResult<ServiceResponse<EmbedTextsOutput>>;
    async fn list_models(
        &self,
        request: ServiceRequest<()>,
    ) -> ServiceClientResult<ServiceResponse<Vec<LocalEmbeddingModelSummary>>>;
    async fn model_download_info(
        &self,
        request: ServiceRequest<EmbeddingModelPayload>,
    ) -> ServiceClientResult<ServiceResponse<EmbeddingModelDownloadInfoSummary>>;
    async fn delete_model(
        &self,
        request: ServiceRequest<EmbeddingModelPayload>,
    ) -> ServiceClientResult<ServiceResponse<()>>;
    async fn download_model_events(
        &self,
        request: ServiceRequest<EmbeddingModelPayload>,
        events: tokio::sync::mpsc::Sender<CapabilityTaskEvent>,
    ) -> ServiceClientResult<()>;
}

#[async_trait]
impl EmbeddingClient for HttpEmbeddingClient {
    async fn embed(
        &self,
        request: ServiceRequest<EmbedTextsPayload>,
    ) -> ServiceClientResult<ServiceResponse<EmbedTextsOutput>> {
        self.transport
            .post(EMBEDDING_EMBED_TEXTS_PATH, request)
            .await
    }

    async fn list_models(
        &self,
        request: ServiceRequest<()>,
    ) -> ServiceClientResult<ServiceResponse<Vec<LocalEmbeddingModelSummary>>> {
        self.transport.post(EMBEDDING_MODELS_PATH, request).await
    }

    async fn model_download_info(
        &self,
        request: ServiceRequest<EmbeddingModelPayload>,
    ) -> ServiceClientResult<ServiceResponse<EmbeddingModelDownloadInfoSummary>> {
        self.transport
            .post(EMBEDDING_MODEL_DOWNLOAD_INFO_PATH, request)
            .await
    }

    async fn delete_model(
        &self,
        request: ServiceRequest<EmbeddingModelPayload>,
    ) -> ServiceClientResult<ServiceResponse<()>> {
        self.transport
            .post(EMBEDDING_MODEL_DELETE_PATH, request)
            .await
    }

    async fn download_model_events(
        &self,
        request: ServiceRequest<EmbeddingModelPayload>,
        events: tokio::sync::mpsc::Sender<CapabilityTaskEvent>,
    ) -> ServiceClientResult<()> {
        self.transport
            .post_event_stream(EMBEDDING_MODEL_DOWNLOAD_EVENTS_PATH, request, events)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_paths_are_explicit() {
        assert_eq!(EMBEDDING_MODELS_PATH, "/embedding/models");
        assert_eq!(
            EMBEDDING_MODEL_DOWNLOAD_INFO_PATH,
            "/embedding/model/download_info"
        );
        assert_eq!(EMBEDDING_MODEL_DELETE_PATH, "/embedding/model/delete");
        assert_eq!(
            EMBEDDING_MODEL_DOWNLOAD_EVENTS_PATH,
            "/embedding/model/download/events"
        );
    }
}
