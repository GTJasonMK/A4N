use std::collections::HashMap;

use a4n_domain::image::{
    IMAGE_GENERATION_SOURCE_VIDEO_FIRST_FRAME_PROMPT, image_generation_prompt_id,
    image_generation_source, reference_image_ids,
};
use a4n_domain::source_spans::metadata_source_content_sha256;
use a4n_domain::source_text_hash;
use a4n_domain::video_prompt::{self as chapter_video_prompt, ChapterVideoPromptRecord};
use a4n_domain::video_timeline::VideoTimelineItemRecord;
use a4n_error::AppError;
use a4n_video_contract::chapter_generation::{
    PromptChainFields, ProviderGenerationWorkflow, boundary_frame_missing_image_message,
    boundary_frame_numbers_for_prompt, ensure_provider_generation_workflow,
    first_frame_chain_missing_start_image_message, first_frame_prompt_matches_video_prompt,
    frame_prompt_matches_video_prompt, latest_boundary_frame_image_ids, latest_storyboard_image_id,
    prompt_provider_workflow_for_recipe, reference_ids_with_storyboard_image,
    required_prompt_source_prompt_type, required_video_execution_identity,
    storyboard_missing_image_message, storyboard_prompt_matches_video_prompt,
};
use a4n_video_contract::{
    VIDEO_EXECUTION_CONTRACT_EPOCH, VideoSegmentExecutionRecipeV1, VideoSegmentGuidanceModeV1,
    VideoSegmentPlanV2, resolve_video_segment_number, validate_video_segment_recipes_for_plan,
    video_segment_recipes_for_plan_from_metadata, video_segment_recipes_from_metadata,
};
use a4n_video_host_contract::VideoProviderValidationMode;
use a4n_video_host_contract::preparation::{
    BoundaryFrameImageIds, PrepareChapterVideoInput, PreparedChapterVideo,
    ResolveVideoSegmentRecipeInput, ResolvedVideoSegmentRecipe, ValidateChapterVideosInput,
};
use serde_json::{Value, json};

use super::VideoRecordApplication;

#[derive(Default)]
struct VideoPromptValidationCache {
    shared_segment_plans: HashMap<i64, ChapterVideoPromptRecord>,
    shared_segment_indexes: HashMap<i64, SharedSegmentValidationIndex>,
    inserted_timeline_items: HashMap<(i64, i64), HashMap<i64, VideoTimelineItemRecord>>,
}

#[derive(Default)]
struct SharedSegmentValidationIndex {
    segments_by_number: HashMap<i32, VideoSegmentPlanV2>,
    segment_numbers_by_shot: HashMap<String, HashMap<i32, i32>>,
    recipes_by_number: HashMap<i32, VideoSegmentExecutionRecipeV1>,
}

struct VideoPromptExecutionContract {
    source_prompt_type: String,
    execution_identity: Value,
    recipe: VideoSegmentExecutionRecipeV1,
}

struct ChapterProviderReferences {
    boundary_frame_ids: BoundaryFrameImageIds,
    storyboard_image_id: Option<i64>,
    provider_reference_image_ids_json: Option<Value>,
    provider_reference_image_ids: Vec<i64>,
}

impl VideoRecordApplication {
    pub(super) async fn resolve_video_segment_recipe(
        &self,
        user_id: i64,
        input: ResolveVideoSegmentRecipeInput,
    ) -> Result<ResolvedVideoSegmentRecipe, AppError> {
        self.verify_editor(input.project_id, user_id).await?;
        let source = self
            .chapter_source(
                input.project_id,
                input.chapter_id,
                "读取当前片段执行方案",
                false,
            )
            .await?;
        let source_hash = source_text_hash(&source.content);
        let plan = a4n_db::video::read_models::chapter_video_prompt_by_id(
            self.database.executor(),
            input.segment_plan_prompt_id,
        )
        .await?
        .ok_or_else(|| invalid_argument("共享片段规划不存在"))?;
        a4n_db::video::read_models::validate_current_shared_segment_plan(
            self.database.executor(),
            &plan,
            input.project_id,
            input.chapter_id,
            &source_hash,
        )
        .await?;
        let style = plan
            .style
            .as_deref()
            .map(str::trim)
            .filter(|style| !style.is_empty())
            .ok_or_else(|| invalid_argument("当前片段规划缺少 style"))?
            .to_string();
        let segment_number = resolve_video_segment_number(
            plan.metadata_json.as_ref(),
            &input.source_shot_id,
            input.segment_index_in_shot,
        )
        .map_err(AppError::InvalidArgument)?;
        let recipe =
            video_segment_recipes_for_plan_from_metadata(plan.metadata_json.as_ref(), &style)
                .map_err(AppError::InvalidArgument)?
                .into_iter()
                .find(|recipe| recipe.segment_number == segment_number)
                .ok_or_else(|| {
                    invalid_argument(format!("当前片段规划缺少片段 {segment_number} 的执行方案"))
                })?;
        let mut reference_ids = recipe.reference_image_ids.clone();
        reference_ids.extend_from_slice(&recipe.video_library_image_ids);
        reference_ids.sort_unstable();
        reference_ids.dedup();
        if !reference_ids.is_empty() {
            a4n_db::video::read_models::video_reference_images_for_editor(
                self.database.executor(),
                user_id,
                input.project_id,
                Some(input.chapter_id),
                Some(&serde_json::json!(reference_ids)),
            )
            .await?;
        }
        Ok(ResolvedVideoSegmentRecipe { style, recipe })
    }

