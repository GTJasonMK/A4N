use a4n_api_contract::video::{
    AssemblyPushAction, CreateAssemblyPushRecordInput, GeneratedVideoSummary,
    PreparedAssemblyPushRecord, UpdateAssemblyPushStatusInput, VideoAssemblyPushApplicationPort,
};
use a4n_db::{TransactionTrait, video::read_models};
use a4n_domain::media::{CreateGeneratedVideoRecordDraftInput, UpdateGeneratedVideoRecordInput};
use a4n_domain::video_workflow::{
    ASSEMBLY_PUSH_STATUS_ACCEPTED, ASSEMBLY_PUSH_STATUS_PENDING, ASSEMBLY_PUSH_STATUS_REJECTED,
    VIDEO_STATUS_COMPLETED, VIDEO_TYPE_ASSEMBLY_PUSH,
};
use a4n_error::AppError;
use a4n_video::assembly::push::{
    active_assembly_push_source_ids, assembly_push_metadata_with_status, assembly_push_records,
    assembly_push_workflow_mode, ensure_active_pushes_match_clip_prefix,
    latest_non_rejected_push_index, selected_assembly_push_end_index,
};
use chrono::Utc;
use serde_json::json;

use super::{load_assembly, lock_assembly_editor, required_video};
use crate::{VideoRecordApplication, video_summary};

