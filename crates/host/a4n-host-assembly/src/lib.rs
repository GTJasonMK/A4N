//! Host-side composition root for Runtime and Orchestrator.
//!
//! This crate owns construction only. HTTP routing, Tauri commands, and domain
//! behavior remain in their respective owners.

#[cfg(test)]
mod media_lifecycle_tests;
mod rpc;
mod task_queue;

use std::collections::HashSet;
use std::sync::Arc;

use a4n_api_contract::workflow::WorkflowLifecycleApplicationPort;
use a4n_error::AppError;
use a4n_orchestrator::OrchestratorContext;
use a4n_runtime::{
    AgentApplicationPorts, AppState, ApplicationPorts, CanvasApplicationPorts,
    ExternalImportApplicationPorts, GalgameApplicationPorts, MangaApplicationPorts,
    RuntimeBootstrap, RuntimeProfile, RuntimeRole, VideoApplicationPorts,
};
use a4n_task_runtime::persistent::PersistentTaskQueue;
use rpc::{
    AgentRpcClient, AssetGraphRpcClient, CanvasRpcClient, GalgameRpcClient, ImportReviewRpcClient,
    MangaRpcClient, SourceSnapshotRpcClient, VideoMediaRpcClient,
    VideoPromptMutationApplicationAdapter, VideoRpcClient,
};
macro_rules! selected_port {
    ($client:expr, $trait:path, $capability:literal) => {{
        match $client {
            Some(client) => client as Arc<dyn $trait>,
            None => return Err($crate::missing_worker_configuration($capability)),
        }
    }};
}

fn missing_worker_configuration(capability: &str) -> AppError {
    AppError::ConfigError(format!(
        "功能包 {capability} 的必需 Worker 未纳入 Host 装配"
    ))
}

fn worker_client<T>(
    bootstrap: &RuntimeBootstrap,
    worker_name: &'static str,
    factory: impl FnOnce() -> T,
) -> Option<Arc<T>> {
    // shortcut: typed Worker Client crates remain compile dependencies until
    // the manifest RPC registry replaces these adapters.
    worker_client_if(bootstrap.worker_enabled(worker_name), factory)
}

fn worker_client_if<T>(enabled: bool, factory: impl FnOnce() -> T) -> Option<Arc<T>> {
    enabled.then(|| Arc::new(factory()))
}

pub async fn initialize_runtime(
    config: a4n_config::app_config::AppConfig,
    runtime_profile: RuntimeProfile,
    runtime_role: RuntimeRole,
) -> Result<AppState, AppError> {
    initialize_runtime_with_ports(config, runtime_profile, runtime_role, |_| {}).await
}