    pub(super) async fn prepare_chapter_video_from_records(
        &self,
        user_id: i64,
        input: PrepareChapterVideoInput,
    ) -> Result<PreparedChapterVideo, AppError> {
        let PrepareChapterVideoInput {
            project_id,
            chapter_id,
            prompt_id,
            mode,
            preview_reference_images,
        } = input;
        if mode == VideoProviderValidationMode::Generate && preview_reference_images.is_some() {
            return Err(invalid_argument("生成视频只能使用已保存的参考图"));
        }
        self.verify_editor(project_id, user_id).await?;
        let (operation, writable) = match mode {
            VideoProviderValidationMode::Generate => ("生成视频", true),
            VideoProviderValidationMode::Preview => ("预览视频生成请求", false),
        };
        let (prompt, source) = tokio::join!(
            load_prompt(self.database.executor(), prompt_id),
            self.chapter_source(project_id, chapter_id, operation, writable),
        );
        let mut prompt = prompt?;
        if prompt.project_id != project_id || prompt.chapter_id != chapter_id {
            return Err(invalid_argument("视频提示词不属于该章节"));
        }
        let source_hash = source_text_hash(&source?.content);
        if prompt.prompt_type != chapter_video_prompt::PROMPT_TYPE_VIDEO {
            return Err(invalid_argument("请选择 video_prompt 类型的提示词生成视频"));
        }
        let execution = self
            .require_current_segment_recipe_for_video_prompt_cached(
                &prompt,
                &source_hash,
                &mut VideoPromptValidationCache::default(),
            )
            .await?;
        let provider_workflow = prompt_provider_workflow_for_recipe(&prompt, &execution.recipe)
            .map_err(AppError::InvalidArgument)?;
        if mode == VideoProviderValidationMode::Generate {
            if prompt.status == chapter_video_prompt::STATUS_RUNNING {
                return Err(invalid_argument(
                    "当前视频提示词正在生成视频，请先等待完成后再重新生成",
                ));
            }
            if let Some(saved_hash) = metadata_source_content_sha256(prompt.metadata_json.as_ref())
                && saved_hash != source_hash
            {
                return Err(invalid_argument(
                    "当前提示词基于旧正文内容，请重新生成视频提示词",
                ));
            }
        }
        if let Some(images) = preview_reference_images {
            prompt.reference_image_ids_json = images.ids;
        }
        let ids_json = prompt.reference_image_ids_json.as_ref();
        let prompt_reference_image_ids =
            reference_image_ids(ids_json).map_err(AppError::InvalidArgument)?;
        if provider_workflow.uses_text_only() && !prompt_reference_image_ids.is_empty() {
            return Err(invalid_argument(
                "纯文本生成不能绑定参考图片；请清空当前片段参考图后重试",
            ));
        }
        let references = self
            .resolve_chapter_provider_references(
                project_id,
                chapter_id,
                &prompt,
                &prompt_reference_image_ids,
                ids_json,
                provider_workflow,
                &execution.recipe,
            )
            .await?;
        Ok(PreparedChapterVideo {
            prompt,
            source_prompt_type: execution.source_prompt_type,
            video_execution_identity: execution.execution_identity,
            provider_workflow,
            boundary_frame_ids: references.boundary_frame_ids,
            storyboard_image_id: references.storyboard_image_id,
            provider_reference_image_ids: references.provider_reference_image_ids,
            provider_reference_image_ids_json: references.provider_reference_image_ids_json,
            prompt_reference_image_count: prompt_reference_image_ids.len(),
        })
    }

