use a4n_api_contract::video::{
    AssemblyPostprocessEditRecordInput, AssemblyPostprocessPlan, AssemblyPostprocessSourcePlan,
    PrepareAssemblyPostprocessEditInput, PreparedAssemblyPostprocessEditRecord,
    VideoAssemblyPostprocessApplicationPort,
};
use a4n_db::video::read_models;
use a4n_db::{ConnectionTrait, TransactionTrait};
use a4n_domain::AssemblyPostprocessOperation;
use a4n_domain::media::{CreateGeneratedVideoRecordDraftInput, GeneratedVideoRecord};
use a4n_domain::video_workflow::assembly_push::parse_assembly_push_metadata;
use a4n_domain::video_workflow::{
    ASSEMBLY_PUSH_STATUS_REJECTED, VIDEO_STATUS_COMPLETED, VIDEO_TYPE_ASSEMBLY_POSTPROCESS_EDIT,
    VIDEO_TYPE_ASSEMBLY_PUSH,
};
use a4n_error::AppError;
use a4n_video::assembly::push::{
    assembly_push_records, assembly_push_workflow_mode, latest_non_rejected_push_index,
};
use chrono::Utc;
use serde_json::json;

use super::{lock_assembly_editor, required_video};
use crate::{VideoRecordApplication, video_summary};

mod rules;

use rules::{parse_postprocess_edit_metadata, postprocess_edit_timing};

#[async_trait::async_trait]
impl VideoAssemblyPostprocessApplicationPort for VideoRecordApplication {
    async fn prepare_assembly_postprocess_edit(
        &self,
        user_id: i64,
        input: PrepareAssemblyPostprocessEditInput,
    ) -> Result<AssemblyPostprocessPlan, AppError> {
        let db = self.database.connection();
        let push = required_video(db, input.push_video_id).await?;
        self.verify_editor(push.project_id, user_id).await?;
        let (chapter_id, base) = postprocess_base(db, &push).await?;
        let source = postprocess_source(
            db,
            push.project_id,
            input.operation,
            input.source_video_id,
            input.has_uploaded_source,
        )
        .await?;
        Ok(AssemblyPostprocessPlan {
            project_id: push.project_id,
            chapter_id,
            base: video_summary(&base),
            source,
        })
    }

