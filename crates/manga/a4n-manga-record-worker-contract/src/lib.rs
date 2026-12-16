//! Manga record worker commands.

pub use a4n_api_contract::manga::{
    BindMangaReferenceImageInput, DeleteMangaPageInput, DeleteMangaPipelineArtifactInput,
    DeleteMangaPromptInput, MangaChapterInput, MangaPageImageInput, MangaPageImagePlan,
    MangaPagePromptSummary, MangaPipelineArtifactDeletionPreview, MangaPipelineArtifactRecord,
    MangaPipelineSource, MangaPipelineSourceInput, MangaPipelineStageInput,
    MangaPipelineStatusSummary, MangaPipelineStatusesInput, MangaReferenceImageInput,
    MangaReferenceImagePlan, MangaStandaloneSourceSummary, PrepareStandaloneComicSourceInput,
    PreviewMangaPipelineArtifactDeletionInput, PublishMangaReferenceImageInput,
    SaveMangaPipelineArtifactInput, UpdateMangaPromptInput,
};
pub use a4n_worker_contract::{WorkerEnvelope, WorkerResponse};

mod pipeline;
pub use pipeline::*;

pub const MANGA_RECORD_WORKER_ID: &str = "manga-record-worker";
pub const MANGA_RECORD_WORKER_CONTRACT_VERSION: &str = "manga-record-v13";
pub const MANGA_RECORD_CAPABILITY: &str = "manga.record.read";
pub const MANGA_RECORD_MUTATION_CAPABILITY: &str = "manga.record.mutation";
pub const MANGA_PIPELINE_CAPABILITY: &str = "manga.pipeline.read";
pub const MANGA_RECORD_LIST_OPERATION: &str = "manga.record.list_page_prompts";
pub const MANGA_SOURCE_PREPARE_OPERATION: &str = "manga.record.prepare_standalone_source";
pub const MANGA_ARTIFACT_LIST_OPERATION: &str = "manga.record.list_artifacts";
pub const MANGA_ARTIFACT_SAVE_OPERATION: &str = "manga.record.save_artifact";
pub const MANGA_PROMPT_UPDATE_OPERATION: &str = "manga.record.update_prompt";
pub const MANGA_DELETION_PREVIEW_OPERATION: &str = "manga.record.preview_artifact_deletion";
pub const MANGA_RECORD_DELETE_OPERATION: &str = "manga.record.delete";
pub const MANGA_REFERENCE_BIND_OPERATION: &str = "manga.record.bind_reference_image";
pub const MANGA_REFERENCE_PREPARE_OPERATION: &str = "manga.record.prepare_reference_image";
pub const MANGA_REFERENCE_PUBLISH_OPERATION: &str = "manga.record.publish_reference_image";
pub const MANGA_PAGE_IMAGE_PREPARE_OPERATION: &str = "manga.record.prepare_page_image";
pub const MANGA_PIPELINE_STATUS_OPERATION: &str = "manga.pipeline.status";
pub const MANGA_PIPELINE_STATUSES_OPERATION: &str = "manga.pipeline.statuses";
pub const MANGA_PIPELINE_SOURCE_OPERATION: &str = "manga.pipeline.prepare_source";
pub const MANGA_PIPELINE_CHECK_STAGE_OPERATION: &str = "manga.pipeline.check_new_stage";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "kind",
    content = "input",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum MangaRecordDeletion {
    Artifact(DeleteMangaPipelineArtifactInput),
    Chapter(MangaChapterInput),
    Page(DeleteMangaPageInput),
    Prompt(DeleteMangaPromptInput),
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MangaRecordDeletionAck {}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_worker_contract::{
        WORKER_SCHEMA_VERSION, WorkerLease, WorkerPrincipal, WorkerPrincipalKind,
    };

    #[test]
    fn manga_record_scope_is_stable() {
        let request = WorkerEnvelope {
            schema_version: WORKER_SCHEMA_VERSION,
            request_id: "request".into(),
            trace_id: "trace".into(),
            principal: WorkerPrincipal {
                kind: WorkerPrincipalKind::User,
                subject: "7".into(),
            },
            operation_id: MANGA_RECORD_LIST_OPERATION.into(),
            idempotency_key: "key".into(),
            project_id: Some(9),
            root_project_id: None,
            target_revision: None,
            runtime_config_snapshot_ref: None,
            lease: WorkerLease {
                worker_id: MANGA_RECORD_WORKER_ID.into(),
                epoch: 1,
                fence_token: "control".into(),
                expires_at: "9999-12-31T23:59:59Z".into(),
            },
            payload: MangaChapterInput {
                project_id: 9,
                chapter_id: 10,
            },
        };
        request.validate().expect("manga record request validates");
    }
}
