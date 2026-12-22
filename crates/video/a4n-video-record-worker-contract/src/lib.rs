//! Internal contracts for the Video Record Worker.

pub use a4n_api_contract::image::GeneratedImageSummary;
pub use a4n_api_contract::video::{
    AssemblyPostprocessEditRecordInput, AssemblyPostprocessPlan, AssemblyRecordsInput,
    AssemblyVideoRecords, ChapterVideoPromptSummary, CommitInsertedSegmentDraftInput,
    CreateAssemblyPushRecordInput, DeleteInsertedSegmentInput, GeneratedVideoSummary,
    GetVideoTimelineInput, LoadVideoSegmentPlanDraftInput, MoveInsertedSegmentInput,
    OptimizeChapterVideoPromptInput, PrepareAssemblyPostprocessEditInput,
    PreparedAssemblyPostprocessEditRecord, PreparedAssemblyPushRecord, SelectSegmentVideoInput,
    UpdateAssemblyPushStatusInput, UpdateChapterVideoSegmentPlanInput,
    UpdateVideoSegmentPlanDraftRecipeInput, VideoPromptMutation, VideoPromptMutationOutcome,
    VideoSegmentExecutionRecipeV1, VideoSegmentPlanDraftSummary, VideoTimelineSummary,
};
use a4n_domain::video_prompt::ChapterVideoPromptRecord;
use a4n_video_host_contract::{
    ImportedVideoProperties,
    final_prompt::{FinalVideoPromptModelRequest, GenerateFinalVideoPromptInput},
    frame_generation::{FramePromptModelRequest, FramePromptProgress, GenerateFramePromptInput},
    preparation::ReferenceMediaVideoTarget,
    segment_plan::{GenerateVideoSegmentPlanInput, SegmentPlanHostRequest},
};
pub use a4n_worker_contract::{WorkerEnvelope, WorkerResponse};
use std::borrow::Cow;

use serde::{Deserialize, Serialize};

pub const VIDEO_RECORD_WORKER_ID: &str = "video-record-worker";
pub const VIDEO_RECORD_WORKER_CONTRACT_VERSION: &str = "video-record-v43";
pub const VIDEO_RECORD_CAPABILITY: &str = "video.record.read";
pub const VIDEO_RECORD_MUTATION_CAPABILITY: &str = "video.record.mutation";
pub const VIDEO_PROMPT_CAPABILITY: &str = "video.prompt.read";
pub const VIDEO_RECORD_LIST_OPERATION: &str = "video.record.list_by_chapter";
pub const VIDEO_RECORD_SELECT_SEGMENT_OPERATION: &str = "video.record.select_segment";
pub const VIDEO_PROMPT_LIST_OPERATION: &str = "video.prompt.list_by_chapter";
pub const VIDEO_PROMPT_MUTATE_OPERATION: &str = "video.prompt.mutate";
pub const VIDEO_PROMPT_OPTIMIZE_OPERATION: &str = "video.prompt.optimize";
pub const VIDEO_PROMPT_GENERATE_OPERATION: &str = "video.prompt.generate";
pub const VIDEO_PROMPT_VALIDATE_SOURCE_OPERATION: &str = "video.prompt.validate_source";
pub const VIDEO_PROMPT_PREPARE_CHAPTER_OPERATION: &str = "video.prompt.prepare_chapter";
pub const VIDEO_PROMPT_PREPARE_FRAME_IMAGE_OPERATION: &str = "video.prompt.prepare_frame_image";
pub const VIDEO_REFERENCE_MEDIA_PREPARE_OPERATION: &str = "video.reference_media.prepare";
pub const VIDEO_REFERENCE_MEDIA_IMPORT_OPERATION: &str = "video.reference_media.import";
pub const VIDEO_PROMPT_VALIDATE_BATCH_OPERATION: &str = "video.prompt.validate_batch";
pub const VIDEO_PROMPT_RESOLVE_RECIPE_OPERATION: &str = "video.prompt.resolve_recipe";
pub const VIDEO_PROMPT_VALIDATE_REFERENCES_OPERATION: &str = "video.prompt.validate_references";
pub const VIDEO_PROMPT_PREPARE_SOURCE_OPERATION: &str = "video.prompt.prepare_source";
pub const VIDEO_PROMPT_PREPARE_SEGMENT_PLAN_SOURCE_OPERATION: &str =
    "video.prompt.prepare_segment_plan_source";
pub const VIDEO_RECORD_IMPORT_CHAPTER_OPERATION: &str = "video.record.import_chapter";
pub const VIDEO_RECORD_IMPORT_ASSEMBLY_INSERT_OPERATION: &str =
    "video.record.import_assembly_insert";
