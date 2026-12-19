use std::borrow::Cow;

use a4n_domain::source_spans::source_spans_for_content;
use a4n_domain::video_prompt as chapter_video_prompt;
use a4n_domain::video_prompt::ChapterVideoPromptRecord;
use a4n_error::AppError;
use a4n_video_host_contract::preparation::{
    PrepareVideoPromptMaterialsInput, VideoPromptMaterialScope,
};
use a4n_video_host_contract::segment_plan::{
    GenerateVideoSegmentPlanInput, VIDEO_SEGMENT_PLAN_PROGRESS_MESSAGE,
    VIDEO_SEGMENT_PLAN_WORKFLOW_KIND,
};

use crate::video::ChapterVideoPromptStageInput;
use crate::video::prompts::generation::frame_prompts::{
    ReusableSharedSegmentPlanQuery, SHARED_SEGMENT_PLAN_CONTEXT, VideoPromptChunk,
    VideoPromptProgress, ensure_no_existing_segment_plan_before_new_planning,
    ensure_segment_plan_generation_can_start, report_video_prompt_progress,
    reusable_shared_segment_plan,
    segment_plan_model::{SegmentPlanModelHost, SegmentPlanModelInput},
};
use crate::video::prompts::store::PromptWorkflowMode;

use super::contracts::SharedSegmentPlanInput;
use super::shooting_script_projection::prepare_segment_plan_source;

pub(in crate::video::prompts::generation::frame_prompts) async fn generate_shared_segment_plan(
    input: SharedSegmentPlanInput<'_, '_>,
    chunks: Option<VideoPromptChunk<'_>>,
    mut progress: Option<VideoPromptProgress<'_>>,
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
    let materials = service
        .video_preparation
        .prepare_prompt_materials(
            user_id,
            PrepareVideoPromptMaterialsInput {
                project_id,
                chapter_id,
                source: source.into(),
                reference_image_ids: options.reference_image_ids.as_slice().into(),
                video_library_image_ids: options.video_library_image_ids.as_slice().into(),
                scope: VideoPromptMaterialScope::Chapter {
                    include_project_context: true,
                },
            },
        )
        .await?;
    let source_spans =
        source_spans_for_content(chapter_id, materials.chapter_number, source.content);
    let crate::video::ChapterVideoPromptOptions {
        regenerate_existing,
        style,
        prompt_output_language,
        duration_secs,
        aspect_ratio,
        workflow_run_id,
        target_narrative_unit_index,
        reference_image_ids,
        ..
    } = options;

    let incremental_unit = target_narrative_unit_index.is_some();
    let reusable_segment = if regenerate_existing || incremental_unit {
        None
    } else {
        reusable_shared_segment_plan(ReusableSharedSegmentPlanQuery {
            service,
            project_id,
            chapter_id,
            source_metadata: &source_metadata,
            source_spans: &source_spans,
            style: &style,
            duration_secs,
            aspect_ratio: &aspect_ratio,
        })
        .await?
    };
    let load_previous_plan = regenerate_existing
        || incremental_unit
        || reusable_segment
            .as_ref()
            .is_some_and(|plan| !plan.plan_complete);
    if !load_previous_plan && reusable_segment.is_none() {
        ensure_no_existing_segment_plan_before_new_planning(
            service,
            project_id,
            chapter_id,
            PromptWorkflowMode::SharedSegmentPlan,
            chapter_video_prompt::PROMPT_TYPE_FRAME_SEGMENT_PLAN,
            SHARED_SEGMENT_PLAN_CONTEXT,
        )
        .await?;
        ensure_segment_plan_generation_can_start(
            service,
            project_id,
            chapter_id,
            PromptWorkflowMode::SharedSegmentPlan,
            chapter_video_prompt::PROMPT_TYPE_FRAME_SEGMENT_PLAN,
            &[],
        )
        .await?;
    }

    report_video_prompt_progress(&mut progress, 20, 100, VIDEO_SEGMENT_PLAN_PROGRESS_MESSAGE)?;
    if let Some(existing) = reusable_segment.filter(|plan| plan.plan_complete) {
        if cancel_token.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
            return Err(AppError::Cancelled);
        }
        let rows = service
            .sync_chapter_prompts(user_id, chapter_id, vec![existing.draft])
            .await?;
        report_video_prompt_progress(&mut progress, 100, 100, "视频片段规划记录已更新")?;
        return Ok(rows);
    }

    let prepared = prepare_segment_plan_source(
        service,
        project_id,
        chapter_id,
        source.content,
        target_narrative_unit_index,
    )
    .await?;
    report_video_prompt_progress(&mut progress, 45, 100, "已从结构化拍摄剧本构建视频执行投影")?;
    let workflow_run_id = a4n_db::workflow::required_llm_call_workflow_run_id(
        workflow_run_id,
        VIDEO_SEGMENT_PLAN_WORKFLOW_KIND,
    )
    .map_err(crate::workflow::workflow_checkpoint_contract_app_error)?;
    if cancel_token.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
        return Err(AppError::Cancelled);
    }
    let rendered_rules = prompt_renderer
        .render_prompt_for_call(
            crate::video::prompts::context::VIDEO_CONTEXT_BUILDER_ASSEMBLY_CALL_KEY,
            "chapter_video_builder_rules",
            &Default::default(),
            Some(project_id),
        )
        .await?;
    let mut host = SegmentPlanModelHost::new(
        SegmentPlanModelInput {
            service,
            prompt_renderer,
            project_id,
            workflow_run_id,
            shot_ids: prepared
                .projection
                .shots()
                .map(|shot| shot.source_shot_id.as_str())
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
                source_content: Cow::Borrowed(source.content),
                chapter_summary: source.summary.map(Cow::Borrowed),
                materials,
                variables: Cow::Borrowed(variables),
                reference_image_ids: Cow::Owned(reference_image_ids),
                rendered_rules,
                shooting_script_identity: Cow::Borrowed(
                    &prepared.projection.shooting_script_identity,
                ),
                scenes: Cow::Borrowed(&prepared.projection.scenes),
                source_shot_order: Cow::Owned(prepared.source_shot_order),
                source_complete: prepared.source_complete,
                load_previous_plan,
                reuse_published_shots: !regenerate_existing,
            },
            &mut host,
        )
        .await
}
