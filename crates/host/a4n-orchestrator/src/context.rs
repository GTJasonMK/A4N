mod project;
use std::sync::Arc;

use a4n_db::DbHandle;
use a4n_prompt_client::PromptClient;

use a4n_rag_core::vector_store::VectorStore;
use a4n_service_manager::ServiceManager;

use crate::chapter_generation::ChapterGenerationService;
use crate::import_analysis::{ImportAnalysisExecutionGuard, ImportAnalysisExecutionLocks};
use a4n_task_runtime::persistent::PersistentTaskQueue;

mod admin;
mod asset;
mod auth;
mod canvas;
mod chapter_content;

mod character;
mod collaboration;
mod construction;
mod cost;
pub(super) mod dynamic_provider;
pub(super) mod generation;
pub(crate) use generation::{GenerationTaskExecution, fail_generation_workflow_execution};
mod import_reverse;
mod import_review;
mod inspiration;
pub(crate) use inspiration::inspiration_db_error_to_app;
mod llm_context;
mod manga;
mod optimize;
mod outline;
mod package;
mod profile_material;

mod prompt_engine;
mod prompt_override;
mod providers;
mod rag;

mod scene_profile;
mod settings;
mod shooting_script;
#[cfg(test)]
pub(crate) use shooting_script::test_shooting_script_publication;
mod source_sync;
mod task_queue;
mod text_anchor;
mod video;

mod workflow;

use asset::AssetApplication;
use auth::AuthApplication;
use canvas::CanvasApplication;
use chapter_content::ChapterContentApplication;
use character::CharacterApplication;
use collaboration::CollaborationApplication;
use generation::GenerationApplication;
use import_reverse::ImportReverseApplication;
use import_review::ImportReviewApplication;
use inspiration::InspirationApplication;
use llm_context::LlmContextApplication;
use manga::MangaApplication;
use optimize::OptimizeApplication;
use profile_material::ProfileMaterialApplication;
use project::blueprint::ProjectBlueprintApplication;
use project::chapter_context::ProjectChapterContextApplication;
use project::chapter_records::ProjectChapterRecordsApplication;
use project::duplication::ProjectDuplicationApplication;
use project::family::ProjectFamilyApplication;
use project::mutation::ProjectMutationApplication;
use project::outline_records::ProjectOutlineRecordsApplication;
use project::read::ProjectReadApplication;
use project::scene_records::ProjectSceneRecordsApplication;
use project::status::ProjectStatusApplication;
use prompt_override::PromptOverrideApplication;
use rag::RagApplication;
use scene_profile::SceneProfileApplication;
use settings::ConfigApplication;
use shooting_script::ShootingScriptApplication;
use source_sync::SourceSyncApplication;
use text_anchor::TextAnchorApplication;
use video::VideoApplication;
use workflow::WorkflowApplication;

/// 宿主业务编排上下文：领域 application owner + 基础设施能力。
#[derive(Clone)]
pub struct OrchestratorContext {
    /// 仅供尚未迁入 application owner 的遗留领域路径；runtime 不得直连。
    pub(crate) database: DbHandle,
    agent_task_accounting: Arc<dyn a4n_agent_runtime_contract::AgentTaskAccountingPort>,
    asset: AssetApplication,
    auth: AuthApplication,
    canvas: CanvasApplication,
    chapter_content: ChapterContentApplication,
    character: CharacterApplication,
    collaboration: CollaborationApplication,
    generation: GenerationApplication,
    import_analysis_execution: ImportAnalysisExecutionLocks,
    import_reverse: ImportReverseApplication,
    import_review: ImportReviewApplication,
    inspiration: InspirationApplication,
    manga: MangaApplication,
    optimize: OptimizeApplication,
    profile_material: ProfileMaterialApplication,
    project_blueprint: ProjectBlueprintApplication,
    project_chapter_context: ProjectChapterContextApplication,
    project_chapter_records: ProjectChapterRecordsApplication,
    project_duplication: ProjectDuplicationApplication,
    project_family: ProjectFamilyApplication,
    project_mutation: ProjectMutationApplication,
    project_outline_records: ProjectOutlineRecordsApplication,
    project_read: ProjectReadApplication,
    project_scene_records: ProjectSceneRecordsApplication,
    project_status: ProjectStatusApplication,
    prompt_override: PromptOverrideApplication,
    rag: RagApplication,
    scene_profile: SceneProfileApplication,
    settings: ConfigApplication,
    shooting_script: ShootingScriptApplication,
    source_sync: SourceSyncApplication,
    text_anchor: TextAnchorApplication,
    video: VideoApplication,
    pub(crate) video_preparation:
        Arc<dyn a4n_video_host_contract::preparation::VideoPreparationPort>,
    pub(crate) video_prompt_write: Arc<dyn a4n_api_contract::video::VideoPromptWritePort>,
    workflow: WorkflowApplication,
    prompt_client: Arc<dyn PromptClient>,
    prompt_context_source: a4n_api_contract::prompt::PromptContextSource,
    service_manager: Arc<ServiceManager>,

    /// 应用配置（含 data_dir）；仅 context 子树与用途方法可访问。
    config: a4n_config::app_config::AppConfig,
    event_bus: Arc<a4n_event::BroadcastEventBus>,
    task_manager: Arc<a4n_task_runtime::channel::TaskManager>,
    /// 章节生成服务（进程内 generation lock，必须共享实例）。
    chapter: ChapterGenerationService,
    rag_store: Arc<dyn VectorStore>,
    task_queue: Arc<PersistentTaskQueue>,
    llm: Arc<dyn a4n_llm_provider_contract::provider::LlmProvider>,
    embedding: Arc<dyn a4n_embedding_provider_contract::EmbeddingProvider>,
    document_export_renderer: Arc<dyn a4n_export_contract::ExportDocumentRenderer>,
}

impl OrchestratorContext {
    pub(crate) fn try_import_analysis_execution(
        &self,
        project_id: i64,
    ) -> Result<ImportAnalysisExecutionGuard, a4n_error::AppError> {
        self.import_analysis_execution.try_acquire(project_id)
    }
}
