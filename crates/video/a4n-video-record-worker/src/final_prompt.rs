use std::borrow::Cow;

use a4n_db::DatabaseConnection;
use a4n_domain::{
    prompt_language::{PromptOutputLanguage, metadata_matches_prompt_output_language},
    source_text_hash,
    video_prompt::{
        ChapterVideoPromptRecord, ChapterVideoPromptSyncPolicy, PROMPT_TYPE_FRAME_SEGMENT_PLAN,
        PROMPT_TYPE_VIDEO, STATUS_RUNNING,
    },
    workflow::WORKFLOW_STATUS_RUNNING,
};
use a4n_error::AppError;
use a4n_video_contract::{
    VideoSegmentGuidanceModeV1, chapter_generation::FRAME_SEGMENT_PLAN_CONTRACT_VERSION,
    validate_video_segment_plan_identity, video_execution_segment_lineage_matches,
    video_segment_execution_identity, video_segment_frame_execution_identity,
    video_segment_plan_from_metadata, video_segment_recipes_for_plan_from_metadata,
};
use a4n_video_host_contract::{
    execution_unit::content_video_unit,
    final_prompt::{
        FinalVideoPromptHost, FinalVideoPromptModelRequest, GenerateFinalVideoPromptInput,
        VIDEO_FINAL_PROMPT_WORKFLOW_KIND,
    },
    model_call::VideoModelCall,
    preparation::{
        PrepareVideoPromptMaterialsInput, PublishChapterVideoPromptsInput, VideoPreparationPort,
        VideoPromptMaterialScope,
    },
    prompt_context::{
        FinalPromptMaterials, FinalPromptMode, FramePromptMaterials,
        PrepareVideoPromptContextInput, PromptGenerationContextForWorkflow, VideoPromptContext,
        available_video_image_ids, prompt_matches_generation_context_for_workflow,
        video_generation_asset_fingerprint,
    },
    prompt_output::FinalVideoPromptKind,
};
use serde_json::{Value, json};

use crate::VideoRecordApplication;
use crate::model_request::{build_video_context_packs, video_prompt_variables};

mod drafts;
mod frames;
mod reuse;