    pub(super) async fn validate_chapter_video_batch(
        &self,
        user_id: i64,
        input: ValidateChapterVideosInput,
    ) -> Result<Vec<i64>, AppError> {
        if input.prompt_ids.is_empty() {
            return Err(invalid_argument("批量生成视频至少需要选择一条视频提示词"));
        }
        self.verify_editor(input.project_id, user_id).await?;
        let (source_result, prompts_result) = tokio::join!(
            self.chapter_source(input.project_id, input.chapter_id, "批量生成视频", true,),
            async {
                let mut unique_prompt_ids = input.prompt_ids.clone();
                unique_prompt_ids.sort_unstable();
                unique_prompt_ids.dedup();
                if unique_prompt_ids.len() != input.prompt_ids.len() {
                    return Err(invalid_argument("批量生成视频 prompt_ids 不能重复"));
                }
                a4n_db::video::read_models::chapter_video_prompts_for_batch_generation(
                    self.database.executor(),
                    &unique_prompt_ids,
                )
                .await
                .map(|rows| (unique_prompt_ids, rows))
                .map_err(AppError::from)
            },
        );
        let source_hash = source_text_hash(&source_result?.content);
        let (unique_prompt_ids, rows) = prompts_result?;
        if rows.len() != unique_prompt_ids.len() {
            return Err(invalid_argument("部分视频提示词不存在，不能批量生成视频"));
        }
        let mut validation_cache = VideoPromptValidationCache::default();
        for row in &rows {
            if row.project_id != input.project_id || row.chapter_id != input.chapter_id {
                return Err(invalid_argument(format!(
                    "视频提示词 #{} 不属于当前项目章节",
                    row.id
                )));
            }
            if row.prompt_type != chapter_video_prompt::PROMPT_TYPE_VIDEO {
                return Err(invalid_argument(format!(
                    "视频提示词 #{} 不是 video_prompt 类型",
                    row.id
                )));
            }
            self.require_current_segment_recipe_for_video_prompt_cached(
                row,
                &source_hash,
                &mut validation_cache,
            )
            .await?;
            ensure_provider_generation_workflow(row).map_err(AppError::InvalidArgument)?;
            if row.status == chapter_video_prompt::STATUS_RUNNING {
                return Err(invalid_argument(format!(
                    "视频提示词 #{} 正在运行，不能批量生成视频",
                    row.id
                )));
            }
        }
        Ok(rows.into_iter().map(|row| row.id).collect())
    }

