use std::sync::Arc;

use a4n_embedding_client::EmbeddingClient;
use a4n_export_client::ExportClient;
use a4n_image_client::ImageClient;
use a4n_import_client::ImportClient;
use a4n_llm_client::LlmClient;
use a4n_media_client::MediaClient;
use a4n_prompt_client::PromptClient;
use a4n_rag_client::RagClient;
use a4n_service_manager::ServiceManager;
use a4n_video_client::VideoClient;

use crate::state::RuntimeProfile;

#[derive(Clone, Default)]
/// Access ports for the selected transport, not an availability snapshot.
/// Sidecar ports check ServiceManager before creating a concrete client for each call.
pub(crate) struct RuntimeCapabilities {
    pub(crate) prompt: Option<Arc<dyn PromptClient>>,
    pub(crate) llm: Option<Arc<dyn LlmClient>>,
    pub(crate) embedding: Option<Arc<dyn EmbeddingClient>>,
    pub(crate) embedding_local: Option<Arc<dyn EmbeddingClient>>,
    pub(crate) rag: Option<Arc<dyn RagClient>>,
    pub(crate) image: Option<Arc<dyn ImageClient>>,
    pub(crate) video: Option<Arc<dyn VideoClient>>,
    pub(crate) import: Option<Arc<dyn ImportClient>>,
    pub(crate) export: Option<Arc<dyn ExportClient>>,
    pub(crate) media: Option<Arc<dyn MediaClient>>,
}

pub(crate) fn runtime_capabilities(
    profile: RuntimeProfile,
    service_manager: Arc<ServiceManager>,
) -> RuntimeCapabilities {
    if !profile.uses_sidecars() {
        return RuntimeCapabilities::default();
    }
    use super::live_clients;
    RuntimeCapabilities {
        prompt: Some(live_clients::prompt(service_manager.clone())),
        llm: Some(live_clients::llm(service_manager.clone())),
        embedding: Some(live_clients::embedding(service_manager.clone())),
        embedding_local: Some(live_clients::embedding_local(service_manager.clone())),
        rag: Some(live_clients::rag(service_manager.clone())),
        image: Some(live_clients::image(service_manager.clone())),
        video: Some(live_clients::video(service_manager.clone())),
        import: Some(live_clients::import(service_manager.clone())),
        export: Some(live_clients::export(service_manager.clone())),
        media: Some(live_clients::media(service_manager)),
    }
}