impl VideoRecordApplication {
    pub(super) async fn run_final_video_prompt(
        &self,
        user_id: i64,
        input: GenerateFinalVideoPromptInput<'_>,
        host: &mut dyn FinalVideoPromptHost,
    ) -> Result<ChapterVideoPromptRecord, AppError> {
        let db = self.database.connection();
        let recipe = &input.recipe;
        let workflow_mode = recipe.workflow_mode.as_str();
        let mode = FinalPromptMode::from_workflow(recipe.workflow_mode)?;
        let language = PromptOutputLanguage::from_code(&recipe.prompt_output_language)?;
        let source_hash = source_text_hash(&input.source.content);
        require_active_run(db, &input, &source_hash).await?;
        let material_request = PrepareVideoPromptMaterialsInput {
            project_id: input.project_id,
            chapter_id: input.chapter_id,
            source: input.source.borrow(),
            reference_image_ids: Cow::Borrowed(&recipe.reference_image_ids),
            video_library_image_ids: Cow::Borrowed(&recipe.video_library_image_ids),
            scope: VideoPromptMaterialScope::Chapter {
                include_project_context: false,
            },
        };
        let materials = self
            .prepare_chapter_prompt_materials(user_id, material_request)
            .await?;
        let plan = a4n_db::video::read_models::completed_shared_segment_plan_for_source_hash(
            db,
            input.project_id,
            input.chapter_id,
            &source_hash,
        )
        .await?
        .filter(|plan| plan.id == input.segment_plan_prompt_id)
        .ok_or_else(|| {
            AppError::InvalidArgument("目标片段规划不是当前规划，请刷新后重试".into())
        })?;
        let metadata = plan
            .metadata_json
            .as_ref()
            .filter(|value| value.is_object())
            .ok_or_else(|| AppError::InvalidArgument("共享片段规划 metadata_json 无效".into()))?;
        if metadata["contract_version"].as_str() != Some(FRAME_SEGMENT_PLAN_CONTRACT_VERSION) {
            return Err(AppError::InvalidArgument(
                "共享片段规划合同已过期，请重新生成".into(),
            ));
        }
        let plan_style = plan
            .style
            .as_deref()
            .ok_or_else(|| AppError::InvalidArgument("当前片段规划缺少 style".into()))?;
        let segments =
            video_segment_plan_from_metadata(metadata).map_err(AppError::InvalidArgument)?;
        let target = segments
            .iter()
            .find(|segment| segment.segment_number == recipe.segment_number)
            .ok_or_else(|| AppError::InvalidArgument("片段执行方案不属于当前规划".into()))?;
        let current_recipe =
            video_segment_recipes_for_plan_from_metadata(Some(metadata), plan_style)
                .map_err(AppError::InvalidArgument)?
                .into_iter()
                .find(|current| current.segment_number == recipe.segment_number)
                .ok_or_else(|| AppError::InvalidArgument("当前片段规划缺少目标执行方案".into()))?;
        if current_recipe
            .generation_fingerprint()
            .map_err(AppError::InvalidArgument)?
            != recipe
                .generation_fingerprint()
                .map_err(AppError::InvalidArgument)?
        {
            return Err(AppError::InvalidArgument(
                "片段执行方案已变化，请刷新后重试".into(),
            ));
        }
        recipe
            .validate_generation_ready()
            .map_err(AppError::InvalidArgument)?;
        recipe
            .validate_director_generation(target)
            .map_err(AppError::InvalidArgument)?;
        let plan_identity = &metadata["video_execution_identity"];
        validate_video_segment_plan_identity(plan_identity, &segments)
            .map_err(AppError::InvalidArgument)?;
        let target_key = (target.source_shot_id.as_str(), target.segment_index_in_shot);
        let frame_identity = video_segment_frame_execution_identity(
            plan_identity.clone(),
            plan.id,
            recipe,
            target_key,
        )
        .map_err(AppError::InvalidArgument)?;
        let mut identity =
            video_segment_execution_identity(plan_identity.clone(), plan.id, recipe, target_key)
                .map_err(AppError::InvalidArgument)?;
        let unit = content_video_unit(target, recipe.duration_secs, recipe.segment_number)?;
        let selected = frames::select_frames(
            db,
            &input,
            &unit,
            mode,
            language,
            &frame_identity,
            &materials.available_assets,
        )
        .await?;
        let available_assets = if selected.reference_ids == recipe.reference_image_ids {
            materials.available_assets
        } else {
            self.prepare_chapter_prompt_materials(
                user_id,
                PrepareVideoPromptMaterialsInput {
                    project_id: input.project_id,
                    chapter_id: input.chapter_id,
                    source: input.source.borrow(),
                    reference_image_ids: Cow::Borrowed(&selected.reference_ids),
                    video_library_image_ids: Cow::Borrowed(&recipe.video_library_image_ids),
                    scope: VideoPromptMaterialScope::UpdatedReferences,
                },
            )
            .await?
            .available_assets
        };
        available_video_image_ids(&available_assets, &selected.reference_ids)?;
        let mut segment = unit.prompt_segment.clone();
        segment.reference_image_ids = selected.reference_ids;
        let asset_fingerprint = video_generation_asset_fingerprint(
            &segment.reference_image_ids,
            &recipe.video_library_image_ids,
            &available_assets,
        );
        let frame_json = json!({ "frames": &selected.frames });
        let reference_ids = json!(segment.reference_image_ids);
        identity["frame_set_sha256"] = json!(source_text_hash(&frame_json.to_string()));
        identity["prompt_output_language"] = json!(language.as_str());
        identity["generation_asset_fingerprint"] = asset_fingerprint.clone();
        let rows = a4n_db::video::read_models::chapter_video_prompt_workflow_shot_records(
            db,
            input.project_id,
            input.chapter_id,
            workflow_mode,
            PROMPT_TYPE_VIDEO,
            unit.unit_number,
        )
        .await?
        .into_iter()
        .filter(|row| {
            metadata_matches_prompt_output_language(row.metadata_json.as_ref(), language)
                && video_execution_segment_lineage_matches(row.metadata_json.as_ref(), &identity)
        })
        .collect::<Vec<_>>();
        let matching = PromptGenerationContextForWorkflow {
            expected_workflow_mode: workflow_mode,
            prompt_type: PROMPT_TYPE_VIDEO,
            source_metadata: &input.source_metadata,
            style: &recipe.style,
            aspect_ratio: &recipe.aspect_ratio,
            reference_ids: &reference_ids,
            generation_asset_fingerprint: Some(&asset_fingerprint),
            source_prompt_type: Some(PROMPT_TYPE_FRAME_SEGMENT_PLAN),
            video_execution_identity: &identity,
            prompt_output_language: language,
        };
        let matching = rows
            .iter()
            .filter(|row| {
                row.duration_secs == segment.duration_secs
                    && prompt_matches_generation_context_for_workflow(row, matching)
            })
            .collect::<Vec<_>>();
        if rows.iter().any(|row| row.status == STATUS_RUNNING) {
            return Err(AppError::InvalidArgument(format!(
                "当前章节已有{}正在运行，不能重新生成视频提示词",
                mode.label(),
            )));
        }
        if input.regenerate_existing && matching.iter().any(|row| row.generated_video_id.is_some())
        {
            return Err(AppError::InvalidArgument(format!(
                "已存在由{} #{} 生成的视频，不能重新生成视频提示词；请先删除对应视频",
                mode.label(),
                unit.unit_number,
            )));
        }
        if !input.regenerate_existing
            && let Some(row) = matching
                .iter()
                .copied()
                .find(|row| row.generated_video_id.is_some())
                .or_else(|| matching.first().copied())
        {
            reuse::validate_saved_prompt(row, mode, language, &segment)?;
            a4n_db::generation::require_project_lifecycle_active(db, user_id, input.project_id)
                .await
                .map_err(a4n_db::video::VideoDbError::from)?;
            return Ok(row.clone());
        }
        a4n_db::video::prompts::consistency::ensure_chapter_video_prompt_stages_mutable(
            db,
            &rows,
            "重新生成",
        )
        .await?;
        let continuity_source = continuity_prompt(db, &input).await?;
        let context =
            crate::prompt_context::prepare_prompt_context(&PrepareVideoPromptContextInput {
                project_id: input.project_id,
                rendered_rules: input.rendered_rules.clone(),
                context: VideoPromptContext::Final {
                    input: FinalPromptMaterials {
                        common: FramePromptMaterials {
                            chapter_summary: input.source.summary.as_deref().map(Cow::Borrowed),
                            chapter_analysis: input.source.analysis.as_deref().map(Cow::Borrowed),
                            segment_plan: Cow::Owned(json!({ "segments": [&segment] })),
                            available_assets: Cow::Borrowed(&available_assets),
                            style: Cow::Borrowed(&recipe.style),
                            prompt_output_language: Cow::Borrowed(language.as_str()),
                            aspect_ratio: Cow::Borrowed(&recipe.aspect_ratio),
                            reference_ids: Cow::Borrowed(&reference_ids),
                        },
                        frame_prompts: Cow::Borrowed(&frame_json),
                        current_segment: Cow::Owned(serde_json::to_value(&segment)?),
                        previous_completed_shot: continuity_source.map(Cow::Owned),
                        duration_secs: recipe.duration_secs,
                    },
                    mode,
                },
            })?;
        let prompt_name = mode.prompt_name();
        let shot_number = segment.segment_number;
        let (source_text, _) = crate::model_request::scoped_source(
            &input.source.content,
            input.chapter_id,
            materials.chapter_number,
            &segment.source_span_ids,
        )?;
        let mut variables = video_prompt_variables(
            &input.variables,
            recipe.style.trim(),
            language,
            recipe.duration_secs,
            &recipe.aspect_ratio,
            &reference_ids,
            &available_assets,
        );
        if recipe.guidance_mode == VideoSegmentGuidanceModeV1::Continuity {
            variables.insert(
                "continuity_source_video_id".into(),
                json!(recipe.continuity_source_video_id),
            );
        }
        let call = VideoModelCall {
            prompt_name: prompt_name.into(),
            fingerprint_extra: json!({
                "project_id": input.project_id,
                "chapter_id": input.chapter_id,
                "shot_number": shot_number,
                "source_span_ids": segment.source_span_ids,
                "continuity_source_video_id": variables.get("continuity_source_video_id"),
                "prompt_type": "video_prompt_draft",
                "output_contract_version": "final_video_prompt_strict_canonical_checkpoint_v2",
            }),
            variables,
            context_manifest: build_video_context_packs(&source_text, &[], None, String::new())?,
            user_context: context,
            prompt_dependencies: vec![
                "chapter_video_segment_plan".into(),
                mode.frame_kind().prompt_name().into(),
                prompt_name.into(),
            ],
            call_key: mode.call_key(shot_number),
            call_order: 400_i32
                .checked_add(shot_number)
                .ok_or_else(|| AppError::InvalidArgument("片段编号超过模型调用顺序范围".into()))?,
            temperature: 0.45,
            checkpoint_context: "视频提示词初稿断点".into(),
        };
        let allowed_refs =
            available_video_image_ids(&available_assets, &segment.reference_image_ids)?;
        let kind = if mode == FinalPromptMode::Chat {
            FinalVideoPromptKind::Chat
        } else {
            FinalVideoPromptKind::Api
        };
        let mut validated = None;
        let trace = host
            .model(
                FinalVideoPromptModelRequest {
                    segment_number: shot_number,
                    duration_secs: segment.duration_secs,
                    aspect_ratio: Cow::Borrowed(&segment.aspect_ratio),
                    call,
                },
                &mut |raw: &str| {
                    let prompt = crate::prompt_output::validate_generated_video(
                        kind,
                        raw,
                        shot_number,
                        &segment,
                        &allowed_refs,
                        mode.label(),
                        language,
                    )?;
                    let checkpoint = prompt.to_json_value()?;
                    validated = Some(prompt);
                    Ok(checkpoint)
                },
            )
            .await?;
        let prompt = validated
            .ok_or_else(|| AppError::ConfigError("Host 未校验最终视频提示词输出".into()))?;
        let draft = drafts::final_prompt_draft(drafts::FinalPromptDraft {
            input: &input,
            mode,
            language,
            unit: &unit,
            segment: &segment,
            frames: &selected.frames,
            assets: &available_assets,
            asset_fingerprint,
            identity,
            prompt,
            trace,
        })?;
        let rows = self
            .publish_chapter_prompts(
                user_id,
                PublishChapterVideoPromptsInput {
                    project_id: input.project_id,
                    chapter_id: input.chapter_id,
                    drafts: vec![draft],
                    policy: ChapterVideoPromptSyncPolicy {
                        preserve_generated_video_prompts: !input.regenerate_existing,
                        ..Default::default()
                    },
                },
            )
            .await?;
        let [row] = <[_; 1]>::try_from(rows)
            .map_err(|_| AppError::ConfigError("最终视频提示词发布未返回目标记录".into()))?;
        Ok(row)
    }
}

