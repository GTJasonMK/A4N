use a4n_canvas_record_worker_contract::{
    CanvasArtifactResult,
    text_node::{ApplyCanvasTextArtifactInput, CanvasTextArtifactAction},
};
use a4n_db::{
    TransactionTrait,
    canvas::CanvasNodeArtifactUpdateInput,
    generation::{
        GENERATION_SPEC_TARGET_ENTITY_KIND_CANVAS_NODE, GENERATION_SPEC_TARGET_KIND_CANVAS_PROMPT,
    },
    workflow,
};
use a4n_domain::{
    CanvasNodeRefKind,
    canvas::{CanvasPromptArtifactUpsertInput, FreeformCanvasGenerationSpecUpsertInput},
    project::ProjectSourceMode,
    workflow::{WORKFLOW_STATUS_COMPLETED, WORKFLOW_STATUS_RUNNING},
};
use a4n_worker_db_adapter::{
    map_collaboration_db_error_preserving_internal, map_database_error, map_project_mutation_error,
    map_workflow_read_error_as_conflict,
};
use serde_json::{Value, json};

use super::{CanvasRecordWorker, ProjectAccessRole, WorkerFailure};
use crate::{artifact_checkpoint::active_canvas_artifact_step, canvas_db_error};

impl CanvasRecordWorker {
    pub async fn apply_text_artifact(
        &self,
        user_id: i64,
        input: ApplyCanvasTextArtifactInput,
    ) -> Result<CanvasArtifactResult, WorkerFailure> {
        let target = input.target;
        let tx = self
            .state
            .database
            .connection()
            .begin()
            .await
            .map_err(map_database_error)?;
        a4n_db::collaboration::verify_project_permission(
            &tx,
            target.project_id,
            user_id,
            ProjectAccessRole::Editor,
        )
        .await
        .map_err(map_collaboration_db_error_preserving_internal)?;
        a4n_db::generation::require_project_lifecycle_active(&tx, user_id, target.project_id)
            .await
            .map_err(|error| WorkerFailure::conflict(error.to_string()))?;
        let active =
            active_canvas_artifact_step(&tx, target, input.workflow_run_id, input.graph_version)
                .await?;
        if active.current_step_key != active.step_key {
            return Err(WorkerFailure::conflict(
                "画布文本产物必须由当前运行节点保存",
            ));
        }
        let step = active.input;
        let begin_model = matches!(input.action, CanvasTextArtifactAction::BeginModel);
        let (kind, label, source, params, result) = if step.get("prompt_text").is_some() {
            if begin_model {
                return Err(WorkerFailure::invalid_request(
                    "RenderTextNode 没有模型调用阶段",
                ));
            }
            let kind = text_field(&step, "prompt_kind")?;
            let text = text_field(&step, "prompt_text")?;
            (
                kind,
                "RenderTextNode",
                json!({"prompt_text": text, "source_node_ids": step["source_node_ids"]}),
                json!({"workflow": "render_prompt", "prompt_kind": kind, "node_config": input.node_config}),
                Some((text.to_string(), None)),
            )
        } else {
            let kind = text_field(&step, "output_kind")?;
            let instruction = text_field(&step, "instruction")?;
            let context = text_field(&step, "source_context")?;
            let result = if begin_model {
                None
            } else {
                let call_key = format!("{}:llm_transform", active.step_key);
                let checkpoint = workflow::workflow_checkpoint_summary_by_step_in(
                    &tx,
                    input.workflow_run_id,
                    &call_key,
                )
                .await
                .map_err(map_workflow_read_error_as_conflict)?
                .filter(|checkpoint| checkpoint.status == WORKFLOW_STATUS_COMPLETED)
                .and_then(|checkpoint| checkpoint.checkpoint_json)
                .ok_or_else(|| WorkerFailure::conflict("画布文本产物缺少已完成的模型检查点"))?;
                let text = text_field(&checkpoint["parsed_output"], "text")?.to_string();
                Some((text, Some(checkpoint)))
            };
            (
                kind,
                "LlmTextNode",
                json!({
                    "prompt_definition": step["prompt_definition"], "user_prompt": format!("指令：{instruction}\n\n输入：\n{context}"),
                    "source_node_ids": step["source_node_ids"],
                }),
                json!({"workflow": "llm_transform", "output_kind": kind, "config_id": step["config_id"],
                 "node_config": input.node_config}),
                result,
            )
        };
        let project = a4n_db::project::project_by_id_record(&tx, target.project_id)
            .await
            .map_err(map_project_mutation_error)?
            .ok_or_else(|| {
                WorkerFailure::not_found(format!("项目不存在: {}", target.project_id))
            })?;
        if project.source_mode().map_err(|error| {
            WorkerFailure::invalid_request(format!("项目 {}: {error}", project.id))
        })? != ProjectSourceMode::Freeform
        {
            return Err(WorkerFailure::invalid_request(format!(
                "{label} 当前只支持 freeform 视频项目"
            )));
        }
        let generation_spec_id = a4n_db::canvas::upsert_freeform_canvas_generation_spec_record(&tx,
            FreeformCanvasGenerationSpecUpsertInput {
                project_id: target.project_id, target_entity_id: target.node_id,
                canvas_text_asset_id: step["canvas_text_asset_id"].as_i64(),
                target_kind: GENERATION_SPEC_TARGET_KIND_CANVAS_PROMPT.into(),
                target_entity_kind: GENERATION_SPEC_TARGET_ENTITY_KIND_CANVAS_NODE.into(),
                status: if begin_model { WORKFLOW_STATUS_RUNNING } else { WORKFLOW_STATUS_COMPLETED }.into(),
                params_json: json!({"canvas_graph_id": target.graph_id, "canvas_node_id": target.node_id,
                    "source_material": source, "params": params}),
            }).await.map_err(canvas_db_error)?;
        let artifacts = if let Some((prompt_text, checkpoint)) = result {
            let artifact = a4n_db::canvas::upsert_canvas_prompt_artifact_record(
                &tx,
                CanvasPromptArtifactUpsertInput {
                    generation_spec_id,
                    prompt_kind: kind.to_string(),
                    prompt_text,
                },
            )
            .await
            .map_err(canvas_db_error)?;
            let mut artifacts = json!({"canvas_runtime_result": true, "data_type": "text", "text": artifact.prompt_text,
                "generation_spec_id": generation_spec_id, "prompt_artifact_id": artifact.id, "prompt_kind": artifact.prompt_kind});
            if let Some(checkpoint) = checkpoint {
                artifacts["llm_finish_reason"] = checkpoint["finish_reason"].clone();
                artifacts["llm_usage"] = checkpoint["usage"].clone();
            }
            a4n_db::canvas::update_canvas_node_artifact_record(
                &tx,
                CanvasNodeArtifactUpdateInput {
                    node_id: target.node_id,
                    expected_graph_version: input.graph_version,
                    ref_type: CanvasNodeRefKind::PromptArtifact.to_string(),
                    ref_id: artifact.id,
                    config_patch: artifacts.clone(),
                },
            )
            .await
            .map_err(canvas_db_error)?;
            Some(artifacts)
        } else {
            None
        };
        tx.commit().await.map_err(map_database_error)?;
        Ok(CanvasArtifactResult {
            generation_spec_id,
            artifacts,
        })
    }
}

fn text_field<'a>(value: &'a Value, field: &str) -> Result<&'a str, WorkerFailure> {
    value
        .get(field)
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .ok_or_else(|| WorkerFailure::conflict(format!("画布文本节点检查点缺少 {field}")))
}
