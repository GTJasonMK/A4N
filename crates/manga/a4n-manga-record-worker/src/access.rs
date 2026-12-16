use a4n_db::project::ChapterMangaSourceSummary;
use a4n_domain::collaboration::ProjectAccessRole;
use a4n_worker_contract::WORKER_AUTH_HEADER;
use axum::http::HeaderMap;

use super::{WorkerState, protocol::WorkerFailure};

impl WorkerState {
    pub(super) fn authorized(&self, headers: &HeaderMap) -> bool {
        a4n_worker_runtime::worker_token_authorized(
            headers,
            WORKER_AUTH_HEADER,
            self.auth_token.as_bytes(),
        )
    }

    pub(super) async fn chapter_source(
        &self,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<ChapterMangaSourceSummary, WorkerFailure> {
        chapter_source(self.database.executor(), project_id, chapter_id).await
    }

    pub(super) async fn writable_source(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
        operation: &str,
    ) -> Result<ChapterMangaSourceSummary, WorkerFailure> {
        verify_manga_access(
            self.database.executor(),
            project_id,
            user_id,
            ProjectAccessRole::Editor,
        )
        .await?;
        writable_manga_source(self.database.executor(), project_id, chapter_id, operation).await
    }
}

async fn chapter_source(
    db: &impl a4n_db::DbExecutor,
    project_id: i64,
    chapter_id: i64,
) -> Result<ChapterMangaSourceSummary, WorkerFailure> {
    WorkerFailure::require_positive_id(chapter_id, "chapter_id")?;
    a4n_db::project::chapter_manga_source_by_id(db, chapter_id, project_id, false)
        .await
        .map_err(a4n_worker_db_adapter::map_project_family_db_error)
}

pub(super) async fn writable_manga_source(
    db: &impl a4n_db::DbExecutor,
    project_id: i64,
    chapter_id: i64,
    operation: &str,
) -> Result<ChapterMangaSourceSummary, WorkerFailure> {
    let source = chapter_source(db, project_id, chapter_id).await?;
    a4n_manga_core::validate_manga_source_write(&source.status, source.chapter_number, operation)
        .map_err(WorkerFailure::invalid_request)?;
    Ok(source)
}

pub(super) async fn verify_manga_access(
    db: &impl a4n_db::DbExecutor,
    project_id: i64,
    user_id: i64,
    required: ProjectAccessRole,
) -> Result<(), WorkerFailure> {
    let (project_id, root_project_id) =
        a4n_db::project::project_or_derived_family_access_ids(db, project_id)
            .await
            .map_err(a4n_worker_db_adapter::map_project_family_db_error)?;
    let project_ids = root_project_id
        .into_iter()
        .chain([project_id])
        .collect::<Vec<_>>();
    a4n_db::collaboration::verify_project_permissions(db, &project_ids, user_id, required)
        .await
        .map(|_| ())
        .map_err(a4n_worker_db_adapter::map_collaboration_db_error)
}
