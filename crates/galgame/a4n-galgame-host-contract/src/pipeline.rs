use std::{collections::BTreeMap, sync::LazyLock};

use a4n_api_contract::{
    galgame::{
        GalgameAssetPlanApplicationPort, GalgamePipelineStopAfter, GalgameProgressReporter,
        GalgameScriptApplicationPort, GalgameScriptDetail, PreviewGalgamePipelineInput,
        StartGalgamePipelineInput,
    },
    media_authoring::GalgameBranchPlanMutationPort,
    prompt::PromptRenderPort,
};
use a4n_domain::galgame::GalgamePipelineStartStage;
pub use a4n_domain::galgame::pipeline::{
    CHECKPOINT_LINES_STAGED, CHECKPOINT_SCENES, CHECKPOINT_VISUAL_PLAN,
    GALGAME_PIPELINE_WORKFLOW_KIND,
};
use a4n_error::AppError;
use a4n_llm_provider_contract::ChatRequest;
use a4n_worker_contract::{WorkerError, WorkerResponse};
use serde::{Deserialize, Serialize};
use serde_json::Value;

mod persist;
pub use persist::{
    GalgameAdaptationSceneRef, GalgamePersistChoice, GalgamePersistLine, GalgamePersistScene,
    GalgameScriptPersistPlan,
};

pub const GALGAME_PIPELINE_RUN_OPERATION: &str = "galgame.pipeline.run";
pub const CHECKPOINT_BRANCH_PLAN: &str = "branch_plan";
pub const CHECKPOINT_LINES_DRAFT: &str = "lines_draft";
pub const CHECKPOINT_PERSIST_SCRIPT: &str = "persist_script";
pub const CHECKPOINT_ASSET_GENERATION: &str = "asset_generation";

pub fn galgame_pipeline_business_key(project_id: i64) -> String {
    format!("{GALGAME_PIPELINE_WORKFLOW_KIND}:{project_id}")
}

pub fn validate_galgame_pipeline_stage_range(
    start: Option<GalgamePipelineStartStage>,
    stop: Option<GalgamePipelineStopAfter>,
) -> Result<GalgamePipelineStartStage, AppError> {
    let last = match stop {
        Some(GalgamePipelineStopAfter::BranchDesign) => GalgamePipelineStartStage::BranchDesign,
        Some(GalgamePipelineStopAfter::Script) => GalgamePipelineStartStage::PersistScript,
        None => GalgamePipelineStartStage::AssetGeneration,
    };
    if start.is_some_and(|stage| stage.order() > last.order()) {
        return Err(AppError::InvalidArgument("开始阶段不能晚于结束阶段".into()));
    }
    Ok(last)
}

pub fn should_restore_galgame_stage_checkpoint(
    resume_from_checkpoint: bool,
    start_from_stage: Option<GalgamePipelineStartStage>,
    stage_order: i32,
) -> bool {
    match start_from_stage {
        Some(start) => stage_order < start.order(),
        None => resume_from_checkpoint,
    }
}

#[async_trait::async_trait]
pub trait GalgamePipelineRecordsPort:
    GalgameScriptApplicationPort + GalgameAssetPlanApplicationPort + GalgameBranchPlanMutationPort
{
    async fn ensure_regeneration_safe(&self, user_id: i64, project_id: i64)
    -> Result<(), AppError>;

    async fn run_pipeline(
        &self,
        user_id: i64,
        input: &GalgamePipelineRunRequest,
        host: &dyn GalgamePipelineHostPort,
    ) -> Result<Option<GalgameScriptDetail>, AppError>;

    async fn prepare_preview(
        &self,
        user_id: i64,
        input: PreviewGalgamePipelineInput,
    ) -> Result<GalgamePipelinePreviewPlan, AppError>;
}

#[async_trait::async_trait]
pub trait GalgameSourceSyncPreparationPort: Send + Sync {
    async fn regenerate_scene(
        &self,
        user_id: i64,
        request: GalgameSceneRegenerationRequest,
        host: &dyn GalgameSourceSyncHostPort,
    ) -> Result<GalgameSceneRegenerationPlan, AppError>;
}

#[async_trait::async_trait]
pub trait GalgameSourceSyncHostPort: Send + Sync {
    async fn prepare_adaptation(
        &self,
        chapter_id: i64,
        previous_plan_id: i64,
    ) -> Result<(), AppError>;

    async fn run_model_stage(
        &self,
        request: GalgameModelStageRequest,
        validator: &dyn GalgameModelOutputValidator,
    ) -> Result<(), AppError>;
}

#[async_trait::async_trait]
pub trait GalgamePipelineHostPort: Send + Sync {
    async fn ensure_adaptation(&self, chapter_id: i64) -> Result<(), AppError>;

    async fn report_progress(
        &self,
        stage: GalgamePipelineStartStage,
        message: &str,
    ) -> Result<(), AppError>;

    async fn run_model_stage(
        &self,
        request: GalgameModelStageRequest,
        marked_projection: &Value,
        validator: &dyn GalgameModelOutputValidator,
    ) -> Result<(), AppError>;
}

