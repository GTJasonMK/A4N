use a4n_api_contract::image::GeneratedImageSummary;
use a4n_api_contract::manga::{
    MangaGenerationEvent, MangaModelOutput, MangaPageImageJob, MangaPagePromptSummary,
    MangaPipelineArtifactStage, MangaPipelinePreviewStep, MangaPipelineRunInput,
    MangaPipelineStopAfter, MangaPromptOptimizationDraft, OptimizeMangaPromptInput,
};
use a4n_llm_context::LlmContextManifest;
use a4n_worker_contract::{WorkerError, WorkerResponse};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MANGA_PIPELINE_REQUEST_OPERATION: &str = "manga.pipeline.request";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "request",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum MangaPipelineRequest {
    Inspect(MangaPipelineInspection),
    Run(MangaPipelineRunInput),
    Optimize(OptimizeMangaPromptInput),
}

impl MangaPipelineRequest {
    pub fn project_id(&self) -> Option<i64> {
        match self {
            Self::Inspect(input) => Some(input.project_id),
            Self::Run(input) => Some(input.project_id),
            Self::Optimize(_) => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MangaPipelineInspection {
    pub project_id: i64,
    pub chapter_number: i32,
    pub page_number: Option<u32>,
    pub stop_after: Option<MangaPipelineStopAfter>,
    pub run_stage: Option<MangaPipelineArtifactStage>,
    pub kind: MangaInspectionKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MangaInspectionKind {
    Preflight,
    Preview { resume_from_checkpoint: bool },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "frame",
    content = "payload",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum MangaWorkerFrame {
    Call { id: u64, request: MangaHostCall },
    ModelAction { id: u64, action: MangaModelAction },
    Event(MangaGenerationEvent),
    Result(WorkerResponse<MangaPipelineResult>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "result",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum MangaModelAction {
    Generate,
    Skip,
    Validation(Result<Value, WorkerError>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "frame",
    content = "payload",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum MangaHostFrame {
    Reply {
        id: u64,
        result: Result<MangaHostReply, WorkerError>,
    },
    ModelPrepared {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workflow_run_id: Option<i64>,
        input_fingerprint: Value,
    },
    Validate {
        id: u64,
        output: String,
    },
    Delta {
        id: u64,
        delta: String,
    },
    ImageProgress {
        id: u64,
        current: u32,
        total: u32,
        message: String,
    },
    Cancel,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "input",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum MangaHostCall {
    ValidatePrompt(MangaPromptRequest),
    PrepareCall(MangaPreviewCallRequest),
    OptimizePrompt(MangaPromptOptimizationDraft),
    PromptFingerprint,
    GenerateImage(Box<MangaPageImageJob>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "result",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum MangaPipelineResult {
    PreflightAccepted,
    Preview(Vec<MangaPipelinePreviewStep>),
    Generated(Vec<(i64, i32, Option<i64>)>),
    Optimized(Box<MangaPagePromptSummary>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MangaPromptRequest {
    pub name: String,
    pub definition: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MangaPreviewCallRequest {
    pub prompt_name: String,
    pub workflow_run_id: Option<i64>,
    pub call_key: String,
    pub call_order: i32,
    pub user_content: LlmContextManifest,
    pub temperature: f32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MangaPreparedPreviewCall {
    pub request: Value,
    pub input_fingerprint: Value,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "output",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum MangaHostReply {
    PromptValid,
    CallPrepared(MangaPreparedPreviewCall),
    PromptFingerprint(Value),
    ModelGenerated(MangaModelOutput),
    ModelSkipped,
    ImageGenerated(GeneratedImageSummary),
}