/// Binds Runtime application adapters before startup uses them.
pub async fn initialize_runtime_with_ports(
    config: a4n_config::app_config::AppConfig,
    runtime_profile: RuntimeProfile,
    runtime_role: RuntimeRole,
    configure_ports: impl FnOnce(&mut ApplicationPorts),
) -> Result<AppState, AppError> {
    let bootstrap = RuntimeBootstrap::prepare(config, runtime_profile, runtime_role).await?;
    let task_queue = Arc::new(PersistentTaskQueue::new(bootstrap.database()).await?);
    let task_queue_application =
        Arc::new(task_queue::TaskQueueApplication::new(task_queue.clone()));
    let novel_planning_worker = worker_client(&bootstrap, "novel-planning-worker", || {
        a4n_novel_planning_worker_client::NovelPlanningWorkerClient::from_env()
    });
    let novel_planning_publication: Arc<
        dyn a4n_api_contract::shooting_script::ShootingScriptRecordMutationApplicationPort,
    > = selected_port!(
        novel_planning_worker.clone(),
        a4n_api_contract::shooting_script::ShootingScriptRecordMutationApplicationPort,
        "novel-management"
    );
    let mut provider_runtime = None;
    let agent_rpc = Arc::new(AgentRpcClient::from_registry(bootstrap.package_workers()));
    let video_rpc = Arc::new(VideoRpcClient::from_registry(bootstrap.package_workers()));
    let orchestrator = Arc::new(OrchestratorContext::bootstrap(
        bootstrap.database(),
        bootstrap.prompt_client()?,
        a4n_runtime::host_api::prompt_records::prompt_context_source(),
        bootstrap.service_manager(),
        bootstrap.config().clone(),
        bootstrap.event_bus(),
        bootstrap.task_manager(),
        bootstrap.rag_store(),
        task_queue,
        bootstrap.document_export_renderer()?,
        novel_planning_publication,
        agent_rpc.clone(),
        video_rpc.clone(),
        |provider_port| {
            let (provider_facade, llm, embedding) = bootstrap.create_provider(provider_port)?;
            provider_runtime = Some(provider_facade);
            Ok((llm, embedding))
        },
    )?);
    let video_prompt_mutation_application = Arc::new(VideoPromptMutationApplicationAdapter::new(
        video_rpc.clone(),
        orchestrator.clone(),
    ));
    let auth_application = Arc::new(orchestrator.auth_application());

    let prompt_read_application = orchestrator.clone();
    let prompt_mutation_application = orchestrator.clone();
    let package_read_application = orchestrator.clone();
    let package_mutation_application = orchestrator.clone();
    let rag_search = orchestrator.clone();
    let rag_ingest = orchestrator.clone();
    let artifact_media_worker = artifact_media_worker_for_profile(
        runtime_profile,
        bootstrap.worker_enabled("artifact-media-worker"),
    )?;
    let agent_worker = Some(agent_rpc.clone());
    let blueprint_worker = worker_client(&bootstrap, "blueprint-worker", || {
        a4n_blueprint_worker_client::BlueprintWorkerClient::from_env()
    });
    let outline_worker = worker_client(&bootstrap, "outline-worker", || {
        a4n_outline_worker_client::OutlineWorkerClient::from_env()
    });
    let asset_graph_worker = worker_client(&bootstrap, "asset-graph-worker", || {
        AssetGraphRpcClient::from_catalog()
    });
    let canvas_record_worker = Some(Arc::new(CanvasRpcClient::from_registry(
        bootstrap.package_workers(),
    )));
    let galgame_record_worker =
        Arc::new(GalgameRpcClient::from_registry(bootstrap.package_workers()));
    let foreshadowing_worker = worker_client(&bootstrap, "foreshadowing-worker", || {
        a4n_foreshadowing_worker_client::ForeshadowingWorkerClient::from_env()
    });
    let object_profile_worker = worker_client(&bootstrap, "object-profile-worker", || {
        a4n_object_profile_worker_client::ObjectProfileWorkerClient::from_env()
    });
    let scene_profile_worker = worker_client(&bootstrap, "scene-profile-worker", || {
        a4n_scene_profile_worker_client::SceneProfileWorkerClient::from_env()
    });
    let portrait_worker = worker_client(&bootstrap, "portrait-worker", || {
        a4n_portrait_worker_client::PortraitWorkerClient::from_env()
    });
    let source_snapshot_worker = Some(Arc::new(SourceSnapshotRpcClient::from_registry(
        bootstrap.package_workers(),
    )));
    let profile_material_worker = worker_client(&bootstrap, "profile-material-worker", || {
        a4n_profile_material_worker_client::ProfileMaterialWorkerClient::from_env()
    });
    let project_status_worker = worker_client(&bootstrap, "project-status-worker", || {
        a4n_project_status_worker_client::ProjectStatusWorkerClient::from_env()
    });
    let project_read_worker = worker_client(&bootstrap, "project-read-worker", || {
        a4n_project_read_worker_client::ProjectReadWorkerClient::from_env()
    });
    let import_review_worker = Some(Arc::new(ImportReviewRpcClient::from_registry(
        bootstrap.package_workers(),
    )));
    let inspiration_worker = worker_client(&bootstrap, "inspiration-history-worker", || {
        a4n_inspiration_worker_client::InspirationWorkerClient::from_env()
    });
    let project_access_worker = worker_client(&bootstrap, "project-access-worker", || {
        a4n_project_access_worker_client::ProjectAccessWorkerClient::from_env()
    });
    let project_collaboration_worker =
        worker_client(&bootstrap, "project-collaboration-worker", || {
            a4n_project_collaboration_worker_client::ProjectCollaborationWorkerClient::from_env()
        });
    let admin_worker = worker_client(&bootstrap, "admin-worker", || {
        a4n_admin_worker_client::AdminWorkerClient::from_env()
    });
    let project_mutation_worker = worker_client(&bootstrap, "project-mutation-worker", || {
        a4n_project_mutation_worker_client::ProjectMutationWorkerClient::from_env()
    });
    let chapter_scene_worker = worker_client(&bootstrap, "chapter-scene-worker", || {
        a4n_chapter_scene_worker_client::ChapterSceneWorkerClient::from_env()
    });
    let chapter_content_worker = worker_client(&bootstrap, "chapter-content-worker", || {
        a4n_chapter_content_worker_client::ChapterContentWorkerClient::from_env()
    });
    let chapter_content_sync_application: Arc<
        dyn a4n_api_contract::chapter::ChapterContentSyncApplicationPort,
    > = orchestrator.clone();
    let chapter_content_mutation_application: Arc<
        dyn a4n_api_contract::chapter::ChapterContentMutationApplicationPort,
    > = Arc::new(ChapterContentMutationAdapter {
        worker: chapter_content_worker.clone(),
        sync: chapter_content_sync_application.clone(),
    });
    let workflow_read_worker = worker_client(&bootstrap, "workflow-read-worker", || {
        a4n_workflow_read_worker_client::WorkflowReadWorkerClient::from_env()
    });
    let workflow_lifecycle_worker = worker_client(&bootstrap, "workflow-lifecycle-worker", || {
        a4n_workflow_lifecycle_worker_client::WorkflowLifecycleWorkerClient::from_env()
    });
    let workflow_cancellation_application: Arc<
        dyn a4n_api_contract::workflow::WorkflowCancellationPort,
    > = Arc::new(WorkflowCancellationAdapter {
        lifecycle: workflow_lifecycle_worker.clone(),
        side_effects: orchestrator.clone(),
    });
    let config_read_worker = worker_client(&bootstrap, "config-read-worker", || {
        a4n_config_read_worker_client::ConfigReadWorkerClient::from_env()
    });
    let character_mutation_worker = worker_client(&bootstrap, "character-mutation-worker", || {
        a4n_character_mutation_worker_client::CharacterMutationWorkerClient::from_env()
    });
    let manga_record_worker = Some(Arc::new(MangaRpcClient::from_registry(
        bootstrap.package_workers(),
    )));
    let theme_read_worker = worker_client(&bootstrap, "theme-read-worker", || {
        a4n_theme_read_worker_client::ThemeReadWorkerClient::from_env()
    });
    let artifact_media_publication_application = artifact_media_worker
        .clone()
        .map(|client| client as Arc<dyn a4n_artifact_media_contract::ArtifactMediaPublicationPort>);
    let image_media_reference_application: Arc<
        dyn a4n_api_contract::image::ImageMediaReferencePort,
    > = if let Some(client) = artifact_media_worker.clone() {
        Arc::new(ArtifactMediaImageReferenceAdapter { client })
    } else {
        orchestrator.clone()
    };
    let image_library_read_application: Arc<
        dyn a4n_api_contract::image::ImageLibraryReadApplicationPort,
    > = if let Some(client) = artifact_media_worker.clone() {
        client
    } else {
        orchestrator.clone()
    };
    let image_record_mutation_application: Arc<
        dyn a4n_api_contract::image::ImageRecordMutationApplicationPort,
    > = if let Some(client) = artifact_media_worker.clone() {
        client
    } else {
        orchestrator.clone()
    };
    let image_reference_read_application: Arc<
        dyn a4n_api_contract::image::ImageReferenceReadApplicationPort,
    > = if let Some(client) = artifact_media_worker.clone() {
        client
    } else {
        orchestrator.clone()
    };
    let artifact_media_reference_application = artifact_media_worker
        .map(|client| client as Arc<dyn a4n_artifact_media_contract::ArtifactMediaReferencePort>);
    let mut application_ports = ApplicationPorts {
        generation_task_read_application: orchestrator.clone(),
        generation_task_mutation_application: orchestrator.clone(),
        generation_lifecycle_application: orchestrator.clone(),
        generation_cleanup_application: orchestrator.clone(),
        source_sync_read_application: orchestrator.clone(),
        source_sync_mutation_application: Arc::new(a4n_orchestrator::SourceSyncMutations::new(
            orchestrator.clone(),
            galgame_record_worker.clone(),
        )),
        shooting_script_current_application: selected_port!(
            novel_planning_worker.clone(),
            a4n_api_contract::shooting_script::ShootingScriptCurrentReadApplicationPort,
            "novel-management"
        ),
        shooting_script_unit_progress_application: selected_port!(
            novel_planning_worker.clone(),
            a4n_api_contract::shooting_script::ShootingScriptUnitProgressReadApplicationPort,
            "novel-management"
        ),
        shooting_script_record_mutation_application: selected_port!(
            novel_planning_worker.clone(),
            a4n_api_contract::shooting_script::ShootingScriptRecordMutationApplicationPort,
            "novel-management"
        ),
        shooting_script_generation_application: orchestrator.clone(),
        auth_read_application: auth_application.clone(),
        auth_mutation_application: auth_application,
        admin_read_application: selected_port!(
            admin_worker.clone(),
            a4n_api_contract::admin::AdminReadApplicationPort,
            "platform"
        ),
        model_usage_read_application: orchestrator.clone(),
        admin_mutation_application: selected_port!(
            admin_worker.clone(),
            a4n_api_contract::admin::AdminMutationApplicationPort,
            "platform"
        ),
        notification_application: selected_port!(
            admin_worker,
            a4n_api_contract::notifications::NotificationApplicationPort,
            "platform"
        ),
        project_status_read_application: selected_port!(
            project_status_worker.clone(),
            a4n_api_contract::project::ProjectStatusReadApplicationPort,
            "novel-management"
        ),
        project_status_mutation_application: selected_port!(
            project_status_worker,
            a4n_api_contract::project::ProjectStatusMutationApplicationPort,
            "novel-management"
        ),
        project_collaboration_application: selected_port!(
            project_collaboration_worker,
            a4n_api_contract::collaboration::ProjectCollaborationApplicationPort,
            "platform"
        ),
        project_access_application: selected_port!(
            project_access_worker,
            a4n_api_contract::collaboration::ProjectAccessApplicationPort,
            "platform"
        ),
        project_read_application: selected_port!(
            project_read_worker,
            a4n_api_contract::project::ProjectReadApplicationPort,
            "novel-management"
        ),
        project_source_snapshot_read_application: selected_port!(
            source_snapshot_worker,
            a4n_api_contract::project::ProjectSourceSnapshotReadApplicationPort,
            "lineage-view"
        ),
        project_mutation_application: selected_port!(
            project_mutation_worker.clone(),
            a4n_api_contract::project::ProjectMutationApplicationPort,
            "novel-management"
        ),
        project_text_asset_application: selected_port!(
            project_mutation_worker,
            a4n_api_contract::canvas::ProjectTextAssetApplicationPort,
            "novel-management"
        ),
        project_asset_graph_application: selected_port!(
            asset_graph_worker,
            a4n_api_contract::project::ProjectAssetGraphApplicationPort,
            "novel-management"
        ),
        project_duplication_application: orchestrator.clone(),
        project_family_transfer_application: orchestrator.clone(),
        project_bundle_transfer_application: orchestrator.clone(),
        canvas_project_transfer_application: orchestrator.clone(),
        chapter_scene_read_application: selected_port!(
            chapter_scene_worker.clone(),
            a4n_api_contract::chapter::ChapterSceneReadApplicationPort,
            "novel-management"
        ),
        chapter_scene_mutation_application: selected_port!(
            chapter_scene_worker,
            a4n_api_contract::chapter::ChapterSceneMutationApplicationPort,
            "novel-management"
        ),
        chapter_scene_generation_application: orchestrator.clone(),
        optimize_session_read_application: orchestrator.clone(),
        optimize_agent_tool_application: orchestrator.clone(),
        optimize_session_mutation_application: orchestrator.clone(),
        optimize_patch_application: orchestrator.clone(),
        optimize_patch_preview_application: orchestrator.clone(),
        optimize_analysis_preview_application: orchestrator.clone(),
        optimize_chat_preview_application: orchestrator.clone(),
        optimize_chat_generation_application: orchestrator.clone(),
        optimize_analysis_generation_application: orchestrator.clone(),
        optimize_patch_generation_application: orchestrator.clone(),
        scene_profile_sync_application: orchestrator.clone(),
        cleanup_outbox_application: orchestrator.clone(),
        character_discovery_application: orchestrator.clone(),
        character_profile_sync_application: orchestrator.clone(),
        workflow_read_application: selected_port!(
            workflow_read_worker.clone(),
            a4n_api_contract::workflow::WorkflowReadApplicationPort,
            "platform"
        ),
        workflow_task_lookup_application: selected_port!(
            workflow_read_worker.clone(),
            a4n_api_contract::workflow::WorkflowTaskLookupApplicationPort,
            "platform"
        ),
        task_read_application: selected_port!(
            workflow_read_worker,
            a4n_api_contract::task::TaskReadApplicationPort,
            "platform"
        ),
        task_cancellation_application: task_queue_application.clone(),
        task_queue_stats_application: task_queue_application,
        workflow_cancellation_application,
        object_profile_read_application: selected_port!(
            object_profile_worker.clone(),
            a4n_api_contract::profile::ObjectProfileReadApplicationPort,
            "novel-management"
        ),
        object_profile_mutation_application: selected_port!(
            object_profile_worker,
            a4n_api_contract::profile::ObjectProfileMutationApplicationPort,
            "novel-management"
        ),
        scene_profile_read_application: selected_port!(
            scene_profile_worker.clone(),
            a4n_api_contract::profile::SceneProfileReadApplicationPort,
            "novel-management"
        ),
        scene_profile_mutation_application: selected_port!(
            scene_profile_worker.clone(),
            a4n_api_contract::profile::SceneProfileMutationApplicationPort,
            "novel-management"
        ),
        scene_profile_record_sync_application: selected_port!(
            scene_profile_worker,
            a4n_api_contract::profile::SceneProfileRecordSyncApplicationPort,
            "novel-management"
        ),
        character_profile_overview_read_application: selected_port!(
            character_mutation_worker.clone(),
            a4n_api_contract::character::CharacterProfileOverviewReadApplicationPort,
            "novel-management"
        ),
        character_timeline_read_application: selected_port!(
            character_mutation_worker.clone(),
            a4n_api_contract::character::CharacterTimelineReadApplicationPort,
            "novel-management"
        ),
        character_profile_mutation_application: selected_port!(
            character_mutation_worker.clone(),
            a4n_api_contract::character::CharacterProfileMutationApplicationPort,
            "novel-management"
        ),
        character_profile_timeline_mutation_application: selected_port!(
            character_mutation_worker.clone(),
            a4n_api_contract::character::CharacterProfileTimelineMutationApplicationPort,
            "novel-management"
        ),
        character_profile_attribute_mutation_application: selected_port!(
            character_mutation_worker.clone(),
            a4n_api_contract::character::CharacterProfileAttributeMutationApplicationPort,
            "novel-management"
        ),
        character_profile_attribute_deletion_application: selected_port!(
            character_mutation_worker.clone(),
            a4n_api_contract::character::CharacterProfileAttributeDeletionApplicationPort,
            "novel-management"
        ),
        character_implicit_review_check_application: orchestrator.clone(),
        character_implicit_review_preview_application: orchestrator.clone(),
        character_implicit_review_apply_application: orchestrator.clone(),
        character_implicit_review_read_application: orchestrator.clone(),
        character_profile_deletion_application: selected_port!(
            character_mutation_worker,
            a4n_api_contract::character::CharacterProfileDeletionApplicationPort,
            "novel-management"
        ),
        character_conflict_application: orchestrator.clone(),
        foreshadowing_read_application: selected_port!(
            foreshadowing_worker.clone(),
            a4n_api_contract::profile::ForeshadowingReadApplicationPort,
            "novel-management"
        ),
        foreshadowing_mutation_application: selected_port!(
            foreshadowing_worker,
            a4n_api_contract::profile::ForeshadowingMutationApplicationPort,
            "novel-management"
        ),
        blueprint_read_application: selected_port!(
            blueprint_worker,
            a4n_api_contract::blueprint::BlueprintReadApplicationPort,
            "novel-management"
        ),
        blueprint_generation_preview_application: orchestrator.clone(),
        blueprint_refinement_preview_application: orchestrator.clone(),
        blueprint_generation_application: orchestrator.clone(),
        blueprint_refinement_application: orchestrator.clone(),
        blueprint_mutation_application: orchestrator.clone(),
        chapter_content_read_application: selected_port!(
            chapter_content_worker.clone(),
            a4n_api_contract::chapter::ChapterContentReadApplicationPort,
            "novel-management"
        ),
        chapter_content_mutation_application,
        chapter_content_sync_application,
        chapter_generation_request_preview_application: orchestrator.clone(),
        chapter_generation_rag_preparation_application: orchestrator.clone(),
        chapter_generation_application: orchestrator.clone(),
        outline_read_application: selected_port!(
            outline_worker.clone(),
            a4n_api_contract::outline::OutlineReadApplicationPort,
            "novel-management"
        ),
        outline_mutation_application: selected_port!(
            outline_worker,
            a4n_api_contract::outline::OutlineMutationApplicationPort,
            "novel-management"
        ),
        outline_generation_application: orchestrator.clone(),
        outline_part_generation_preview_application: orchestrator.clone(),
        outline_part_mutation_preview_application: orchestrator.clone(),
        outline_part_chapter_generation_preview_application: orchestrator.clone(),
        outline_batch_part_generation_preview_application: orchestrator.clone(),
        outline_chapter_count_generation_preview_application: orchestrator.clone(),
        outline_chapter_regeneration_preview_application: orchestrator.clone(),
        outline_beat_mapping_preview_application: orchestrator.clone(),
        theme_read_application: selected_port!(
            theme_read_worker.clone(),
            a4n_api_contract::theme::ThemeReadApplicationPort,
            "platform"
        ),
        theme_mutation_application: selected_port!(
            theme_read_worker,
            a4n_api_contract::theme::ThemeMutationApplicationPort,
            "platform"
        ),
        config_read_application: selected_port!(
            config_read_worker.clone(),
            a4n_api_contract::config::ConfigReadApplicationPort,
            "platform"
        ),
        config_mutation_application: selected_port!(
            config_read_worker.clone(),
            a4n_api_contract::config::ConfigMutationApplicationPort,
            "platform"
        ),
        settings_export_application: selected_port!(
            config_read_worker.clone(),
            a4n_api_contract::config::SettingsExportApplicationPort,
            "platform"
        ),
        settings_import_application: selected_port!(
            config_read_worker,
            a4n_api_contract::config::SettingsImportApplicationPort,
            "platform"
        ),
        prompt_read_application,
        prompt_mutation_application,
        agent: AgentApplicationPorts {
            generation_binding_application: selected_port!(agent_worker.clone(), a4n_agent_runtime_contract::AgentGenerationBindingApplicationPort, "agent"),
            generation_cancel_application: selected_port!(agent_worker.clone(), a4n_agent_runtime_contract::AgentGenerationCancelApplicationPort, "agent"),
            workflow_cancel_application: selected_port!(agent_worker.clone(), a4n_agent_runtime_contract::AgentWorkflowCancelApplicationPort, "agent"),
            external_task_wait_application: selected_port!(agent_worker.clone(), a4n_agent_runtime_contract::AgentExternalTaskWaitApplicationPort, "agent"),
            workflow_binding_application: selected_port!(agent_worker.clone(), a4n_agent_runtime_contract::AgentWorkflowBindingApplicationPort, "agent"),
            thread_mutation_application: selected_port!(
                agent_worker.clone(),
                a4n_api_contract::agent::AgentThreadMutationApplicationPort,
                "agent"
            ),
            thread_read_application: selected_port!(
                agent_worker.clone(),
                a4n_api_contract::agent::AgentThreadReadApplicationPort,
                "agent"
            ),
            run_mutation_application: selected_port!(
                agent_worker.clone(),
                a4n_api_contract::agent::AgentRunMutationApplicationPort,
                "agent"
            ),
            run_read_application: selected_port!(
                agent_worker.clone(),
                a4n_api_contract::agent::AgentRunReadApplicationPort,
                "agent"
            ),
            delegation_application: selected_port!(
                agent_worker.clone(),
                a4n_api_contract::agent::AgentDelegationApplicationPort,
                "agent"
            ),
            tool_read_application: selected_port!(
                agent_worker.clone(),
                a4n_api_contract::agent::AgentToolReadApplicationPort,
                "agent"
            ),
            skill_application: selected_port!(
                agent_worker.clone(),
                a4n_api_contract::agent::AgentSkillApplicationPort,
                "agent"
            ),
            event_read_application: selected_port!(
                agent_worker.clone(),
                a4n_api_contract::agent::AgentEventReadApplicationPort,
                "agent"
            ),
            memory_read_application: selected_port!(
                agent_worker.clone(),
                a4n_api_contract::agent::AgentMemoryReadApplicationPort,
                "agent"
            ),
            memory_mutation_application: selected_port!(
                agent_worker.clone(),
                a4n_api_contract::agent::AgentMemoryMutationApplicationPort,
                "agent"
            ),
            approval_application: selected_port!(
                agent_worker.clone(),
                a4n_api_contract::agent::AgentApprovalApplicationPort,
                "agent"
            ),
            resource_access_application: agent_rpc.clone(),
            host_application: agent_rpc,
        },
        canvas: CanvasApplicationPorts {
            read_application: selected_port!(
                canvas_record_worker.clone(),
                a4n_api_contract::canvas::CanvasReadApplicationPort,
                "canvas"
            ),
            mutation_application: selected_port!(
                canvas_record_worker.clone(),
                a4n_api_contract::canvas::CanvasMutationApplicationPort,
                "canvas"
            ),
            text_application: orchestrator.clone(),
            node_worker: selected_port!(
                canvas_record_worker.clone(),
                a4n_canvas_record_worker_contract::CanvasNodeWorkerPort,
                "canvas"
            ),
            image_application: orchestrator.clone(),
            video_application: orchestrator.clone(),
            preview_application: orchestrator.clone(),
            editing_application: orchestrator.clone(),
            result_node_application: orchestrator.clone(),
            image_import_application: orchestrator.clone(),
            video_import_application: orchestrator.clone(),
            video_import_record_application: selected_port!(
                canvas_record_worker.clone(),
                a4n_api_contract::video::CanvasVideoImportApplicationPort,
                "canvas"
            ),
            media_import_authorization: orchestrator.clone(),
            graph_preparation_application: selected_port!(
                canvas_record_worker,
                a4n_canvas_record_worker_contract::CanvasGraphPreparationApplicationPort,
                "canvas"
            ),
            graph_execution_application: orchestrator.clone(),
            graph_failure_application: orchestrator.clone(),
        },
        package_read_application,
        package_mutation_application,
        import_analysis_progress_application: orchestrator.clone(),
        import_analysis_preview_application: orchestrator.clone(),
        import_analysis_generation_application: orchestrator.clone(),
        import_analysis_cancellation_application: orchestrator.clone(),
        import_reverse_preview_application: orchestrator.clone(),
        import_reverse_generation_application: orchestrator.clone(),
        import_reverse_confirmation_application: orchestrator.clone(),
        import_reverse_read_application: orchestrator.clone(),
        chapter_analysis_generation_application: orchestrator.clone(),
        project_fact_feedback_application: orchestrator.clone(),
        chapter_analysis_resume_application: orchestrator.clone(),
        chapter_analysis_generation_preview_application: orchestrator.clone(),
        chapter_analysis_resume_preview_application: orchestrator.clone(),
        external_import: ExternalImportApplicationPorts {
            ingestion_application: orchestrator.clone(),
            acceptance_application: orchestrator.clone(),
            mutation_application: selected_port!(
                import_review_worker.clone(),
                a4n_api_contract::import_review::ImportReviewMutationApplicationPort,
                "external-import"
            ),
            read_application: selected_port!(
                import_review_worker,
                a4n_api_contract::import_review::ImportReviewReadApplicationPort,
                "external-import"
            ),
        },
        project_export_application: orchestrator.clone(),
        video: VideoApplicationPorts {
            media_application: Arc::new(VideoMediaRpcClient::from_catalog()),
            chapter_record_application: video_rpc.clone(),
            chapter_import_application: video_rpc.clone(),
            reference_media_import_application: video_rpc.clone(),
            assembly_import_application: video_rpc.clone(),
            assembly_planning_application: video_rpc.clone(),
            assembly_push_application: video_rpc.clone(),
            assembly_postprocess_application: video_rpc.clone(),
            record_completion_application: orchestrator.clone(),
            tail_frame_application: orchestrator.clone(),
            record_failure_application: orchestrator.clone(),
            record_lifecycle_application: orchestrator.clone(),
            canvas_media_application: orchestrator.clone(),
            prompt_read_application: video_rpc.clone(),
            prompt_mutation_application: video_prompt_mutation_application,
            prompt_timeline_application: video_rpc.clone(),
            segment_plan_application: video_rpc,
            provider_config: orchestrator.clone(),
            provider_execution: orchestrator.clone(),
            generation_application: orchestrator.clone(),
            canvas_request_preview_application: orchestrator.clone(),
            chapter_request_preview_application: orchestrator.clone(),
            reference_request_preview_application: orchestrator.clone(),
        },
        chapter_visual_plan_read_application: orchestrator.clone(),
        chapter_visual_plan_record_read_application: selected_port!(
            novel_planning_worker.clone(),
            a4n_api_contract::chapter_visual_plan::ChapterVisualPlanRecordReadApplicationPort,
            "novel-management"
        ),
        chapter_visual_plan_mutation_application: orchestrator.clone(),
        chapter_visual_plan_record_persistence_application: selected_port!(
            novel_planning_worker.clone(),
            a4n_api_contract::chapter_visual_plan::ChapterVisualPlanRecordPersistenceApplicationPort,
            "novel-management"
        ),
        image_record_read_application: orchestrator.clone(),
        image_reference_read_application,
        image_library_read_application,
        image_record_mutation_application,
        image_record_cascade_mutation_application: orchestrator.clone(),
        image_import_preparation_application: orchestrator.clone(),
        image_import_publication_application: orchestrator.clone(),
        artifact_media_publication_application,
        artifact_media_reference_application,
        image_publication_recovery_application: orchestrator.clone(),
        image_publication_recovery_read_application: orchestrator.clone(),
        image_media_reference_application,
        image_canvas_request_preview_application: orchestrator.clone(),
        image_batch_request_preview_application: orchestrator.clone(),
        image_object_profile_request_preview_application: orchestrator.clone(),
        image_page_request_preview_application: orchestrator.clone(),
        image_scene_request_preview_application: orchestrator.clone(),
        image_generation_task_application: orchestrator.clone(),
        image_profile_prompt_application: orchestrator.clone(),
        profile_material_read_application: selected_port!(
            profile_material_worker.clone(),
            a4n_api_contract::profile::ProfileMaterialReadApplicationPort,
            "novel-management"
        ),
        profile_material_mutation_application: selected_port!(
            profile_material_worker,
            a4n_api_contract::profile::ProfileMaterialMutationApplicationPort,
            "novel-management"
        ),
        profile_material_upload_application: orchestrator.clone(),
        portrait_record_read_application: selected_port!(
            portrait_worker.clone(),
            a4n_api_contract::portrait::PortraitRecordReadApplicationPort,
            "novel-management"
        ),
        portrait_record_mutation_application: selected_port!(
            portrait_worker,
            a4n_api_contract::portrait::PortraitRecordMutationApplicationPort,
            "novel-management"
        ),
        portrait_prompt_request_preview_application: orchestrator.clone(),
        portrait_image_request_preview_application: orchestrator.clone(),
        portrait_prompt_application: orchestrator.clone(),
        portrait_upload_application: orchestrator.clone(),
        portrait_generation_application: orchestrator.clone(),
        galgame: GalgameApplicationPorts {
            export_application: galgame_record_worker.clone(),
            image_generation_application: orchestrator.clone(),
            pipeline_execution_application: orchestrator.clone(),
            pipeline_preview_application: orchestrator.clone(),
            pipeline_read_application: orchestrator.clone(),
            pipeline_cancellation_application: orchestrator.clone(),
            records_application: galgame_record_worker.clone(),
            asset_generation_application: galgame_record_worker.clone(),
            story_graph_mutation_application: galgame_record_worker.clone(),
            media_mutation_application: galgame_record_worker,
        },
        media_authoring_application: orchestrator.clone(),
        manga: MangaApplicationPorts {
            pipeline_execution_application: orchestrator.clone(),
            pipeline_preview_application: selected_port!(
                manga_record_worker.clone(),
                a4n_api_contract::manga::MangaPipelinePreviewApplicationPort,
                "manga"
            ),
            pipeline_read_application: selected_port!(
                manga_record_worker.clone(),
                a4n_api_contract::manga::MangaPipelineReadApplicationPort,
                "manga"
            ),
            pipeline_worker: selected_port!(
                manga_record_worker.clone(),
                a4n_api_contract::manga::MangaPipelineWorkerPort,
                "manga"
            ),
            record_application: selected_port!(
                manga_record_worker,
                a4n_api_contract::manga::MangaRecordApplicationPort,
                "manga"
            ),
        },
        inspiration_history_read_application: selected_port!(
            inspiration_worker,
            a4n_api_contract::inspiration::InspirationHistoryReadApplicationPort,
            "novel-management"
        ),
        inspiration_generation_application: orchestrator.clone(),
        inspiration_request_application: orchestrator.clone(),
    };
    configure_ports(&mut application_ports);
    let provider_runtime = provider_runtime.ok_or_else(|| AppError::InvalidState {
        current: "provider runtime port 未初始化".to_string(),
        operation: "构造 Runtime provider".to_string(),
    })?;
    bootstrap
        .finish(application_ports, provider_runtime, rag_search, rag_ingest)
        .await
}

