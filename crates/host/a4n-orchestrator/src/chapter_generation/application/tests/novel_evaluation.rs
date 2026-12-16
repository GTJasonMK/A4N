//! Explicit ignored-test driver; never registered as a product capability.

use std::path::Path;
use std::sync::Arc;

use a4n_embedding_provider_contract::EmbeddingProvider;
use a4n_llm_provider_contract::provider::{ChatRequest, ModelCapabilities};
use a4n_prompt::rendering::PromptRenderer;
use a4n_rag_index::{QdrantStoreConfig, QdrantVectorStore};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::chapter_generation::PreparedGenerationRagSearch;
use crate::generation::events::{GenerationEventPublisher, GenerationSessionError};

#[derive(Default)]
struct EvidencePublisher {
    content: std::sync::Mutex<String>,
    events: std::sync::Mutex<Vec<Value>>,
}

#[async_trait::async_trait]
impl GenerationEventPublisher for EvidencePublisher {
    async fn progress(
        &self,
        event: a4n_service_protocol::ProgressEvent,
    ) -> Result<(), GenerationSessionError> {
        self.events
            .lock()
            .expect("event evidence lock")
            .push(json!({"progress": event}));
        Ok(())
    }

    async fn text_delta(&self, stream_id: &str, delta: &str) -> Result<(), GenerationSessionError> {
        if stream_id == "main" {
            self.content
                .lock()
                .expect("text evidence lock")
                .push_str(delta);
        }
        self.events
            .lock()
            .expect("event evidence lock")
            .push(json!({"stream_id": stream_id, "delta": delta}));
        Ok(())
    }