    async fn require_current_segment_recipe_for_video_prompt_cached(
        &self,
        prompt: &ChapterVideoPromptRecord,
        source_hash: &str,
        cache: &mut VideoPromptValidationCache,
    ) -> Result<VideoPromptExecutionContract, AppError> {
        let metadata = prompt
            .metadata_json
            .as_ref()
            .and_then(Value::as_object)
            .ok_or_else(|| invalid_argument(format!("视频提示词 #{} 缺少 metadata", prompt.id)))?;
        let source_prompt_type =
            required_prompt_source_prompt_type(prompt.id, prompt.metadata_json.as_ref())
                .map_err(AppError::InvalidArgument)?;
        if prompt.timeline_item_id.is_some() {
            if source_prompt_type
                != a4n_video_contract::timeline::INSERTED_SEGMENT_SOURCE_PROMPT_TYPE
            {
                return Err(invalid_argument(format!(
                    "插入片段提示词 #{} source_prompt_type 无效",
                    prompt.id
                )));
            }
            let item_id = prompt
                .timeline_item_id
                .filter(|id| *id > 0)
                .ok_or_else(|| {
                    invalid_argument(format!("插入片段提示词 #{} 缺少有效时间线项 ID", prompt.id))
                })?;
            let timeline_key = (prompt.project_id, prompt.chapter_id);
            match cache.inserted_timeline_items.get(&timeline_key) {
                Some(_) => {}
                None => {
                    let snapshot = self
                        .stored_video_timeline_snapshot(prompt.project_id, prompt.chapter_id)
                        .await?;
                    cache
                        .inserted_timeline_items
                        .insert(timeline_key, timeline_items_by_id(snapshot.items));
                }
            }
            let items_by_id = cache
                .inserted_timeline_items
                .get(&timeline_key)
                .expect("inserted timeline items are loaded");
            let item = items_by_id
                .get(&item_id)
                .ok_or_else(|| invalid_argument(format!("插入片段时间线项 #{item_id} 不存在")))?;
            if item.item_kind != a4n_db::video::TIMELINE_INSERTED_KIND
                || item.status != a4n_db::video::TIMELINE_ACTIVE_STATUS
                || item.insert_plan_prompt_id != Some(prompt.id)
            {
                return Err(invalid_argument(format!(
                    "插入片段提示词 #{} 对应的时间线项不是当前活动项，请刷新时间线后重试",
                    prompt.id
                )));
            }
            let recipe = serde_json::from_value::<VideoSegmentExecutionRecipeV1>(
                metadata.get("segment_recipe").cloned().ok_or_else(|| {
                    invalid_argument(format!("插入片段提示词 #{} 缺少 segment_recipe", prompt.id))
                })?,
            )
            .map_err(|error| {
                invalid_argument(format!(
                    "插入片段提示词 #{} segment_recipe 无效: {error}",
                    prompt.id
                ))
            })?;
            recipe
                .validate_generation_ready()
                .map_err(AppError::InvalidArgument)?;
            let execution_identity = inserted_video_execution_identity(prompt, &recipe)?;
            return Ok(VideoPromptExecutionContract {
                source_prompt_type: source_prompt_type.to_string(),
                execution_identity,
                recipe,
            });
        }
        if source_prompt_type != chapter_video_prompt::PROMPT_TYPE_FRAME_SEGMENT_PLAN {
            return Err(invalid_argument(format!(
                "视频提示词 #{} source_prompt_type={source_prompt_type}，当前要求 {}",
                prompt.id,
                chapter_video_prompt::PROMPT_TYPE_FRAME_SEGMENT_PLAN
            )));
        }
        let execution_identity =
            required_video_execution_identity(prompt.id, prompt.metadata_json.as_ref())
                .map_err(AppError::InvalidArgument)?;
        let plan_id = execution_identity
            .get("segment_plan_prompt_id")
            .and_then(Value::as_i64)
            .ok_or_else(|| {
                invalid_argument(format!("视频提示词 #{} 缺少片段规划 ID", prompt.id))
            })?;
        let source_shot_id = execution_identity
            .get("source_shot_id")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid_argument(format!("视频提示词 #{} 缺少镜头 ID", prompt.id)))?;
        let segment_index_in_shot = execution_identity
            .get("segment_index_in_shot")
            .and_then(Value::as_i64)
            .and_then(|value| i32::try_from(value).ok())
            .ok_or_else(|| invalid_argument(format!("视频提示词 #{} 缺少镜头内序号", prompt.id)))?;
        match cache.shared_segment_plans.get(&plan_id) {
            Some(_) => {}
            None => {
                let db = self.database.executor();
                let plan = load_prompt(db, plan_id).await?;
                a4n_db::video::read_models::validate_current_shared_segment_plan(
                    db,
                    &plan,
                    prompt.project_id,
                    prompt.chapter_id,
                    source_hash,
                )
                .await?;
                let plan =
                    a4n_db::video::read_models::with_video_plan_source_sync(db, plan).await?;
                cache.shared_segment_plans.insert(plan_id, plan);
            }
        }
        let plan = cache
            .shared_segment_plans
            .get(&plan_id)
            .expect("shared segment plan is loaded");
        a4n_video_contract::ensure_video_segment_source_current(
            plan.metadata_json.as_ref(),
            source_shot_id,
        )
        .map_err(AppError::InvalidArgument)?;
        let segment_number = match cache.shared_segment_indexes.get(&plan_id) {
            Some(index) => {
                let segment_number =
                    resolve_cached_segment_number(index, source_shot_id, segment_index_in_shot)
                        .map_err(AppError::InvalidArgument)?;
                plan.style
                    .as_deref()
                    .map(str::trim)
                    .filter(|style| !style.is_empty())
                    .ok_or_else(|| invalid_argument("当前片段规划缺少 style"))?;
                segment_number
            }
            None => {
                let source_shot_id = source_shot_id.trim();
                if source_shot_id.is_empty() || segment_index_in_shot <= 0 {
                    return Err(invalid_argument(
                        "稳定片段目标必须提供镜头 ID 和正整数镜头内序号",
                    ));
                }
                let segments = serde_json::from_value::<Vec<VideoSegmentPlanV2>>(
                    plan.metadata_json
                        .as_ref()
                        .and_then(|metadata| metadata.get("segments"))
                        .cloned()
                        .ok_or_else(|| invalid_argument("片段规划 metadata_json 缺少 segments"))?,
                )
                .map_err(|error| invalid_argument(format!("片段规划 segments 无效：{error}")))?;
                let mut segment_numbers_by_shot = HashMap::with_capacity(segments.len());
                for segment in &segments {
                    segment_numbers_by_shot
                        .entry(segment.source_shot_id.clone())
                        .or_insert_with(HashMap::new)
                        .entry(segment.segment_index_in_shot)
                        .or_insert(segment.segment_number);
                }
                let segment_number = segment_numbers_by_shot
                    .get(source_shot_id)
                    .and_then(|by_index| by_index.get(&segment_index_in_shot))
                    .copied()
                    .ok_or_else(|| {
                        invalid_argument(format!(
                            "当前片段规划不存在镜头 {source_shot_id} 的第 {segment_index_in_shot} 个片段"
                        ))
                    })?;
                let plan_style = plan
                    .style
                    .as_deref()
                    .map(str::trim)
                    .filter(|style| !style.is_empty())
                    .ok_or_else(|| invalid_argument("当前片段规划缺少 style"))?;
                let recipes = video_segment_recipes_from_metadata(plan.metadata_json.as_ref())
                    .map_err(AppError::InvalidArgument)?;
                validate_video_segment_recipes_for_plan(&recipes, &segments, plan_style)
                    .map_err(AppError::InvalidArgument)?;
                let recipe_count = recipes.len();
                let recipes_by_number = recipes.into_iter().fold(
                    HashMap::with_capacity(recipe_count),
                    |mut by_number, recipe| {
                        by_number.entry(recipe.segment_number).or_insert(recipe);
                        by_number
                    },
                );
                cache.shared_segment_indexes.insert(
                    plan_id,
                    SharedSegmentValidationIndex {
                        segments_by_number: segments
                            .into_iter()
                            .map(|segment| (segment.segment_number, segment))
                            .collect(),
                        segment_numbers_by_shot,
                        recipes_by_number,
                    },
                );
                segment_number
            }
        };
        let recipe = cache
            .shared_segment_indexes
            .get(&plan_id)
            .and_then(|index| index.recipes_by_number.get(&segment_number))
            .cloned()
            .ok_or_else(|| {
                invalid_argument(format!("当前规划缺少片段 {segment_number} 的执行方案"))
            })?;
        let segment = cache
            .shared_segment_indexes
            .get(&plan_id)
            .and_then(|index| index.segments_by_number.get(&segment_number))
            .ok_or_else(|| invalid_argument("当前规划缺少执行片段"))?;
        recipe
            .validate_director_generation(segment)
            .map_err(AppError::InvalidArgument)?;
        let plan_identity = plan
            .metadata_json
            .as_ref()
            .and_then(|value| value.get("video_execution_identity"))
            .cloned()
            .ok_or_else(|| invalid_argument("当前片段规划缺少执行身份"))?;
        let expected_identity = a4n_video_contract::video_segment_execution_identity(
            plan_identity,
            plan_id,
            &recipe,
            (source_shot_id, segment_index_in_shot),
        )
        .map_err(AppError::InvalidArgument)?;
        let valid = a4n_video_contract::video_execution_segment_lineage_matches(
            prompt.metadata_json.as_ref(),
            &expected_identity,
        ) && prompt.workflow_mode == recipe.workflow_mode.as_str()
            && prompt.style.as_deref().map(str::trim) == Some(recipe.style.trim())
            && prompt.aspect_ratio.as_deref() == Some(recipe.aspect_ratio.as_str())
            && metadata
                .get("prompt_output_language")
                .and_then(Value::as_str)
                == Some(recipe.prompt_output_language.as_str())
            && reference_image_ids(prompt.reference_image_ids_json.as_ref())
                .map_err(AppError::InvalidArgument)?
                == recipe.provider_reference_image_ids();
        if !valid {
            return Err(invalid_argument(format!(
                "视频提示词 #{} 不属于当前片段执行方案，请在当前片段配置中重新生成",
                prompt.id
            )));
        }
        Ok(VideoPromptExecutionContract {
            source_prompt_type: source_prompt_type.to_string(),
            execution_identity,
            recipe,
        })
    }

    async fn resolve_chapter_provider_references(
        &self,
        project_id: i64,
        chapter_id: i64,
        prompt: &ChapterVideoPromptRecord,
        prompt_reference_image_ids: &[i64],
        prompt_reference_image_ids_json: Option<&Value>,
        provider_workflow: ProviderGenerationWorkflow,
        recipe: &VideoSegmentExecutionRecipeV1,
    ) -> Result<ChapterProviderReferences, AppError> {
        let storyboard_workflow = provider_workflow.uses_storyboard();
        let (boundary_frame_ids, storyboard_image_id) = if provider_workflow.uses_text_only()
            || provider_workflow.uses_keyframes()
        {
            (BoundaryFrameImageIds::default(), None)
        } else if provider_workflow.uses_first_frame_chain() {
            let start = self
                .first_frame_chain_start_image_id_for_prompt(project_id, chapter_id, prompt, recipe)
                .await?;
            if start.is_none() {
                return Err(invalid_argument(
                    first_frame_chain_missing_start_image_message(prompt, recipe.guidance_mode),
                ));
            }
            (
                BoundaryFrameImageIds {
                    first: start,
                    last: None,
                },
                None,
            )
        } else if storyboard_workflow {
            let storyboard_image_id = self
                .storyboard_image_id_for_prompt(project_id, chapter_id, prompt)
                .await?;
            if storyboard_image_id.is_none() {
                return Err(invalid_argument(storyboard_missing_image_message(prompt)));
            }
            (BoundaryFrameImageIds::default(), storyboard_image_id)
        } else {
            let frame_ids = self
                .boundary_frame_image_ids_for_prompt(project_id, chapter_id, prompt)
                .await?;
            if let Some(message) = boundary_frame_missing_image_message(
                prompt,
                frame_ids.first.is_some(),
                frame_ids.last.is_some(),
            ) {
                return Err(invalid_argument(message));
            }
            (frame_ids, None)
        };
        let provider_reference_image_ids = if provider_workflow.uses_text_only() {
            Vec::new()
        } else if provider_workflow.uses_keyframes() {
            prompt_reference_image_ids.to_vec()
        } else if storyboard_workflow {
            reference_ids_with_storyboard_image(storyboard_image_id, prompt_reference_image_ids)
        } else {
            prompt_reference_image_ids.to_vec()
        };
        let provider_reference_ids_are_authoritative = provider_workflow.uses_text_only()
            || provider_workflow.uses_keyframes()
            || storyboard_workflow;
        let provider_reference_image_ids_json = if provider_reference_ids_are_authoritative {
            Some(json!(provider_reference_image_ids.clone()))
        } else {
            prompt_reference_image_ids_json.cloned()
        };
        Ok(ChapterProviderReferences {
            boundary_frame_ids,
            storyboard_image_id,
            provider_reference_image_ids_json,
            provider_reference_image_ids,
        })
    }

    async fn boundary_frame_image_ids_for_prompt(
        &self,
        project_id: i64,
        chapter_id: i64,
        prompt: &ChapterVideoPromptRecord,
    ) -> Result<BoundaryFrameImageIds, AppError> {
        let (first_frame_number, last_frame_number) =
            boundary_frame_numbers_for_prompt(prompt).map_err(AppError::InvalidArgument)?;
        let frame_prompts = a4n_db::video::chapter_video_boundary_frame_prompt_candidates(
            self.database.executor(),
            project_id,
            chapter_id,
            first_frame_number,
            last_frame_number,
        )
        .await?;
        let mut first_prompt_id = None;
        let mut last_prompt_id = None;
        for frame in &frame_prompts {
            if !frame_prompt_matches_video_prompt(prompt, frame) {
                continue;
            }
            if first_prompt_id.is_none() && frame.shot_number() == first_frame_number {
                first_prompt_id = Some(frame.id);
            }
            if last_prompt_id.is_none() && frame.shot_number() == last_frame_number {
                last_prompt_id = Some(frame.id);
            }
            if first_prompt_id.is_some() && last_prompt_id.is_some() {
                break;
            }
        }
        if first_prompt_id.is_none() && last_prompt_id.is_none() {
            return Ok(BoundaryFrameImageIds::default());
        }
        let images = self
            .generated_images_for_video_prompt_references(project_id, chapter_id)
            .await?;
        let (first_image_id, last_image_id) =
            latest_boundary_frame_image_ids(&images, (first_prompt_id, last_prompt_id));
        Ok(BoundaryFrameImageIds {
            first: first_image_id,
            last: last_image_id,
        })
    }

    async fn first_frame_chain_start_image_id_for_prompt(
        &self,
        project_id: i64,
        chapter_id: i64,
        prompt: &ChapterVideoPromptRecord,
        recipe: &VideoSegmentExecutionRecipeV1,
    ) -> Result<Option<i64>, AppError> {
        if recipe.guidance_mode == VideoSegmentGuidanceModeV1::SystemFrames {
            let candidates = a4n_db::video::chapter_video_first_frame_prompt_candidates(
                self.database.executor(),
                project_id,
                chapter_id,
            )
            .await?;
            let Some(first_frame_prompt) = candidates
                .iter()
                .find(|frame| first_frame_prompt_matches_video_prompt(prompt, frame))
            else {
                return Ok(None);
            };
            let images = self
                .generated_images_for_video_prompt_references(project_id, chapter_id)
                .await?;
            return Ok(images
                .iter()
                .find(|image| {
                    let metadata = image.metadata_json.as_ref();
                    image_generation_prompt_id(metadata) == Some(first_frame_prompt.id)
                        && image_generation_source(metadata)
                            == Some(IMAGE_GENERATION_SOURCE_VIDEO_FIRST_FRAME_PROMPT)
                })
                .map(|image| image.id));
        }
        if recipe.guidance_mode == VideoSegmentGuidanceModeV1::Continuity {
            let source_video_id = recipe.continuity_source_video_id.ok_or_else(|| {
                invalid_argument("首帧续接提示词缺少已冻结的 continuity_source_video_id")
            })?;
            a4n_db::video::read_models::completed_chapter_continuity_source(
                self.database.connection(),
                project_id,
                chapter_id,
                source_video_id,
            )
            .await?;
            let images = self
                .generated_images_for_video_prompt_references(project_id, chapter_id)
                .await?;
            return Ok(images
                .iter()
                .find(|image| {
                    a4n_video::tail_frame_metadata_belongs_to_video(
                        &image.image_type,
                        image.metadata_json.as_ref(),
                        source_video_id,
                    )
                })
                .map(|image| image.id));
        }
        Err(invalid_argument(
            "首帧输入必须使用本片段独立首帧或显式选择的续接来源视频",
        ))
    }

    async fn storyboard_image_id_for_prompt(
        &self,
        project_id: i64,
        chapter_id: i64,
        prompt: &ChapterVideoPromptRecord,
    ) -> Result<Option<i64>, AppError> {
        let prompts = a4n_db::video::chapter_video_storyboard_prompt_candidates(
            self.database.executor(),
            project_id,
            chapter_id,
            prompt.shot_number,
        )
        .await?;
        let Some(storyboard_prompt) = prompts
            .iter()
            .find(|candidate| storyboard_prompt_matches_video_prompt(prompt, candidate))
        else {
            return Ok(None);
        };
        let images = self
            .generated_images_for_video_prompt_references(project_id, chapter_id)
            .await?;
        Ok(latest_storyboard_image_id(&images, storyboard_prompt))
    }
}