#[async_trait::async_trait]
pub trait GalgameModelOutputValidator: Send + Sync {
    async fn validate(&self, value: Value) -> Result<Value, AppError>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GalgamePipelineRunRequest {
    pub workflow_run_id: i64,
    pub root_project_id: i64,
    pub source_snapshot_id: i64,
    pub input: StartGalgamePipelineInput,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GalgameSceneRegenerationRequest {
    pub project_id: i64,
    pub sync_run_id: i64,
    pub workflow_run_id: i64,
    pub conflict_id: i64,
    pub scene_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GalgameSceneRegenerationPlan {
    pub scene: GalgamePersistScene,
    pub stage_outputs_json: Value,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "input",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum GalgameTextRunRequest {
    Pipeline(GalgamePipelineRunRequest),
    RegenerateScene(GalgameSceneRegenerationRequest),
}

impl GalgameTextRunRequest {
    pub fn project_id(&self) -> i64 {
        match self {
            Self::Pipeline(request) => request.input.project_id,
            Self::RegenerateScene(request) => request.project_id,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "output",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum GalgameTextRunResult {
    Script(Option<GalgameScriptDetail>),
    RegeneratedScene(GalgameSceneRegenerationPlan),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GalgameModelStage {
    BranchDesign,
    ScriptAdaptation,
    CharacterStaging,
    VisualPlanning,
}

pub struct GalgameModelStageInfo {
    pub stage: GalgamePipelineStartStage,
    pub checkpoint_key: &'static str,
    pub prompt_name: &'static str,
    pub title: &'static str,
}

pub fn galgame_output_schema(prompt_name: &str) -> Result<Value, AppError> {
    static SCHEMAS: LazyLock<Result<BTreeMap<String, Value>, serde_json::Error>> =
        LazyLock::new(|| serde_json::from_str(include_str!("pipeline/model_schemas.json")));
    SCHEMAS
        .as_ref()
        .map_err(|error| AppError::ConfigError(format!("Galgame 输出合同无法读取：{error}")))?
        .get(prompt_name)
        .cloned()
        .ok_or_else(|| AppError::InvalidArgument(format!("未知 Galgame 输出合同：{prompt_name}")))
}

impl GalgameModelStage {
    pub const ALL: [Self; 4] = [
        Self::BranchDesign,
        Self::ScriptAdaptation,
        Self::CharacterStaging,
        Self::VisualPlanning,
    ];

    pub const fn info(self) -> GalgameModelStageInfo {
        use GalgamePipelineStartStage as Stage;
        let (stage, checkpoint_key, prompt_name, title) = match self {
            Self::BranchDesign => (
                Stage::BranchDesign,
                CHECKPOINT_BRANCH_PLAN,
                "galgame_branch_design",
                "分支设计",
            ),
            Self::ScriptAdaptation => (
                Stage::ScriptAdaptation,
                CHECKPOINT_LINES_DRAFT,
                "galgame_script_adaptation",
                "剧本行改编",
            ),
            Self::CharacterStaging => (
                Stage::CharacterStaging,
                CHECKPOINT_LINES_STAGED,
                "galgame_character_staging",
                "角色演出标注",
            ),
            Self::VisualPlanning => (
                Stage::VisualPlanning,
                CHECKPOINT_VISUAL_PLAN,
                "galgame_visual_planning",
                "视觉资产规划",
            ),
        };
        GalgameModelStageInfo {
            stage,
            checkpoint_key,
            prompt_name,
            title,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GalgameModelStageRequest {
    pub stage: GalgameModelStage,
    pub user_prompt: String,
    pub fingerprint_user_prompt: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "frame",
    content = "payload",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum GalgamePipelineWorkerFrame {
    AdaptChapter(i64),
    AdaptSyncedChapter {
        chapter_id: i64,
        previous_plan_id: i64,
    },
    Progress {
        stage: GalgamePipelineStartStage,
        message: String,
    },
    ModelContext(Value),
    ModelStage(GalgameModelStageRequest),
    Validation(Result<Value, WorkerError>),
    Completed(WorkerResponse<GalgameTextRunResult>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "frame",
    content = "payload",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum GalgamePipelineHostFrame {
    Acknowledged,
    Validate(Value),
}

#[async_trait::async_trait]
pub trait GalgamePipelineExecutionApplicationPort: Send + Sync {
    async fn start(
        &self,
        user_id: i64,
        input: StartGalgamePipelineInput,
        progress_reporter: Option<GalgameProgressReporter>,
        prompt_renderer: &dyn PromptRenderPort,
        records: &dyn GalgamePipelineRecordsPort,
    ) -> Result<Option<GalgameScriptDetail>, AppError>;
}

#[async_trait::async_trait]
pub trait GalgamePipelinePreviewApplicationPort: Send + Sync {
    async fn preview(
        &self,
        user_id: i64,
        input: PreviewGalgamePipelineInput,
        prompt_renderer: &dyn PromptRenderPort,
        records: &dyn GalgamePipelineRecordsPort,
    ) -> Result<Vec<GalgamePipelinePreviewStep>, AppError>;
}

pub struct GalgamePipelinePreviewStep {
    pub key: String,
    pub title: String,
    pub prompt_name: String,
    pub request: ChatRequest,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GalgamePipelinePreviewPlan {
    MissingAdaptations {
        chapters: Vec<GalgamePreviewAdaptation>,
    },
    ModelStages {
        marked_projection: Value,
        steps: Vec<GalgamePreviewStage>,
    },
    NoModelSteps,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GalgamePreviewAdaptation {
    pub source_chapter_id: i64,
    pub chapter_number: i32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GalgamePreviewStage {
    pub stage: GalgameModelStage,
    pub user_prompt: String,
}
