use std::borrow::Cow;

use a4n_domain::{
    prompt_language::{PromptOutputLanguage, with_prompt_output_language_metadata},
    source_text_hash,
    video_prompt::{
        ChapterVideoPromptRecord, ChapterVideoPromptRecordFields, ChapterVideoPromptSyncDraft,
        PROMPT_TYPE_FRAME_SEGMENT_PLAN, PreparedVideoPromptGenerationTrace, STATUS_RUNNING,
    },
    workflow::WORKFLOW_STATUS_RUNNING,
};
use a4n_error::AppError;
use a4n_video_contract::{
    VideoExecutionUnitV2,
    chapter_generation::{
        BOUNDARY_FRAME_PROMPT_CONTRACT_VERSION, FIRST_FRAME_CHAIN_CONTRACT_VERSION,
        FRAME_SEGMENT_PLAN_CONTRACT_VERSION, STORYBOARD_PROMPT_CONTRACT_VERSION,
    },
    validate_video_segment_recipes_for_plan, video_segment_frame_execution_identity,
    video_segment_plan_from_metadata, video_segment_recipes_from_metadata,
};
use a4n_video_host_contract::{
    execution_unit::content_video_unit,
    frame_generation::{
        FramePromptHost, FramePromptKind, FramePromptModelRequest, FramePromptProgress,
        GenerateFramePromptInput, VIDEO_FRAME_PROMPT_WORKFLOW_KIND, frame_reference_image_ids,
    },
    model_call::VideoModelCall,
    preparation::{
        PrepareVideoPromptMaterialsInput, PreparedVideoPromptMaterials,
        PublishChapterVideoPromptsInput, VideoPreparationPort, VideoPromptMaterialScope,
    },
    prompt_context::{
        FramePromptMaterials, FramePromptMode, PrepareVideoPromptContextInput,
        PreparedVideoPromptContext, PromptGenerationContextForWorkflow, VideoPromptContext,
        available_video_image_ids, frame_prompt_available_assets_context,
        frame_prompts_for_execution, prompt_matches_generation_context_for_workflow,
        reference_slots_for_frame, video_generation_asset_fingerprint,
    },
    prompt_output::{
        FramePromptOutputKind, VideoFramePrompt, VideoFramePromptDefaults, saved_frame_prompt,
        validate_storyboard_frame,
    },
};
use serde_json::{Value, json};

use crate::VideoRecordApplication;
use crate::model_request::{build_video_context_packs, video_prompt_variables};

mod boundary;

impl VideoRecordApplication {
    pub(super) async fn run_frame_prompt(
        &self,
        user_id: i64,
        input: GenerateFramePromptInput<'_>,
        host: &mut dyn FramePromptHost,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        let kind = input.kind;
        if input.prompt_batch_size <= 0 {
            return Err(AppError::InvalidArgument(
                "帧提示词批次大小必须大于零".into(),
            ));
        }
        let language = PromptOutputLanguage::from_code(&input.prompt_output_language)?;
        let materials = self
            .prepare_chapter_prompt_materials(
                user_id,
                PrepareVideoPromptMaterialsInput {
                    project_id: input.project_id,
                    chapter_id: input.chapter_id,
                    source: input.source.borrow(),
                    reference_image_ids: Cow::Borrowed(&input.reference_image_ids),
                    video_library_image_ids: Cow::Borrowed(&input.video_library_image_ids),
                    scope: VideoPromptMaterialScope::Chapter {
                        include_project_context: true,
                    },
                },
            )
            .await?;
        let (unit, execution_identity) = self.frame_prompt_execution(&input).await?;
        report(host, 20, "已加载当前共享片段规划").await?;
        let generation = FrameGeneration {
            reference_ids: json!(input.reference_image_ids),
            asset_fingerprint: video_generation_asset_fingerprint(
                &input.reference_image_ids,
                &input.video_library_image_ids,
                &materials.available_assets,
            ),
            input,
            unit,
            execution_identity,
            materials,
            language,
        };
        if kind == FramePromptKind::Boundary {
            return self.run_boundary_frames(user_id, generation, host).await;
        }
        self.run_single_frame(user_id, generation, host).await
    }

