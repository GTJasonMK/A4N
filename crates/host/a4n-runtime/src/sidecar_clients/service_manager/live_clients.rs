use std::sync::Arc;

use a4n_service_client::{ServiceClient, ServiceClientResult};
use a4n_service_manager::{
    ServiceConnection, ServiceManager, ServiceManagerError, is_loopback_http_url,
};
use a4n_service_protocol::{
    CapabilityTaskEvent, SecretMaterialScope, ServiceError, ServiceErrorCode, ServiceHealth,
    ServiceRequest, ServiceResponse, egress_data_type_for_service, validate_egress_scope,
};
use async_trait::async_trait;
use tokio::sync::mpsc::Sender;

struct LiveCapability<C: ServiceClient + ?Sized> {
    manager: Arc<ServiceManager>,
    service: &'static str,
    build: fn(ServiceConnection) -> Arc<C>,
}

impl<C: ServiceClient + ?Sized> LiveCapability<C> {
    fn connection(&self) -> ServiceClientResult<ServiceConnection> {
        self.manager
            .config(self.service)
            .and_then(|config| self.manager.connection_for(&config))
            .map_err(|error| {
                ServiceError::non_retryable(
                    if matches!(error, ServiceManagerError::CapabilityDisabled(_)) {
                        ServiceErrorCode::CapabilityDisabled
                    } else {
                        ServiceErrorCode::ConfigurationError
                    },
                    error.to_string(),
                )
            })
    }

    fn resolve_for_request<T>(&self, request: &ServiceRequest<T>) -> ServiceClientResult<Arc<C>> {
        let connection = self.connection()?;
        if !is_loopback_http_url(&connection.url) {
            if a4n_process_catalog::service_catalog_entry_ref(self.service)
                .is_some_and(|entry| entry.local_only)
                || request.secret_policy.scope != SecretMaterialScope::TrustedRemote
                || !request.secret_policy.is_secret_free()
            {
                return Err(ServiceError::non_retryable(
                    ServiceErrorCode::Unauthorized,
                    "sidecar request is not authorized for the actual remote endpoint",
                ));
            }
            let data_type = egress_data_type_for_service(self.service).ok_or_else(|| {
                ServiceError::non_retryable(
                    ServiceErrorCode::ConfigurationError,
                    "sidecar service has no registered egress data type",
                )
            })?;
            validate_egress_scope(self.service, data_type, &request.secret_policy.scope)?;
        }
        // Validate and send using the same configuration snapshot.
        Ok((self.build)(connection))
    }
}

#[async_trait]
impl<C: ServiceClient + ?Sized> ServiceClient for LiveCapability<C> {
    async fn health(&self) -> ServiceClientResult<ServiceHealth> {
        (self.build)(self.connection()?).health().await
    }
}

macro_rules! live_capability {
    ($factory:ident, $port:path, $client:ty, $service:expr, {
        $(fn $method:ident($request:ident: $request_type:ty $(, $arg:ident: $input:ty)* $(,)?) -> $output:ty;)*
    }) => {
        pub(super) fn $factory(manager: Arc<ServiceManager>) -> Arc<dyn $port> {
            Arc::new(LiveCapability::<dyn $port> {
                manager, service: $service,
                build: |connection: ServiceConnection| {
                    let client = match connection.auth_token {
                        Some(token) => <$client>::new_with_auth_token(connection.url, token),
                        None => <$client>::new(connection.url),
                    };
                    Arc::new(client.with_http_client_factory(connection.client_factory))
                },
            })
        }
        #[async_trait]
        impl $port for LiveCapability<dyn $port> {
            $(async fn $method(&self, $request: $request_type $(, $arg: $input)*) -> ServiceClientResult<$output> {
                self.resolve_for_request(&$request)?.$method($request $(, $arg)*).await
            })*
        }
    };
}

