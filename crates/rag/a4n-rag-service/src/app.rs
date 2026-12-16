use crate::handlers::{
    events::ingest_events,
    healthz,
    management::{
        completeness_report_by_ids, delete_records, drop_collection, metadata_by_filter,
        metadata_by_ids,
    },
    search::{query, search, search_text},
};
use a4n_domain::ProviderError as AppError;
use a4n_rag_core::vector_store::VectorStore;
use a4n_service_protocol::{
    RAG_COMPLETENESS_REPORT_BY_IDS_PATH, RAG_DELETE_PATH, RAG_DROP_COLLECTION_PATH,
    RAG_INGEST_EVENTS_PATH, RAG_METADATA_BY_FILTER_PATH, RAG_METADATA_BY_IDS_PATH, RAG_QUERY_PATH,
    RAG_SEARCH_PATH, RAG_SEARCH_TEXT_PATH,
};
use axum::{
    Router,
    extract::DefaultBodyLimit,
    routing::{get, post},
};
use std::{
    future::Future,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::{Mutex, MutexGuard};

const RAG_MUTATION_MARKER_FILE: &str = ".a4n-rag-mutation-in-progress";

#[derive(Clone)]
pub(crate) struct RagServiceState {
    pub(crate) store: Arc<dyn VectorStore>,
    mutation_lock: Arc<Mutex<()>>,
    data_dir: PathBuf,
}

impl RagServiceState {
    pub(crate) async fn lock_mutation(&self) -> MutexGuard<'_, ()> {
        self.mutation_lock.lock().await
    }

    pub(crate) async fn persist_mutation<T>(
        &self,
        _lock: MutexGuard<'_, ()>,
        mutation: impl Future<Output = Result<T, AppError>>,
    ) -> Result<T, AppError> {
        let marker = RagMutationMarker::begin(&self.data_dir)?;
        let output = mutation.await;
        if output.is_ok() {
            marker.complete()?;
        }
        output
    }
}

struct RagMutationMarker {
    path: PathBuf,
}

impl RagMutationMarker {
    fn require_clean(data_dir: &Path) -> anyhow::Result<()> {
        let path = data_dir.join(RAG_MUTATION_MARKER_FILE);
        if path.exists() {
            anyhow::bail!(
                "RAG 索引存在未完成写入标记 {}；请确认 Qdrant 数据一致后删除该标记，并从 canonical source records 显式重建",
                path.display()
            );
        }
        Ok(())
    }

    fn begin(data_dir: &Path) -> Result<Self, AppError> {
        let path = data_dir.join(RAG_MUTATION_MARKER_FILE);
        let file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)?;
        file.sync_all()?;
        Ok(Self { path })
    }

    fn complete(self) -> Result<(), AppError> {
        std::fs::remove_file(self.path)?;
        Ok(())
    }
}

pub(crate) async fn run() -> anyhow::Result<()> {
    a4n_sidecar_bootstrap::init_tracing(
        "A4N_RAG_SERVICE_LOG",
        "a4n_rag_service=info,tower_http=warn",
    )?;

    let data_dir = data_dir()?;
    std::fs::create_dir_all(&data_dir)?;
    a4n_sidecar_bootstrap::ensure_data_directory_manifest(
        &data_dir,
        "rag-index",
        "rebuildable_derived_data",
        2,
        false,
        "rebuild_from_source_records",
        serde_json::json!({"engines": ["qdrant"]}),
    )?;
    RagMutationMarker::require_clean(&data_dir)?;
    let (store, backend) = crate::qdrant::connect(&data_dir).await?;
    let state = RagServiceState {
        store,
        mutation_lock: Arc::new(Mutex::new(())),
        data_dir: data_dir.clone(),
    };
    let addr = a4n_sidecar_bootstrap::socket_addr(
        a4n_rag_sidecar_contract::RAG_SERVICE_ADDR_ENV,
        a4n_rag_sidecar_contract::RAG_SERVICE_DEFAULT_ADDR,
    )?;

    tracing::info!(%addr, data_dir = ?data_dir, "starting rag sidecar (qdrant backend)");
    let serve = a4n_sidecar_bootstrap::serve_sidecar(
        router(state),
        addr,
        a4n_service_protocol::RAG_SERVICE_NAME,
    );
    match backend {
        Some(backend) => backend.serve(serve).await,
        None => serve.await,
    }
}

fn data_dir() -> Result<PathBuf, AppError> {
    let value = std::env::var_os("A4N_RAG_SERVICE_DATA_DIR")
        .ok_or_else(|| AppError::Configuration("A4N_RAG_SERVICE_DATA_DIR 未设置".to_string()))?;
    if value.to_string_lossy().trim().is_empty() {
        return Err(AppError::Configuration(
            "A4N_RAG_SERVICE_DATA_DIR 不能为空".to_string(),
        ));
    }
    Ok(PathBuf::from(value))
}