    async fn frame_prompt_execution(
        &self,
        input: &GenerateFramePromptInput<'_>,
    ) -> Result<(VideoExecutionUnitV2, Value), AppError> {
        let db = self.database.connection();
        let run = a4n_db::workflow::workflow_run_summary_by_id(db, input.workflow_run_id).await?;
        let invalid_run = || AppError::Forbidden("帧提示词请求不属于当前活动工作流".into());
        let fingerprint = run
            .input_fingerprint_json
            .as_ref()
            .ok_or_else(invalid_run)?;
        let options = &fingerprint["options"];
        let source_hash = source_text_hash(&input.source.content);
        let number = input.target_segment_number;
        if run.project_id != Some(input.project_id)
            || run.chapter_id != Some(input.chapter_id)
            || run.workflow_kind != VIDEO_FRAME_PROMPT_WORKFLOW_KIND
            || run.mode.as_deref() != Some(input.kind.workflow_mode())
            || run.status != WORKFLOW_STATUS_RUNNING
            || run.active_task_id.is_none()
            || fingerprint["source"]["content_sha256"].as_str() != Some(source_hash.as_str())
            || input.source_metadata["content_sha256"].as_str() != Some(source_hash.as_str())
            || number <= 0
            || options["target_shot_number"].as_i64() != Some(i64::from(number))
            || options["duration_secs"].as_i64() != Some(i64::from(input.duration_secs))
            || options["regenerate_existing"].as_bool() != Some(input.regenerate_existing)
            || options["prompt_batch_size"].as_i64() != Some(i64::from(input.prompt_batch_size))
        {
            return Err(invalid_run());
        }
        let plan_id = options["segment_plan_prompt_id"]
            .as_i64()
            .filter(|id| *id > 0)
            .ok_or_else(invalid_run)?;
        let duration_secs = options["duration_secs"]
            .as_i64()
            .and_then(|duration| i32::try_from(duration).ok())
            .ok_or_else(invalid_run)?;
        let source = self
            .chapter_source(
                input.project_id,
                input.chapter_id,
                "读取当前共享片段规划",
                false,
            )
            .await?;
        if source_text_hash(&source.content) != source_hash {
            return Err(AppError::InvalidArgument(
                "目标片段规划对应的章节正文已变化，请重新生成片段规划".into(),
            ));
        }
        use a4n_db::video::read_models;
        let plan = read_models::chapter_video_prompt_by_id(db, plan_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("视频提示词 #{plan_id} 不存在")))?;
        read_models::validate_current_shared_segment_plan(
            db,
            &plan,
            input.project_id,
            input.chapter_id,
            &source_hash,
        )
        .await?;
        let plan = read_models::with_video_plan_source_sync(db, plan).await?;
        let metadata = plan
            .metadata_json
            .as_ref()
            .filter(|value| value.is_object())
            .ok_or_else(|| AppError::InvalidArgument("共享片段规划 metadata_json 无效".into()))?;
        if metadata["contract_version"].as_str() != Some(FRAME_SEGMENT_PLAN_CONTRACT_VERSION) {
            return Err(AppError::InvalidArgument(format!(
                "共享片段规划合同已过期，当前需要 {FRAME_SEGMENT_PLAN_CONTRACT_VERSION}"
            )));
        }
        let segments =
            video_segment_plan_from_metadata(metadata).map_err(AppError::InvalidArgument)?;
        let segment = segments
            .iter()
            .find(|segment| segment.segment_number == number)
            .ok_or_else(|| {
                AppError::InvalidArgument(format!("共享片段规划中不存在目标片段 {number}"))
            })?;
        let style = plan
            .style
            .as_deref()
            .map(str::trim)
            .filter(|style| !style.is_empty())
            .ok_or_else(|| AppError::InvalidArgument("当前片段规划缺少 style".into()))?;
        let recipes = video_segment_recipes_from_metadata(Some(metadata))
            .map_err(AppError::InvalidArgument)?;
        validate_video_segment_recipes_for_plan(&recipes, &segments, style)
            .map_err(AppError::InvalidArgument)?;
        let recipe = recipes
            .iter()
            .find(|recipe| recipe.segment_number == number)
            .ok_or_else(|| {
                AppError::InvalidArgument(format!("当前片段规划缺少片段 {number} 的执行方案"))
            })?;
        let recipe_fingerprint = recipe
            .generation_fingerprint()
            .map_err(AppError::InvalidArgument)?;
        if options["segment_recipe_fingerprint"].as_str() != Some(recipe_fingerprint.as_str())
            || recipe.workflow_mode.as_str() != input.kind.workflow_mode()
        {
            return Err(AppError::InvalidArgument(
                "片段执行方案已变化，请刷新后重试".into(),
            ));
        }
        let execution_identity = video_segment_frame_execution_identity(
            metadata["video_execution_identity"].clone(),
            plan_id,
            recipe,
            (&segment.source_shot_id, segment.segment_index_in_shot),
        )
        .map_err(AppError::InvalidArgument)?;
        Ok((
            content_video_unit(segment, duration_secs, number)?,
            execution_identity,
        ))
    }

    async fn run_single_frame(
        &self,
        user_id: i64,
        generation: FrameGeneration<'_>,
        host: &mut dyn FramePromptHost,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        let input = &generation.input;
        let kind = input.kind;
        let unit = &generation.unit;
        let segment = &unit.prompt_segment;
        let db = self.database.connection();
        let (check_message, final_message, mode) = match kind {
            FramePromptKind::FirstFrame => (
                "视频片段已规划，正在检查初始首帧提示词",
                "初始首帧提示词记录已更新",
                FramePromptMode::FirstFrame,
            ),
            FramePromptKind::Storyboard => (
                "视频片段已规划，正在检查分镜提示词",
                "分镜提示词记录已更新",
                FramePromptMode::Storyboard {
                    current_frame: Cow::Owned(storyboard_context(unit)),
                },
            ),
            FramePromptKind::Boundary => {
                unreachable!("boundary pairs have their own publication loop")
            }
        };
        report(host, 60, check_message).await?;
        let frame_number = *kind.frame_numbers(unit.unit_number).start();
        if !input.regenerate_existing {
            let rows = a4n_db::video::read_models::chapter_video_prompt_workflow_records(
                db,
                input.project_id,
                input.chapter_id,
                kind.prompt_type(),
                kind.workflow_mode(),
                false,
            )
            .await?;
            if kind == FramePromptKind::Storyboard {
                let matching = rows.iter().find(|row| {
                    row.status != STATUS_RUNNING
                        && row.shot_number == frame_number
                        && row.duration_secs == unit.duration_secs
                        && prompt_matches_generation_context_for_workflow(
                            row,
                            generation.matching_context(),
                        )
                });
                if let Some(row) = matching {
                    let frame = saved_frame_prompt(row, "storyboard_frame", "分镜提示词")?;
                    let allowed_ids = available_video_image_ids(
                        &generation.materials.available_assets,
                        &input.reference_image_ids,
                    )?;
                    if frame.frame_number == frame_number
                        && validate_storyboard_frame(
                            &frame,
                            &segment.aspect_ratio,
                            &[unit.unit_number],
                            &allowed_ids,
                        )
                        .is_ok()
                    {
                        a4n_db::generation::require_project_lifecycle_active(
                            db,
                            user_id,
                            input.project_id,
                        )
                        .await
                        .map_err(a4n_db::video::VideoDbError::from)?;
                        committed(host, frame_number, "已复用 1 条分镜提示词").await?;
                        report(host, 100, final_message).await?;
                        return Ok(vec![row.clone()]);
                    }
                }
            }
            let rows = frame_prompts_for_execution(
                rows,
                generation.language,
                &generation.execution_identity,
            );
            a4n_db::video::prompts::consistency::ensure_chapter_video_prompt_stages_mutable(
                db,
                &rows,
                "重新生成",
            )
            .await?;
        }
        let action = if input.regenerate_existing {
            "正在重新生成"
        } else {
            "正在生成"
        };
        let message = match kind {
            FramePromptKind::FirstFrame => format!("{action}初始首帧提示词"),
            FramePromptKind::Storyboard => format!(
                "{action}分镜提示词：正在生成目标片段 #{frame_number} 的分镜，本批第 1/{} 条",
                input.prompt_batch_size,
            ),
            FramePromptKind::Boundary => {
                unreachable!("boundary pairs have their own publication loop")
            }
        };
        report(host, 60, &message).await?;
        let context = generation.prepare_context(
            mode,
            &generation.materials.available_assets,
            &generation.reference_ids,
        )?;
        let draft = generation
            .generate(host, context, frame_number, None, &message)
            .await?;
        let rows = self
            .publish_chapter_prompts(
                user_id,
                PublishChapterVideoPromptsInput {
                    project_id: input.project_id,
                    chapter_id: input.chapter_id,
                    drafts: vec![draft],
                    policy: Default::default(),
                },
            )
            .await?;
        match kind {
            FramePromptKind::FirstFrame => {
                committed(host, frame_number, "初始首帧提示词已保存").await?;
            }
            FramePromptKind::Storyboard => {
                committed(
                    host,
                    frame_number,
                    "分镜提示词第 1/1 条已保存，本批已生成 1 条",
                )
                .await?;
                report(host, 90, "分镜提示词已全部生成，共 1/1 条").await?;
            }
            FramePromptKind::Boundary => {
                unreachable!("boundary pairs have their own publication loop")
            }
        }
        report(host, 100, final_message).await?;
        Ok(rows)
    }
}