use a4n_prompt_contract::*;
live_capability!(
    prompt,
    a4n_prompt_client::PromptClient,
    a4n_prompt_client::HttpPromptClient,
    PROMPT_SERVICE_NAME,
    {
        fn describe(
            request: ServiceRequest<PromptDescriptionsPayload>,
        ) -> ServiceResponse<PromptDescriptionsOutput>;
        fn list(request: ServiceRequest<PromptEmptyPayload>) -> ServiceResponse<PromptListOutput>;
        fn get(request: ServiceRequest<PromptNamePayload>) -> ServiceResponse<PromptEntry>;
        fn render(
            request: ServiceRequest<PromptRenderPayload>,
        ) -> ServiceResponse<PromptRenderOutput>;
        fn render_resolved(
            request: ServiceRequest<PromptRenderResolvedPayload>,
        ) -> ServiceResponse<PromptRenderOutput>;
        fn validate_sources(
            request: ServiceRequest<PromptValidateSourcesPayload>,
        ) -> ServiceResponse<CountOutput>;
        fn validate(
            request: ServiceRequest<PromptValidatePayload>,
        ) -> ServiceResponse<PromptValidateOutput>;
        fn render_ab(
            request: ServiceRequest<PromptRenderAbPayload>,
        ) -> ServiceResponse<PromptRenderAbOutput>;
        fn load_defaults(
            request: ServiceRequest<PromptEmptyPayload>,
        ) -> ServiceResponse<CountOutput>;
        fn update(request: ServiceRequest<PromptUpdatePayload>) -> ServiceResponse<PromptEntry>;
        fn update_many(
            request: ServiceRequest<PromptUpdateManyPayload>,
        ) -> ServiceResponse<Vec<PromptEntry>>;
        fn version_history(
            request: ServiceRequest<PromptNamePayload>,
        ) -> ServiceResponse<PromptVersionHistoryOutput>;
        fn diff(
            request: ServiceRequest<PromptVersionDiffPayload>,
        ) -> ServiceResponse<PromptVersionDiffOutput>;
        fn categories(
            request: ServiceRequest<PromptEmptyPayload>,
        ) -> ServiceResponse<Vec<PromptCategory>>;
    }
);

use a4n_model_discovery_contract::{ModelDiscoveryRequest, ModelDiscoveryResult};
live_capability!(
    llm,
    a4n_llm_client::LlmClient,
    a4n_llm_client::HttpLlmClient,
    a4n_service_protocol::LLM_SERVICE_NAME,
    {
        fn stream(
            request: a4n_llm_client::LlmGatewayRequest,
            events: Sender<CapabilityTaskEvent>,
        ) -> ();
        fn probe(request: a4n_llm_client::LlmGatewayRequest) -> a4n_llm_client::LlmProbeResponse;
        fn discover_models(
            request: ServiceRequest<ModelDiscoveryRequest>,
        ) -> ServiceResponse<ModelDiscoveryResult>;
    }
);

use a4n_embedding_contract::*;
live_capability!(
    embedding,
    a4n_embedding_client::EmbeddingClient,
    a4n_embedding_client::HttpEmbeddingClient,
    a4n_service_protocol::EMBEDDING_SERVICE_NAME,
    {
        fn embed(request: ServiceRequest<EmbedTextsPayload>) -> ServiceResponse<EmbedTextsOutput>;
        fn list_models(
            request: ServiceRequest<()>,
        ) -> ServiceResponse<Vec<LocalEmbeddingModelSummary>>;
        fn model_download_info(
            request: ServiceRequest<EmbeddingModelPayload>,
        ) -> ServiceResponse<EmbeddingModelDownloadInfoSummary>;
        fn delete_model(request: ServiceRequest<EmbeddingModelPayload>) -> ServiceResponse<()>;
        fn download_model_events(
            request: ServiceRequest<EmbeddingModelPayload>,
            events: Sender<CapabilityTaskEvent>,
        ) -> ();
    }
);

pub(super) fn embedding_local(
    manager: Arc<ServiceManager>,
) -> Arc<dyn a4n_embedding_client::EmbeddingClient> {
    Arc::new(
        LiveCapability::<dyn a4n_embedding_client::EmbeddingClient> {
            manager,
            service: a4n_service_protocol::EMBEDDING_LOCAL_SERVICE_NAME,
            build: |connection| {
                let mut client = a4n_embedding_client::HttpEmbeddingClient::local(connection.url)
                    .with_http_client_factory(connection.client_factory);
                if let Some(token) = connection.auth_token {
                    client = client.with_auth_token(token);
                }
                Arc::new(client)
            },
        },
    )
}

