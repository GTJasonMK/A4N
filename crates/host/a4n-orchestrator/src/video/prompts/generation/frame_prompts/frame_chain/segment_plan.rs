use std::borrow::Cow;

use a4n_domain::source_text_hash;
use a4n_domain::video_prompt::ChapterVideoPromptRecord;
use a4n_error::AppError;
use a4n_video_host_contract::segment_plan::{
    GenerateVideoSegmentPlanInput, VIDEO_SEGMENT_PLAN_WORKFLOW_KIND,
};

use crate::video::ChapterVideoPromptStageInput;
use crate::video::prompts::generation::frame_prompts::{
    VideoPromptChunk, VideoPromptProgress,
    segment_plan_model::{SegmentPlanModelHost, SegmentPlanModelInput},
};

use super::contracts::SharedSegmentPlanInput;

pub(in crate::video::prompts::generation::frame_prompts) async fn generate_shared_segment_plan(
    input: SharedSegmentPlanInput<'_, '_>,
    chunks: Option<VideoPromptChunk<'_>>,
    progress: Option<VideoPromptProgress<'_>>,
) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
    let SharedSegmentPlanInput { service, stage } = input;
    let ChapterVideoPromptStageInput {
        user_id,
        project_id,
        chapter_id,
        workflow_mode: _,
        source,
        prompt_renderer,
        variables,
        options,
        cancel_token,
    } = stage;
    let options = super::super::validate_prompt_options(options)?;
    let source_metadata = super::super::video_source_metadata(&source);
    let crate::video::ChapterVideoPromptOptions {
        regenerate_existing,
        style,
        prompt_output_language,
        duration_secs,
        aspect_ratio,
        workflow_run_id,
        target_narrative_unit_index,
        reference_image_ids,
        video_library_image_ids,
        ..
    } = options;
    let prepared = service
        .video_preparation
        .prepare_video_segment_plan_source(
            user_id,
            a4n_video_host_contract::preparation::PrepareVideoSegmentPlanSourceInput {
                project_id,
                chapter_id,
                source_content_sha256: source_text_hash(source.content),
                target_narrative_unit_index,
            },
        )
        .await?;
    let workflow_run_id = a4n_db::workflow::required_llm_call_workflow_run_id(
        workflow_run_id,
        VIDEO_SEGMENT_PLAN_WORKFLOW_KIND,
    )
    .map_err(crate::workflow::workflow_checkpoint_contract_app_error)?;
    if cancel_token.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
        return Err(AppError::Cancelled);
    }
    let mut host = SegmentPlanModelHost::new(
        SegmentPlanModelInput {
            service,
            prompt_renderer,
            project_id,
            workflow_run_id,
            shot_ids: prepared
                .shooting_script
                .scenes
                .iter()
                .flat_map(|scene| &scene.shots)
                .map(|shot| shot.shot_id.as_str())
                .collect(),
            cancel_token,
        },
        progress,
        chunks,
    );
    service
        .video_preparation
        .generate_video_segment_plan(
            user_id,
            GenerateVideoSegmentPlanInput {
                project_id,
                chapter_id,
                workflow_run_id,
                style: Cow::Borrowed(&style),
                prompt_output_language: Cow::Borrowed(prompt_output_language.as_str()),
                duration_secs,
                aspect_ratio: Cow::Borrowed(&aspect_ratio),
                source_metadata: Cow::Borrowed(&source_metadata),
                source: source.into(),
                variables: Cow::Borrowed(variables),
                reference_image_ids: Cow::Owned(reference_image_ids),
                video_library_image_ids: Cow::Owned(video_library_image_ids),
                shooting_script_identity: Cow::Borrowed(&prepared.shooting_script_identity),
                shooting_script: Cow::Borrowed(&prepared.shooting_script),
                source_shot_order: Cow::Owned(prepared.source_shot_order),
                source_complete: prepared.source_complete,
                regenerate_existing,
                target_narrative_unit_index,
            },
            &mut host,
        )
        .await
}
