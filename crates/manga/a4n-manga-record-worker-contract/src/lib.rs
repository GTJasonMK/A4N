//! Manga record worker commands.

pub use a4n_api_contract::manga::{
    BindMangaReferenceImageInput, DeleteMangaPageInput, DeleteMangaPipelineArtifactInput,
    DeleteMangaPromptInput, MangaChapterInput, MangaPageImageInput, MangaPageImagePlan,
    MangaPagePromptSummary, MangaPipelineArtifactDeletionPreview, MangaPipelineArtifactRecord,
    MangaPipelineSource, MangaPipelineSourceInput, MangaPipelineStatusSummary,
    MangaPipelineStatusesInput, MangaPipelineWorkflowInput, MangaReferenceImageInput,
    MangaReferenceImagePlan, MangaStandaloneSourceSummary, PrepareStandaloneComicSourceInput,
    PreviewMangaPipelineArtifactDeletionInput, PublishMangaPageImageInput,
    PublishMangaReferenceImageInput, SaveMangaPipelineArtifactInput, UpdateMangaPromptInput,
};
pub use a4n_worker_contract::{WorkerEnvelope, WorkerResponse};

mod pipeline;
pub use pipeline::*;

pub const MANGA_RECORD_WORKER_ID: &str = "manga-record-worker";
pub const MANGA_RECORD_WORKER_CONTRACT_VERSION: &str = "manga-record-v15";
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
pub const MANGA_PAGE_IMAGE_PUBLISH_OPERATION: &str = "manga.record.publish_page_image";
pub const MANGA_PIPELINE_STATUS_OPERATION: &str = "manga.pipeline.status";
pub const MANGA_PIPELINE_STATUSES_OPERATION: &str = "manga.pipeline.statuses";
pub const MANGA_PIPELINE_SOURCE_OPERATION: &str = "manga.pipeline.prepare_source";
pub const MANGA_PIPELINE_BEGIN_WORKFLOW_OPERATION: &str = "manga.pipeline.begin_workflow";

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

    #[test]
    fn manga_pipeline_workflow_request_keeps_project_scope() {
        let request = WorkerEnvelope {
            schema_version: WORKER_SCHEMA_VERSION,
            request_id: "request".into(),
            trace_id: "trace".into(),
            principal: WorkerPrincipal {
                kind: WorkerPrincipalKind::User,
                subject: "7".into(),
            },
            operation_id: MANGA_PIPELINE_BEGIN_WORKFLOW_OPERATION.into(),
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
            payload: MangaPipelineWorkflowInput {
                project_id: 9,
                chapter_id: 10,
                source_fingerprint: serde_json::json!({"source": "fingerprint"}),
                task_id: "task".into(),
                resume_from_checkpoint: true,
                run_stage: None,
                page_number: None,
            },
        };

        let encoded = serde_json::to_vec(&request).unwrap();
        let decoded: WorkerEnvelope<MangaPipelineWorkflowInput> =
            serde_json::from_slice(&encoded).unwrap();
        decoded.validate().expect("workflow request validates");
        assert_eq!(
            decoded
                .require_project_scope(decoded.payload.project_id)
                .unwrap(),
            9
        );
    }
}
