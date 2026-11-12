use std::sync::Arc;

use a4n_api_contract::chapter::StartChapterGenerationInput;
pub use a4n_api_contract::chapter::{
    PreparedGenerationRagEmbeddingRequest, PreviewChapterPromptInput,
};
use a4n_api_contract::generation_tasks::{GenerationTaskHandle, GenerationTaskStartError};
use a4n_chapter_generation_contract::ChapterGenerationApplicationContext;
use a4n_embedding_provider_contract::EmbeddingModelIdentity;

use crate::{
    AppState,
    actions::request_preview::{
        ChatRequestStepInput, ModelRequestPreview, chat_request_step_for_state,
        model_request_preview,
    },
};

pub async fn start_chapter_generation_typed(
    state: &AppState,
    user_id: i64,
    input: StartChapterGenerationInput,
) -> Result<GenerationTaskHandle, GenerationTaskStartError> {
    let has_client_rag_payload = input.client_rag_embedding_identity.is_some()
        || input.client_rag_query_fingerprint.is_some()
        || input.client_rag_query_vectors.is_some();
    let runtime_embedding_identity = if input.chapter_number > 1 && !has_client_rag_payload {
        runtime_embedding_identity(state).await.map_err(|error| {
            GenerationTaskStartError::new("generation_request_invalid", error, false)
        })?
    } else {
        None
    };
    let start = state
        .chapter_generation_application()
        .start_task(user_id, &input)
        .await?;
    if !start.should_run {
        return Ok(start.handle);
    }

    let worker_state = state.clone();
    let worker_input = input;
    state.spawn_generation_execution(
        start.handle.clone(),
        "chapter_generation",
        move |handle| async move {
            let prompt_renderer = &worker_state;
            let host_port = crate::workflow::RuntimeChapterAnalysisHostPort::new(&worker_state);
            worker_state
                .chapter_generation_application()
                .run_task(
                    ChapterGenerationApplicationContext {
                        prompt_renderer,
                        runtime_embedding_identity,
                    },
                    worker_input,
                    handle,
                    Arc::new(host_port),
                )
                .await
        },
    );
    Ok(start.handle)
}

pub async fn preview_chapter_prompt(
    state: &AppState,
    user_id: i64,
    input: PreviewChapterPromptInput,
) -> Result<ModelRequestPreview, String> {
    let runtime_embedding_identity = if input.chapter_number > 1 {
        runtime_embedding_identity(state).await?
    } else {
        None
    };
    let prompt_renderer = state;
    let preview = state
        .chapter_generation_request_preview_application()
        .preview_request(
            user_id,
            ChapterGenerationApplicationContext {
                prompt_renderer,
                runtime_embedding_identity,
            },
            input,
        )
        .await?;
    Ok(model_request_preview(
        "chapter_generation",
        preview.title,
        vec![
            chat_request_step_for_state(
                state,
                ChatRequestStepInput {
                    key: "chapter_generation".to_string(),
                    title: "章节正文生成 LLM 请求".to_string(),
                    prompt_name: Some("writing".to_string()),
                    prompt_assembly: None,
                    state: "ready".to_string(),
                    note: Some(preview.note),
                    request: preview.request,
                },
            )
            .await?,
        ],
    ))
}

pub async fn prepare_chapter_generation_rag_embedding(
    state: &AppState,
    user_id: i64,
    input: PreviewChapterPromptInput,
) -> Result<PreparedGenerationRagEmbeddingRequest, String> {
    state
        .chapter_generation_rag_preparation_application()
        .prepare_rag_embedding(user_id, input, runtime_embedding_identity(state).await?)
        .await
}

async fn runtime_embedding_identity(
    state: &AppState,
) -> Result<Option<EmbeddingModelIdentity>, String> {
    state
        .provider_runtime()
        .default_embedding_config_optional()
        .await
        .map_err(|error| error.to_string())?
        .as_ref()
        .map(crate::dynamic_embedding::model_identity_from_config)
        .transpose()
        .map_err(|error| error.to_string())
}
