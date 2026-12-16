use crate::app::RagServiceState;
use crate::protocol::service_error;
use a4n_rag_core::vector_store::EmbeddingRecord;
use a4n_rag_sidecar_contract::{EmbeddingRecordPayload, IngestPayload};
use a4n_service_protocol::{CapabilityTaskEvent, RAG_SERVICE_NAME, ServiceRequest};
use a4n_sidecar_bootstrap::{
    failed_service_event_response, service_event_channel, service_event_ndjson_response,
};
use axum::{Json, body::Bytes, extract::State, response::IntoResponse};
use futures::Stream;
use std::convert::Infallible;

pub(crate) async fn ingest_events(
    State(state): State<RagServiceState>,
    Json(request): Json<ServiceRequest<IngestPayload>>,
) -> impl IntoResponse {
    if let Err(error) = request.validate_known_service(RAG_SERVICE_NAME) {
        return failed_service_event_response(request.request_id, error);
    }
    service_event_ndjson_response(rag_ingest_event_stream(state, request))
}

fn rag_ingest_event_stream(
    state: RagServiceState,
    request: ServiceRequest<IngestPayload>,
) -> impl Stream<Item = Result<Bytes, Infallible>> + Send + 'static {
    let (event_tx, event_stream) = service_event_channel();
    let task_id = request.request_id;
    let payload = request.payload;
    let collection = payload.collection;
    let records = payload
        .records
        .into_iter()
        .map(core_embedding_record)
        .collect();
    tokio::spawn(async move {
        if event_tx
            .send(CapabilityTaskEvent::progress_message(
                task_id.clone(),
                1,
                "rag sidecar 已接收向量索引写入",
            ))
            .await
            .is_err()
        {
            return;
        }
        let lock = tokio::select! {
            biased;
            _ = event_tx.closed() => return,
            lock = state.lock_mutation() => lock,
        };
        // Once admitted, finish the mutation even if the client disconnects.
        let result = state
            .persist_mutation(lock, async {
                state.store.add_embeddings(&collection, records).await
            })
            .await;
        let event = match result {
            Ok(output) => CapabilityTaskEvent::completed_or_failed(
                task_id,
                2,
                output,
                "rag ingest output serialization failed",
            ),
            Err(error) => CapabilityTaskEvent::failed(task_id, 2, service_error(error)),
        };
        if let Err(undelivered) = event_tx.send(event).await
            && let Some(error) = undelivered.0.error
        {
            tracing::error!(message = %error.message, "rag ingest failed after client disconnect");
        }
    });
    event_stream
}

fn core_embedding_record(record: EmbeddingRecordPayload) -> EmbeddingRecord {
    EmbeddingRecord {
        id: record.id,
        embedding: record.embedding,
        metadata: record.metadata,
        content: record.content,
    }
}