struct FrameGeneration<'a> {
    input: GenerateFramePromptInput<'a>,
    unit: VideoExecutionUnitV2,
    execution_identity: Value,
    materials: PreparedVideoPromptMaterials,
    language: PromptOutputLanguage,
    asset_fingerprint: Value,
    reference_ids: Value,
}

impl FrameGeneration<'_> {
    fn matching_context(&self) -> PromptGenerationContextForWorkflow<'_> {
        let input = &self.input;
        PromptGenerationContextForWorkflow {
            expected_workflow_mode: input.kind.workflow_mode(),
            prompt_type: input.kind.prompt_type(),
            source_metadata: &input.source_metadata,
            style: &input.style,
            aspect_ratio: &input.aspect_ratio,
            reference_ids: &self.reference_ids,
            generation_asset_fingerprint: Some(&self.asset_fingerprint),
            source_prompt_type: Some(PROMPT_TYPE_FRAME_SEGMENT_PLAN),
            video_execution_identity: &self.execution_identity,
            prompt_output_language: self.language,
        }
    }

    fn prepare_context(
        &self,
        mode: FramePromptMode<'_>,
        assets: &Value,
        reference_ids: &Value,
    ) -> Result<PreparedVideoPromptContext, AppError> {
        let input = &self.input;
        crate::prompt_context::prepare_prompt_context(&PrepareVideoPromptContextInput {
            project_id: input.project_id,
            rendered_rules: input.rendered_rules.clone(),
            context: VideoPromptContext::Frame {
                input: FramePromptMaterials {
                    chapter_summary: input.source.summary.as_deref().map(Cow::Borrowed),
                    chapter_analysis: input.source.analysis.as_deref().map(Cow::Borrowed),
                    segment_plan: Cow::Owned(json!({ "segments": [&self.unit.prompt_segment] })),
                    available_assets: Cow::Owned(frame_prompt_available_assets_context(assets)?),
                    style: Cow::Borrowed(&input.style),
                    prompt_output_language: Cow::Borrowed(&input.prompt_output_language),
                    aspect_ratio: Cow::Borrowed(&input.aspect_ratio),
                    reference_ids: Cow::Borrowed(reference_ids),
                },
                mode,
            },
        })
    }

    async fn generate(
        &self,
        host: &mut dyn FramePromptHost,
        context: PreparedVideoPromptContext,
        frame_number: i32,
        previous_frame_image_id: Option<i64>,
        message: &str,
    ) -> Result<ChapterVideoPromptSyncDraft, AppError> {
        let input = &self.input;
        let duration_secs = self.unit.duration_secs;
        let segment_number = self.unit.unit_number;
        let prompt_name = input.kind.prompt_name();
        let (source_text, selected_spans) = crate::model_request::scoped_source(
            &input.source.content,
            input.chapter_id,
            self.materials.chapter_number,
            &self.unit.prompt_segment.source_span_ids,
        )?;
        let variables = video_prompt_variables(
            &input.variables,
            &input.style,
            self.language,
            duration_secs,
            &input.aspect_ratio,
            &self.reference_ids,
            &self.materials.available_assets,
        );
        let mut fingerprint_extra = json!({
            "project_id": input.project_id,
            "chapter_id": input.chapter_id,
            "source_span_ids": selected_spans.iter().map(|span| &span.id).collect::<Vec<_>>(),
            "frame_prompt_type": input.kind.prompt_type(),
        });
        let (output_kind, call_order, checkpoint_context) = match input.kind {
            FramePromptKind::FirstFrame => {
                fingerprint_extra["expected_frame_count"] = json!(1);
                (FramePromptOutputKind::FirstFrame, 300, "首帧提示词断点")
            }
            FramePromptKind::Storyboard => {
                fingerprint_extra["frame_number"] = json!(frame_number);
                (
                    FramePromptOutputKind::Storyboard {
                        style: input.style.as_ref().into(),
                        required_aspect_ratio: self
                            .unit
                            .prompt_segment
                            .aspect_ratio
                            .as_str()
                            .into(),
                    },
                    300_i32.checked_add(frame_number).ok_or_else(|| {
                        AppError::InvalidArgument("分镜提示词编号超过调用顺序范围".into())
                    })?,
                    "分镜提示词断点",
                )
            }
            FramePromptKind::Boundary => {
                fingerprint_extra["frame_number"] = json!(frame_number);
                (
                    FramePromptOutputKind::Boundary {
                        style: input.style.as_ref().into(),
                        required_aspect_ratios: vec![
                            self.unit.prompt_segment.aspect_ratio.as_str().into(),
                        ],
                        previous_frame_image_id,
                    },
                    300 + frame_number,
                    "边界帧提示词断点",
                )
            }
        };
        let defaults = VideoFramePromptDefaults {
            frame_number,
            duration_secs,
            aspect_ratio: input.aspect_ratio.as_ref().into(),
            segment_numbers: vec![segment_number],
            reference_image_ids: frame_reference_image_ids(
                &input.reference_image_ids,
                previous_frame_image_id,
            ),
        };
        let mut allowed_reference_ids = available_video_image_ids(
            &self.materials.available_assets,
            &input.reference_image_ids,
        )?;
        allowed_reference_ids.extend(previous_frame_image_id);
        let call = VideoModelCall {
            prompt_name: prompt_name.into(),
            variables,
            context_manifest: build_video_context_packs(
                &source_text,
                &[],
                self.materials.project_context.as_ref(),
                String::new(),
            )?,
            user_context: context,
            prompt_dependencies: vec!["chapter_video_segment_plan".into(), prompt_name.into()],
            fingerprint_extra,
            call_key: input.kind.call_key(frame_number),
            call_order,
            temperature: 0.45,
            checkpoint_context: checkpoint_context.into(),
        };
        let mut validated = None;
        let trace = host
            .model(
                FramePromptModelRequest {
                    frame_number,
                    segment_number,
                    duration_secs,
                    previous_frame_image_id,
                    call,
                    message: Cow::Borrowed(message),
                },
                &mut |raw: &str| {
                    let frame = crate::prompt_output::validate_generated_frame(
                        output_kind.clone(),
                        raw,
                        defaults.clone(),
                        &allowed_reference_ids,
                        self.language,
                    )?;
                    let checkpoint = if input.kind == FramePromptKind::FirstFrame {
                        serde_json::to_value([&frame])
                    } else {
                        serde_json::to_value(&frame)
                    }
                    .map_err(|error| {
                        AppError::InvalidArgument(format!(
                            "{checkpoint_context} 序列化失败: {error}"
                        ))
                    })?;
                    validated = Some(frame);
                    Ok(checkpoint)
                },
            )
            .await?;
        let frame =
            validated.ok_or_else(|| AppError::ConfigError("Host 未校验帧提示词输出".into()))?;
        if trace.workflow_run_id != Some(self.input.workflow_run_id)
            || trace.prompt_name != self.input.kind.prompt_name()
            || frame.frame_number != frame_number
            || frame.segment_numbers != [self.unit.unit_number]
        {
            return Err(AppError::InvalidArgument(
                "帧提示词生成记录不属于当前工作流".into(),
            ));
        }
        self.draft(frame, trace)
    }

    fn draft(
        &self,
        frame: VideoFramePrompt,
        trace: PreparedVideoPromptGenerationTrace,
    ) -> Result<ChapterVideoPromptSyncDraft, AppError> {
        let input = &self.input;
        let (version, frame_key) = match input.kind {
            FramePromptKind::FirstFrame => (FIRST_FRAME_CHAIN_CONTRACT_VERSION, "first_frame"),
            FramePromptKind::Storyboard => (STORYBOARD_PROMPT_CONTRACT_VERSION, "storyboard_frame"),
            FramePromptKind::Boundary => (BOUNDARY_FRAME_PROMPT_CONTRACT_VERSION, "boundary_frame"),
        };
        let mut metadata = with_prompt_output_language_metadata(
            json!({
                "contract_version": version,
                (frame_key): &frame,
                "reference_slots": reference_slots_for_frame(frame.reference_image_ids.len(), None),
                "blocking_state": frame.blocking_state,
                "lighting_state": frame.lighting_state,
                "available_assets": self.materials.available_assets,
                "generation_asset_fingerprint": self.asset_fingerprint,
                "video_execution_identity": self.execution_identity,
                "source_prompt_type": PROMPT_TYPE_FRAME_SEGMENT_PLAN,
                "source": input.source_metadata,
            }),
            self.language,
        );
        match input.kind {
            FramePromptKind::Storyboard => {
                metadata["video_unit"] = serde_json::to_value(&self.unit)?
            }
            FramePromptKind::Boundary => {
                metadata["video_frame_boundary"] = json!({
                    "source_segment_numbers": frame.segment_numbers,
                    "shared_between_units": frame.segment_numbers.len() > 1,
                })
            }
            FramePromptKind::FirstFrame => {}
        }
        Ok(ChapterVideoPromptSyncDraft {
            fields: ChapterVideoPromptRecordFields {
                project_id: input.project_id,
                chapter_id: input.chapter_id,
                style: Some(input.style.to_string()),
                prompt_type: input.kind.prompt_type().into(),
                workflow_mode: input.kind.workflow_mode().into(),
                shot_number: frame.frame_number,
                title: Some(frame.title),
                scene_summary: Some(frame.scene_summary),
                visual_prompt: frame.frame_prompt,
                motion_prompt: None,
                negative_prompt: Some(frame.negative_prompt),
                duration_secs: frame.duration_secs,
                aspect_ratio: Some(frame.aspect_ratio),
                reference_image_ids_json: Some(json!(frame.reference_image_ids)),
                metadata_json: Some(metadata),
            },
            generation_trace: Some(trace),
        })
    }
}