live_capability!(
    image,
    a4n_image_client::ImageClient,
    a4n_image_client::HttpImageClient,
    a4n_service_protocol::IMAGE_SERVICE_NAME,
    {
        fn generate_events(
            request: a4n_image_client::ImageProviderRequest,
            events: Sender<CapabilityTaskEvent>,
        ) -> ();
        fn preview_request(
            request: a4n_image_client::ImageProviderRequest,
        ) -> a4n_image_client::JsonResponse;
        fn discover_models(
            request: ServiceRequest<ModelDiscoveryRequest>,
        ) -> ServiceResponse<ModelDiscoveryResult>;
    }
);

live_capability!(
    video,
    a4n_video_client::VideoClient,
    a4n_video_client::HttpVideoClient,
    a4n_service_protocol::VIDEO_SERVICE_NAME,
    {
        fn generate_events(
            request: a4n_video_client::VideoProviderRequest,
            events: Sender<CapabilityTaskEvent>,
        ) -> ();
        fn poll(request: a4n_video_client::VideoPollRequest) -> a4n_video_client::VideoJobResponse;
        fn status(
            request: a4n_video_client::VideoPollRequest,
        ) -> a4n_video_client::VideoStatusResponse;
        fn delete(
            request: a4n_video_client::VideoPollRequest,
        ) -> a4n_video_client::VideoDeleteResponse;
        fn preview_request(
            request: a4n_video_client::VideoProviderRequest,
        ) -> a4n_video_client::JsonResponse;
        fn discover_models(
            request: ServiceRequest<ModelDiscoveryRequest>,
        ) -> ServiceResponse<ModelDiscoveryResult>;
    }
);

use a4n_rag_client::*;
live_capability!(
    rag,
    RagClient,
    HttpRagClient,
    a4n_service_protocol::RAG_SERVICE_NAME,
    {
        fn query(request: QueryRequest) -> QueryResponse;
        fn search_text(request: SearchTextRequest) -> SearchTextResponse;
        fn ingest_events(request: IngestRequest, events: Sender<CapabilityTaskEvent>) -> ();
        fn search(request: SearchRequest) -> SearchResponse;
        fn delete(request: DeleteRequest) -> DeleteResponse;
        fn drop_collection(request: DropCollectionRequest) -> DropCollectionResponse;
        fn metadata_by_ids(request: MetadataByIdsRequest) -> MetadataByIdsResponse;
        fn metadata_by_filter(request: MetadataByFilterRequest) -> MetadataByFilterResponse;
        fn completeness_report_by_ids(
            request: CompletenessByIdsRequest,
        ) -> CompletenessByIdsResponse;
    }
);

use a4n_import_contract::*;
live_capability!(
    import,
    a4n_import_client::ImportClient,
    a4n_import_client::HttpImportClient,
    IMPORT_SERVICE_NAME,
    {
        fn parse_document(
            request: ServiceRequest<ImportParseDocumentInput>,
        ) -> ServiceResponse<ImportParseDocumentOutput>;
        fn read_media_package_zip(
            request: ServiceRequest<ImportReadMediaPackageZipInput>,
        ) -> ServiceResponse<ImportReadPackageZipOutput>;
        fn read_theme_package_zip(
            request: ServiceRequest<ImportReadThemePackageZipInput>,
        ) -> ServiceResponse<ImportReadThemePackageZipOutput>;
    }
);

use a4n_export_contract::*;
live_capability!(
    export,
    a4n_export_client::ExportClient,
    a4n_export_client::HttpExportClient,
    EXPORT_SERVICE_NAME,
    {
        fn render_document(
            request: ServiceRequest<ExportRenderDocumentInput>,
        ) -> ServiceResponse<ExportRenderDocumentOutput>;
        fn render_json(request: ServiceRequest<ExportRenderJsonInput>) -> ServiceResponse<String>;
        fn render_zip(
            request: ServiceRequest<ExportRenderZipInput>,
        ) -> ServiceResponse<ExportRenderZipOutput>;
    }
);

use a4n_media_contract::*;
live_capability!(
    media,
    a4n_media_client::MediaClient,
    a4n_media_client::HttpMediaClient,
    MEDIA_SERVICE_NAME,
    {
        fn execute(
            request: ServiceRequest<MediaExecuteInput>,
        ) -> ServiceResponse<MediaExecuteOutput>;
    }
);

#[cfg(test)]
mod tests;