    async fn create_assembly_postprocess_edit_record(
        &self,
        user_id: i64,
        input: AssemblyPostprocessEditRecordInput,
    ) -> Result<PreparedAssemblyPostprocessEditRecord, AppError> {
        let tx = self.database.connection().begin().await?;
        lock_assembly_editor(&tx, input.project_id, user_id).await?;
        let push = required_video(&tx, input.push_video_id).await?;
        if push.project_id != input.project_id {
            return Err(AppError::InvalidArgument("推送批次不属于当前项目".into()));
        }
        let (chapter_id, base) = postprocess_base(&tx, &push).await?;
        if base.id != input.expected_base_video_id
            || base.updated_at.and_utc().to_rfc3339() != input.expected_base_updated_at
        {
            return Err(AppError::InvalidArgument(
                "后处理基底视频已变化，请刷新后重试".into(),
            ));
        }
        postprocess_source(
            &tx,
            push.project_id,
            input.operation,
            input.source_video_id,
            input.source_video_id.is_none() && input.source_file_name.is_some(),
        )
        .await?;
        if base.width <= 0 || base.height <= 0 {
            return Err(AppError::InvalidArgument(format!(
                "后处理基底视频尺寸无效：{}x{}",
                base.width, base.height
            )));
        }
        if base.fps <= 0 {
            return Err(AppError::InvalidArgument(format!(
                "后处理基底视频帧率无效：{}",
                base.fps
            )));
        }
        let (start_secs, end_secs, duration_secs) = postprocess_edit_timing(
            base.duration_secs,
            input.operation,
            input.at_secs,
            input.start_secs,
            input.end_secs,
            input.source_duration_secs,
        )
        .map_err(AppError::InvalidArgument)?;
        let video = read_models::create_generated_video_record(
            &tx,
            CreateGeneratedVideoRecordDraftInput {
                project_id: push.project_id,
                chapter_id: Some(chapter_id),
                video_type: VIDEO_TYPE_ASSEMBLY_POSTPROCESS_EDIT.to_string(),
                workflow_mode: push.workflow_mode,
                prompt: format!(
                    "后处理编辑：推送批次 #{} {}",
                    push.id,
                    input.operation.as_str()
                ),
                negative_prompt: None,
                model: "a4n-postprocess-edit".to_string(),
                width: base.width,
                height: base.height,
                duration_secs,
                fps: base.fps,
                source_video_id: Some(base.id),
                source_image_id: None,
                provider_job_id: None,
                metadata_json: Some(json!({
                    "postprocess_edit": {
                        "push_video_id": push.id,
                        "base_video_id": base.id,
                        "operation": input.operation,
                        "at_secs": input.at_secs,
                        "start_secs": start_secs,
                        "end_secs": end_secs,
                        "source_video_id": input.source_video_id,
                        "source_file_name": input.source_file_name,
                        "edited_at": Utc::now().to_rfc3339(),
                    }
                })),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(PreparedAssemblyPostprocessEditRecord {
            video: video_summary(&video),
            start_secs,
            end_secs,
        })
    }
}

async fn postprocess_base(
    db: &impl ConnectionTrait,
    push: &GeneratedVideoRecord,
) -> Result<(i64, GeneratedVideoRecord), AppError> {
    if push.video_type != VIDEO_TYPE_ASSEMBLY_PUSH {
        return Err(AppError::InvalidArgument(format!(
            "视频 #{} 不是后处理推送批次",
            push.id
        )));
    }
    if push.status != VIDEO_STATUS_COMPLETED {
        return Err(AppError::InvalidArgument(format!(
            "推送批次 #{} 尚未完成",
            push.id
        )));
    }
    if parse_assembly_push_metadata(push.id, push.metadata_json.as_ref())
        .map_err(AppError::InvalidArgument)?
        .status
        == ASSEMBLY_PUSH_STATUS_REJECTED
    {
        return Err(AppError::InvalidArgument(
            "已拒绝的推送批次不能继续编辑".into(),
        ));
    }
    let chapter_id = push
        .chapter_id
        .ok_or_else(|| AppError::InvalidArgument(format!("推送批次 #{} 缺少章节绑定", push.id)))?;
    let workflow_mode = assembly_push_workflow_mode(push).map_err(AppError::InvalidArgument)?;
    let rows = read_models::generated_videos_for_chapter(db, push.project_id, chapter_id).await?;
    let pushes = assembly_push_records(&rows, workflow_mode).map_err(AppError::InvalidArgument)?;
    let latest_index =
        latest_non_rejected_push_index(pushes.iter().map(|candidate| candidate.status.as_str()))
            .ok_or_else(|| AppError::InvalidArgument("当前章节没有可编辑的推送批次".into()))?;
    if pushes[latest_index].video.id != push.id {
        return Err(AppError::InvalidArgument(
            "只能编辑当前最新推送批次，不能跨推送操作".into(),
        ));
    }
    let mut latest: Option<GeneratedVideoRecord> = None;
    for row in rows.into_iter().filter(|row| {
        row.video_type == VIDEO_TYPE_ASSEMBLY_POSTPROCESS_EDIT
            && row.status == VIDEO_STATUS_COMPLETED
    }) {
        let metadata = parse_postprocess_edit_metadata(row.id, row.metadata_json.as_ref())
            .map_err(AppError::InvalidArgument)?;
        if metadata.push_video_id != push.id {
            continue;
        }
        if row.source_video_id != Some(metadata.base_video_id) {
            return Err(AppError::InvalidArgument(format!(
                "后处理编辑视频 #{} 的 source_video_id 与 postprocess_edit.base_video_id 不一致",
                row.id
            )));
        }
        if row.workflow_mode != push.workflow_mode {
            return Err(AppError::InvalidArgument(format!(
                "后处理编辑视频 #{} 的 workflow_mode 与推送批次 #{} 不一致",
                row.id, push.id
            )));
        }
        if latest
            .as_ref()
            .is_none_or(|base| (row.created_at, row.id) > (base.created_at, base.id))
        {
            latest = Some(row);
        }
    }
    Ok((chapter_id, latest.unwrap_or_else(|| push.clone())))
}

async fn postprocess_source(
    db: &impl ConnectionTrait,
    project_id: i64,
    operation: AssemblyPostprocessOperation,
    source_video_id: Option<i64>,
    has_uploaded_source: bool,
) -> Result<AssemblyPostprocessSourcePlan, AppError> {
    if operation == AssemblyPostprocessOperation::Delete {
        if source_video_id.is_some() || has_uploaded_source {
            return Err(AppError::InvalidArgument(
                "删除后处理片段不接受来源视频".into(),
            ));
        }
        return Ok(AssemblyPostprocessSourcePlan::None);
    }
    if source_video_id.is_some() && has_uploaded_source {
        return Err(AppError::InvalidArgument(
            "插入或替换后处理片段只能选择一个来源视频".into(),
        ));
    }
    if let Some(video_id) = source_video_id {
        let video = required_video(db, video_id).await?;
        if video.project_id != project_id {
            return Err(AppError::InvalidArgument(format!(
                "替换/插入来源视频 #{} 不属于当前项目",
                video.id
            )));
        }
        if video.status != VIDEO_STATUS_COMPLETED {
            return Err(AppError::InvalidArgument(format!(
                "替换/插入来源视频 #{} 尚未完成",
                video.id
            )));
        }
        if video
            .file_path
            .as_deref()
            .map(str::trim)
            .is_none_or(str::is_empty)
        {
            return Err(AppError::InvalidArgument(format!(
                "替换/插入来源视频 #{} 没有本地文件",
                video.id
            )));
        }
        return Ok(AssemblyPostprocessSourcePlan::Existing(video_summary(
            &video,
        )));
    }
    if has_uploaded_source {
        return Ok(AssemblyPostprocessSourcePlan::Upload);
    }
    Err(AppError::InvalidArgument(
        "插入或替换后处理片段时必须选择上传视频或 API 生成视频".into(),
    ))
}