async fn report(
    host: &mut dyn FramePromptHost,
    current: u32,
    message: &str,
) -> Result<(), AppError> {
    host.progress(FramePromptProgress::Progress {
        current,
        message: message.into(),
    })
    .await
}

async fn committed(
    host: &mut dyn FramePromptHost,
    frame_number: i32,
    message: &str,
) -> Result<(), AppError> {
    host.progress(FramePromptProgress::Committed {
        frame_number,
        message: message.into(),
    })
    .await
}

fn storyboard_context(unit: &VideoExecutionUnitV2) -> Value {
    json!({
        "frame_number": unit.unit_number,
        "total_frame_count": 1,
        "role": "content_storyboard",
        "video_unit": unit,
        "expected_segment_numbers": [unit.unit_number],
        "required_duration_secs": unit.duration_secs,
        "required_aspect_ratio": &unit.prompt_segment.aspect_ratio,
        "previous_segment": Value::Null,
        "current_segment": &unit.prompt_segment,
        "next_segment": Value::Null,
        "reference_slot_instruction": "后端提供的 constraints.reference_slots 顺序就是本帧成图输入顺序；frame_prompt 只能按槽位顺序写参考图 1、参考图 2，不要输出 reference_image_ids，不得写 image_id、图片 ID、available_assets、候选素材标签或原始图片数字 ID。",
        "continuity_instruction": "这是当前内容片段的视频单元多格分镜板，用于表达本段核心构图、动作姿态、空间关系和光影，不是首帧或尾帧。",
    })
}
