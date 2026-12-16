use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use a4n_api_contract::chapter::{ChapterContentSyncApplicationPort, ChapterDerivedCleanupHostPort};
use a4n_chapter_content_core::{
    CHAPTER_CONTENT_SYNC_POSTPROCESS_STEP, CHAPTER_CONTENT_SYNC_WAITING_RAG_STEP,
};
use a4n_domain::{chapter::ChapterRecord, project::ChapterDerivedCleanupArtifacts};
use a4n_error::AppError;
use a4n_rag_contract::RagIngestPort;
use a4n_rag_core::{EnhancedRagQuery, PreparedEnhancedRagSearch, vector_store::SearchFilter};
use tokio::sync::Notify;

use crate::{OrchestratorContext, test_support::TestOrchestratorBuilder};

#[derive(Default)]
struct IndexHost {
    calls: AtomicUsize,
    fail: bool,
    available: bool,
}

#[async_trait::async_trait]
impl ChapterDerivedCleanupHostPort for IndexHost {
    async fn chapter_embedding_available(&self) -> Result<bool, AppError> {
        Ok(self.available)
    }

    async fn finish_chapter_derived_cleanup(
        &self,
        _: i64,
        _: i64,
        _: i32,
        _: ChapterDerivedCleanupArtifacts,
    ) -> Result<(), AppError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        if self.fail {
            return Err(AppError::VectorStoreError("index unavailable".into()));
        }
        Ok(())
    }

    async fn sync_chapter_rag_records(&self, _: i64, _: i64, _: i64) -> Result<(), AppError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

