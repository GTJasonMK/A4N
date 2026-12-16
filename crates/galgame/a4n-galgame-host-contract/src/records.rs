use a4n_api_contract::galgame::{
    AdvanceGalgameStoryRuntimeInput, BindGalgameMediaInput, DeleteGalgameLineInput,
    GalgameMediaBindingSummary, GetGalgameStoryRuntimeInput, InsertGalgameLineInput,
    PreviewGalgamePipelineInput, ReorderGalgameLinesInput, SaveGalgameStoryGraphInput,
    StartGalgameStoryRuntimeInput, UnbindGalgameMediaInput, UpdateGalgameChoicesInput,
    UpdateGalgameLineInput, UpdateGalgameSceneInput,
};
use a4n_api_contract::media_authoring::{AdoptAuthoringDocumentInput, SaveAuthoringDocumentInput};
use a4n_domain::galgame::GalgameAudioRole;
use a4n_error::AppError;
use serde::{Deserialize, Serialize};

pub const GALGAME_RECORD_WORKER_ID: &str = "galgame-record-worker";
pub const GALGAME_RECORD_CAPABILITY: &str = "galgame.records";
pub const GALGAME_RECORD_CONTRACT_VERSION: &str = "galgame-record-v10";
pub const GALGAME_RECORD_OPERATION: &str = "galgame.records";

#[async_trait::async_trait]
pub trait GalgameMediaMutationApplicationPort: Send + Sync {
    async fn bind_media(
        &self,
        user_id: i64,
        input: BindGalgameMediaInput,
    ) -> Result<GalgameMediaBindingSummary, AppError>;

    async fn unbind_media(
        &self,
        user_id: i64,
        input: UnbindGalgameMediaInput,
    ) -> Result<u64, AppError>;

    async fn check_audio_target(
        &self,
        user_id: i64,
        project_id: i64,
        target_line_id: i64,
    ) -> Result<(), AppError>;

    async fn import_audio(
        &self,
        user_id: i64,
        project_id: i64,
        input: PreparedGalgameAudio,
    ) -> Result<GalgameMediaBindingSummary, AppError>;
}

pub const GALGAME_AUDIO_STAGING_PREFIX: &str = ".galgame_audio_";

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedGalgameAudio {
    pub target_line_id: i64,
    pub role: GalgameAudioRole,
    pub staging_path: String,
    pub file_name: String,
    pub mime_type: String,
    pub duration_secs: f32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GalgameRecordInput {
    pub project_id: i64,
    pub command: GalgameRecordCommand,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "action",
    content = "input",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum GalgameRecordCommand {
    Script,
    EnsureRegenerationSafe,
    PreparePipelinePreview(PreviewGalgamePipelineInput),
    SaveBranchPlan(SaveAuthoringDocumentInput),
    AdoptBranchPlan(AdoptAuthoringDocumentInput),
    EditScript(GalgameScriptEdit),
    BindMedia(BindGalgameMediaInput),
    UnbindMedia(UnbindGalgameMediaInput),
    CheckAudioTarget(i64),
    ImportAudio(PreparedGalgameAudio),
    ReadAssetPlan,
    PlanAssets,
    SaveStoryGraph(SaveGalgameStoryGraphInput),
    StoryRuntimeState(GetGalgameStoryRuntimeInput),
    StartStoryRuntime(StartGalgameStoryRuntimeInput),
    AdvanceStoryRuntime(AdvanceGalgameStoryRuntimeInput),
    ExportWebgal,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "edit",
    content = "input",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum GalgameScriptEdit {
    UpdateLine(UpdateGalgameLineInput),
    InsertLine(InsertGalgameLineInput),
    UpdateScene(UpdateGalgameSceneInput),
    DeleteLine(DeleteGalgameLineInput),
    ReorderLines(ReorderGalgameLinesInput),
    UpdateChoices(UpdateGalgameChoicesInput),
}