    async fn usage(
        &self,
        event: a4n_service_protocol::UsageEvent,
    ) -> Result<(), GenerationSessionError> {
        self.events
            .lock()
            .expect("event evidence lock")
            .push(json!({"usage": event}));
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DriverInput {
    operation: String,
    payload: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Preparation {
    project_id: i64,
    user_id: i64,
    chapter_number: i32,
    writing_notes: String,
    min_word_count: i32,
    max_word_count: i32,
    embedding_identity: EmbeddingModelIdentity,
    raw_only: bool,
}

async fn context() -> Result<OrchestratorContext, String> {
    let url =
        std::env::var("A4N_TEST_DATABASE_URL").map_err(|_| "缺少隔离测试数据库".to_string())?;
    a4n_config::validate_postgres_database_url("A4N_TEST_DATABASE_URL", &url)
        .map_err(|error| error.to_string())?;
    let database_path = url.split(['?', '#']).next().unwrap_or_default();
    if !database_path
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .starts_with("novel_eval")
    {
        return Err("隔离数据库名必须以 novel_eval 开头".into());
    }
    let data_dir =
        std::env::var("A4N_NOVEL_EVAL_DATA_DIR").map_err(|_| "缺少评测数据目录".to_string())?;
    let database = sea_orm::Database::connect(url)
        .await
        .map_err(|_| "评测数据库连接失败".to_string())?;
    Ok(
        crate::test_support::TestOrchestratorBuilder::new(Arc::new(database))
            .with_config(a4n_config::app_config::AppConfig {
                data_dir: data_dir.into(),
                ..Default::default()
            })
            .build()
            .await,
    )
}

async fn execute(input: DriverInput) -> Result<Value, String> {
    match input.operation.as_str() {
        "foreshadowing_request" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Replay {
                chapter: a4n_domain::chapter::ChapterRecord,
                facts: Value,
                pending: Value,
                response_content: Option<String>,
            }
            let data: Replay =
                serde_json::from_value(input.payload).map_err(|error| error.to_string())?;
            let prompts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../prompts");
            let renderer = a4n_prompt_engine::TeraPromptEngine::from_directory(&prompts)
                .map_err(|error| error.to_string())?;
            let request = crate::chapter_analysis::build_chapter_foreshadowing_events_request(
                &data.chapter,
                &renderer,
                &data.facts,
                &data.pending,
            )
            .await
            .map_err(|error| error.to_string())?;
            if let Some(raw) = data.response_content {
                let schema = request
                    .output_validator()
                    .map_err(|error| error.to_string())?;
                let output = a4n_domain::json_contract::parse_strict_json_value(&raw)
                    .map_err(|error| error.to_string())?;
                schema
                    .ok_or("伏笔请求缺少输出合同")?
                    .validate(&output)
                    .map_err(|error| error.to_string())?;
                let spans = a4n_domain::source_spans::source_spans_for_chapters(&[data.chapter]);
                let markers = crate::source_markers::SourceMarkerMap::from_source_spans(&spans)
                    .map_err(|error| error.to_string())?;
                let decoded = markers
                    .decode_output(&output)
                    .map_err(|error| error.to_string())?;
                crate::chapter_analysis::validate_chapter_foreshadowing_events(
                    &decoded,
                    &data.facts,
                    &data.pending,
                )
                .map_err(|error| error.to_string())?;
                return Ok(json!({"validated": true, "output": decoded}));
            }
            Ok(json!({"request": &request, "manifest": request.context_manifest_json}))
        }
        "validate_feedback" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Feedback {
                output: a4n_domain::fact_feedback::FactConsolidationOutput,
                world_facts: Vec<a4n_domain::fact_feedback::WorldFact>,
            }
            let data: Feedback =
                serde_json::from_value(input.payload).map_err(|error| error.to_string())?;
            data.output.validate(&data.world_facts)?;
            Ok(json!({"changes": data.output.changes.len(), "validated": true}))
        }
        "fuse" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Replay {
                batches: Vec<(f32, Vec<a4n_rag_core::vector_store::SearchResult>)>,
                chapter: i32,
            }
            let data: Replay =
                serde_json::from_value(input.payload).map_err(|error| error.to_string())?;
            Ok(
                crate::chapter_generation::rag_context::novel_evaluation::replay(
                    data.batches,
                    data.chapter,
                ),
            )
        }
        "prepare" => {
            let data: Preparation =
                serde_json::from_value(input.payload).map_err(|error| error.to_string())?;
            let ctx = context().await?;
            if data.raw_only {
                ctx.verify_project_permission(
                    data.project_id,
                    data.user_id,
                    ProjectAccessRole::Editor,
                )
                .await
                .map_err(|error| error.to_string())?;
                ctx.ensure_text_source_project(data.project_id, "小说原文基线评测")
                    .await?;
            } else {
                ctx.validate_chapter_generation_application_access(
                    data.user_id,
                    data.project_id,
                    data.chapter_number,
                    "小说评测",
                )
                .await?;
            }
            let sources = ctx
                .prepare_chapter_generation_sources(
                    data.project_id,
                    data.chapter_number,
                    Some(&data.writing_notes),
                    Some(data.min_word_count),
                    Some(data.max_word_count),
                    None,
                )
                .await?;
            let search = ctx
                .prepare_generation_rag_search(
                    data.project_id,
                    data.chapter_number,
                    sources.source_outline.as_ref(),
                    &sources.rag_query_outline_text,
                    sources.writing_instruction.as_deref(),
                    data.embedding_identity,
                )
                .await?;
            Ok(json!({"sources": sources, "search": search}))
        }
        "assemble" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Assembly {
                sources: PreparedChapterGenerationSources,
                project_id: i64,
                chapter: i32,
                rag: Option<String>,
            }
            let data: Assembly =
                serde_json::from_value(input.payload).map_err(|error| error.to_string())?;
            let ctx = context().await?;
            let (outline, variables) =
                generation_prompt_parts(&data.sources, data.chapter, data.rag.as_deref());
            let system = ctx
                .render_request_definition(
                    "ChapterService.generate_stream",
                    "writing",
                    &variables,
                    Some(data.project_id),
                )
                .await
                .map_err(|error| error.to_string())?;
            let request = a4n_prompt::chapter_generation::build_chapter_generation_request(
                data.project_id,
                data.chapter,
                system,
                &outline,
                data.sources.context_before.as_deref(),
            )
            .map_err(|error| error.to_string())?;
            Ok(
                json!({"request": a4n_llm_trace::context_aware_chat_request_trace_json(&request)
                .map_err(|error| error.to_string())?, "outline": outline,
                "manifest": request.context_manifest_json, "context_before": data.sources.context_before}),
            )
        }
        "configuration" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Selection {
                user_id: i64,
                writer_id: Option<i64>,
                judge_id: i64,
                embedding_id: Option<i64>,
            }
            let data: Selection =
                serde_json::from_value(input.payload).map_err(|error| error.to_string())?;
            let ctx = context().await?;
            use a4n_config_read_core::provider_access::{
                ConfigurationCaller, resolve_embedding_config, resolve_llm_config,
            };
            let caller = ConfigurationCaller::User(data.user_id);
            let writer = resolve_llm_config(ctx.database.executor(), caller, data.writer_id)
                .await
                .map_err(|error| error.to_string())?;
            let judge = resolve_llm_config(ctx.database.executor(), caller, Some(data.judge_id))
                .await
                .map_err(|error| error.to_string())?;
            let embedding =
                resolve_embedding_config(ctx.database.executor(), caller, data.embedding_id)
                    .await
                    .map_err(|error| error.to_string())?;
            if writer.model == judge.model {
                return Err("被测与评审模型必须不同".into());
            }
            Ok(json!({"writer": writer, "judge": judge, "embedding": embedding}))
        }
        "chat" | "plan" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Chat {
                config: a4n_provider_contract::LlmProviderConfig,
                request: Value,
                manifest: Option<Value>,
            }
            let data: Chat =
                serde_json::from_value(input.payload).map_err(|error| error.to_string())?;
            let mut value = data.request;
            if let Some(object) = value.as_object_mut() {
                for key in ["trace_context", "context_manifest_summary"] {
                    object.remove(key);
                }
            }
            let mut request: ChatRequest =
                serde_json::from_value(value).map_err(|error| error.to_string())?;
            request.context_manifest_json = data.manifest;
            let capabilities = ModelCapabilities {
                max_context_tokens: usize::try_from(data.config.max_context_tokens)
                    .map_err(|_| "模型上下文无效")?,
                max_output_tokens: usize::try_from(data.config.max_output_tokens)
                    .map_err(|_| "模型输出预算无效")?,
            };
            let output_reserve = request.max_tokens.unwrap_or(capabilities.max_output_tokens);
            a4n_llm_context::preview_context_aware_chat_request(
                &mut request,
                capabilities.max_context_tokens,
                output_reserve,
            )
            .map_err(|error| error.to_string())?;
            let outgoing = a4n_llm_provider_contract::request_body_preview(
                &data.config.identity,
                &data.config.model,
                data.config.extra_body_json.clone(),
                capabilities.clone(),
                &request,
            )
            .map_err(|error| error.to_string())?;
            if input.operation == "plan" {
                return Ok(json!({"planned_request": request, "outgoing": outgoing}));
            }
            let provider: Arc<dyn a4n_llm_provider_contract::provider::LlmProvider> = Arc::from(
                a4n_llm_http::pick_llm_provider(
                    &data.config.identity,
                    data.config.base_url,
                    data.config.model,
                    data.config.api_key,
                    u64::try_from(data.config.timeout_secs).map_err(|_| "模型超时无效")?,
                    data.config.extra_body_json,
                    capabilities,
                )
                .map_err(|error| error.to_string())?,
            );
            let planned_request =
                serde_json::to_value(&request).map_err(|error| error.to_string())?;
            let publisher = EvidencePublisher::default();
            let response =
                match crate::generation::stream::execute_llm_chat_response_with_publisher(
                    provider.as_ref(),
                    request,
                    CancellationToken::new(),
                    &publisher,
                )
                .await
                {
                    Ok(response) => response,
                    Err(error) => {
                        let output = std::env::var("A4N_NOVEL_EVAL_OUTPUT")
                            .map_err(|_| "缺少评测输出路径")?;
                        private_json(
                            &Path::new(&output).with_extension("partial.json"),
                            &json!({"partial_content": *publisher.content.lock().expect("text evidence lock"),
                            "events": *publisher.events.lock().expect("event evidence lock"),
                            "planned_request": planned_request, "outgoing": outgoing, "error": error.to_string()}),
                        )?;
                        return Err(error.to_string());
                    }
                };
            Ok(
                json!({"response": response, "outgoing": outgoing, "planned_request": planned_request,
                    "events": *publisher.events.lock().expect("event evidence lock")}),
            )
        }
        "search" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Search {
                prepared: PreparedGenerationRagSearch,
                vectors: Vec<Vec<f32>>,
                method: String,
            }
            let data: Search =
                serde_json::from_value(input.payload).map_err(|error| error.to_string())?;
            if !["B1", "B2", "M", "A_single", "A_raw", "A_time"].contains(&data.method.as_str()) {
                return Err("未知检索方法".into());
            }
            let collection = std::env::var("A4N_NOVEL_EVAL_QDRANT_COLLECTION")
                .map_err(|_| "缺少隔离 collection".to_string())?;
            if !collection.starts_with("novel_eval_") {
                return Err("评测 collection 必须以 novel_eval_ 开头".into());
            }
            let store = QdrantVectorStore::connect(QdrantStoreConfig {
                url: std::env::var("A4N_NOVEL_EVAL_QDRANT_URL")
                    .map_err(|_| "缺少评测 Qdrant 地址".to_string())?,
                api_key: std::env::var("A4N_NOVEL_EVAL_QDRANT_KEY").ok(),
                collection,
            })
            .await
            .map_err(|error| error.to_string())?;
            crate::chapter_generation::rag_context::novel_evaluation::search(
                store.as_ref(),
                data.prepared,
                data.vectors,
                &data.method,
            )
            .await
        }
        "embedding" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Embed {
                config: a4n_provider_contract::EmbeddingProviderConfig,
                texts: Vec<String>,
            }
            let data: Embed =
                serde_json::from_value(input.payload).map_err(|error| error.to_string())?;
            let provider: Box<dyn EmbeddingProvider> = if data.config.backend == "api" {
                Box::new(
                    a4n_embedding_providers::HttpEmbeddingProvider::new_with_batch(
                        &data.config.identity,
                        data.config.base_url.ok_or("嵌入缺少地址")?,
                        data.config.model,
                        usize::try_from(data.config.dimension).map_err(|_| "嵌入维度无效")?,
                        data.config.api_key,
                        usize::try_from(data.config.batch_size).map_err(|_| "嵌入批次无效")?,
                    )
                    .map_err(|error| error.to_string())?,
                )
            } else if data.config.backend == "fastembed" {
                Box::new(
                    a4n_embedding_fastembed::FastEmbedProvider::try_new(
                        data.config.model,
                        usize::try_from(data.config.batch_size).map_err(|_| "嵌入批次无效")?,
                        std::env::var("A4N_NOVEL_EVAL_EMBEDDING_CACHE")
                            .map_err(|_| "缺少已有语义模型缓存路径")?
                            .into(),
                    )
                    .map_err(|error| error.to_string())?,
                )
            } else {
                return Err("不能用哈希嵌入报告语义召回成绩".into());
            };
            let (vectors, identity) = provider
                .embed_with_identity(data.texts)
                .await
                .map_err(|error| error.to_string())?;
            Ok(json!({"vectors": vectors, "identity": identity}))
        }
        _ => Err("未知小说评测操作".into()),
    }
}

