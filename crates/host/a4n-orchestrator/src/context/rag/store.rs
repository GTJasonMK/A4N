use std::collections::HashMap;

use a4n_embedding_provider_contract::EmbeddingModelIdentity;
use a4n_error::AppError;
use a4n_rag_contract::RagProjectRevision;
use a4n_rag_core::vector_store::DeleteFilter;
use serde_json::Value;

use super::super::OrchestratorContext;
use a4n_rag_core::{EnhancedRagSearchResult, PreparedEnhancedRagSearch, RagEmbeddedInput};

use crate::rag::{RagEmbeddingInput, embed_rag_records, store_embedded_rag_records_in_store};

pub(super) async fn require_current_rag_revision(
    db: &impl a4n_db::ConnectionTrait,
    revision: RagProjectRevision,
) -> Result<(), AppError> {
    let current = a4n_db::rag::project_index_revision(db, revision.project_id).await?;
    if current == revision.content_revision {
        return Ok(());
    }
    Err(AppError::InvalidState {
        current: "project_index_source_changed".into(),
        operation: "项目内容已重置或回退，请重新同步索引".into(),
    })
}

impl OrchestratorContext {
    pub(crate) async fn rag_project_revision(
        &self,
        project_id: i64,
    ) -> Result<RagProjectRevision, AppError> {
        Ok(RagProjectRevision {
            project_id,
            content_revision: a4n_db::rag::project_index_revision(
                self.database.executor(),
                project_id,
            )
            .await?,
        })
    }

    async fn require_current_chapter_index(
        &self,
        project_id: i64,
        chapter_range: Option<(u32, u32)>,
    ) -> Result<RagProjectRevision, AppError> {
        let revision = self.require_project_rag_index_settled(project_id).await?;
        if a4n_db::workflow::project_has_unfinished_chapter_workflow(
            self.database.executor(),
            project_id,
            a4n_chapter_content_core::CHAPTER_CONTENT_SYNC_WORKFLOW_KIND,
            chapter_range,
        )
        .await
        .map_err(crate::workflow::workflow_read_app_error)?
        {
            return Err(AppError::InvalidState {
                current: "chapter_index_pending".into(),
                operation: "章节索引尚未同步，请完成索引同步后再检索".into(),
            });
        }
        Ok(revision)
    }

    pub(crate) async fn rag_embed_and_store_record(
        &self,
        revision: RagProjectRevision,
        chunk_id: &str,
        text: &str,
        metadata: Value,
    ) -> Result<Vec<f32>, AppError> {
        let (embedded, identity) = embed_rag_records(
            vec![RagEmbeddingInput {
                chunk_id: chunk_id.to_string(),
                text: text.to_string(),
                metadata,
            }],
            self.embedding.as_ref(),
        )
        .await?;
        let vector = embedded
            .first()
            .map(|input| input.embedding.clone())
            .ok_or_else(|| AppError::Internal(anyhow::anyhow!("单条 RAG 向量生成后为空")))?;
        self.rag_store_embedded_records(revision, embedded, identity)
            .await?;
        Ok(vector)
    }

    pub(crate) async fn rag_embed_and_store_records(
        &self,
        revision: RagProjectRevision,
        inputs: Vec<RagEmbeddingInput>,
    ) -> Result<usize, AppError> {
        if inputs.is_empty() {
            return Ok(0);
        }
        let (embedded, identity) = embed_rag_records(inputs, self.embedding.as_ref()).await?;
        self.rag_store_embedded_records(revision, embedded, identity)
            .await
    }

    pub(crate) async fn rag_store_embedded_records(
        &self,
        revision: RagProjectRevision,
        inputs: Vec<RagEmbeddedInput>,
        embedding_identity: EmbeddingModelIdentity,
    ) -> Result<usize, AppError> {
        self.with_rag_project_write(
            revision,
            store_embedded_rag_records_in_store(
                self.rag_store.as_ref(),
                revision.project_id,
                inputs,
                embedding_identity,
            ),
        )
        .await
    }

    pub(in crate::context::rag) async fn with_rag_project_write<T: Send>(
        &self,
        revision: RagProjectRevision,
        mutation: impl Future<Output = Result<T, AppError>> + Send,
    ) -> Result<T, AppError> {
        a4n_db::transaction::run_in_transaction(
            self.database.executor(),
            "写入 RAG 向量",
            |tx| {
                Box::pin(async move {
                    let result = async {
                        a4n_db::generation::require_project_owner_lifecycle_active(
                            &tx,
                            revision.project_id,
                        )
                        .await
                        .map_err(crate::errors::generation_lifecycle_gate_error_to_app_error)?;
                        require_current_rag_revision(&tx, revision).await?;
                        mutation.await
                    }
                    .await;
                    (tx, result)
                }) as a4n_db::transaction::TransactionWork<'_, T>
            },
        )
        .await
    }

