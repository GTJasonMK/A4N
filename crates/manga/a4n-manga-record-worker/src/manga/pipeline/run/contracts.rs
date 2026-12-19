use a4n_api_contract::manga::{MangaGenerationEvent, MangaPagePromptSourceSummary};
use a4n_domain::media::GeneratedImageRecord;
use a4n_error::AppError;
use a4n_manga_record_worker_contract::PublishMangaPageImageInput;
use a4n_progress::{ProgressPhaseKind, ProgressSeverity};
use a4n_service_protocol::ProgressEvent;
use serde_json::Value;

use crate::{
    WorkerState,
    generation_writes::{CommitMangaPagesInput, GeneratedMangaPage, GeneratedMangaPageSlots},
    pipeline_session::MangaHost,
};
use a4n_domain::media_authoring::PreparedAdaptation;
use a4n_domain::source_markers::SourceMarkerMap;
use a4n_domain::{
    manga::{MangaPagePromptRecord, MangaPipelineArtifactStage},
    source_spans::SourceSpan,
    source_text_hash,
};

pub(super) use a4n_manga_core::pipeline::manga_stage_output_exists_error;

pub(super) fn should_generate_manga_stage(
    stage: MangaPipelineArtifactStage,
    page_number: u32,
    should_run: bool,
    requested: bool,
    has_output: bool,
    output_is_current: bool,
    resume_from_checkpoint: bool,
) -> Result<bool, AppError> {
    if !should_run {
        return Ok(false);
    }
    if has_output {
        if requested && resume_from_checkpoint && output_is_current {
            return Ok(false);
        }
        return Err(manga_stage_output_exists_error(stage, Some(page_number)));
    }
    Ok(true)
}

pub(super) struct MangaRunContext<'a> {
    pub(super) service: &'a WorkerState,
    pub(super) chapter_id: i64,
    pub(super) chapter_number: i32,
    pub(super) page_number: Option<u32>,
    pub(super) project_id: i64,
    pub(super) user_id: i64,
    pub(super) adaptation: PreparedAdaptation,
    pub(super) host: &'a MangaHost,
    pub(super) task_id: &'a str,
    pub(super) workflow_run_id: i64,
    pub(super) resume_from_checkpoint: bool,
    pub(super) stop_after: Option<a4n_api_contract::manga::MangaPipelineStopAfter>,
    pub(super) run_stage: Option<MangaPipelineArtifactStage>,
    pub(super) image_size: Option<a4n_domain::ImageSize>,
    pub(super) chapter_content: String,
    pub(super) source_spans: Vec<SourceSpan>,
    pub(super) source_markers: SourceMarkerMap,
    pub(super) reference_assets: Value,
    pub(super) source_metadata: MangaPagePromptSourceSummary,
    pub(super) available_reference_images: Vec<GeneratedImageRecord>,
    pub(super) prompt_fingerprint: Value,
}

impl MangaRunContext<'_> {
    pub(super) async fn commit_pages(
        &self,
        page_slots: Option<GeneratedMangaPageSlots>,
        pages: Vec<GeneratedMangaPage>,
        image: Option<PublishMangaPageImageInput>,
    ) -> Result<Vec<MangaPagePromptRecord>, AppError> {
        self.service
            .commit_pages(
                self.user_id,
                CommitMangaPagesInput {
                    project_id: self.project_id,
                    chapter_id: self.chapter_id,
                    workflow_run_id: self.workflow_run_id,
                    task_id: self.task_id,
                    page_slots,
                    pages,
                    image,
                },
            )
            .await
    }

    pub(super) fn artifact_input_fingerprint<T: serde::Serialize>(
        &self,
        stage: MangaPipelineArtifactStage,
        input: &T,
    ) -> Result<String, AppError> {
        let fingerprint = serde_json::to_string(&serde_json::json!({
            "contract": "manga_stage_artifact_v1",
            "stage": stage.key(),
            "source": self.source_metadata,
            "prompt_fingerprint": self.prompt_fingerprint,
            "input": input,
        }))?;
        Ok(source_text_hash(&fingerprint))
    }

    pub(super) fn publish_progress(
        &self,
        stage_code: &str,
        phase_kind: ProgressPhaseKind,
        current: i32,
        total: i32,
        message: &str,
        unit_label: &str,
        item_key: Option<String>,
        item_index: Option<u64>,
        item_total: Option<u64>,
    ) {
        let Ok(current) = u64::try_from(current) else {
            return;
        };
        let Ok(total) = u64::try_from(total) else {
            return;
        };
        self.host
            .event(MangaGenerationEvent::Progress(ProgressEvent {
                stage_code: format!("manga_{stage_code}"),
                phase_kind,
                current: Some(current),
                total: Some(total.max(1)),
                message: message.to_string(),
                unit_label: Some(unit_label.to_string()),
                item_key,
                item_index,
                item_total,
                severity: ProgressSeverity::Info,
                estimated: false,
            }));
    }

    pub(super) fn check_cancelled(&self) -> Result<(), AppError> {
        if self.host.cancellation().is_cancelled() {
            return Err(AppError::Cancelled);
        }
        Ok(())
    }
}
