mod asset_generation;
mod pipeline;

use std::sync::Arc;

use a4n_api_contract::{
    export::{ExportFileData, GalgameExportApplicationPort},
    galgame::{
        AdvanceGalgameStoryRuntimeInput, BindGalgameMediaInput, DeleteGalgameLineInput,
        GalgameAssetPlan, GalgameAssetPlanApplicationPort, GalgameChoice, GalgameLine,
        GalgameMediaBindingSummary, GalgameScene, GalgameScriptApplicationPort,
        GalgameScriptDetail, GalgameStoryGraphMutationApplicationPort, GalgameStoryRuntimeView,
        GetGalgameStoryRuntimeInput, InsertGalgameLineInput, PreviewGalgamePipelineInput,
        ReorderGalgameLinesInput, SaveGalgameStoryGraphInput, StartGalgameStoryRuntimeInput,
        UnbindGalgameMediaInput, UpdateGalgameChoicesInput, UpdateGalgameLineInput,
        UpdateGalgameSceneInput,
    },
    media_authoring::{
        AdoptAuthoringDocumentInput, AuthoringDocumentRecord, GalgameBranchPlanMutationPort,
        SaveAuthoringDocumentInput,
    },
};
use a4n_domain::galgame::StoryGraph;
use a4n_error::AppError;
use a4n_galgame_host_contract::pipeline::{
    GalgamePipelineHostPort, GalgamePipelinePreviewPlan, GalgamePipelineRecordsPort,
    GalgamePipelineRunRequest, GalgameSceneRegenerationPlan, GalgameSceneRegenerationRequest,
    GalgameSourceSyncHostPort, GalgameSourceSyncPreparationPort, GalgameTextRunRequest,
    GalgameTextRunResult,
};
use a4n_galgame_host_contract::records::{
    GALGAME_RECORD_OPERATION, GALGAME_RECORD_WORKER_ID, GalgameMediaMutationApplicationPort,
    GalgameRecordCommand, GalgameRecordInput, GalgameScriptEdit, PreparedGalgameAudio,
};
use async_trait::async_trait;
use serde::de::DeserializeOwned;

use super::WorkerRpcClient;

pub(crate) struct GalgameRpcClient(WorkerRpcClient);

impl GalgameRpcClient {
    pub(crate) fn from_registry(registry: Arc<a4n_runtime::PackageWorkerRegistry>) -> Self {
        Self(WorkerRpcClient::from_registry(
            GALGAME_RECORD_WORKER_ID,
            registry,
        ))
    }

    async fn command<T: DeserializeOwned>(
        &self,
        user_id: i64,
        project_id: i64,
        command: GalgameRecordCommand,
    ) -> Result<T, AppError> {
        self.0
            .command(
                user_id,
                Some(project_id),
                GALGAME_RECORD_OPERATION,
                GalgameRecordInput {
                    project_id,
                    command,
                },
            )
            .await
    }

    async fn script_edit<T: DeserializeOwned>(
        &self,
        user_id: i64,
        project_id: i64,
        edit: GalgameScriptEdit,
    ) -> Result<T, AppError> {
        self.command(user_id, project_id, GalgameRecordCommand::EditScript(edit))
            .await
    }
}

#[async_trait]
impl GalgameMediaMutationApplicationPort for GalgameRpcClient {
    async fn bind_media(
        &self,
        user_id: i64,
        input: BindGalgameMediaInput,
    ) -> Result<GalgameMediaBindingSummary, AppError> {
        self.command(
            user_id,
            input.project_id,
            GalgameRecordCommand::BindMedia(input),
        )
        .await
    }

    async fn unbind_media(
        &self,
        user_id: i64,
        input: UnbindGalgameMediaInput,
    ) -> Result<u64, AppError> {
        self.command(
            user_id,
            input.project_id,
            GalgameRecordCommand::UnbindMedia(input),
        )
        .await
    }

    async fn check_audio_target(
        &self,
        user_id: i64,
        project_id: i64,
        target_line_id: i64,
    ) -> Result<(), AppError> {
        self.command(
            user_id,
            project_id,
            GalgameRecordCommand::CheckAudioTarget(target_line_id),
        )
        .await
    }

    async fn import_audio(
        &self,
        user_id: i64,
        project_id: i64,
        input: PreparedGalgameAudio,
    ) -> Result<GalgameMediaBindingSummary, AppError> {
        self.command(
            user_id,
            project_id,
            GalgameRecordCommand::ImportAudio(input),
        )
        .await
    }
}

#[async_trait]
impl GalgameBranchPlanMutationPort for GalgameRpcClient {
    async fn save_branch_plan(
        &self,
        user_id: i64,
        input: SaveAuthoringDocumentInput,
    ) -> Result<AuthoringDocumentRecord, AppError> {
        self.command(
            user_id,
            input.project_id,
            GalgameRecordCommand::SaveBranchPlan(input),
        )
        .await
    }

    async fn adopt_branch_plan(
        &self,
        user_id: i64,
        input: AdoptAuthoringDocumentInput,
    ) -> Result<AuthoringDocumentRecord, AppError> {
        self.command(
            user_id,
            input.project_id,
            GalgameRecordCommand::AdoptBranchPlan(input),
        )
        .await
    }
}

#[async_trait]
impl GalgamePipelineRecordsPort for GalgameRpcClient {
    async fn prepare_preview(
        &self,
        user_id: i64,
        input: PreviewGalgamePipelineInput,
    ) -> Result<GalgamePipelinePreviewPlan, AppError> {
        self.command(
            user_id,
            input.project_id,
            GalgameRecordCommand::PreparePipelinePreview(input),
        )
        .await
    }