struct ArtifactMediaImageReferenceAdapter {
    client: Arc<a4n_artifact_media_client::ArtifactMediaWorkerClient>,
}

fn require_worker<'a, T>(worker: Option<&'a Arc<T>>, capability: &str) -> Result<&'a T, AppError> {
    worker
        .map(Arc::as_ref)
        .ok_or_else(|| missing_worker_configuration(capability))
}

struct WorkflowCancellationAdapter {
    lifecycle: Option<Arc<a4n_workflow_lifecycle_worker_client::WorkflowLifecycleWorkerClient>>,
    side_effects: Arc<dyn a4n_api_contract::workflow::WorkflowCancellationSideEffectsPort>,
}

#[async_trait::async_trait]
impl a4n_api_contract::workflow::WorkflowCancellationPort for WorkflowCancellationAdapter {
    async fn cancel(&self, workflow_run_id: i64, reason: &str) -> Result<bool, AppError> {
        let cancellation = require_worker(self.lifecycle.as_ref(), "platform")?
            .cancel(workflow_run_id, reason)
            .await?;
        let cancelled = cancellation.cancelled;
        self.side_effects
            .apply_cancellation_side_effects(cancellation, reason)
            .await?;
        Ok(cancelled)
    }

    async fn resume_with_active_task(
        &self,
        workflow_run_id: i64,
        active_task_id: &str,
    ) -> Result<(), AppError> {
        require_worker(self.lifecycle.as_ref(), "platform")?
            .resume_with_active_task(workflow_run_id, active_task_id)
            .await
    }
}