    pub(crate) async fn rag_drop_project_collection(
        &self,
        project_id: i64,
    ) -> Result<(), AppError> {
        self.rag_store
            .drop_collection(&project_id.to_string())
            .await
            .map_err(AppError::from)
    }

    pub(crate) async fn rag_delete_project_records(
        &self,
        project_id: i64,
        filter: DeleteFilter,
    ) -> Result<usize, AppError> {
        self.rag_store
            .delete(&project_id.to_string(), filter)
            .await
            .map_err(AppError::from)
    }

    pub(crate) async fn rag_delete_project_records_at_revision(
        &self,
        revision: RagProjectRevision,
        filter: DeleteFilter,
    ) -> Result<usize, AppError> {
        self.with_rag_project_write(
            revision,
            self.rag_delete_project_records(revision.project_id, filter),
        )
        .await
    }

    pub(crate) async fn rag_project_metadata_by_filter(
        &self,
        project_id: i64,
        filter: DeleteFilter,
    ) -> Result<HashMap<String, Value>, AppError> {
        self.rag_store
            .metadata_by_filter(&project_id.to_string(), filter)
            .await
            .map_err(AppError::from)
    }

    pub(crate) async fn rag_project_metadata_by_ids(
        &self,
        project_id: i64,
        ids: &[String],
    ) -> Result<HashMap<String, Value>, AppError> {
        self.rag_store
            .metadata_by_ids(&project_id.to_string(), ids)
            .await
            .map_err(AppError::from)
    }

    pub(crate) async fn execute_prepared_chapter_generation_rag_search(
        &self,
        prepared: &crate::chapter_generation::PreparedGenerationRagSearch,
    ) -> Result<Option<String>, String> {
        let revision = self
            .require_current_chapter_index(prepared.project_id, prepared.filter.chapter_range)
            .await
            .map_err(|error| error.to_string())?;
        let result = crate::chapter_generation::rag_context::execute_prepared_chapter_generation_rag_search_in_store(
            self.rag_store.as_ref(),
            self.embedding.as_ref(),
            prepared,
        )
        .await?;
        require_current_rag_revision(self.database.executor(), revision)
            .await
            .map_err(|error| error.to_string())?;
        Ok(result)
    }

    pub(crate) async fn execute_prepared_chapter_generation_rag_search_with_vectors(
        &self,
        prepared: &crate::chapter_generation::PreparedGenerationRagSearch,
        embedding_identity: &a4n_embedding_provider_contract::EmbeddingModelIdentity,
        query_vectors: Vec<Vec<f32>>,
    ) -> Result<Option<String>, String> {
        let revision = self
            .require_current_chapter_index(prepared.project_id, prepared.filter.chapter_range)
            .await
            .map_err(|error| error.to_string())?;
        let result = crate::chapter_generation::rag_context::execute_prepared_chapter_generation_rag_search_with_vectors_in_store(
            self.rag_store.as_ref(),
            prepared,
            embedding_identity,
            query_vectors,
        )
        .await?;
        require_current_rag_revision(self.database.executor(), revision)
            .await
            .map_err(|error| error.to_string())?;
        Ok(result)
    }

    pub(crate) async fn execute_prepared_enhanced_rag_search(
        &self,
        prepared: PreparedEnhancedRagSearch,
    ) -> Result<EnhancedRagSearchResult, a4n_error::AppError> {
        let revision = self
            .require_current_chapter_index(prepared.project_id, prepared.filter.chapter_range)
            .await?;
        let result = crate::rag::search::enhanced::execute_prepared_enhanced_rag_search_in_store(
            self.rag_store.as_ref(),
            self.embedding.as_ref(),
            prepared,
        )
        .await?;
        require_current_rag_revision(self.database.executor(), revision).await?;
        Ok(result)
    }

    pub(crate) async fn execute_prepared_enhanced_rag_search_with_vectors(
        &self,
        prepared: PreparedEnhancedRagSearch,
        embedding_identity: &a4n_embedding_provider_contract::EmbeddingModelIdentity,
        query_vectors: Vec<Vec<f32>>,
    ) -> Result<EnhancedRagSearchResult, a4n_error::AppError> {
        let revision = self
            .require_current_chapter_index(prepared.project_id, prepared.filter.chapter_range)
            .await?;
        let result = crate::rag::search::enhanced::execute_prepared_enhanced_rag_search_with_vectors_in_store(
            self.rag_store.as_ref(),
            prepared,
            embedding_identity,
            query_vectors,
        )
        .await?;
        require_current_rag_revision(self.database.executor(), revision).await?;
        Ok(result)
    }
}