#[async_trait::async_trait]
impl VideoAssemblyPushApplicationPort for VideoRecordApplication {
    async fn create_assembly_push_record(
        &self,
        user_id: i64,
        input: CreateAssemblyPushRecordInput,
    ) -> Result<PreparedAssemblyPushRecord, AppError> {
        let tx = self.database.connection().begin().await?;
        lock_assembly_editor(&tx, input.project_id, user_id).await?;
        if let Some((package_id, reason)) =
            a4n_db::package::package_admission_block(&tx, "assembly", None, None).await?
        {
            return Err(AppError::InvalidState {
                current: format!("功能包 {package_id} 当前不可用（{reason}）"),
                operation: "推送成片片段".into(),
            });
        }
        let (rows, assembly) = load_assembly(
            &tx,
            input.project_id,
            input.chapter_id,
            &input.workflow_mode,
            "推送成片片段",
            true,
        )
        .await?;
        let workflow_mode = assembly.workflow_mode;
        let pushes =
            assembly_push_records(&rows, &workflow_mode).map_err(AppError::InvalidArgument)?;
        if pushes
            .iter()
            .any(|push| push.video.status != VIDEO_STATUS_COMPLETED)
        {
            return Err(AppError::InvalidState {
                current: "assembly_push_running".into(),
                operation: "成片正在推送，请等待当前批次完成".into(),
            });
        }
        if pushes
            .iter()
            .any(|push| push.status == ASSEMBLY_PUSH_STATUS_PENDING)
        {
            return Err(AppError::InvalidArgument(
                "当前最新推送尚未同意或拒绝，不能继续推送后续片段".into(),
            ));
        }
        if assembly.clips.is_empty() {
            return Err(AppError::InvalidArgument(
                "当前视频生成流程还没有可推送的成片片段".into(),
            ));
        }
        let clip_ids = assembly
            .clips
            .iter()
            .map(|clip| clip.video_id)
            .collect::<Vec<_>>();
        let active_source_ids = active_assembly_push_source_ids(
            pushes
                .iter()
                .map(|push| (push.status.as_str(), push.source_video_ids.as_slice())),
        );
        ensure_active_pushes_match_clip_prefix(&clip_ids, &active_source_ids)
            .map_err(AppError::InvalidArgument)?;
        let start = active_source_ids.len();
        let end = start
            + selected_assembly_push_end_index(&clip_ids[start..], input.end_video_id)
                .map_err(AppError::InvalidArgument)?;
        let clips = assembly.clips[start..=end].to_vec();
        let source_video_ids = &clip_ids[start..=end];
        let source_sort_orders = clips.iter().map(|clip| clip.sort_order).collect::<Vec<_>>();
        let push_index = pushes
            .last()
            .map_or(0, |push| push.push_index)
            .checked_add(1)
            .ok_or_else(|| AppError::InvalidArgument("成片推送批次序号超过 i32 上限".into()))?;
        let (width, height, fps, duration_secs) =
            a4n_video::assembly_media_properties(clips.iter().map(|clip| {
                (
                    clip.video_id,
                    clip.duration_secs,
                    clip.width,
                    clip.height,
                    clip.fps,
                )
            }))
            .map_err(AppError::InvalidArgument)?;
        let video = read_models::create_generated_video_record(
            &tx,
            CreateGeneratedVideoRecordDraftInput {
                project_id: input.project_id,
                chapter_id: Some(input.chapter_id),
                video_type: VIDEO_TYPE_ASSEMBLY_PUSH.to_string(),
                workflow_mode: Some(workflow_mode.clone()),
                prompt: format!("成片后处理推送批次 {push_index}"),
                negative_prompt: None,
                model: "a4n-assembly-push".to_string(),
                width,
                height,
                duration_secs,
                fps,
                source_video_id: source_video_ids.first().copied(),
                source_image_id: None,
                provider_job_id: None,
                metadata_json: Some(json!({
                    "assembly_push": {
                        "status": ASSEMBLY_PUSH_STATUS_PENDING,
                        "push_index": push_index,
                        "workflow_mode": workflow_mode,
                        "source_video_ids": source_video_ids,
                        "source_sort_orders": source_sort_orders,
                        "source_clip_count": clips.len(),
                        "pushed_at": Utc::now().to_rfc3339(),
                    }
                })),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(PreparedAssemblyPushRecord {
            record_id: video.id,
            workflow_mode,
            width,
            height,
            fps,
            clips,
            push_index,
        })
    }

    async fn update_assembly_push_status(
        &self,
        user_id: i64,
        video_id: i64,
        input: UpdateAssemblyPushStatusInput,
    ) -> Result<GeneratedVideoSummary, AppError> {
        let tx = self.database.connection().begin().await?;
        let project_id = required_video(&tx, video_id).await?.project_id;
        lock_assembly_editor(&tx, project_id, user_id).await?;
        let existing = required_video(&tx, video_id).await?;
        if existing.project_id != project_id || existing.video_type != VIDEO_TYPE_ASSEMBLY_PUSH {
            return Err(AppError::InvalidArgument(format!(
                "视频 #{video_id} 不是当前项目的成片后处理推送批次"
            )));
        }
        if existing.status != VIDEO_STATUS_COMPLETED {
            return Err(AppError::InvalidArgument(format!(
                "推送批次 #{video_id} 尚未完成"
            )));
        }
        let chapter_id = existing.chapter_id.ok_or_else(|| {
            AppError::InvalidArgument(format!("推送批次 #{video_id} 缺少章节绑定"))
        })?;
        let workflow_mode =
            assembly_push_workflow_mode(&existing).map_err(AppError::InvalidArgument)?;
        let rows = read_models::generated_videos_for_chapter(&tx, project_id, chapter_id).await?;
        let pushes =
            assembly_push_records(&rows, workflow_mode).map_err(AppError::InvalidArgument)?;
        let latest = latest_non_rejected_push_index(pushes.iter().map(|push| push.status.as_str()))
            .map(|index| &pushes[index])
            .ok_or_else(|| AppError::InvalidArgument("当前章节没有可管理的推送批次".into()))?;
        if latest.video.id != video_id {
            return Err(AppError::InvalidArgument(
                "只能管理当前最新推送批次，不能跨推送操作".into(),
            ));
        }
        let next_status = next_assembly_push_status(input.action, &latest.status)?;
        let updated = read_models::update_generated_video_record(
            &tx,
            video_id,
            UpdateGeneratedVideoRecordInput {
                prompt: None,
                negative_prompt: None,
                clear_negative_prompt: false,
                metadata_json: Some(assembly_push_metadata_with_status(
                    existing.metadata_json,
                    next_status,
                )),
                clear_metadata_json: false,
                is_favorite: None,
                expected_updated_at: Some(existing.updated_at.and_utc().to_rfc3339()),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(video_summary(&updated))
    }
}

fn next_assembly_push_status(
    action: AssemblyPushAction,
    status: &str,
) -> Result<&'static str, AppError> {
    match (action, status) {
        (AssemblyPushAction::Accept, ASSEMBLY_PUSH_STATUS_PENDING) => {
            Ok(ASSEMBLY_PUSH_STATUS_ACCEPTED)
        }
        (AssemblyPushAction::Reject, ASSEMBLY_PUSH_STATUS_PENDING) => {
            Ok(ASSEMBLY_PUSH_STATUS_REJECTED)
        }
        (AssemblyPushAction::Undo, ASSEMBLY_PUSH_STATUS_ACCEPTED) => {
            Ok(ASSEMBLY_PUSH_STATUS_PENDING)
        }
        (AssemblyPushAction::Accept, _) => {
            Err(AppError::InvalidArgument("只有待处理推送可以同意".into()))
        }
        (AssemblyPushAction::Reject, _) => {
            Err(AppError::InvalidArgument("只有待处理推送可以拒绝".into()))
        }
        (AssemblyPushAction::Undo, _) => Err(AppError::InvalidArgument(
            "只有已同意的最新推送可以撤销".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assembly_push_status_transition_has_one_owner() {
        assert_eq!(
            next_assembly_push_status(AssemblyPushAction::Accept, ASSEMBLY_PUSH_STATUS_PENDING)
                .unwrap(),
            ASSEMBLY_PUSH_STATUS_ACCEPTED
        );
        assert_eq!(
            next_assembly_push_status(AssemblyPushAction::Undo, ASSEMBLY_PUSH_STATUS_ACCEPTED)
                .unwrap(),
            ASSEMBLY_PUSH_STATUS_PENDING
        );
        assert!(
            next_assembly_push_status(AssemblyPushAction::Reject, ASSEMBLY_PUSH_STATUS_ACCEPTED)
                .is_err()
        );
    }
}