pub const VIDEO_PROMPT_BEGIN_WORKFLOW_OPERATION: &str = "video.prompt.begin_workflow";
pub const VIDEO_PROMPT_DRAFT_CAPABILITY: &str = "video.prompt.draft";
pub const VIDEO_PROMPT_DRAFT_LOAD_OPERATION: &str = "video.prompt.draft.load";
pub const VIDEO_PROMPT_DRAFT_UPDATE_OPERATION: &str = "video.prompt.draft.update";
pub const VIDEO_PROMPT_RECIPE_UPDATE_OPERATION: &str = "video.prompt.recipe.update";
pub const VIDEO_SEGMENT_PLAN_UPDATE_OPERATION: &str = "video.segment_plan.update";
pub const VIDEO_TIMELINE_CAPABILITY: &str = "video.timeline";
pub const VIDEO_TIMELINE_GET_OPERATION: &str = "video.timeline.get";
pub const VIDEO_TIMELINE_COMMIT_OPERATION: &str = "video.timeline.commit";
pub const VIDEO_TIMELINE_MOVE_OPERATION: &str = "video.timeline.move";
pub const VIDEO_TIMELINE_DELETE_OPERATION: &str = "video.timeline.delete";
pub const VIDEO_ASSEMBLY_RECORDS_OPERATION: &str = "video.assembly.records";
pub const VIDEO_ASSEMBLY_PREPARE_POSTPROCESS_OPERATION: &str = "video.assembly.prepare_postprocess";
pub const VIDEO_ASSEMBLY_CREATE_POSTPROCESS_OPERATION: &str = "video.assembly.create_postprocess";
pub const VIDEO_ASSEMBLY_CREATE_PUSH_OPERATION: &str = "video.assembly.create_push";
pub const VIDEO_ASSEMBLY_UPDATE_PUSH_STATUS_OPERATION: &str = "video.assembly.update_push_status";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateImportedReferenceMediaVideoInput<'a> {
    pub target: ReferenceMediaVideoTarget<'a>,
    pub properties: ImportedVideoProperties,
    pub source_file_name: Cow<'a, str>,
    pub source_extension: Cow<'a, str>,
    pub imported_at: Cow<'a, str>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateImportedChapterVideoInput<'a> {
    pub project_id: i64,
    pub chapter_id: i64,
    pub prompt_id: i64,
    pub properties: a4n_video_host_contract::ImportedVideoProperties,
    pub source_file_name: Cow<'a, str>,
    pub source_extension: Cow<'a, str>,
    pub imported_at: Cow<'a, str>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateImportedAssemblyInsertVideoInput<'a> {
    pub project_id: i64,
    pub chapter_id: i64,
    pub workflow_mode: Cow<'a, str>,
    pub insert_after_video_id: Option<i64>,
    pub properties: ImportedVideoProperties,
    pub source_file_name: Cow<'a, str>,
    pub source_extension: Cow<'a, str>,
    pub imported_at: Cow<'a, str>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoPromptGenerationRequest<'a> {
    Frame(GenerateFramePromptInput<'a>),
    Final(GenerateFinalVideoPromptInput<'a>),
    SegmentPlan(GenerateVideoSegmentPlanInput<'a>),
    Inserted(a4n_video_host_contract::timeline::GenerateInsertedSegmentInput),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum VideoPromptGenerationResult {
    Prompts(Vec<ChapterVideoPromptRecord>),
    Inserted(a4n_video_host_contract::timeline::InsertedSegmentGenerationResult),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoPromptWorkerFrame<'a> {
    Progress(FramePromptProgress),
    Model(FramePromptModelRequest<'a>),
    FinalModel(FinalVideoPromptModelRequest<'a>),
    Validation(Result<serde_json::Value, a4n_worker_contract::WorkerError>),
    SegmentPlan(SegmentPlanHostRequest),
    BeginInserted(Box<a4n_domain::workflow::ClaimExclusiveWorkflowRunInput>),
    InsertedModel(Box<a4n_video_host_contract::model_call::PreparedVideoModelCall>),
    Result(WorkerResponse<VideoPromptGenerationResult>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum VideoPromptModelHostReply<
    T = Box<a4n_domain::video_prompt::PreparedVideoPromptGenerationTrace>,
> {
    Validate(String),
    Completed(T),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateChapterVideoSegmentRecipeInput {
    pub prompt_id: i64,
    pub recipe: VideoSegmentExecutionRecipeV1,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateVideoSegmentPlanInput {
    pub prompt_id: i64,
    pub input: UpdateChapterVideoSegmentPlanInput,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoPromptMutationInput {
    pub prompt_id: i64,
    pub mutation: VideoPromptMutation,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptimizeVideoPromptInput {
    pub prompt_id: i64,
    pub input: OptimizeChapterVideoPromptInput,
}

mod optimization;
pub use optimization::{VideoOptimizationHostFrame, VideoOptimizationWorkerFrame};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssemblyPushStatusInput {
    pub video_id: i64,
    pub input: UpdateAssemblyPushStatusInput,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct VideoSegmentSelectionInput {
    pub project_id: i64,
    pub chapter_id: i64,
    pub video_id: i64,
    pub input: SelectSegmentVideoInput,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ChapterVideosInput {
    pub project_id: i64,
    pub chapter_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VideoSourceInput {
    pub project_id: i64,
    pub chapter_id: i64,
    pub operation: String,
    pub writable: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_worker_contract::{
        WORKER_SCHEMA_VERSION, WorkerLease, WorkerPrincipal, WorkerPrincipalKind,
    };

    #[test]
    fn video_record_scope_is_stable() {
        let request = WorkerEnvelope {
            schema_version: WORKER_SCHEMA_VERSION,
            request_id: "request".into(),
            trace_id: "trace".into(),
            principal: WorkerPrincipal {
                kind: WorkerPrincipalKind::User,
                subject: "7".into(),
            },
            operation_id: VIDEO_RECORD_LIST_OPERATION.into(),
            idempotency_key: "key".into(),
            project_id: Some(9),
            root_project_id: None,
            target_revision: None,
            runtime_config_snapshot_ref: None,
            lease: WorkerLease {
                worker_id: VIDEO_RECORD_WORKER_ID.into(),
                epoch: 1,
                fence_token: "control".into(),
                expires_at: "9999-12-31T23:59:59Z".into(),
            },
            payload: ChapterVideosInput {
                project_id: 9,
                chapter_id: 10,
            },
        };
        request.validate().expect("video record request validates");
    }
}