fn private_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|error| error.to_string())?;
    serde_json::to_writer(&mut file, value).map_err(|error| error.to_string())?;
    file.flush().map_err(|error| error.to_string())
}

#[tokio::test]
#[ignore = "only run through run_novel_eval.py with explicit isolated inputs"]
async fn novel_evaluation_driver() {
    let source = std::env::var("A4N_NOVEL_EVAL_INPUT").expect("explicit eval input required");
    let destination =
        std::env::var("A4N_NOVEL_EVAL_OUTPUT").expect("explicit eval output required");
    let input: DriverInput = serde_json::from_slice(&std::fs::read(source).unwrap()).unwrap();
    let output = match execute(input).await {
        Ok(value) => json!({"ok": true, "data": value}),
        Err(error) => json!({"ok": false, "error": error}),
    };
    private_json(Path::new(&destination), &output).expect("eval output must be saved");
}

#[test]
fn shared_prompt_parts_remove_disabled_sources_from_variables_and_outline() {
    let mut sources = PreparedChapterGenerationSources {
        chapter_title: "续写".into(),
        source_outline: None,
        writing_instruction: Some("继续调查".into()),
        rag_query_outline_text: "继续调查".into(),
        base_outline_text: "章节计划".into(),
        reference_context: Some("秘密属于甲".into()),
        context_before: None,
        word_count_range: ChapterGenerationWordCountRange { min: 100, max: 200 },
    };
    let (outline, variables) = generation_prompt_parts(&sources, 3, Some("远章证据"));
    assert_eq!(outline, "章节计划\n\n秘密属于甲\n\n远章证据");
    assert_eq!(variables["generation_reference_context"], "秘密属于甲");
    sources.reference_context = None;
    let (outline, variables) = generation_prompt_parts(&sources, 3, None);
    assert_eq!(outline, "章节计划");
    assert!(!variables.contains_key("generation_reference_context"));
    assert!(!variables.contains_key("generation_rag_context"));
}