fn router(state: RagServiceState) -> Router {
    let policy =
        a4n_service_protocol::sidecar_resource_policy(a4n_service_protocol::RAG_SERVICE_NAME)
            .expect("rag sidecar must have a resource policy");
    Router::new()
        .route(a4n_service_protocol::SIDECAR_HEALTH_PATH, get(healthz))
        .route(RAG_QUERY_PATH, post(query))
        .route(RAG_SEARCH_TEXT_PATH, post(search_text))
        .route(RAG_INGEST_EVENTS_PATH, post(ingest_events))
        .route(RAG_SEARCH_PATH, post(search))
        .route(RAG_DELETE_PATH, post(delete_records))
        .route(RAG_DROP_COLLECTION_PATH, post(drop_collection))
        .route(RAG_METADATA_BY_IDS_PATH, post(metadata_by_ids))
        .route(RAG_METADATA_BY_FILTER_PATH, post(metadata_by_filter))
        .route(
            RAG_COMPLETENESS_REPORT_BY_IDS_PATH,
            post(completeness_report_by_ids),
        )
        .layer(DefaultBodyLimit::max(
            policy.body_limit(a4n_service_protocol::BodyLimitKind::Json),
        ))
        .layer(a4n_sidecar_bootstrap::concurrency_limit(
            policy.max_concurrent_requests,
        ))
        .with_state(state)
}

#[cfg(test)]
mod mutation_marker_tests {
    use super::{RagMutationMarker, RagServiceState};
    use a4n_domain::ProviderError as AppError;
    use a4n_rag_core::memory_store::MemoryVectorStore;
    use a4n_rag_sidecar_contract::{EmbeddingRecordPayload, IngestPayload};
    use a4n_service_protocol::RAG_INDEX_CAPABILITY_VERSION;
    use a4n_test_support::process::{SidecarProcessTestDir, request_context};
    use axum::{Json, extract::State, response::IntoResponse};
    use futures::StreamExt;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn interrupted_mutation_marker_survives_drop_until_explicit_rebuild() {
        let data_dir = SidecarProcessTestDir::new("rag-mutation-marker");
        let marker = RagMutationMarker::begin(data_dir.path()).unwrap();
        drop(marker);
        assert!(RagMutationMarker::require_clean(data_dir.path()).is_err());
    }

    #[tokio::test]
    async fn failed_mutation_keeps_marker_for_explicit_recovery() {
        let data_dir = SidecarProcessTestDir::new("rag-mutation-error");
        let state = RagServiceState {
            store: Arc::new(MemoryVectorStore::new()),
            mutation_lock: Arc::new(tokio::sync::Mutex::new(())),
            data_dir: data_dir.path().to_path_buf(),
        };

        let error = state
            .persist_mutation(state.lock_mutation().await, async {
                Err::<(), _>(AppError::Configuration("expected".into()))
            })
            .await
            .expect_err("mutation should fail");

        assert!(matches!(error, AppError::Configuration(message) if message == "expected"));
        assert!(RagMutationMarker::require_clean(data_dir.path()).is_err());
    }

    #[tokio::test]
    async fn disconnected_ingest_waiting_for_the_lock_does_not_write() {
        let data_dir = SidecarProcessTestDir::new("rag-disconnected-queue");
        let state = RagServiceState {
            store: Arc::new(MemoryVectorStore::new()),
            mutation_lock: Arc::new(tokio::sync::Mutex::new(())),
            data_dir: data_dir.path().to_path_buf(),
        };
        let before = state.mutation_lock.lock().await;
        let response = super::ingest_events(
            State(state.clone()),
            Json(request_context(
                "queued-ingest",
                "queued-ingest-trace",
                RAG_INDEX_CAPABILITY_VERSION,
                IngestPayload {
                    collection: "42".into(),
                    records: vec![EmbeddingRecordPayload {
                        id: "stale".into(),
                        embedding: vec![1.0],
                        metadata: serde_json::json!({}),
                        content: "旧正文".into(),
                    }],
                },
            )),
        )
        .await;
        let mut events = response.into_response().into_body().into_data_stream();
        assert!(
            tokio::time::timeout(Duration::from_secs(2), events.next())
                .await
                .unwrap()
                .is_some()
        );
        drop(events);
        drop(before);
        let _after = state.mutation_lock.lock().await;
        assert!(
            state
                .store
                .metadata_by_ids("42", &["stale".into()])
                .await
                .unwrap()
                .is_empty()
        );
        assert!(RagMutationMarker::require_clean(data_dir.path()).is_ok());
    }
}