async fn require_active_run(
    db: &DatabaseConnection,
    input: &GenerateFinalVideoPromptInput<'_>,
    source_hash: &str,
) -> Result<(), AppError> {
    let run = a4n_db::workflow::workflow_run_summary_by_id(db, input.workflow_run_id).await?;
    let recipe_fingerprint = input
        .recipe
        .generation_fingerprint()
        .map_err(AppError::InvalidArgument)?;
    if run.project_id != Some(input.project_id)
        || run.chapter_id != Some(input.chapter_id)
        || run.workflow_kind != VIDEO_FINAL_PROMPT_WORKFLOW_KIND
        || run.mode.as_deref() != Some(input.recipe.workflow_mode.as_str())
        || run.status != WORKFLOW_STATUS_RUNNING
        || run.active_task_id.is_none()
        || !run
            .input_fingerprint_json
            .as_ref()
            .is_some_and(|fingerprint| {
                let options = &fingerprint["options"];
                fingerprint["source"]["content_sha256"].as_str() == Some(source_hash)
                    && input.source_metadata["content_sha256"].as_str() == Some(source_hash)
                    && options["segment_plan_prompt_id"].as_i64()
                        == Some(input.segment_plan_prompt_id)
                    && options["target_shot_number"].as_i64()
                        == Some(i64::from(input.recipe.segment_number))
                    && options["segment_recipe_fingerprint"].as_str()
                        == Some(recipe_fingerprint.as_str())
                    && options["regenerate_existing"].as_bool() == Some(input.regenerate_existing)
            })
    {
        return Err(AppError::Forbidden(
            "最终视频提示词请求不属于当前活动工作流".into(),
        ));
    }
    Ok(())
}

async fn continuity_prompt(
    db: &DatabaseConnection,
    input: &GenerateFinalVideoPromptInput<'_>,
) -> Result<Option<Value>, AppError> {
    if input.recipe.guidance_mode != VideoSegmentGuidanceModeV1::Continuity {
        return Ok(None);
    }
    let video_id = input
        .recipe
        .continuity_source_video_id
        .ok_or_else(|| AppError::InvalidArgument("续接片段缺少来源视频".into()))?;
    let video = a4n_db::video::read_models::completed_chapter_continuity_source(
        db,
        input.project_id,
        input.chapter_id,
        video_id,
    )
    .await?;
    let prompt = a4n_domain::project::required_text(&video.prompt, "续接来源视频提示词")
        .map_err(AppError::InvalidArgument)?;
    Ok(Some(json!({
        "generation_prompt": prompt,
        "evidence_kind": "selected_video_generation_prompt",
        "usage": "从该视频生成提示词的结尾描述提取衔接状态。它不是实际尾帧的视觉观察；视频的起点以绑定尾帧为准，不要强制重置人物姿态、道具或机位。",
    })))
}