async fn load_prompt(
    db: &impl a4n_db::DbExecutor,
    prompt_id: i64,
) -> Result<ChapterVideoPromptRecord, AppError> {
    a4n_db::video::read_models::chapter_video_prompt_by_id(db, prompt_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("视频提示词不存在: {prompt_id}")))
}

fn resolve_cached_segment_number(
    index: &SharedSegmentValidationIndex,
    source_shot_id: &str,
    segment_index_in_shot: i32,
) -> Result<i32, String> {
    let source_shot_id = source_shot_id.trim();
    if source_shot_id.is_empty() || segment_index_in_shot <= 0 {
        return Err("稳定片段目标必须提供镜头 ID 和正整数镜头内序号".to_string());
    }
    index
        .segment_numbers_by_shot
        .get(source_shot_id)
        .and_then(|by_index| by_index.get(&segment_index_in_shot))
        .copied()
        .ok_or_else(|| {
            format!("当前片段规划不存在镜头 {source_shot_id} 的第 {segment_index_in_shot} 个片段")
        })
}

fn timeline_items_by_id(
    items: Vec<VideoTimelineItemRecord>,
) -> HashMap<i64, VideoTimelineItemRecord> {
    let item_count = items.len();
    items
        .into_iter()
        .fold(HashMap::with_capacity(item_count), |mut by_id, item| {
            by_id.entry(item.id).or_insert(item);
            by_id
        })
}

