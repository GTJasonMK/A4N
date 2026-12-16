use a4n_api_contract::media_authoring::{AdoptAuthoringDocumentInput, SaveAuthoringDocumentInput};
use a4n_db::media_authoring as authoring;
use a4n_domain::{
    collaboration::ProjectAccessRole,
    media_authoring::{
        AuthoringDocumentInputs, AuthoringDocumentKind, AuthoringDocumentRecord,
        AuthoringDocumentStatus,
    },
};
use a4n_error::AppError;
use a4n_galgame_core::pipeline::{
    GalgamePipelinePromptContext, branch_plan::galgame_branch_plan_inputs,
    context::load_galgame_prompt_context, galgame_adaptation_projection,
    json::branch_design_from_value, persist::validate_galgame_branch_design,
};
use a4n_galgame_core::script::load_galgame_context;
use serde_json::Value;

use crate::{GalgameRecordWorker, pipeline_preview::load_branch_adaptations};

impl GalgameRecordWorker {
    pub(super) async fn save_branch_plan(
        &self,
        user_id: i64,
        project_id: i64,
        input: SaveAuthoringDocumentInput,
    ) -> Result<AuthoringDocumentRecord, AppError> {
        let kind = AuthoringDocumentKind::GalgameBranchPlan;
        if input.project_id != project_id || input.kind != kind || input.chapter_id.is_some() {
            return Err(AppError::InvalidArgument(
                "分支计划必须属于当前 Galgame 项目范围".into(),
            ));
        }
        let context = self.branch_plan_context(user_id, project_id).await?;
        let source_snapshot_id = context.source_snapshot_id;
        let db = self.database.executor();
        let existing = authoring::authoring_edit_base(
            db,
            project_id,
            input.record_id,
            input.expected_revision,
        )
        .await?;
        let inputs = self
            .validate_manual_branch_plan(context, existing.as_ref(), &input.document)
            .await?;
        let draft = existing.filter(|record| record.status == AuthoringDocumentStatus::Draft);
        Ok(authoring::save_authoring_document(
            db,
            authoring::SaveAuthoringDocument {
                project_id,
                source_snapshot_id,
                source_chapter_id: None,
                kind,
                record_id: draft.as_ref().map(|record| record.id),
                expected_revision: draft.map(|record| record.revision),
                inputs,
                document: input.document,
            },
        )
        .await?)
    }

    pub(super) async fn adopt_branch_plan(
        &self,
        user_id: i64,
        project_id: i64,
        input: AdoptAuthoringDocumentInput,
    ) -> Result<AuthoringDocumentRecord, AppError> {
        if input.project_id != project_id {
            return Err(AppError::InvalidArgument(
                "分支计划必须属于当前 Galgame 项目范围".into(),
            ));
        }
        let context = self.branch_plan_context(user_id, project_id).await?;
        let db = self.database.executor();
        let record = authoring::authoring_document(db, project_id, input.record_id).await?;
        if record.revision != input.expected_revision {
            return Err(authoring::AuthoringDocumentError::RevisionConflict(record.id).into());
        }
        self.validate_manual_branch_plan(context, Some(&record), &record.document)
            .await?;
        Ok(
            authoring::adopt_authoring_document(db, project_id, record.id, input.expected_revision)
                .await?,
        )
    }

    async fn branch_plan_context(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<GalgamePipelinePromptContext, AppError> {
        self.verify_project_access(user_id, project_id, ProjectAccessRole::Editor)
            .await?;
        let db = self.database.executor();
        let family = load_galgame_context(db, project_id).await?;
        self.verify_project_access(user_id, family.root_project.id, ProjectAccessRole::Viewer)
            .await?;
        load_galgame_prompt_context(db, &family).await
    }

    async fn validate_manual_branch_plan(
        &self,
        mut context: GalgamePipelinePromptContext,
        existing: Option<&AuthoringDocumentRecord>,
        document: &Value,
    ) -> Result<AuthoringDocumentInputs, AppError> {
        if existing.is_some_and(|record| {
            record.kind != AuthoringDocumentKind::GalgameBranchPlan
                || record.source_chapter_id.is_some()
                || record.source_snapshot_id != context.source_snapshot_id
        }) {
            return Err(AppError::InvalidArgument(
                "文档种类、章节或快照与编辑请求不匹配".into(),
            ));
        }
        let db = self.database.executor();
        let missing = load_branch_adaptations(db, &mut context, true).await?;
        if let Some(chapter) = missing.first() {
            return Err(AppError::InvalidState {
                current: "adaptation_not_adopted".into(),
                operation: format!("请先采用第 {} 章的改编计划", chapter.chapter_number),
            });
        }
        let mut inputs = galgame_branch_plan_inputs(db, &context, false).await?;
        if let Some(record) = existing {
            if record.inputs.sources != inputs.sources {
                return Err(AppError::InvalidArgument(
                    "文档来源与当前原文快照不一致".into(),
                ));
            }
            if record.inputs.dependencies != inputs.dependencies {
                return Err(AppError::InvalidArgument(
                    "分支依赖的改编计划版本已变化".into(),
                ));
            }
            inputs = record.inputs.clone();
        }
        let projection = galgame_adaptation_projection(&context)?;
        let branch = branch_design_from_value(document.clone(), "保存分支计划")?;
        validate_galgame_branch_design(&branch, &projection)?;
        Ok(inputs)
    }
}
