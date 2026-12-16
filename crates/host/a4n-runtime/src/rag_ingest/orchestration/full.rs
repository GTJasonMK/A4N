use super::super::contracts::RagIngestTaskScope;
use super::super::sync::{RagIngestProgress, sync_project_records};
use crate::{actions::access, state::AppState};
use a4n_api_contract::rag::RagIngestResult;

pub async fn rag_ingest_all(
    state: &AppState,
    user_id: i64,
    scope: RagIngestTaskScope,
    task_id: Option<&str>,
    rebuild: bool,
    mut progress: Option<&mut RagIngestProgress<'_>>,
) -> Result<RagIngestResult, String> {
    let RagIngestTaskScope {
        project_id,
        expected,
        index_sync,
        ..
    } = scope;
    let revision = index_sync.revision();
    let rebuild = rebuild || index_sync.requires_rebuild();
    let result = async {
        let trace_id = crate::sidecar_clients::rag_ingest_operation_trace_id(project_id, task_id)?;
        crate::sidecar_clients::scope_rag_operation_trace(trace_id, async move {
            access::verify_project_editor(state, user_id, project_id)
                .await
                .map_err(|error| error.to_string())?;
            if rebuild {
                state
                    .rag_ingest()
                    .clear_project_rag_for_rebuild(revision)
                    .await
                    .map_err(|error| error.to_string())?;
            }
            if let Some(progress) = progress.as_deref_mut() {
                progress.stage("正在检查已同步 RAG 数据")?;
            }
            let stats =
                sync_project_records(state, revision, expected.into_records(), progress).await?;
            Ok(stats.into_result())
        })
        .await
    }
    .await;
    index_sync
        .finish(result.as_ref().err().cloned())
        .await
        .map_err(|error| error.to_string())?;
    result
}
