use super::super::contracts::RagIngestTaskScope;
use super::super::expected_records::expected_rag_records;
use crate::{actions::access, state::AppState};

pub async fn rag_ingest_task_scope(
    state: &AppState,
    user_id: i64,
    project_id: i64,
) -> Result<RagIngestTaskScope, String> {
    access::verify_project_editor(state, user_id, project_id)
        .await
        .map_err(|error| error.to_string())?;
    let index_sync = state
        .rag_ingest()
        .begin_project_index_sync(project_id)
        .await
        .map_err(|error| error.to_string())?;
    let prepared = async {
        let expected = expected_rag_records(state, project_id).await?;
        let total = u32::try_from(expected.total())
            .map_err(|_| format!("RAG 预期记录数超过 u32 上限：{}", expected.total()))?;
        Ok::<_, String>((expected, total))
    }
    .await;
    let (expected, total) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => {
            index_sync
                .finish(Some(error.clone()))
                .await
                .map_err(|error| error.to_string())?;
            return Err(error);
        }
    };
    Ok(RagIngestTaskScope {
        project_id,
        total,
        expected,
        index_sync,
    })
}