async fn setup() -> (
    Arc<a4n_db::DatabaseConnection>,
    OrchestratorContext,
    ChapterRecord,
) {
    let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
    a4n_test_support::database::ensure_test_user(db.as_ref(), 1).await;
    let project = a4n_db::project::create_project_record(
        db.as_ref(),
        a4n_db::project::CreateProjectRecordInput {
            user_id: 1,
            title: "可选章节索引".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let chapter = write_chapter(db.as_ref(), project.id, "保存在 Core 中的正文。").await;
    let context = TestOrchestratorBuilder::new(db.clone()).build().await;
    (db, context, chapter)
}

async fn write_chapter(
    db: &a4n_db::DatabaseConnection,
    project_id: i64,
    content: &str,
) -> ChapterRecord {
    let chapter = a4n_db::chapter_content::import_chapter_content_record(
        db,
        a4n_domain::chapter::ImportChapterContentInput {
            project_id,
            chapter_number: 1,
            title: Some("第一章".into()),
            content: content.into(),
        },
        "测试写入",
    )
    .await
    .unwrap();
    a4n_db::chapter_content::chapter_by_id_for_analysis(db, chapter.id)
        .await
        .unwrap()
}

fn prepared(project_id: i64) -> PreparedEnhancedRagSearch {
    PreparedEnhancedRagSearch {
        project_id,
        queries: Vec::new(),
        filter: SearchFilter {
            equals: None,
            chapter_range: None,
            data_types: None,
        },
        top_k: 1,
        chapter_number: None,
        embedding_identity: a4n_test_support::rag::test_embedding_identity("optional-index"),
    }
}

#[tokio::test]
async fn core_can_resume_local_work_without_the_index_package() {
    let (_db, context, chapter) = setup().await;
    let host = IndexHost::default();
    let run = context
        .begin_existing_chapter_content_sync(chapter.id)
        .await
        .unwrap();
    context
        .mark_workflow_status(run.id, "failed", true, Some("local processing interrupted"))
        .await
        .unwrap();
    let failed = context.workflow_run_summary(run.id).await.unwrap();
    context
        .resume_chapter_content_sync_workflow_run_validated(&host, &failed)
        .await
        .unwrap();
    let waiting = context.workflow_run_summary(run.id).await.unwrap();
    assert_eq!(waiting.status, "interrupted");
    assert_eq!(
        waiting.current_step_key.as_deref(),
        Some(CHAPTER_CONTENT_SYNC_WAITING_RAG_STEP)
    );
    assert_eq!(host.calls.load(Ordering::Relaxed), 0);
    let local = a4n_db::workflow::workflow_checkpoint_summary_by_step_in(
        context.database.executor(),
        run.id,
        CHAPTER_CONTENT_SYNC_POSTPROCESS_STEP,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(local.status, "completed");
}

#[tokio::test]
async fn core_save_finishes_local_work_and_retains_index_recovery() {
    let (db, context, chapter) = setup().await;
    let host = IndexHost::default();
    let run = context
        .begin_existing_chapter_content_sync(chapter.id)
        .await
        .unwrap();
    context.settle(&host, run.id).await.unwrap();
    assert_eq!(host.calls.load(Ordering::Relaxed), 0);
    let saved = a4n_db::chapter_content::chapter_by_id_for_analysis(db.as_ref(), chapter.id)
        .await
        .unwrap();
    assert!(saved.style_tags.is_some());
    let waiting = context.workflow_run_summary(run.id).await.unwrap();
    assert_eq!(waiting.status, "interrupted");
    assert_eq!(
        waiting.current_step_key.as_deref(),
        Some(CHAPTER_CONTENT_SYNC_WAITING_RAG_STEP)
    );
    assert!(waiting.can_resume);
    let checkpoints =
        a4n_db::workflow::workflow_checkpoint_summaries_for_runs(&context.database, &[run.id])
            .await
            .unwrap();
    assert!(
        checkpoints
            .iter()
            .any(|cp| cp.step_key == CHAPTER_CONTENT_SYNC_POSTPROCESS_STEP
                && cp.status == "completed")
    );
    assert!(
        context
            .execute_prepared_enhanced_rag_search(prepared(chapter.project_id))
            .await
            .err()
            .unwrap()
            .to_string()
            .contains("chapter_index_pending")
    );

    a4n_db::package::ensure_host_package_states(
        db.as_ref(),
        &[
            "platform".into(),
            "novel-management".into(),
            "vector-rag".into(),
        ],
    )
    .await
    .unwrap();
    context
        .resume_chapter_content_sync_workflow_run_validated(&host, &waiting)
        .await
        .unwrap();
    assert_eq!(host.calls.load(Ordering::Relaxed), 0);
    let waiting = context.workflow_run_summary(run.id).await.unwrap();
    assert_eq!(waiting.status, "interrupted");
    let host = IndexHost {
        available: true,
        ..Default::default()
    };
    let failed_host = IndexHost {
        fail: true,
        available: true,
        ..Default::default()
    };
    assert!(
        context
            .resume_chapter_content_sync_workflow_run_validated(&failed_host, &waiting)
            .await
            .unwrap_err()
            .to_string()
            .contains("index unavailable")
    );
    assert_eq!(
        context.workflow_run_summary(run.id).await.unwrap().status,
        "failed"
    );
    let failed = context.workflow_run_summary(run.id).await.unwrap();
    context
        .resume_chapter_content_sync_workflow_run_validated(&host, &failed)
        .await
        .unwrap();
    assert_eq!(host.calls.load(Ordering::Relaxed), 2);
    assert_eq!(
        context.workflow_run_summary(run.id).await.unwrap().status,
        "completed"
    );
    assert!(
        context
            .pending_index_runs(chapter.project_id)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn full_index_receipt_cannot_complete_a_newer_chapter_revision() {
    let (db, context, chapter) = setup().await;
    let host = IndexHost::default();
    let first = context
        .begin_existing_chapter_content_sync(chapter.id)
        .await
        .unwrap();
    let inherited_cleanup = a4n_chapter_content_core::chapter_content_sync_checkpoint_input(
        first.id,
        first.input_fingerprint_json.clone().unwrap(),
        &chapter,
        &ChapterDerivedCleanupArtifacts {
            stale_attribute_event_ids: vec![987],
            ..Default::default()
        },
    )
    .unwrap();
    a4n_db::workflow::upsert_workflow_checkpoint(&context.database, inherited_cleanup)
        .await
        .unwrap();
    context.settle(&host, first.id).await.unwrap();
    let receipt = context
        .pending_index_runs(chapter.project_id)
        .await
        .unwrap();
    write_chapter(
        db.as_ref(),
        chapter.project_id,
        "后续修订不能被旧索引回执确认。",
    )
    .await;
    let second = context
        .begin_existing_chapter_content_sync(chapter.id)
        .await
        .unwrap();
    context.settle(&host, second.id).await.unwrap();
    assert_ne!(first.id, second.id);
    let checkpoint = a4n_db::workflow::workflow_checkpoint_summary_by_step_in(
        db.as_ref(),
        second.id,
        a4n_chapter_content_core::CHAPTER_CONTENT_SYNC_CLEANUP_STEP,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        checkpoint.artifacts_json.unwrap()["stale_attribute_event_ids"],
        serde_json::json!([987])
    );
    assert!(
        context
            .complete_pending_chapter_indexes(chapter.project_id, &receipt)
            .await
            .is_err()
    );
    assert_eq!(
        context
            .workflow_run_summary(second.id)
            .await
            .unwrap()
            .status,
        "interrupted"
    );
    let current = context
        .pending_index_runs(chapter.project_id)
        .await
        .unwrap();
    assert_eq!(current.len(), 1);
    assert_eq!(current[0].id, second.id);
    assert!(
        context
            .complete_pending_chapter_indexes(chapter.project_id + 1, &current)
            .await
            .is_err()
    );
    context
        .complete_pending_chapter_indexes(chapter.project_id, &current)
        .await
        .unwrap();
    context
        .complete_pending_chapter_indexes(chapter.project_id, &current)
        .await
        .unwrap();
    assert!(
        context
            .pending_index_runs(chapter.project_id)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        context
            .execute_prepared_enhanced_rag_search(prepared(chapter.project_id))
            .await
            .is_ok()
    );
    assert_eq!(host.calls.load(Ordering::Relaxed), 0);
}

async fn enable_index(db: &a4n_db::DatabaseConnection) {
    a4n_db::package::ensure_host_package_states(
        db,
        &[
            "platform".into(),
            "novel-management".into(),
            "vector-rag".into(),
        ],
    )
    .await
    .unwrap();
}

async fn reset_project(db: &a4n_db::DatabaseConnection, project_id: i64) {
    a4n_db::generation::begin_project_lifecycle_gate(
        db,
        project_id,
        1,
        a4n_domain::generation::ProjectLifecycleOperation::Reset,
    )
    .await
    .unwrap();
    a4n_db::project::reset::reset_project_generated_data_record(db, project_id)
        .await
        .unwrap();
}

async fn write_index(context: &OrchestratorContext, project_id: i64, text: &str) {
    let identity = a4n_test_support::rag::test_embedding_identity("optional-index");
    context.rag_store_embedded_records(
        context.rag_project_revision(project_id).await.unwrap(),
        vec![a4n_rag_core::RagEmbeddedInput {
            chunk_id: "chapter:1".into(),
            text: text.into(),
            metadata: serde_json::json!({"project_id": project_id, "chapter_number": 1, "data_type": "chapter"}),
            embedding: vec![1.0; identity.dimension],
        }],
        identity,
    ).await.unwrap();
}

#[tokio::test]
async fn stale_full_index_blocks_reads_even_after_new_chapter_sync_completed() {
    let (db, context, chapter) = setup().await;
    let host = IndexHost {
        available: true,
        ..Default::default()
    };
    let first = context
        .begin_existing_chapter_content_sync(chapter.id)
        .await
        .unwrap();
    context.settle(&host, first.id).await.unwrap();
    enable_index(db.as_ref()).await;
    let full = context
        .begin_project_index_sync(chapter.project_id)
        .await
        .unwrap();
    assert!(
        context
            .clone()
            .begin_project_index_sync(chapter.project_id)
            .await
            .is_err()
    );

    let updated = write_chapter(db.as_ref(), chapter.project_id, "新正文需要新向量。").await;
    let second = context
        .begin_existing_chapter_content_sync(chapter.id)
        .await
        .unwrap();
    context.settle(&host, second.id).await.unwrap();
    write_index(&context, chapter.project_id, &updated.content).await;
    assert_eq!(
        context
            .workflow_run_summary(second.id)
            .await
            .unwrap()
            .status,
        "completed"
    );

    write_index(&context, chapter.project_id, &chapter.content).await;
    let stored = context
        .rag_project_metadata_by_ids(chapter.project_id, &["chapter:1".into()])
        .await
        .unwrap();
    assert_eq!(
        stored["chapter:1"]["content_hash"],
        a4n_rag_core::metadata::content_hash(&chapter.content).unwrap()
    );
    assert!(
        full.finish(None)
            .await
            .unwrap_err()
            .to_string()
            .contains("project_index_source_changed")
    );
    assert!(
        context
            .execute_prepared_enhanced_rag_search(prepared(chapter.project_id))
            .await
            .err()
            .unwrap()
            .to_string()
            .contains("project_index_pending")
    );

    let rebuilt = context
        .begin_project_index_sync(chapter.project_id)
        .await
        .unwrap();
    write_index(&context, chapter.project_id, &updated.content).await;
    rebuilt.finish(None).await.unwrap();
    let stored = context
        .rag_project_metadata_by_ids(chapter.project_id, &["chapter:1".into()])
        .await
        .unwrap();
    assert_eq!(
        stored["chapter:1"]["content_hash"],
        a4n_rag_core::metadata::content_hash(&updated.content).unwrap()
    );
    assert!(
        context
            .execute_prepared_enhanced_rag_search(prepared(chapter.project_id))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn project_index_failure_and_dropped_request_retain_the_rebuild_requirement() {
    let (db, context, chapter) = setup().await;
    let project_id = chapter.project_id;
    let previous = context.rag_project_revision(project_id).await.unwrap();
    write_index(&context, project_id, &chapter.content).await;
    reset_project(db.as_ref(), project_id).await;
    assert!(matches!(
        context
            .rag_delete_project_records_at_revision(
                previous,
                a4n_rag_core::vector_store::DeleteFilter {
                    ids: vec!["chapter:1".into()],
                    id_prefixes: Vec::new(),
                },
            )
            .await,
        Err(AppError::InvalidState { current, .. }) if current == "project_index_source_changed"
    ));
    let chapter = write_chapter(db.as_ref(), project_id, "重置后的新正文。").await;
    let run = context
        .begin_existing_chapter_content_sync(chapter.id)
        .await
        .unwrap();
    context.settle(&IndexHost::default(), run.id).await.unwrap();
    enable_index(db.as_ref()).await;
    let full = context
        .begin_project_index_sync(chapter.project_id)
        .await
        .unwrap();
    assert!(full.requires_rebuild());
    assert!(
        full.finish(Some("vector write failed".into()))
            .await
            .unwrap_err()
            .to_string()
            .contains("vector write failed")
    );
    let retry = context
        .begin_project_index_sync(chapter.project_id)
        .await
        .unwrap();
    assert!(retry.requires_rebuild());
    drop(retry);
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let latest = context
                .latest_workflow_run_by_business_key(&format!(
                    "project_rag_index:{}",
                    chapter.project_id
                ))
                .await
                .unwrap()
                .unwrap();
            if latest.status == "failed" {
                assert!(latest.error_message.unwrap().contains("完成前中断"));
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(
        context
            .execute_prepared_enhanced_rag_search(prepared(chapter.project_id))
            .await
            .is_err()
    );
    let recovered = context
        .begin_project_index_sync(chapter.project_id)
        .await
        .unwrap();
    assert!(recovered.requires_rebuild());
    context
        .clear_project_rag_for_rebuild(recovered.revision())
        .await
        .unwrap();
    write_index(&context, chapter.project_id, &chapter.content).await;
    recovered.finish(None).await.unwrap();
    assert!(
        !context
            .project_index_requires_rebuild(project_id)
            .await
            .unwrap()
    );
    assert!(
        context
            .pending_index_runs(chapter.project_id)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        context
            .execute_prepared_enhanced_rag_search(prepared(chapter.project_id))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn rollback_invalidates_a_completed_index_by_advancing_the_source_version() {
    use a4n_domain::project::ProjectStatus;

    let (db, context, chapter) = setup().await;
    let project_id = chapter.project_id;
    enable_index(db.as_ref()).await;
    let index = context.begin_project_index_sync(project_id).await.unwrap();
    write_index(&context, project_id, &chapter.content).await;
    index.finish(None).await.unwrap();
    let key = format!("project_rag_index:{project_id}");
    let before = context
        .latest_workflow_run_by_business_key(&key)
        .await
        .unwrap()
        .unwrap();
    let project = context.project_by_id(project_id).await.unwrap().unwrap();
    let now = chrono::Utc::now().naive_utc();
    a4n_db::project::update_project_status_record(
        db.as_ref(),
        project,
        ProjectStatus::Writing,
        now,
    )
    .await
    .unwrap();
    a4n_db::project::reset::rollback_project_status_record(
        db.as_ref(),
        project_id,
        ProjectStatus::Writing,
        ProjectStatus::ChapterOutlinesReady,
        now,
    )
    .await
    .unwrap();

    assert_eq!(
        context
            .latest_workflow_run_by_business_key(&key)
            .await
            .unwrap()
            .unwrap()
            .id,
        before.id
    );
    assert!(matches!(
        context.execute_prepared_enhanced_rag_search(prepared(project_id)).await,
        Err(AppError::InvalidState { current, .. }) if current == "project_index_pending"
    ));
    let rebuilt = context.begin_project_index_sync(project_id).await.unwrap();
    assert!(rebuilt.requires_rebuild());
    context
        .clear_project_rag_for_rebuild(rebuilt.revision())
        .await
        .unwrap();
    rebuilt.finish(None).await.unwrap();
    assert!(
        !context
            .project_index_requires_rebuild(project_id)
            .await
            .unwrap()
    );
}

#[derive(Default)]
struct PausedEmbedding {
    started: Notify,
    release: Notify,
}

#[async_trait::async_trait]
impl a4n_embedding_provider_contract::EmbeddingProvider for PausedEmbedding {
    async fn embed(&self, texts: Vec<String>) -> Result<Vec<Vec<f32>>, a4n_domain::ProviderError> {
        self.started.notify_one();
        self.release.notified().await;
        Ok(texts.into_iter().map(|_| vec![1.0, 1.0]).collect())
    }

    fn dimension(&self) -> usize {
        2
    }

    fn model_name(&self) -> &str {
        "optional-index"
    }

    fn backend(&self) -> a4n_embedding_provider_contract::EmbeddingBackend {
        a4n_embedding_provider_contract::EmbeddingBackend::LocalHash
    }
}

#[tokio::test]
async fn search_started_before_reset_rejects_results_from_the_old_revision() {
    let (db, _, chapter) = setup().await;
    let provider = Arc::new(PausedEmbedding::default());
    let context = TestOrchestratorBuilder::new(db.clone())
        .with_embedding(provider.clone())
        .build()
        .await;
    write_index(&context, chapter.project_id, &chapter.content).await;
    let mut query = prepared(chapter.project_id);
    query.queries.push(EnhancedRagQuery {
        label: "正文",
        query: chapter.content,
        weight: 1.0,
    });
    let search =
        tokio::spawn(async move { context.execute_prepared_enhanced_rag_search(query).await });
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        provider.started.notified(),
    )
    .await
    .unwrap();
    reset_project(db.as_ref(), chapter.project_id).await;
    provider.release.notify_one();
    assert!(matches!(search.await.unwrap(),
        Err(AppError::InvalidState { current, .. }) if current == "project_index_source_changed"
    ));
}