    async fn ensure_regeneration_safe(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<(), AppError> {
        self.command(
            user_id,
            project_id,
            GalgameRecordCommand::EnsureRegenerationSafe,
        )
        .await
    }

    async fn run_pipeline(
        &self,
        user_id: i64,
        input: &GalgamePipelineRunRequest,
        host: &dyn GalgamePipelineHostPort,
    ) -> Result<Option<GalgameScriptDetail>, AppError> {
        let result = pipeline::run(
            self,
            user_id,
            GalgameTextRunRequest::Pipeline(input.clone()),
            pipeline::TextHost::Pipeline(host),
        )
        .await?;
        match result {
            GalgameTextRunResult::Script(script) => Ok(script),
            _ => Err(AppError::ConfigError(
                "Galgame Worker 返回了非剧本结果".into(),
            )),
        }
    }
}

#[async_trait]
impl GalgameSourceSyncPreparationPort for GalgameRpcClient {
    async fn regenerate_scene(
        &self,
        user_id: i64,
        request: GalgameSceneRegenerationRequest,
        host: &dyn GalgameSourceSyncHostPort,
    ) -> Result<GalgameSceneRegenerationPlan, AppError> {
        let result = pipeline::run(
            self,
            user_id,
            GalgameTextRunRequest::RegenerateScene(request),
            pipeline::TextHost::SourceSync(host),
        )
        .await?;
        match result {
            GalgameTextRunResult::RegeneratedScene(plan) => Ok(plan),
            _ => Err(AppError::ConfigError(
                "Galgame Worker 返回了非源同步结果".into(),
            )),
        }
    }
}

#[async_trait]
impl GalgameAssetPlanApplicationPort for GalgameRpcClient {
    async fn asset_plan(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<Option<GalgameAssetPlan>, AppError> {
        self.command(user_id, project_id, GalgameRecordCommand::ReadAssetPlan)
            .await
    }

    async fn plan(&self, user_id: i64, project_id: i64) -> Result<GalgameAssetPlan, AppError> {
        self.command(user_id, project_id, GalgameRecordCommand::PlanAssets)
            .await
    }
}

#[async_trait]
impl GalgameScriptApplicationPort for GalgameRpcClient {
    async fn script(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<Option<GalgameScriptDetail>, AppError> {
        self.command(user_id, project_id, GalgameRecordCommand::Script)
            .await
    }

    async fn update_line(
        &self,
        user_id: i64,
        project_id: i64,
        input: UpdateGalgameLineInput,
    ) -> Result<GalgameLine, AppError> {
        self.script_edit(user_id, project_id, GalgameScriptEdit::UpdateLine(input))
            .await
    }

    async fn insert_line(
        &self,
        user_id: i64,
        project_id: i64,
        input: InsertGalgameLineInput,
    ) -> Result<GalgameLine, AppError> {
        self.script_edit(user_id, project_id, GalgameScriptEdit::InsertLine(input))
            .await
    }

    async fn update_scene(
        &self,
        user_id: i64,
        project_id: i64,
        input: UpdateGalgameSceneInput,
    ) -> Result<GalgameScene, AppError> {
        self.script_edit(user_id, project_id, GalgameScriptEdit::UpdateScene(input))
            .await
    }

    async fn delete_line(
        &self,
        user_id: i64,
        project_id: i64,
        input: DeleteGalgameLineInput,
    ) -> Result<(), AppError> {
        self.script_edit(user_id, project_id, GalgameScriptEdit::DeleteLine(input))
            .await
    }

    async fn reorder_lines(
        &self,
        user_id: i64,
        project_id: i64,
        input: ReorderGalgameLinesInput,
    ) -> Result<Vec<GalgameLine>, AppError> {
        self.script_edit(user_id, project_id, GalgameScriptEdit::ReorderLines(input))
            .await
    }

    async fn update_choices(
        &self,
        user_id: i64,
        project_id: i64,
        input: UpdateGalgameChoicesInput,
    ) -> Result<Vec<GalgameChoice>, AppError> {
        self.script_edit(user_id, project_id, GalgameScriptEdit::UpdateChoices(input))
            .await
    }
}

#[async_trait]
impl GalgameStoryGraphMutationApplicationPort for GalgameRpcClient {
    async fn save(
        &self,
        user_id: i64,
        project_id: i64,
        input: SaveGalgameStoryGraphInput,
    ) -> Result<StoryGraph, AppError> {
        self.command(
            user_id,
            project_id,
            GalgameRecordCommand::SaveStoryGraph(input),
        )
        .await
    }

    async fn runtime_state(
        &self,
        user_id: i64,
        project_id: i64,
        input: GetGalgameStoryRuntimeInput,
    ) -> Result<Option<GalgameStoryRuntimeView>, AppError> {
        self.command(
            user_id,
            project_id,
            GalgameRecordCommand::StoryRuntimeState(input),
        )
        .await
    }

    async fn start_runtime(
        &self,
        user_id: i64,
        project_id: i64,
        input: StartGalgameStoryRuntimeInput,
    ) -> Result<GalgameStoryRuntimeView, AppError> {
        self.command(
            user_id,
            project_id,
            GalgameRecordCommand::StartStoryRuntime(input),
        )
        .await
    }

    async fn advance_runtime(
        &self,
        user_id: i64,
        project_id: i64,
        input: AdvanceGalgameStoryRuntimeInput,
    ) -> Result<GalgameStoryRuntimeView, AppError> {
        self.command(
            user_id,
            project_id,
            GalgameRecordCommand::AdvanceStoryRuntime(input),
        )
        .await
    }
}

#[async_trait]
impl GalgameExportApplicationPort for GalgameRpcClient {
    async fn export_galgame_webgal(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<ExportFileData, AppError> {
        self.command(user_id, project_id, GalgameRecordCommand::ExportWebgal)
            .await
    }
}
