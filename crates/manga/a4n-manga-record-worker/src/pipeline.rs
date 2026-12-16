use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

const WORKFLOW_STATUS_BINDING_READ_ATTEMPTS: usize = 12;
const WORKFLOW_STATUS_BINDING_READ_DELAY: Duration = Duration::from_millis(50);

use a4n_api_contract::{
    generation_tasks::{
        GENERATION_EVENT_SCHEMA_VERSION, GenerationTaskHandle, GenerationTaskStatus,
    },
    manga::MangaPipelineStatusSummary,
};
use a4n_domain::{collaboration::ProjectAccessRole, generation::GenerationLifecycleTask};
use a4n_manga_record_worker_contract::{
    MANGA_PIPELINE_STATUS_OPERATION, MANGA_PIPELINE_STATUSES_OPERATION, MangaChapterInput,
    MangaPipelineStatusesInput,
};
use a4n_worker_contract::WorkerEnvelope;

use super::{
    WorkerState,
    access::verify_manga_access,
    protocol::{WorkerFailure, manga_error, validate_request},
};

impl WorkerState {
    pub(super) async fn pipeline_status(
        &self,
        request: WorkerEnvelope<MangaChapterInput>,
    ) -> Result<MangaPipelineStatusSummary, WorkerFailure> {
        validate_request(&request, MANGA_PIPELINE_STATUS_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        let input = request.payload;
        let mut statuses = self
            .pipeline_statuses_for(user_id, input.project_id, &[input.chapter_id])
            .await?;
        statuses
            .pop()
            .ok_or_else(|| WorkerFailure::invalid_request("章节状态列表为空"))
    }

    pub(super) async fn pipeline_statuses(
        &self,
        request: WorkerEnvelope<MangaPipelineStatusesInput>,
    ) -> Result<Vec<MangaPipelineStatusSummary>, WorkerFailure> {
        validate_request(&request, MANGA_PIPELINE_STATUSES_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        let input = request.payload;
        self.pipeline_statuses_for(user_id, input.project_id, &input.chapter_ids)
            .await
    }

    async fn pipeline_statuses_for(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_ids: &[i64],
    ) -> Result<Vec<MangaPipelineStatusSummary>, WorkerFailure> {
        WorkerFailure::require_positive_id(project_id, "project_id")?;
        verify_manga_access(
            self.database.executor(),
            project_id,
            user_id,
            ProjectAccessRole::Viewer,
        )
        .await?;
        if chapter_ids.is_empty() {
            return Err(WorkerFailure::invalid_request("chapter_ids 不能为空"));
        }
        if chapter_ids.len() > 200 {
            return Err(WorkerFailure::invalid_request(
                "chapter_ids 最多支持 200 个章节",
            ));
        }
        let mut seen = HashSet::with_capacity(chapter_ids.len());
        for chapter_id in chapter_ids {
            WorkerFailure::require_positive_id(*chapter_id, "chapter_id")?;
            if !seen.insert(*chapter_id) {
                return Err(WorkerFailure::invalid_request(format!(
                    "chapter_id 重复: {chapter_id}"
                )));
            }
        }

        let mut summaries = chapter_ids
            .iter()
            .copied()
            .map(|chapter_id| (chapter_id, empty_pipeline_status(chapter_id)))
            .collect::<HashMap<_, _>>();
        let (prompt_statuses, runs, active_tasks) = tokio::try_join!(
            async {
                a4n_db::manga::manga_page_prompt_statuses_by_chapters(
                    self.database.connection(),
                    project_id,
                    chapter_ids,
                )
                .await
                .map_err(manga_error)
            },
            async {
                a4n_db::workflow::list_workflow_runs(
                    self.database.connection(),
                    a4n_db::workflow::ListWorkflowRunsInput {
                        project_id: Some(project_id),
                        chapter_id: None,
                        chapter_ids: Some(chapter_ids.to_vec()),
                        workflow_kind: Some("manga_pipeline".to_string()),
                        status: None,
                        resumable_only: None,
                        limit: None,
                    },
                )
                .await
                .map_err(a4n_worker_db_adapter::map_workflow_read_error_as_invalid_request)
            },
            async {
                a4n_db::generation::active_generation_tasks_for_project(
                    self.database.connection(),
                    project_id,
                )
                .await
                .map_err(a4n_worker_db_adapter::map_database_error)
            },
        )?;
        let mut active_handles = active_tasks
            .into_iter()
            .map(generation_task_handle)
            .collect::<Result<HashMap<_, _>, _>>()?;
        for (chapter_id, prompt_id, status) in prompt_statuses {
            let summary = summaries.get_mut(&chapter_id).ok_or_else(|| {
                WorkerFailure::invalid_request(format!("批量状态返回未知章节: {chapter_id}"))
            })?;
            match status.as_str() {
                "pending" => summary.pending += 1,
                "generating" => summary.generating += 1,
                "completed" => summary.completed += 1,
                "failed" => summary.failed += 1,
                "cancelled" => summary.cancelled += 1,
                status => {
                    return Err(WorkerFailure::invalid_request(format!(
                        "漫画页面提示词 #{} 包含未知状态: {status}",
                        prompt_id
                    )));
                }
            }
        }

        let mut latest_runs = HashMap::new();
        for run in runs {
            let chapter_id = run.chapter_id.ok_or_else(|| {
                WorkerFailure::invalid_request("漫画流水线 workflow 缺少 chapter_id")
            })?;
            latest_runs.entry(chapter_id).or_insert(run);
        }
        let runs_to_resolve = latest_runs
            .iter()
            .map(|(chapter_id, run)| (*chapter_id, run.clone()))
            .collect::<Vec<_>>();
        for (chapter_id, mut run) in runs_to_resolve {
            let mut resolved = false;
            for binding_attempt in 0..WORKFLOW_STATUS_BINDING_READ_ATTEMPTS {
                if run.status != "running" {
                    resolved = true;
                    break;
                }
                let Some(task_id) = run.active_task_id.clone() else {
                    let latest = a4n_db::workflow::workflow_run_summary_by_id(
                        self.database.connection(),
                        run.id,
                    )
                    .await
                    .map_err(a4n_worker_db_adapter::map_workflow_read_error_as_invalid_request)?;
                    if latest.status != run.status || latest.active_task_id != run.active_task_id {
                        run = latest;
                        latest_runs.insert(chapter_id, run.clone());
                        continue;
                    }
                    if binding_attempt + 1 < WORKFLOW_STATUS_BINDING_READ_ATTEMPTS {
                        tokio::time::sleep(WORKFLOW_STATUS_BINDING_READ_DELAY).await;
                        continue;
                    }
                    return Err(WorkerFailure::invalid_request(format!(
                        "漫画 workflow {} 缺少活动 Generation Task",
                        run.id
                    )));
                };
                if active_handles.contains_key(&task_id) {
                    resolved = true;
                    break;
                }
                let checkpoint = match a4n_db::generation::load_generation_task_checkpoint(
                    self.database.connection(),
                    &task_id,
                )
                .await
                {
                    Ok(checkpoint) => checkpoint,
                    Err(error) => {
                        let latest = a4n_db::workflow::workflow_run_summary_by_id(
                            self.database.connection(),
                            run.id,
                        )
                        .await
                        .map_err(
                            a4n_worker_db_adapter::map_workflow_read_error_as_invalid_request,
                        )?;
                        if latest.status != run.status
                            || latest.active_task_id != run.active_task_id
                        {
                            run = latest;
                            latest_runs.insert(chapter_id, run.clone());
                            continue;
                        }
                        if binding_attempt + 1 < WORKFLOW_STATUS_BINDING_READ_ATTEMPTS {
                            tokio::time::sleep(WORKFLOW_STATUS_BINDING_READ_DELAY).await;
                            continue;
                        }
                        return Err(WorkerFailure::unavailable(error.to_string()));
                    }
                };
                if (checkpoint.project_id != Some(project_id)
                    && checkpoint.root_project_id != Some(project_id))
                    || checkpoint.workflow_run_id != Some(run.id)
                {
                    let latest = a4n_db::workflow::workflow_run_summary_by_id(
                        self.database.connection(),
                        run.id,
                    )
                    .await
                    .map_err(a4n_worker_db_adapter::map_workflow_read_error_as_invalid_request)?;
                    if latest.status != run.status || latest.active_task_id != run.active_task_id {
                        run = latest;
                        latest_runs.insert(chapter_id, run.clone());
                        continue;
                    }
                    if binding_attempt + 1 < WORKFLOW_STATUS_BINDING_READ_ATTEMPTS {
                        tokio::time::sleep(WORKFLOW_STATUS_BINDING_READ_DELAY).await;
                        continue;
                    }
                    return Err(WorkerFailure::unavailable(format!(
                        "漫画 workflow {} 与 Generation Task {task_id} 的归属不一致",
                        run.id
                    )));
                }
                let attempt = u32::try_from(checkpoint.attempt).map_err(|_| {
                    WorkerFailure::invalid_request(format!(
                        "Generation Task {task_id} 的 attempt 无效: {}",
                        checkpoint.attempt
                    ))
                })?;
                active_handles.insert(
                    task_id.clone(),
                    generation_task_handle_parts(task_id, attempt, &checkpoint.status)?,
                );
                resolved = true;
                break;
            }
            if run.status != "running" {
                resolved = true;
            }
            if !resolved {
                return Err(WorkerFailure::unavailable(format!(
                    "漫画 workflow {} 在任务绑定读取期间持续变化",
                    run.id
                )));
            }
        }
        let run_ids = latest_runs.values().map(|run| run.id).collect::<Vec<_>>();
        let checkpoints = a4n_db::workflow::workflow_checkpoint_statuses_for_runs(
            self.database.connection(),
            &run_ids,
        )
        .await
        .map_err(a4n_worker_db_adapter::map_workflow_read_error_as_invalid_request)?;
        let completed_checkpoint_runs = checkpoints
            .into_iter()
            .filter_map(|(run_id, status)| (status == "completed").then_some(run_id))
            .collect::<HashSet<_>>();
        let checkpoint_chapter_ids = latest_runs
            .iter()
            .filter_map(|(chapter_id, run)| {
                completed_checkpoint_runs
                    .contains(&run.id)
                    .then_some(*chapter_id)
            })
            .collect::<Vec<_>>();
        let (asset_project_id, root_project_id) =
            a4n_db::project::project_or_derived_family_access_ids(
                self.database.connection(),
                project_id,
            )
            .await
            .map_err(a4n_worker_db_adapter::map_project_family_db_error)?;
        let mut asset_project_ids = vec![asset_project_id];
        if let Some(root_project_id) = root_project_id {
            asset_project_ids.push(root_project_id);
        }
        let (sources, character_portraits) = tokio::try_join!(
            async {
                a4n_db::project::chapter_manga_sources_by_ids(
                    self.database.connection(),
                    project_id,
                    &checkpoint_chapter_ids,
                    false,
                )
                .await
                .map_err(a4n_worker_db_adapter::map_project_family_db_error)
            },
            async {
                if checkpoint_chapter_ids.is_empty() {
                    Ok(Vec::new())
                } else {
                    a4n_db::project::manga_character_portrait_refs(
                        self.database.connection(),
                        project_id,
                    )
                    .await
                    .map_err(a4n_worker_db_adapter::map_project_family_db_error)
                }
            },
        )?;
        let sources_by_chapter = sources
            .into_iter()
            .map(|source| (source.chapter_id, source))
            .collect::<HashMap<_, _>>();
        for chapter_id in chapter_ids {
            let Some(run) = latest_runs.get(chapter_id) else {
                continue;
            };
            let summary = summaries.get_mut(chapter_id).ok_or_else(|| {
                WorkerFailure::invalid_request(format!("批量状态返回未知章节: {chapter_id}"))
            })?;
            summary.pipeline_status = Some(run.status.clone());
            summary.stage = run.current_step_key.clone();
            if run.status == "running" {
                let task_id = run.active_task_id.as_deref().ok_or_else(|| {
                    WorkerFailure::invalid_request(format!(
                        "漫画 workflow {} 缺少活动 Generation Task",
                        run.id
                    ))
                })?;
                let handle = active_handles.get(task_id).cloned().ok_or_else(|| {
                    WorkerFailure::unavailable(format!(
                        "漫画 workflow {} 的活动 Generation Task {task_id} 不存在",
                        run.id
                    ))
                })?;
                summary.can_cancel = matches!(
                    handle.status,
                    GenerationTaskStatus::Reserved | GenerationTaskStatus::Running
                );
                summary.task_handle = Some(handle);
            }
            summary.message = run.error_message.clone();
            if let Some(progress) = run.progress.as_ref() {
                summary.current = Some(i32::try_from(progress.current).map_err(|_| {
                    WorkerFailure::invalid_request("漫画流水线 current 超出 i32 范围")
                })?);
                summary.total = Some(i32::try_from(progress.total).map_err(|_| {
                    WorkerFailure::invalid_request("漫画流水线 total 超出 i32 范围")
                })?);
                if summary.message.is_none() {
                    summary.message = Some(progress.message.clone());
                }
            }
            summary.has_checkpoint = completed_checkpoint_runs.contains(&run.id);
            if summary.has_checkpoint {
                let source = sources_by_chapter
                    .get(chapter_id)
                    .ok_or_else(|| WorkerFailure::not_found(format!("章节不存在: {chapter_id}")))?;
                let available_reference_images =
                    a4n_db::video::read_models::video_reference_candidate_image_records(
                        self.database.connection(),
                        &asset_project_ids,
                        source.chapter_id,
                    )
                    .await
                    .map_err(a4n_worker_db_adapter::map_database_error)?;
                let available_reference_images = serde_json::json!(
                    available_reference_images
                        .iter()
                        .map(|image| (
                            image.id,
                            &image.image_type,
                            &image.file_path,
                            &image.prompt,
                            &image.metadata_json,
                        ))
                        .collect::<Vec<_>>()
                );
                let run_stage = run
                    .input_fingerprint_json
                    .as_ref()
                    .and_then(|fingerprint| fingerprint.get("run_stage"))
                    .map(|stage| serde_json::from_value(stage.clone()))
                    .transpose()
                    .map_err(|error| {
                        WorkerFailure::invalid_request(format!(
                            "漫画 workflow {} 的阶段指纹无效: {error}",
                            run.id
                        ))
                    })?;
                let current_fingerprint =
                    a4n_manga_core::manga_pipeline_fingerprint_with_reference_images(
                        &source.content,
                        &character_portraits,
                        available_reference_images,
                        run_stage,
                    );
                summary.checkpoint_valid =
                    run.input_fingerprint_json.as_ref() == Some(&current_fingerprint);
            }
            summary.can_resume = run.can_resume
                && summary.checkpoint_valid
                && matches!(run.status.as_str(), "failed" | "cancelled" | "interrupted");
        }
        chapter_ids
            .iter()
            .map(|chapter_id| {
                summaries.remove(chapter_id).ok_or_else(|| {
                    WorkerFailure::invalid_request(format!("批量状态缺少章节: {chapter_id}"))
                })
            })
            .collect()
    }
}

fn empty_pipeline_status(chapter_id: i64) -> MangaPipelineStatusSummary {
    MangaPipelineStatusSummary {
        chapter_id,
        pending: 0,
        generating: 0,
        completed: 0,
        failed: 0,
        cancelled: 0,
        pipeline_status: None,
        stage: None,
        current: None,
        total: None,
        message: None,
        task_handle: None,
        can_cancel: false,
        can_resume: false,
        has_checkpoint: false,
        checkpoint_valid: false,
    }
}

fn generation_task_handle(
    task: GenerationLifecycleTask,
) -> Result<(String, GenerationTaskHandle), WorkerFailure> {
    let task_id = task.task_id;
    let handle = generation_task_handle_parts(task_id.clone(), task.attempt, &task.status)?;
    Ok((task_id, handle))
}

fn generation_task_handle_parts(
    task_id: String,
    attempt: u32,
    status: &str,
) -> Result<GenerationTaskHandle, WorkerFailure> {
    let status = match status {
        "reserved" => GenerationTaskStatus::Reserved,
        "running" => GenerationTaskStatus::Running,
        "finalizing" => GenerationTaskStatus::Finalizing,
        "cancelling" => GenerationTaskStatus::Cancelling,
        "completed" => GenerationTaskStatus::Completed,
        "failed" => GenerationTaskStatus::Failed,
        "cancelled" => GenerationTaskStatus::Cancelled,
        "interrupted" => GenerationTaskStatus::Interrupted,
        status => {
            return Err(WorkerFailure::invalid_request(format!(
                "Generation Task {task_id} 包含未知状态: {status}"
            )));
        }
    };
    Ok(GenerationTaskHandle {
        event_schema_version: GENERATION_EVENT_SCHEMA_VERSION,
        task_id,
        attempt,
        status,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_task_handle_keeps_attempt_and_active_status() {
        let (task_id, handle) = generation_task_handle(GenerationLifecycleTask {
            task_id: "f4b4b4ad-5437-4ce2-a7e5-c508df1a4bb0".into(),
            attempt: 3,
            status: "running".into(),
        })
        .unwrap();

        assert_eq!(task_id, handle.task_id);
        assert_eq!(handle.attempt, 3);
        assert_eq!(handle.status, GenerationTaskStatus::Running);
        assert_eq!(handle.event_schema_version, GENERATION_EVENT_SCHEMA_VERSION);
    }

    #[test]
    fn generation_task_handle_rejects_unknown_persisted_status() {
        let error = generation_task_handle(GenerationLifecycleTask {
            task_id: "f4b4b4ad-5437-4ce2-a7e5-c508df1a4bb0".into(),
            attempt: 1,
            status: "working".into(),
        })
        .unwrap_err();

        assert!(error.message().contains("未知状态"));
    }
}
