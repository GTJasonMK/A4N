use super::*;
use a4n_worker_contract::WorkerEnvelope;

impl WorkerState {
    pub(super) async fn list_by_chapter(
        &self,
        request: WorkerEnvelope<ChapterVideosInput>,
    ) -> Result<Vec<GeneratedVideoSummary>, WorkerFailure> {
        validate_request(&request, VIDEO_RECORD_LIST_OPERATION)?;
        validate_required_project_scope(&request, request.payload.project_id)?;
        let user_id = request.principal.require_user_id()?;
        let input = request.payload;
        WorkerFailure::require_positive_id(input.project_id, "project_id")?;
        WorkerFailure::require_positive_id(input.chapter_id, "chapter_id")?;
        verify_project_permission(
            &self.database,
            input.project_id,
            user_id,
            ProjectAccessRole::Viewer,
        )
        .await?;
        a4n_db::video::ensure_video_chapter_belongs_to_project_record(
            self.database.connection(),
            input.project_id,
            input.chapter_id,
        )
        .await
        .map_err(video_error)?;
        a4n_db::video::read_models::generated_videos_for_chapter(
            self.database.connection(),
            input.project_id,
            input.chapter_id,
        )
        .await
        .map_err(a4n_worker_db_adapter::map_database_error)
        .map(|videos| videos.iter().map(video_summary).collect())
    }
}
