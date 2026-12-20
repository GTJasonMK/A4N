use std::collections::HashSet;

use a4n_domain::video_prompt::{
    ChapterVideoPromptRecord, ChapterVideoPromptRecordFields, ChapterVideoPromptSyncDraft,
    PROMPT_TYPE_FRAME_SEGMENT_PLAN, STATUS_RUNNING, WORKFLOW_MODE_SHARED_SEGMENT_PLAN,
};
use a4n_error::AppError;
use a4n_video_contract::{
    VideoShootingScriptIdentityV1, chapter_generation::FRAME_SEGMENT_PLAN_CONTRACT_VERSION,
    validate_video_segment_plan_identity, video_segment_plan_from_metadata,
    video_segment_plan_visual_prompt,
};
use a4n_video_host_contract::segment_plan::{
    GenerateVideoSegmentPlanInput, video_segment_plan_execution_identity,
};
use serde_json::{Value, json};

use crate::VideoRecordApplication;

use super::{
    VideoSegmentPlanValidation,
    publication::{
        PublishedVideoSegmentPlan, published_segment_plan_from_records, segment_plan_records,
    },
    validate_video_segment_plan,
};

const CONTEXT: &str = "视频分段规划";

pub(super) enum SegmentPlanStart {
    Reused(Vec<ChapterVideoPromptRecord>),
    Generate(Option<PublishedVideoSegmentPlan>),
}

impl VideoRecordApplication {
    pub(super) async fn start_segment_plan(
        &self,
        user_id: i64,
        input: &GenerateVideoSegmentPlanInput<'_>,
        source_span_ids: &[String],
    ) -> Result<SegmentPlanStart, AppError> {
        let txn = self
            .begin_segment_plan_publication(
                user_id,
                input.project_id,
                input.chapter_id,
                input.workflow_run_id,
            )
            .await?;
        let rows = segment_plan_records(&txn, input.project_id, input.chapter_id).await?;
        if !input.regenerate_existing && input.target_narrative_unit_index.is_none() {
            let mut first_mismatch_error = None;
            let mut reusable = false;
            for row in rows.iter().filter(|row| row.status != STATUS_RUNNING) {
                match reusable_segment_plan_from_row(row, input, source_span_ids) {
                    Ok(Some(draft)) => {
                        let rows =
                            a4n_db::video::read_models::sync_chapter_video_prompts_in_transaction(
                                &txn,
                                input.project_id,
                                input.chapter_id,
                                vec![draft],
                                Default::default(),
                            )
                            .await?;
                        txn.commit().await?;
                        return Ok(SegmentPlanStart::Reused(rows));
                    }
                    Ok(None) => {
                        reusable = true;
                        break;
                    }
                    Err(err @ (AppError::InvalidArgument(_) | AppError::Serialization(_))) => {
                        if first_mismatch_error.is_none() {
                            first_mismatch_error = Some(err);
                        }
                    }
                    Err(err) => return Err(err),
                }
            }
            if !reusable {
                if let Some(err) = first_mismatch_error {
                    return Err(AppError::InvalidArgument(format!(
                        "已有{CONTEXT}无法用于续跑：{err}；请删除该片段规划及其后续记录后重新生成"
                    )));
                }
                if let Some(row) = rows.iter().find(|row| row.status == STATUS_RUNNING) {
                    return Err(AppError::InvalidArgument(format!(
                        "当前章节已有{CONTEXT} #{} 正在运行，不能续跑或重新规划",
                        row.shot_number
                    )));
                }
            }
        }
        let previous = published_segment_plan_from_records(&rows)?;
        txn.commit().await?;
        Ok(SegmentPlanStart::Generate(previous))
    }
}