struct ChapterContentMutationAdapter {
    worker: Option<Arc<a4n_chapter_content_worker_client::ChapterContentWorkerClient>>,
    sync: Arc<dyn a4n_api_contract::chapter::ChapterContentSyncApplicationPort>,
}

#[async_trait::async_trait]
impl a4n_api_contract::chapter::ChapterContentMutationApplicationPort
    for ChapterContentMutationAdapter
{
    async fn update(
        &self,
        user_id: i64,
        host_port: &dyn a4n_api_contract::chapter::ChapterDerivedCleanupHostPort,
        input: a4n_api_contract::chapter::UpdateChapterContentInput,
    ) -> Result<i64, a4n_error::AppError> {
        let result = require_worker(self.worker.as_ref(), "novel-management")?
            .update_content(user_id, input)
            .await?;
        if let Err(error) = self.sync.settle(host_port, result.workflow_run_id).await {
            tracing::warn!(
                chapter_id = result.chapter_id,
                workflow_run_id = result.workflow_run_id,
                error = %error,
                "章节正文已保存，派生资料同步待恢复"
            );
        }
        Ok(result.chapter_id)
    }

    async fn import(
        &self,
        user_id: i64,
        host_port: &dyn a4n_api_contract::chapter::ChapterDerivedCleanupHostPort,
        input: a4n_api_contract::chapter::ImportChapterInput,
    ) -> Result<i64, a4n_error::AppError> {
        let result = require_worker(self.worker.as_ref(), "novel-management")?
            .import_content(user_id, input)
            .await?;
        if let Err(error) = self.sync.settle(host_port, result.workflow_run_id).await {
            tracing::warn!(
                chapter_id = result.chapter_id,
                workflow_run_id = result.workflow_run_id,
                error = %error,
                "导入正文已保存，派生资料同步待恢复"
            );
        }
        Ok(result.chapter_id)
    }
}