fn inserted_video_execution_identity(
    prompt: &ChapterVideoPromptRecord,
    recipe: &VideoSegmentExecutionRecipeV1,
) -> Result<Value, AppError> {
    let metadata = prompt
        .metadata_json
        .as_ref()
        .and_then(Value::as_object)
        .ok_or_else(|| invalid_argument(format!("插入片段提示词 #{} 缺少 metadata", prompt.id)))?;
    let identity = metadata
        .get("video_execution_identity")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            invalid_argument(format!(
                "插入片段提示词 #{} 缺少 video_execution_identity",
                prompt.id
            ))
        })?;
    if identity.get("contract_epoch").and_then(Value::as_u64)
        != Some(VIDEO_EXECUTION_CONTRACT_EPOCH as u64)
    {
        return Err(invalid_argument(format!(
            "插入片段提示词 #{} 的执行合同已失效，请重新生成插入片段",
            prompt.id
        )));
    }
    let source_content_sha256 = metadata
        .get("source")
        .and_then(|source| source.get("content_sha256"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| invalid_argument(format!("插入片段提示词 #{} 缺少正文指纹", prompt.id)))?;
    let prompt_matches_recipe = prompt.workflow_mode == recipe.workflow_mode.as_str()
        && prompt.style.as_deref().map(str::trim) == Some(recipe.style.trim())
        && prompt.duration_secs == recipe.duration_secs
        && prompt.aspect_ratio.as_deref() == Some(recipe.aspect_ratio.as_str())
        && metadata
            .get("prompt_output_language")
            .and_then(Value::as_str)
            == Some(recipe.prompt_output_language.as_str())
        && reference_image_ids(prompt.reference_image_ids_json.as_ref())
            .map_err(AppError::InvalidArgument)?
            == recipe.provider_reference_image_ids();
    if !prompt_matches_recipe
        || identity
            .get("source_content_sha256")
            .and_then(Value::as_str)
            .map(str::trim)
            != Some(source_content_sha256)
        || identity
            .get("segment_sha256")
            .and_then(Value::as_str)
            .map(str::trim)
            .is_none_or(str::is_empty)
    {
        return Err(invalid_argument(format!(
            "插入片段提示词 #{} 不属于当前执行方案，请重新生成插入片段",
            prompt.id
        )));
    }
    Ok(Value::Object(identity.clone()))
}

