use a4n_db::workflow::{
    CompletedLlmCallCheckpoint, CompletedLlmCallCheckpointInput, UpsertWorkflowRunInput,
    recent_custom_outputs, save_completed_llm_call_checkpoint, upsert_workflow_run,
};
use serde_json::json;

#[tokio::test]
async fn custom_output_context_reads_json_storage_and_keeps_project_scope() {
    let connection = a4n_migration::test_support::connect_test_database().await;
    a4n_test_support::database::ensure_test_user(&connection, 1).await;
    let database = a4n_db::DbHandle::new(std::sync::Arc::new(connection.clone()));
    let mut projects = Vec::new();
    for index in 0..2 {
        let project = a4n_db::project::create_canvas_project_record(
            &connection,
            1,
            a4n_db::project::CreateCanvasProjectParams {
                title: format!("自定义输出 {index}"),
                description: String::new(),
            },
        )
        .await
        .unwrap();
        let run = upsert_workflow_run(
            &connection,
            UpsertWorkflowRunInput {
                business_key: format!("custom-output:{}", project.id),
                workflow_kind: "custom-output-test".into(),
                project_id: Some(project.id),
                root_project_id: Some(project.id),
                source_snapshot_id: None,
                scope_table: None,
                scope_id: None,
                chapter_id: None,
                mode: None,
                input_fingerprint_json: None,
                status: "running".into(),
                current_step_key: None,
                active_task_id: None,
                can_resume: true,
                resume_block_reason: None,
                error_message: None,
            },
        )
        .await
        .unwrap();
        save_completed_llm_call_checkpoint(&database, CompletedLlmCallCheckpointInput {
            workflow_run_id:run.id,call_key:"custom-stage".into(),call_order:1,input_fingerprint_json:json!({"source":index}),
            checkpoint:CompletedLlmCallCheckpoint {
                parsed_output:json!({"id":index+1}),response_content:json!({"id":index+1}).to_string(),
                usage:None,finish_reason:Some("stop".into()),artifacts_json:Some(json!({
                    "custom_output":{"model_output":{"自定义字段":{"值":index,"保留数组":[1,2]}}}
                })),
            },
        }).await.unwrap();
        projects.push((project.id, run.id));
    }
    for (index, (project_id, run_id)) in projects.into_iter().enumerate() {
        let values = recent_custom_outputs(&database, project_id).await.unwrap();
        assert_eq!(values.len(), 1);
        assert_eq!(values[0]["workflow_run_id"], run_id);
        assert_eq!(values[0]["call_key"], "custom-stage");
        assert_eq!(values[0]["output"]["自定义字段"]["值"], index);
        assert_eq!(values[0]["output"]["自定义字段"]["保留数组"], json!([1, 2]));
    }
}