#[async_trait::async_trait]
impl a4n_api_contract::image::ImageMediaReferencePort for ArtifactMediaImageReferenceAdapter {
    async fn unreferenced_media_paths(
        &self,
        paths: &[String],
    ) -> Result<Vec<String>, a4n_error::AppError> {
        self.client
            .unreferenced_paths(a4n_artifact_media_contract::MediaPathsRequest {
                paths: paths.to_vec(),
            })
            .await
            .map_err(|error| a4n_error::AppError::ConfigError(error.to_string()))
    }

    async fn media_path_prefix_has_persisted_reference(
        &self,
        prefix: &str,
    ) -> Result<bool, a4n_error::AppError> {
        self.client
            .path_prefix_has_reference(a4n_artifact_media_contract::MediaPathPrefixRequest {
                prefix: prefix.to_string(),
            })
            .await
            .map_err(|error| a4n_error::AppError::ConfigError(error.to_string()))
    }

    async fn project_has_active_image_publication(
        &self,
        project_id: i64,
    ) -> Result<bool, a4n_error::AppError> {
        self.client
            .project_has_publication(a4n_artifact_media_contract::ProjectPublicationRequest {
                project_id,
            })
            .await
            .map_err(|error| a4n_error::AppError::ConfigError(error.to_string()))
    }