fn invalid_argument(message: impl Into<String>) -> AppError {
    AppError::InvalidArgument(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> SharedSegmentValidationIndex {
        SharedSegmentValidationIndex {
            segments_by_number: HashMap::new(),
            segment_numbers_by_shot: HashMap::from([(
                "shot-a".to_string(),
                HashMap::from([(1, 7), (2, 8)]),
            )]),
            recipes_by_number: HashMap::new(),
        }
    }

    #[test]
    fn cached_segment_lookup_keeps_contract() {
        let index = index();
        assert_eq!(resolve_cached_segment_number(&index, " shot-a ", 1), Ok(7));
        assert_eq!(
            resolve_cached_segment_number(&index, "missing", 1),
            Err("当前片段规划不存在镜头 missing 的第 1 个片段".to_string())
        );
        assert_eq!(
            resolve_cached_segment_number(&index, "shot-a", 0),
            Err("稳定片段目标必须提供镜头 ID 和正整数镜头内序号".to_string())
        );
    }

    #[test]
    fn cached_timeline_item_lookup_keeps_first_duplicate() {
        let first = VideoTimelineItemRecord {
            id: 7,
            timeline_id: 1,
            position: Some(1),
            item_kind: "inserted".to_string(),
            status: "active".to_string(),
            native_source_shot_id: None,
            native_segment_index_in_shot: None,
            insert_plan_prompt_id: Some(10),
            workflow_run_id: None,
            created_at: chrono::Utc::now().naive_utc(),
            updated_at: chrono::Utc::now().naive_utc(),
        };
        let second = VideoTimelineItemRecord {
            insert_plan_prompt_id: Some(11),
            ..first.clone()
        };
        let items = timeline_items_by_id(vec![first, second]);
        assert_eq!(
            items.get(&7).and_then(|item| item.insert_plan_prompt_id),
            Some(10)
        );
    }
}