pub fn reusable_segment_plan_from_row(
    row: &ChapterVideoPromptRecord,
    input: &GenerateVideoSegmentPlanInput<'_>,
    source_span_ids: &[String],
) -> Result<Option<ChapterVideoPromptSyncDraft>, AppError> {
    let number = row.shot_number;
    let saved_style = row.style.as_deref().ok_or_else(|| {
        AppError::InvalidArgument(format!(
            "已保存{CONTEXT} #{number} 缺少 style，不能用于续跑；请删除旧规划并重新生成"
        ))
    })?;
    if saved_style != input.style {
        return Err(AppError::InvalidArgument(format!(
            "已保存{CONTEXT} #{number} style 与当前请求不一致，不能用于续跑；请删除旧规划并重新生成"
        )));
    }
    let saved_aspect_ratio = row.aspect_ratio.as_deref().ok_or_else(|| {
        AppError::InvalidArgument(format!(
            "已保存{CONTEXT} #{number} 缺少 aspect_ratio，不能用于续跑；请删除旧规划并重新生成"
        ))
    })?;
    if saved_aspect_ratio != input.aspect_ratio {
        return Err(AppError::InvalidArgument(format!(
            "已保存{CONTEXT} #{number} aspect_ratio 与当前请求不一致，不能用于续跑；请删除旧规划并重新生成"
        )));
    }
    if row.duration_secs != input.duration_secs {
        return Err(AppError::InvalidArgument(format!(
            "已保存{CONTEXT} #{number} duration_secs={} 与当前请求 {} 不一致，不能用于续跑",
            row.duration_secs, input.duration_secs
        )));
    }
    let mut metadata_json = row.metadata_json.clone().ok_or_else(|| {
        AppError::InvalidArgument(format!(
            "已保存{CONTEXT} #{number} 缺少 metadata_json，不能用于续跑；请删除旧规划并重新生成"
        ))
    })?;
    let metadata = metadata_json.as_object().ok_or_else(|| {
        AppError::InvalidArgument(format!("已保存{CONTEXT} #{number} 元数据格式无效"))
    })?;
    if metadata.get("contract_version").and_then(Value::as_str)
        != Some(FRAME_SEGMENT_PLAN_CONTRACT_VERSION)
    {
        return Err(AppError::InvalidArgument(format!(
            "已保存{CONTEXT} #{number} contract_version 不是当前合同 {FRAME_SEGMENT_PLAN_CONTRACT_VERSION}"
        )));
    }
    let plan_complete = metadata
        .get("plan_complete")
        .and_then(Value::as_bool)
        .ok_or_else(|| {
            AppError::InvalidArgument(format!(
                "已保存{CONTEXT} #{number} 缺少有效的 plan_complete"
            ))
        })?;
    let saved_source_hash = metadata
        .get("source")
        .and_then(source_hash)
        .ok_or_else(|| {
            AppError::InvalidArgument(format!(
                "已保存{CONTEXT} #{number} metadata_json 缺少 source.content_sha256，不能用于续跑；请删除旧规划并重新生成"
            ))
        })?;
    let request_source_hash = source_hash(&input.source_metadata).ok_or_else(|| {
        AppError::InvalidArgument(format!(
            "当前视频源 metadata 缺少 content_sha256，不能复用{CONTEXT}"
        ))
    })?;
    if saved_source_hash != request_source_hash {
        return Err(AppError::InvalidArgument(format!(
            "已保存{CONTEXT} #{number} 来源内容与当前请求不一致，不能用于续跑；请删除旧规划并重新生成"
        )));
    }
    let segments = validate_video_segment_plan(VideoSegmentPlanValidation::Stored {
        segments: video_segment_plan_from_metadata(&metadata_json)
            .map_err(AppError::InvalidArgument)?,
        source_span_ids: source_span_ids.to_vec(),
        expected_aspect_ratio: input.aspect_ratio.as_ref().into(),
    })?;
    let expected_identity = video_segment_plan_execution_identity(
        &input.shooting_script_identity,
        &segments,
        &input.style,
        input.duration_secs,
        &input.aspect_ratio,
    )
    .map_err(AppError::InvalidArgument)?;
    let saved_identity = metadata.get("video_execution_identity").ok_or_else(|| {
        AppError::InvalidArgument(format!(
            "已保存{CONTEXT} #{number} 缺少 video_execution_identity，不能用于续跑"
        ))
    })?;
    validate_video_segment_plan_identity(saved_identity, &segments)
        .map_err(AppError::InvalidArgument)?;
    if [
        "contract_epoch",
        "source_content_sha256",
        "style_sha256",
        "duration_secs",
        "aspect_ratio",
    ]
    .iter()
    .any(|field| saved_identity.get(*field) != expected_identity.get(*field))
    {
        return Err(AppError::InvalidArgument(format!(
            "已保存{CONTEXT} #{number} 的拍摄剧本、投影、片段或视频单元身份已变化，不能用于续跑"
        )));
    }
    let saved_source: VideoShootingScriptIdentityV1 =
        serde_json::from_value(saved_identity["shooting_script_identity"].clone())?;
    let source = &input.shooting_script_identity;
    let covered_shots = segments
        .iter()
        .map(|segment| segment.source_shot_id.as_str())
        .collect::<HashSet<_>>();
    let plan_complete = plan_complete
        && input.source_complete
        && covered_shots.iter().all(|id| {
            saved_source.matches_shot(
                &source.source_content_sha256,
                id,
                source.shot_fingerprints.get(*id),
            )
        })
        && input
            .shooting_script
            .scenes
            .iter()
            .flat_map(|scene| &scene.shots)
            .all(|shot| covered_shots.contains(shot.shot_id.as_str()));
    if !plan_complete {
        return Ok(None);
    }
    metadata_json["video_execution_identity"] = expected_identity;
    metadata_json["segments"] = json!(segments);
    metadata_json["source"] = input.source_metadata.as_ref().clone();
    Ok(Some(ChapterVideoPromptSyncDraft {
        fields: ChapterVideoPromptRecordFields {
            project_id: row.project_id,
            chapter_id: row.chapter_id,
            workflow_mode: WORKFLOW_MODE_SHARED_SEGMENT_PLAN.into(),
            style: Some(input.style.to_string()),
            prompt_type: PROMPT_TYPE_FRAME_SEGMENT_PLAN.into(),
            shot_number: number,
            title: Some("视频片段规划".into()),
            scene_summary: row.scene_summary.clone(),
            visual_prompt: video_segment_plan_visual_prompt(Some(&metadata_json))
                .map_err(AppError::InvalidArgument)?,
            motion_prompt: row.motion_prompt.clone(),
            negative_prompt: row.negative_prompt.clone(),
            duration_secs: row.duration_secs,
            aspect_ratio: Some(input.aspect_ratio.to_string()),
            reference_image_ids_json: Some(json!([])),
            metadata_json: Some(metadata_json),
        },
        generation_trace: None,
    }))
}

fn source_hash(metadata: &Value) -> Option<&str> {
    metadata
        .get("content_sha256")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}