    async fn protected_image_publication_cleanup_paths(
        &self,
        project_id: i64,
        paths: &[String],
    ) -> Result<HashSet<String>, a4n_error::AppError> {
        let paths = self
            .client
            .protected_paths(a4n_artifact_media_contract::ProjectPathsRequest {
                project_id,
                paths: paths.to_vec(),
            })
            .await
            .map_err(|error| a4n_error::AppError::ConfigError(error.to_string()))?;
        Ok(paths.into_iter().collect())
    }
}

fn artifact_media_worker_for_profile(
    runtime_profile: RuntimeProfile,
    enabled: bool,
) -> Result<Option<Arc<a4n_artifact_media_client::ArtifactMediaWorkerClient>>, AppError> {
    if !enabled || !matches!(runtime_profile, RuntimeProfile::Sidecar) {
        return Ok(None);
    }

    let client = a4n_artifact_media_client::ArtifactMediaWorkerClient::from_env().ok_or_else(
        || {
            AppError::ConfigError(
                "sidecar runtime requires A4N_ARTIFACT_MEDIA_WORKER_URL and A4N_ARTIFACT_MEDIA_WORKER_TOKEN"
                    .to_string(),
            )
        },
    )?;
    Ok(Some(Arc::new(client)))
}

#[cfg(test)]
mod tests {
    use super::{AppError, Arc, worker_client_if};

    #[test]
    fn missing_required_worker_rejects_assembly_instead_of_creating_a_partial_host() {
        fn bind() -> Result<Arc<dyn a4n_api_contract::admin::AdminReadApplicationPort>, AppError> {
            Ok(selected_port!(
                None::<Arc<a4n_admin_worker_client::AdminWorkerClient>>,
                a4n_api_contract::admin::AdminReadApplicationPort,
                "platform"
            ))
        }
        let error = bind()
            .err()
            .expect("missing Core Worker must reject initialization");
        assert!(matches!(error, AppError::ConfigError(_)));
    }

    #[test]
    fn unselected_worker_does_not_construct_client() {
        let mut constructed = false;
        assert!(
            worker_client_if(false, || {
                constructed = true;
                ()
            })
            .is_none()
        );
        assert!(!constructed);
    }
}
