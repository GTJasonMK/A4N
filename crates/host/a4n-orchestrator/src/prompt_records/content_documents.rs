use crate::OrchestratorContext;
use a4n_api_contract::prompt::{
    ListContentDocumentsInput, PromptExecutionContext, ReadContentDocumentInput,
    SaveContentDocumentInput,
};
use a4n_domain::{
    collaboration::ProjectAccessRole,
    content::{ContentDocumentRecord, ContentDocumentSummary},
};
use a4n_error::AppError;

impl OrchestratorContext {
    pub(super) async fn list_content_documents_validated(
        &self,
        user_id: i64,
        input: ListContentDocumentsInput,
    ) -> Result<Vec<ContentDocumentSummary>, AppError> {
        self.verify_project_permission(input.project_id, user_id, ProjectAccessRole::Viewer)
            .await?;
        if input.chapter_id.is_some_and(|id| id <= 0) || input.before_id.is_some_and(|id| id <= 0) {
            return Err(AppError::InvalidArgument(
                "章节和分页 ID 必须为正整数".into(),
            ));
        }
        if let Some(producer) = &input.producer {
            a4n_domain::prompt::validate_key(producer, "创作内容来源")
                .map_err(AppError::InvalidArgument)?;
        }
        a4n_db::content::list_documents(
            self.database.executor(),
            input.project_id,
            input.producer.as_deref(),
            input.chapter_id,
            input.before_id,
        )
        .await
        .map_err(AppError::database)
    }

    pub(super) async fn read_content_document_validated(
        &self,
        user_id: i64,
        input: ReadContentDocumentInput,
    ) -> Result<ContentDocumentRecord, AppError> {
        self.verify_project_permission(input.project_id, user_id, ProjectAccessRole::Viewer)
            .await?;
        a4n_db::content::document_by_id(
            self.database.executor(),
            input.project_id,
            input.document_id,
        )
        .await
        .map_err(AppError::database)?
        .ok_or_else(|| AppError::NotFound("创作成果不存在".into()))
    }

    pub(super) async fn save_content_document_validated(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: SaveContentDocumentInput,
    ) -> Result<ContentDocumentRecord, AppError> {
        self.verify_project_permission(input.project_id, user_id, ProjectAccessRole::Editor)
            .await?;
        if input.document_id.is_some() != input.expected_revision.is_some()
            || input.document_id.is_some_and(|id| id <= 0)
            || input
                .expected_revision
                .is_some_and(|revision| revision <= 0)
        {
            return Err(AppError::InvalidArgument(
                "编辑须同时提供有效成果 ID 与预期版本；导入新成果时两者均为 null".into(),
            ));
        }
        let document = input
            .document
            .compile()
            .map_err(AppError::InvalidArgument)?;
        self.prompt_entry_for_execution(context, &document.schema.producer)
            .await?;
        let tx = a4n_db::prompt_override::configuration_transaction(&self.database, true)
            .await
            .map_err(AppError::database)?;
        let chapter_id = match input.document_id {
            Some(id) => {
                a4n_db::content::document_by_id(&tx, input.project_id, id)
                    .await
                    .map_err(AppError::database)?
                    .ok_or_else(|| AppError::NotFound("创作成果不存在".into()))?
                    .chapter_id
            }
            None => None,
        };
        let field_ids = document
            .schema
            .definition
            .field_ids()
            .map_err(AppError::InvalidArgument)?;
        let sources = self
            .prompt_configuration_sources_in(context, Some(input.project_id), &tx)
            .await?;
        for name in sources.keys() {
            let consumer =
                a4n_prompt::definition::resolve_definition_sources(name, None, &sources)?;
            for binding in consumer.bindings.iter().filter(|binding| {
                binding.producer == document.schema.producer
                    && binding.document_id.is_none()
                    && binding.chapter_id.is_none_or(|id| Some(id) == chapter_id)
            }) {
                if let Some(id) = &binding.field_id
                    && !field_ids.contains(id)
                {
                    return Err(AppError::InvalidArgument(format!(
                        "成果缺少提示词 {name} 的资料绑定 {} 引用的字段 {id}",
                        binding.variable
                    )));
                }
            }
        }
        let record = a4n_db::content::save_document_revision(
            &tx,
            input.project_id,
            input.document_id,
            input.expected_revision,
            &document,
        )
        .await
        .map_err(AppError::database)?;
        tx.commit().await.map_err(AppError::database)?;
        Ok(record)
    }
}
