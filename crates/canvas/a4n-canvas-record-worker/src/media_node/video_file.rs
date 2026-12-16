use std::path::Path;

use a4n_canvas_contract::media_node::{
    PublishCanvasVideoFileInput, canvas_video_publication_cleanup_key, canvas_video_staging_prefix,
};
use a4n_db::{
    TransactionTrait,
    cleanup_outbox::{
        FileArtifactCleanupPayload, lock_file_artifact_cleanup_reservation_for_paths,
    },
    video::read_models::{
        generated_video_by_id, mark_generated_video_completed_and_link_prompt_record,
    },
};
use a4n_domain::{
    collaboration::ProjectAccessRole,
    media::{GeneratedVideoRecord, VideoFileProperties, canonical_video_extension},
    video_workflow::{VIDEO_STATUS_COMPLETED, VIDEO_TYPE_CANVAS, WORKFLOW_MODE_CANVAS_VIDEO},
};
use a4n_storage::{
    ProjectPaths, data_file_record_facts, promote_data_file, staged_media_destination,
};
use a4n_worker_db_adapter::{map_database_error, map_video_db_error};
use serde_json::json;

use crate::{
    CanvasRecordWorker, WorkerFailure, artifact_checkpoint::require_canvas_artifact_write,
};

use super::{publication::media_belongs_to_node, video_generation::active_canvas_video_node};

impl CanvasRecordWorker {
    pub async fn publish_video_file(
        &self,
        user_id: i64,
        input: PublishCanvasVideoFileInput,
    ) -> Result<GeneratedVideoRecord, WorkerFailure> {
        let target = input.target;
        self.state
            .verify_project_permission(target.project_id, user_id, ProjectAccessRole::Editor)
            .await?;
        if input.video_id <= 0 {
            return Err(WorkerFailure::invalid_request("画布视频 ID 必须是正整数"));
        }
        let extension = Path::new(&input.staging_path)
            .extension()
            .and_then(|value| value.to_str())
            .and_then(canonical_video_extension)
            .ok_or_else(|| WorkerFailure::invalid_request("画布暂存视频格式无效"))?;
        let data_dir = &self.state.data_dir;
        let relative_path = staged_media_destination(
            data_dir,
            &ProjectPaths::new(data_dir, target.project_id).videos_dir(),
            &input.staging_path,
            &canvas_video_staging_prefix(input.video_id),
            extension,
        )
        .map_err(WorkerFailure::invalid_request)?;
        let db = self.state.database.connection();
        let tx = db.begin().await.map_err(map_database_error)?;
        lock_file_artifact_cleanup_reservation_for_paths(
            &tx,
            &canvas_video_publication_cleanup_key(&relative_path),
            FileArtifactCleanupPayload::new(
                target.project_id,
                vec![input.staging_path.clone(), relative_path.clone()],
            ),
        )
        .await
        .map_err(map_database_error)?;
        require_canvas_artifact_write(&tx, user_id, target.project_id).await?;
        active_canvas_video_node(&tx, target, input.workflow_run_id, input.graph_version).await?;
        let video = generated_video_by_id(&tx, input.video_id)
            .await
            .map_err(map_database_error)?
            .filter(|video| {
                video.project_id == target.project_id
                    && video.chapter_id.is_none()
                    && video.video_type == VIDEO_TYPE_CANVAS
                    && video.workflow_mode.as_deref() == Some(WORKFLOW_MODE_CANVAS_VIDEO)
                    && media_belongs_to_node(
                        video.metadata_json.as_ref(),
                        target,
                        input.workflow_run_id,
                    )
            })
            .ok_or_else(|| WorkerFailure::conflict("视频记录与当前画布节点运行不一致"))?;
        if video.status == VIDEO_STATUS_COMPLETED {
            return Ok(video);
        }
        let (_, file_size) = data_file_record_facts(
            data_dir,
            &data_dir.join(&input.staging_path),
            "画布暂存视频",
            "画布暂存视频",
        )
        .map_err(WorkerFailure::invalid_request)?;
        if file_size != input.expected_file_size {
            return Err(WorkerFailure::invalid_request(
                "画布暂存视频在探测后发生变化",
            ));
        }
        let properties = VideoFileProperties {
            width: input.probe.width,
            height: input.probe.height,
            duration_secs: input.probe.duration_secs,
            fps: input.probe.fps,
            file_size,
        };
        let completed = mark_generated_video_completed_and_link_prompt_record(
            &tx,
            video.id,
            &relative_path,
            None,
            &properties,
            Some(json!({"provider": input.provider_metadata, "canvas_video": true})),
            None,
        )
        .await
        .map_err(map_video_db_error)?;
        promote_data_file(data_dir, &input.staging_path, &relative_path, "画布视频")
            .map_err(WorkerFailure::invalid_request)?;
        tx.commit().await.map_err(map_database_error)?;
        Ok(completed)
    }
}
