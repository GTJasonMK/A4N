use super::*;
use a4n_db_models::models::{
    ai::generated_video,
    chapter::{chapter, chapter_video_prompt},
    user::user,
};
use a4n_domain::media::{CreateGeneratedVideoRecordDraftInput, UpdateGeneratedVideoRecordInput};
use a4n_video_contract::{
    VIDEO_EXECUTION_CONTRACT_EPOCH, VideoSegmentPlanV2, VideoShootingScriptIdentityV1,
    default_video_segment_recipes, video_segment_content_fingerprint,
};
use a4n_worker_contract::{WorkerLease, WorkerPrincipal, WorkerPrincipalKind, WorkerResponse};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use serde_json::{Value, json};

#[test]
fn required_project_scope_rejects_missing_and_mismatched_scope() {
    let mut request = selection_request(7, 9, 10, 11, 12);
    const ERROR: &str = "worker scope project_id 与资源 project_id 不一致或无效";
    assert!(validate_required_project_scope(&request, 9).is_ok());

    request.project_id = None;
    assert!(validate_required_project_scope(&request, 9).is_err());

    request.project_id = Some(10);
    let error = validate_required_project_scope(&request, 9)
        .expect_err("resource scope mismatch should fail");
    assert_eq!(error.message(), ERROR);
}

#[tokio::test]
async fn chapter_preparation_routes_require_a_user_and_matching_scope() {
    use a4n_video_host_contract::VideoProviderValidationMode;
    use a4n_video_host_contract::preparation::PreparedChapterVideo;
    use a4n_worker_contract::{WorkerErrorCode, WorkerResponse};

    let worker = VideoRecordWorker::new(
        a4n_db::DatabaseConnection::Disconnected,
        VIDEO_RECORD_WORKER_ID,
        "test",
    );
    let input = PrepareChapterVideoInput {
        project_id: 9,
        chapter_id: 10,
        prompt_id: 11,
        mode: VideoProviderValidationMode::Preview,
        preview_reference_images: None,
    };
    let request = user_request(7, 8, VIDEO_PROMPT_PREPARE_CHAPTER_OPERATION, input);
    let unauthorized = prepare_chapter_video(
        State(worker.state.clone()),
        HeaderMap::new(),
        Json(request.clone()),
    )
    .await;
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

    let mut headers = HeaderMap::new();
    headers.insert(WORKER_AUTH_HEADER, "test".parse().unwrap());
    let wrong_scope =
        prepare_chapter_video(State(worker.state.clone()), headers.clone(), Json(request)).await;
    let body = axum::body::to_bytes(wrong_scope.into_body(), 4096)
        .await
        .unwrap();
    let envelope: WorkerResponse<PreparedChapterVideo> = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        envelope.error.unwrap().code,
        WorkerErrorCode::InvalidRequest
    );

    let mut batch = user_request(
        7,
        9,
        VIDEO_PROMPT_VALIDATE_BATCH_OPERATION,
        ValidateChapterVideosInput {
            project_id: 9,
            chapter_id: 10,
            prompt_ids: vec![11],
        },
    );
    batch.principal = WorkerPrincipal {
        kind: WorkerPrincipalKind::Service,
        subject: "runtime".into(),
    };
    let response = validate_chapter_videos(State(worker.state), headers, Json(batch)).await;
    let body = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .unwrap();
    let envelope: WorkerResponse<Vec<i64>> = serde_json::from_slice(&body).unwrap();
    assert_eq!(envelope.error.unwrap().code, WorkerErrorCode::Unauthorized);
}

#[tokio::test]
async fn assembly_import_route_requires_a_user_and_matching_scope() {
    use a4n_video_host_contract::ImportedVideoProperties;
    use a4n_video_record_worker_contract::VIDEO_RECORD_IMPORT_ASSEMBLY_INSERT_OPERATION;
    use a4n_worker_contract::{WorkerErrorCode, WorkerResponse};

    let worker = VideoRecordWorker::new(
        a4n_db::DatabaseConnection::Disconnected,
        VIDEO_RECORD_WORKER_ID,
        "test",
    );
    let input = CreateImportedAssemblyInsertVideoInput {
        project_id: 9,
        chapter_id: 10,
        workflow_mode: "mixed".into(),
        insert_after_video_id: None,
        properties: ImportedVideoProperties {
            width: 1920,
            height: 1080,
            duration_secs: 3.0,
            fps: 24,
        },
        source_file_name: "clip.mp4".into(),
        source_extension: "mp4".into(),
        imported_at: "2026-12-22T00:00:00Z".into(),
    };
    let request = user_request(7, 8, VIDEO_RECORD_IMPORT_ASSEMBLY_INSERT_OPERATION, input);
    let unauthorized = create_imported_assembly_insert_video_record(
        State(worker.state.clone()),
        HeaderMap::new(),
        Json(request.clone()),
    )
    .await;
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

    let mut headers = HeaderMap::new();
    headers.insert(WORKER_AUTH_HEADER, "test".parse().unwrap());
    let wrong_scope =
        create_imported_assembly_insert_video_record(State(worker.state), headers, Json(request))
            .await;
    let body = axum::body::to_bytes(wrong_scope.into_body(), 4096)
        .await
        .unwrap();
    let envelope: WorkerResponse<a4n_api_contract::video::VideoImportRecordSummary> =
        serde_json::from_slice(&body).unwrap();
    assert_eq!(
        envelope.error.unwrap().code,
        WorkerErrorCode::InvalidRequest
    );
}

#[tokio::test]
async fn assembly_import_creates_the_record_inside_the_video_worker() {
    use a4n_db::project::{CreateProjectRecordInput, create_project_record};
    use a4n_video_host_contract::ImportedVideoProperties;
    use a4n_video_record_worker_contract::VIDEO_RECORD_IMPORT_ASSEMBLY_INSERT_OPERATION;

    let db = a4n_migration::test_support::connect_test_database().await;
    let owner = insert_user(&db).await;
    let project = create_project_record(
        &db,
        CreateProjectRecordInput {
            user_id: owner.id,
            title: "Assembly 导入".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let chapter = insert_chapter(&db, project.id).await;
    let worker = VideoRecordWorker::new(db.clone(), VIDEO_RECORD_WORKER_ID, "test-token");
    let created = worker
        .state
        .create_imported_assembly_insert_video_record(user_request(
            owner.id,
            project.id,
            VIDEO_RECORD_IMPORT_ASSEMBLY_INSERT_OPERATION,
            CreateImportedAssemblyInsertVideoInput {
                project_id: project.id,
                chapter_id: chapter.id,
                workflow_mode: "chat_video".into(),
                insert_after_video_id: None,
                properties: ImportedVideoProperties {
                    width: 1280,
                    height: 720,
                    duration_secs: 4.0,
                    fps: 24,
                },
                source_file_name: "insert.mp4".into(),
                source_extension: "mp4".into(),
                imported_at: "2026-12-22T00:00:00Z".into(),
            },
        ))
        .await
        .expect("Worker should validate and create the Assembly insert record");

    assert_eq!(created.project_id, project.id);
    assert_eq!(created.chapter_id, Some(chapter.id));
    let stored = a4n_db::video::read_models::generated_video_by_id(&db, created.id)
        .await
        .unwrap()
        .expect("created record should be persisted");
    assert_eq!(
        stored.video_type,
        a4n_domain::video_workflow::VIDEO_TYPE_ASSEMBLY_INSERT
    );
    assert_eq!(
        stored.metadata_json.unwrap()["assembly_insert"]["source_extension"],
        "mp4"
    );
}

#[tokio::test]
async fn frame_image_preparation_route_requires_user_and_matching_scope() {
    use a4n_video_host_contract::VideoProviderValidationMode;
    use a4n_worker_contract::WorkerErrorCode;

    let worker = VideoRecordWorker::new(
        a4n_db::DatabaseConnection::Disconnected,
        VIDEO_RECORD_WORKER_ID,
        "test",
    );
    let mut headers = HeaderMap::new();
    headers.insert(WORKER_AUTH_HEADER, "test".parse().unwrap());
    let input = PrepareVideoFrameImageInput {
        project_id: 9,
        chapter_id: 10,
        prompt_id: 11,
        generation_source: a4n_domain::image::IMAGE_GENERATION_SOURCE_VIDEO_BOUNDARY_FRAME_PROMPT
            .into(),
        reference_image_ids: vec![],
        mode: VideoProviderValidationMode::Generate,
    };
    let mut request = user_request(7, 8, VIDEO_PROMPT_PREPARE_FRAME_IMAGE_OPERATION, input);
    let response = prepare_frame_image(
        State(worker.state.clone()),
        HeaderMap::new(),
        Json(request.clone()),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let response = prepare_frame_image(
        State(worker.state.clone()),
        headers.clone(),
        Json(request.clone()),
    )
    .await;
    let body = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .unwrap();
    let envelope: WorkerResponse<Vec<i64>> = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        envelope.error.unwrap().code,
        WorkerErrorCode::InvalidRequest
    );
    request.project_id = Some(9);
    request.principal = WorkerPrincipal {
        kind: WorkerPrincipalKind::Service,
        subject: "runtime".into(),
    };
    let response = prepare_frame_image(State(worker.state), headers, Json(request)).await;
    let body = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .unwrap();
    let envelope: WorkerResponse<Vec<i64>> = serde_json::from_slice(&body).unwrap();
    assert_eq!(envelope.error.unwrap().code, WorkerErrorCode::Unauthorized);
}

#[test]
fn prompt_context_rejects_duplicate_reference_images() {
    let input = serde_json::from_value(json!({
        "project_id": 9,
        "rendered_rules": json!({
            "task_instruction_chapter_video_first_frame_prompts": "test"
        }).to_string(),
        "context": {"frame": {
            "mode": "first_frame",
            "input": {
                "chapter_summary": null, "chapter_analysis": null,
                "segment_plan": {"segments": [{"segment_number": 1}]},
                "available_assets": [],
                "style": "test", "prompt_output_language": "zh_cn", "aspect_ratio": "16:9",
                "reference_ids": [2, 2]
            }
        }}
    }))
    .unwrap();
    let error = crate::prepare_prompt_context(&input).unwrap_err();
    assert!(
        matches!(error, a4n_error::AppError::InvalidArgument(ref message) if message.contains("重复图片 ID：2"))
    );
}

#[tokio::test]
async fn prompt_materials_checks_scope_and_keeps_explicit_image_order() {
    use crate::prompt_materials::{PrepareVideoPromptMaterialsInput, VideoPromptMaterialScope};
    use a4n_db::project::{CreateProjectRecordInput, create_project_record};
    use a4n_db_models::models::ai::generated_image;
    use a4n_db_models::models::project::novel_blueprint;
    use a4n_video_host_contract::preparation::VideoPromptMaterialSource;
    use a4n_worker_contract::WorkerErrorCode;

    let db = a4n_migration::test_support::connect_test_database().await;
    let owner = insert_user(&db).await;
    let outsider = insert_named_user(&db, "video-material-outsider").await;
    let create_project = |title: &str| {
        create_project_record(
            &db,
            CreateProjectRecordInput {
                user_id: owner.id,
                title: title.into(),
                description: String::new(),
                project_type: "novel_long".into(),
            },
        )
    };
    let project = create_project("视频素材项目").await.unwrap();
    let chapter = insert_chapter(&db, project.id).await;
    let now = Utc::now().naive_utc();
    novel_blueprint::ActiveModel {
        project_id: Set(project.id),
        title: Set("示例蓝图".into()),
        genre: Set("悬疑".into()),
        one_sentence_summary: Set(Some("示例摘要".into())),
        full_synopsis: Set(Some("未纳入提示词的详细梗概".into())),
        world_setting: Set(Some(json!({"place": "殿内"}))),
        current_version: Set("1.0.0".into()),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&db)
    .await
    .unwrap();
    let other_project = create_project("其他素材项目").await.unwrap();
    let other_chapter = insert_chapter(&db, other_project.id).await;
    let image = |project_id| generated_image::ActiveModel {
        project_id: Set(project_id),
        image_type: Set("illustration".into()),
        file_path: Set("images/material.png".into()),
        prompt: Set("示例素材".into()),
        model: Set("fixture-model".into()),
        width: Set(512),
        height: Set(512),
        is_favorite: Set(false),
        created_at: Set(Utc::now().naive_utc()),
        ..Default::default()
    };
    let first = image(project.id).insert(&db).await.unwrap();
    let second = image(project.id).insert(&db).await.unwrap();
    let foreign = image(other_project.id).insert(&db).await.unwrap();
    let app = VideoRecordApplication::new(DbHandle::new(Arc::new(db)));
    let invoke = async |actor, chapter_id, ids: Vec<i64>| {
        app.prepare_chapter_prompt_materials(
            actor,
            PrepareVideoPromptMaterialsInput {
                project_id: project.id,
                chapter_id,
                source: VideoPromptMaterialSource {
                    content: chapter.content.as_str().into(),
                    summary: None,
                    analysis: None,
                },
                reference_image_ids: ids.into(),
                video_library_image_ids: vec![first.id].into(),
                scope: VideoPromptMaterialScope::Chapter {
                    include_project_context: true,
                },
            },
        )
        .await
        .map_err(|error| {
            a4n_worker_contract::WorkerError::from(a4n_worker_db_adapter::map_app_error(error))
        })
    };

    let wrong_user = invoke(outsider.id, chapter.id, vec![second.id]).await;
    assert_eq!(wrong_user.unwrap_err().code, WorkerErrorCode::Unauthorized);
    let wrong_chapter = invoke(owner.id, other_chapter.id, vec![second.id]).await;
    assert_eq!(
        wrong_chapter.unwrap_err().code,
        WorkerErrorCode::InvalidRequest
    );
    let wrong_image = invoke(owner.id, chapter.id, vec![foreign.id]).await;
    assert_eq!(
        wrong_image.unwrap_err().code,
        WorkerErrorCode::InvalidRequest
    );

    let prepared = invoke(owner.id, chapter.id, vec![second.id]).await.unwrap();
    assert_eq!(prepared.chapter_number, chapter.chapter_number);
    assert_eq!(
        prepared.project_context.unwrap()["blueprint"],
        json!({
            "title": "示例蓝图", "genre": "悬疑", "one_sentence_summary": "示例摘要",
            "world_setting": {"place": "殿内"},
        })
    );
    let assets = prepared.available_assets.as_array().unwrap();
    assert_eq!(assets.len(), 2);
    assert_eq!(assets[0]["image_id"], second.id);
    assert_eq!(assets[1]["image_id"], first.id);
}

#[tokio::test]
async fn prompt_generation_requires_authentication_and_a_scoped_user() {
    use a4n_video_record_worker_contract::{
        VIDEO_PROMPT_GENERATE_OPERATION, VideoPromptWorkerFrame,
    };
    use a4n_worker_contract::WorkerErrorCode;
    use futures::StreamExt;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let worker = VideoRecordWorker::new(
        a4n_db::DatabaseConnection::Disconnected,
        VIDEO_RECORD_WORKER_ID,
        "test",
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, worker.router()).await.unwrap() });
    // Invalid requests must terminate without reaching the disconnected database.
    let mut request = user_request(
        7,
        8,
        VIDEO_PROMPT_GENERATE_OPERATION,
        json!({"inserted": {
            "project_id": 9, "chapter_id": 10, "root_project_id": 9, "active_task_id": "task", "retry_of_task_id": null,
            "options": {"timeline_id": 1, "expected_timeline_revision": 1, "user_prompt": "test", "style": "test", "prompt_output_language": "zh_cn", "duration_secs": 5, "duration_secs_options": [5], "aspect_ratio": "16:9", "allow_without_visual_anchor": true}
        }}),
    );
    for (token, scope, service_principal, status, error) in [
        ("bad-token", 8, false, 401, None),
        ("test", 8, false, 101, Some(WorkerErrorCode::InvalidRequest)),
        ("test", 9, true, 101, Some(WorkerErrorCode::Unauthorized)),
    ] {
        request.project_id = Some(scope);
        if service_principal {
            request.principal = WorkerPrincipal {
                kind: WorkerPrincipalKind::Service,
                subject: "runtime".into(),
            };
        }
        let body = serde_json::to_vec(&request).unwrap();
        let mut connection = tokio::net::TcpStream::connect(address).await.unwrap();
        connection.write_all(format!("POST /v1/commands/{VIDEO_PROMPT_GENERATE_OPERATION} HTTP/1.1\r\nHost: {address}\r\nConnection: Upgrade\r\nUpgrade: {}\r\n{WORKER_AUTH_HEADER}: {token}\r\nContent-Length: {}\r\n\r\n", a4n_worker_contract::WORKER_STREAM_PROTOCOL, body.len()).as_bytes()).await.unwrap();
        connection.write_all(&body).await.unwrap();
        let mut connection = BufReader::new(connection);
        let mut line = String::new();
        connection.read_line(&mut line).await.unwrap();
        assert!(line.starts_with(&format!("HTTP/1.1 {status} ")), "{line}");
        if let Some(error) = error {
            loop {
                line.clear();
                assert_ne!(connection.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
            }
            let frame = a4n_worker_runtime::worker_frames(connection)
                .next()
                .await
                .unwrap()
                .unwrap();
            let VideoPromptWorkerFrame::Result(response) = serde_json::from_slice(&frame).unwrap()
            else {
                panic!("invalid request did not terminate")
            };
            assert_eq!(response.error.unwrap().code, error);
        }
    }
    server.abort();
}

#[tokio::test]
async fn prompt_publication_checks_editor_and_workflow_scope_and_commits_trace_atomically() {
    use a4n_db::workflow::{UpsertWorkflowRunInput, upsert_workflow_run_summary};
    use a4n_db_models::models::{generation::generation_run, project::project_member};
    use a4n_domain::video_prompt::{
        ChapterVideoPromptRecordFields, ChapterVideoPromptSyncDraft,
        PreparedVideoPromptGenerationTrace,
    };
    use a4n_worker_contract::WorkerErrorCode;
    use sea_orm::{ConnectionTrait, PaginatorTrait};

    let db = a4n_migration::test_support::connect_test_database().await;
    let owner = insert_user(&db).await;
    let create_project = |title: &str| {
        a4n_db::project::create_project_record(
            &db,
            a4n_db::project::CreateProjectRecordInput {
                user_id: owner.id,
                title: title.into(),
                description: String::new(),
                project_type: "novel_long".into(),
            },
        )
    };
    let project = create_project("发布视频提示词").await.unwrap();
    let chapter = insert_chapter(&db, project.id).await;
    let viewer = insert_named_user(&db, "video-record-viewer").await;
    let now = Utc::now().naive_utc();
    project_member::ActiveModel {
        project_id: Set(project.id),
        user_id: Set(viewer.id),
        role: Set("viewer".into()),
        invited_by_user_id: Set(owner.id),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&db)
    .await
    .unwrap();
    let other_project = create_project("另一项目").await.unwrap();
    let other_chapter = insert_chapter(&db, other_project.id).await;
    let create_run = |project_id, chapter_id| {
        upsert_workflow_run_summary(
            &db,
            UpsertWorkflowRunInput {
                business_key: format!("prompt-publication:{project_id}:{chapter_id:?}"),
                workflow_kind: "video_segment_plan".into(),
                project_id: Some(project_id),
                chapter_id,
                root_project_id: None,
                source_snapshot_id: None,
                scope_table: None,
                scope_id: None,
                mode: Some("shared_segment_plan".into()),
                input_fingerprint_json: None,
                status: "running".into(),
                current_step_key: None,
                active_task_id: None,
                can_resume: false,
                resume_block_reason: None,
                error_message: None,
            },
        )
    };
    let run = create_run(project.id, Some(chapter.id)).await.unwrap();
    let project_run = create_run(project.id, None).await.unwrap();
    let other_run = create_run(other_project.id, Some(other_chapter.id))
        .await
        .unwrap();
    let app = VideoRecordApplication::new(DbHandle::new(Arc::new(db.clone())));
    let publish = async |user_id, workflow_run_id| {
        app.publish_chapter_prompts(
            user_id,
            PublishChapterVideoPromptsInput {
                project_id: project.id,
                chapter_id: chapter.id,
                drafts: vec![ChapterVideoPromptSyncDraft {
                    fields: ChapterVideoPromptRecordFields {
                        project_id: project.id,
                        chapter_id: chapter.id,
                        style: Some("cinematic".into()),
                        prompt_type: "frame_segment_plan".into(),
                        workflow_mode: "shared_segment_plan".into(),
                        shot_number: 0,
                        title: None,
                        scene_summary: None,
                        visual_prompt: "{}".into(),
                        motion_prompt: None,
                        negative_prompt: None,
                        duration_secs: 6,
                        aspect_ratio: Some("16:9".into()),
                        reference_image_ids_json: None,
                        metadata_json: None,
                    },
                    generation_trace: Some(PreparedVideoPromptGenerationTrace {
                        prompt_name: "chapter_video_segment_plan".into(),
                        request_json: json!({"messages": [{"role": "user", "content": "片段规划"}]}),
                        response_text: "{}".into(),
                        workflow_run_id: Some(workflow_run_id),
                        usage_json: None,
                    }),
                }],
                policy: Default::default(),
            },
        ).await.map_err(|error| a4n_worker_contract::WorkerError::from(a4n_worker_db_adapter::map_app_error(error)))
    };

    let forbidden = publish(viewer.id, run.id).await.unwrap_err();
    assert_eq!(forbidden.code, WorkerErrorCode::Unauthorized);
    for mismatched_run in [project_run.id, other_run.id] {
        let mismatch = publish(owner.id, mismatched_run).await.unwrap_err();
        assert_eq!(mismatch.code, WorkerErrorCode::InvalidRequest);
        assert!(mismatch.message.contains("与当前项目或章节不一致"));
    }

    db.execute_unprepared(
        "ALTER TABLE generation_run ADD CONSTRAINT publication_trace_failure \
         CHECK (step_key <> 'chapter_video_segment_plan')",
    )
    .await
    .unwrap();
    let failure = publish(owner.id, run.id).await.unwrap_err();
    assert!(failure.message.contains("publication_trace_failure"));
    assert_eq!(
        chapter_video_prompt::Entity::find()
            .count(&db)
            .await
            .unwrap(),
        0
    );
    assert_eq!(generation_run::Entity::find().count(&db).await.unwrap(), 0);
    db.execute_unprepared("ALTER TABLE generation_run DROP CONSTRAINT publication_trace_failure")
        .await
        .unwrap();

    let rows = publish(owner.id, run.id).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, "completed");
    let persisted = generation_run::Entity::find()
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(persisted.workflow_run_id, Some(run.id));
    let request = persisted.request_json.unwrap();
    assert_eq!(
        persisted.rendered_messages_json.as_ref(),
        request.get("messages")
    );
    let repeated = publish(owner.id, run.id).await.unwrap();
    assert_eq!(repeated, rows);
    assert_eq!(generation_run::Entity::find().count(&db).await.unwrap(), 1);
}

#[tokio::test]
async fn stored_snapshot_does_not_create_a_timeline() {
    let db = a4n_migration::test_support::connect_test_database().await;
    let owner = insert_user(&db).await;
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: owner.id,
            title: "视频时间线快照".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let chapter = insert_chapter(&db, project.id).await;
    let db = DbHandle::new(Arc::new(db));
    let timeline = VideoRecordApplication::new(db.clone());
    assert!(matches!(
        timeline
            .stored_video_timeline_snapshot(project.id, chapter.id)
            .await,
        Err(a4n_error::AppError::InvalidArgument(_))
    ));
    let persisted = a4n_db::video::chapter_video_timeline_by_scope(
        db.connection(),
        project.id,
        chapter.id,
        a4n_domain::video_prompt::WORKFLOW_MODE_SHARED_SEGMENT_PLAN,
    )
    .await
    .unwrap();
    assert!(persisted.is_none());
    let reconciled =
        crate::timeline::reconcile_video_timeline(db.executor(), project.id, chapter.id, None)
            .await
            .unwrap();
    assert_eq!(
        timeline
            .stored_video_timeline_snapshot(project.id, chapter.id)
            .await
            .unwrap(),
        reconciled
    );
}

#[tokio::test]
async fn completed_segment_plan_draft_is_readable_but_cannot_be_edited() {
    use a4n_db::workflow::{UpsertWorkflowRunInput, upsert_workflow_run_summary};
    use a4n_video_record_worker_contract::{
        LoadVideoSegmentPlanDraftInput, UpdateVideoSegmentPlanDraftRecipeInput,
        VIDEO_PROMPT_DRAFT_LOAD_OPERATION, VIDEO_PROMPT_DRAFT_UPDATE_OPERATION,
    };

    let db = a4n_migration::test_support::connect_test_database().await;
    let owner = insert_user(&db).await;
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: owner.id,
            title: "已完成规划读取".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let chapter = insert_chapter(&db, project.id).await;
    let run = upsert_workflow_run_summary(&db, UpsertWorkflowRunInput {
        business_key: "completed-shared-plan".into(), workflow_kind: "video_segment_plan".into(),
        project_id: Some(project.id), root_project_id: None, source_snapshot_id: None,
        scope_table: None, scope_id: None, chapter_id: Some(chapter.id),
        mode: Some("shared_segment_plan".into()),
        input_fingerprint_json: Some(json!({
            "schema_version": 1, "workflow_kind": "video_segment_plan", "project_id": project.id,
            "chapter_id": chapter.id, "workflow_mode": "shared_segment_plan", "options": {"style": "cinematic"},
        })),
        status: "completed".into(), current_step_key: None, active_task_id: None,
        can_resume: false, resume_block_reason: None, error_message: None,
    }).await.unwrap();
    let state = VideoRecordWorker::new(db, VIDEO_RECORD_WORKER_ID, "test-token").state;
    let input = LoadVideoSegmentPlanDraftInput {
        project_id: project.id,
        chapter_id: chapter.id,
        workflow_run_id: run.id,
    };
    let summary = state
        .load_video_segment_plan_draft(draft_request(
            owner.id,
            project.id,
            VIDEO_PROMPT_DRAFT_LOAD_OPERATION,
            input.clone(),
        ))
        .await
        .unwrap();
    assert_eq!(summary.run.status, "completed");
    assert!(!summary.run.can_resume);
    assert!(summary.segments.is_empty());
    let wrong_chapter = LoadVideoSegmentPlanDraftInput {
        chapter_id: chapter.id + 1,
        ..input
    };
    assert!(
        state
            .load_video_segment_plan_draft(draft_request(
                owner.id,
                project.id,
                VIDEO_PROMPT_DRAFT_LOAD_OPERATION,
                wrong_chapter
            ))
            .await
            .is_err()
    );
    let segments = vec![segment(1)];
    let recipe = default_video_segment_recipes(&segments, "cinematic", "zh_cn")
        .unwrap()
        .remove(0);
    let failure = state
        .update_video_segment_plan_draft_recipe(draft_request(
            owner.id,
            project.id,
            VIDEO_PROMPT_DRAFT_UPDATE_OPERATION,
            UpdateVideoSegmentPlanDraftRecipeInput {
                project_id: project.id,
                chapter_id: chapter.id,
                workflow_run_id: run.id,
                source_shot_id: "stable-shot".into(),
                segment_index_in_shot: 1,
                recipe,
            },
        ))
        .await
        .unwrap_err();
    assert!(failure.message().contains("completed:更新片段规划草稿"));
}

#[tokio::test]
async fn shared_plan_publication_rolls_back_final_marker_and_preserves_shot_checkpoint() {
    use std::borrow::Cow;

    use crate::segment_plan::publication::{
        PublishVideoSegmentPlanInput, VideoSegmentPlanPublication,
    };
    use a4n_db::workflow::{self, UpsertWorkflowCheckpointInput, UpsertWorkflowRunInput};
    use a4n_domain::video_prompt::{
        PreparedVideoPromptGenerationTrace, WORKFLOW_MODE_SHARED_SEGMENT_PLAN,
    };
    use a4n_video_host_contract::segment_plan::{
        VIDEO_SEGMENT_PLAN_SHOT_PREFIX, VIDEO_SEGMENT_PLAN_WORKFLOW_KIND,
    };
    use sea_orm::ConnectionTrait;

    let db = a4n_migration::test_support::connect_test_database().await;
    let owner = insert_user(&db).await;
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: owner.id,
            title: "片段原子发布".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let chapter = insert_chapter(&db, project.id).await;
    let handle = DbHandle::new(Arc::new(db.clone()));
    let app = VideoRecordApplication::new(handle.clone());
    let run = workflow::upsert_workflow_run_summary(
        &db,
        UpsertWorkflowRunInput {
            business_key: "shared-plan-publication".into(),
            workflow_kind: VIDEO_SEGMENT_PLAN_WORKFLOW_KIND.into(),
            project_id: Some(project.id),
            root_project_id: None,
            source_snapshot_id: None,
            chapter_id: Some(chapter.id),
            scope_table: None,
            scope_id: None,
            mode: Some(WORKFLOW_MODE_SHARED_SEGMENT_PLAN.into()),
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
    let mut planned = segment(1);
    planned.shot_segment_count = 1;
    let shot = planned.source_shot_id.clone();
    let segments = vec![planned];
    let recipes = default_video_segment_recipes(&segments, "cinematic", "zh_cn").unwrap();
    let shot_step = format!("{VIDEO_SEGMENT_PLAN_SHOT_PREFIX}{shot}");
    let saved = workflow::upsert_workflow_checkpoint(
        &handle,
        UpsertWorkflowCheckpointInput {
            workflow_run_id: run.id,
            step_key: shot_step.clone(),
            step_order: 200,
            status: "completed".into(),
            input_fingerprint_sha256: None,
            input_fingerprint_json: Some(json!({"extra": {"shot_index": 1, "total_shots": 1}})),
            checkpoint_json: Some(json!({"parsed_output": segments})),
            artifacts_json: Some(json!({"segment_recipes": recipes})),
            generation_run_ids_json: None,
            error_message: None,
            completed: true,
        },
    )
    .await
    .unwrap();
    let source_hash = a4n_domain::source_text_hash(&chapter.content);
    let input = |publication| PublishVideoSegmentPlanInput {
        project_id: project.id,
        chapter_id: chapter.id,
        workflow_run_id: run.id,
        style: "cinematic".into(),
        prompt_output_language: "zh_cn".into(),
        duration_secs: 6,
        aspect_ratio: "16:9".into(),
        source_metadata: Cow::Owned(json!({"content_sha256": source_hash})),
        shooting_script_identity: Cow::Owned(VideoShootingScriptIdentityV1 {
            record_id: 1,
            revision: 1,
            source_revision_key: "fixture".into(),
            source_content_sha256: source_hash.clone(),
            script_sha256: "a".repeat(64),
            shot_fingerprints: [(shot.clone(), "b".repeat(64))].into(),
        }),
        source_shot_order: Cow::Owned(vec![shot.clone()]),
        source_complete: true,
        merge_with_published: false,
        stage_outputs: json!({"segment_plan_per_shot": []}),
        publication,
    };
    let rows = app
        .publish_shared_segment_plan(
            owner.id,
            input(VideoSegmentPlanPublication::Partial {
                reused_source_shot_ids: Vec::new(),
            }),
        )
        .await
        .unwrap();
    assert!(rows.is_empty());
    let partial = chapter_video_prompt::Entity::find()
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        partial.metadata_json.as_ref().unwrap()["plan_complete"],
        false
    );

    let complete = || {
        input(VideoSegmentPlanPublication::Complete {
            updated_segments: Cow::Borrowed(&segments),
            scoped_segment_plan_sha256: "c".repeat(64),
            scoped_segment_count: 1,
            trace: Some(PreparedVideoPromptGenerationTrace {
                prompt_name: "chapter_video_segment_plan".into(),
                request_json: json!({"messages":[{"role":"user", "content":"片段规划"}]}),
                response_text: "{}".into(),
                workflow_run_id: Some(run.id),
                usage_json: None,
            }),
        })
    };
    db.execute_unprepared("ALTER TABLE generation_run ADD CONSTRAINT reject_final_shared_plan_test CHECK (step_key <> 'chapter_video_segment_plan')")
        .await.unwrap();
    let failed = app
        .publish_shared_segment_plan(owner.id, complete())
        .await
        .unwrap_err();
    db.execute_unprepared(
        "ALTER TABLE generation_run DROP CONSTRAINT reject_final_shared_plan_test",
    )
    .await
    .unwrap();
    assert!(failed.to_string().contains("reject_final_shared_plan_test"));
    assert!(
        workflow::workflow_checkpoint_summary_by_step_in(&db, run.id, "video_segment_plan.final")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        workflow::workflow_checkpoint_summary_by_step_in(&db, run.id, &shot_step)
            .await
            .unwrap()
            .unwrap()
            .id,
        saved.id
    );
    assert_eq!(
        chapter_video_prompt::Entity::find()
            .one(&db)
            .await
            .unwrap()
            .unwrap(),
        partial
    );

    let rows = app
        .publish_shared_segment_plan(owner.id, complete())
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, partial.id);
    assert_eq!(
        rows[0].metadata_json.as_ref().unwrap()["plan_complete"],
        true
    );
    assert_eq!(
        rows[0].metadata_json.as_ref().unwrap()["segment_recipes"],
        json!(recipes)
    );
    let final_checkpoint =
        workflow::workflow_checkpoint_summary_by_step_in(&db, run.id, "video_segment_plan.final")
            .await
            .unwrap()
            .unwrap();
    let cancellation = workflow::cancel_workflow_run_persistence(&db, run.id, "测试取消")
        .await
        .unwrap();
    assert!(cancellation.cancelled);
    for checkpoint in [saved, final_checkpoint] {
        let current =
            workflow::workflow_checkpoint_summary_by_step_in(&db, run.id, &checkpoint.step_key)
                .await
                .unwrap()
                .unwrap();
        assert_eq!(
            serde_json::to_value(current).unwrap(),
            serde_json::to_value(checkpoint).unwrap()
        );
    }
}

fn draft_request<T>(
    user_id: i64,
    project_id: i64,
    operation: &str,
    payload: T,
) -> WorkerEnvelope<T> {
    WorkerEnvelope {
        schema_version: WORKER_SCHEMA_VERSION,
        request_id: "draft-read-test".into(),
        trace_id: "draft-read-test".into(),
        principal: WorkerPrincipal {
            kind: WorkerPrincipalKind::User,
            subject: user_id.to_string(),
        },
        operation_id: operation.into(),
        idempotency_key: "draft-read-test".into(),
        project_id: Some(project_id),
        root_project_id: None,
        target_revision: None,
        runtime_config_snapshot_ref: None,
        lease: WorkerLease::control_request(VIDEO_RECORD_WORKER_ID),
        payload,
    }
}

#[tokio::test]
async fn select_segment_rejects_stale_or_corrupt_plan_without_adopting_video() {
    let db = a4n_migration::test_support::connect_test_database().await;
    let owner = insert_user(&db).await;
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: owner.id,
            title: "采用视频片段测试".to_string(),
            description: String::new(),
            project_type: "novel_long".to_string(),
        },
    )
    .await
    .unwrap();
    let chapter = insert_chapter(&db, project.id).await;
    let source_content_sha256 = a4n_domain::source_text_hash(&chapter.content);
    let style_sha256 = a4n_domain::source_text_hash("cinematic");
    let segments = vec![segment(1), segment(2)];
    let recipes = default_video_segment_recipes(&segments, "cinematic", "zh_cn").unwrap();
    let recipe = recipes
        .iter()
        .find(|recipe| recipe.segment_number == 2)
        .unwrap()
        .clone();
    let segment_sha256 = video_segment_content_fingerprint(&segments[1]).unwrap();
    let first_segment_sha256 = video_segment_content_fingerprint(&segments[0]).unwrap();
    let recipe_fingerprint = recipe.generation_fingerprint().unwrap();
    let plan = insert_plan(
        &db,
        project.id,
        chapter.id,
        json!({
            "video_execution_identity": {
                "contract_epoch": VIDEO_EXECUTION_CONTRACT_EPOCH,
                "source_content_sha256": source_content_sha256,
                "shooting_script_identity": VideoShootingScriptIdentityV1 {
                    record_id: 1,
                    revision: 1,
                    source_revision_key: "legacy-source".into(),
                    source_content_sha256: source_content_sha256.clone(),
                    script_sha256: "a".repeat(64),
                    shot_fingerprints: Default::default(),
                },
                "style_sha256": style_sha256,
                "duration_secs": 6,
                "aspect_ratio": "16:9",
                "segment_identities": [
                    {
                        "source_shot_id": "stable-shot",
                        "segment_index_in_shot": 1,
                        "segment_sha256": first_segment_sha256
                    },
                    {
                        "source_shot_id": "stable-shot",
                        "segment_index_in_shot": 2,
                        "segment_sha256": segment_sha256
                    }
                ]
            },
            "segments": segments,
            "segment_recipes": recipes
        }),
    )
    .await;
    let video_identity = |segment_recipe_fingerprint: &str| {
        json!({
            "video_execution_identity": {
                "contract_epoch": VIDEO_EXECUTION_CONTRACT_EPOCH,
                "source_content_sha256": source_content_sha256,
                "style_sha256": style_sha256,
                "duration_secs": 6,
                "aspect_ratio": "16:9",
                "segment_plan_prompt_id": plan.id,
                "source_shot_id": "stable-shot",
                "segment_index_in_shot": 2,
                "segment_sha256": segment_sha256,
                "segment_recipe_fingerprint": segment_recipe_fingerprint
            }
        })
    };
    let matching_video = insert_completed_video(
        &db,
        project.id,
        chapter.id,
        video_identity(&recipe_fingerprint),
        "matching-lineage",
    )
    .await;
    let state = VideoRecordWorker::new(db.clone(), VIDEO_RECORD_WORKER_ID, "test-token").state;

    let failure = state
        .select_segment(selection_request(
            owner.id,
            project.id,
            chapter.id,
            plan.id,
            matching_video.id,
        ))
        .await
        .expect_err("legacy plans without proven shot sources must not accept videos");
    let failure: a4n_worker_contract::WorkerError = failure.into();
    assert!(failure.message.contains("来源已更新"), "{failure:?}");
    let unchanged = chapter_video_prompt::Entity::find_by_id(plan.id)
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        unchanged.metadata_json.as_ref().unwrap()["segment_recipes"][1]["adopted_video_id"],
        Value::Null
    );

    let mut metadata = unchanged.metadata_json.clone().unwrap();
    metadata["segments"][1]["scene_summary"] = json!("内容已变化但执行指纹未更新");
    let mut tampered: chapter_video_prompt::ActiveModel = unchanged.clone().into();
    tampered.metadata_json = Set(Some(metadata));
    tampered.update(&db).await.unwrap();
    let failure = state
        .select_segment(selection_request(
            owner.id,
            project.id,
            chapter.id,
            plan.id,
            matching_video.id,
        ))
        .await
        .expect_err("adoption must validate the stored plan content before accepting its video");
    let failure: a4n_worker_contract::WorkerError = failure.into();
    assert!(failure.message.contains("内容指纹"));
    let mut restored: chapter_video_prompt::ActiveModel = unchanged.clone().into();
    restored.metadata_json = Set(unchanged.metadata_json);
    restored.update(&db).await.unwrap();

    let updated = chapter_video_prompt::Entity::find_by_id(plan.id)
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        updated.metadata_json.unwrap()["segment_recipes"][1]["adopted_video_id"],
        Value::Null
    );
}

async fn insert_user(db: &sea_orm::DatabaseConnection) -> user::Model {
    insert_named_user(db, "video-record-owner").await
}

async fn insert_named_user(db: &sea_orm::DatabaseConnection, username: &str) -> user::Model {
    let now = Utc::now().naive_utc();
    user::ActiveModel {
        username: Set(username.into()),
        email: Set(format!("{username}@example.test")),
        password_hash: Set("test-password-hash".to_string()),
        role: Set("user".to_string()),
        oauth_provider: Set(None),
        oauth_subject: Set(None),
        avatar_url: Set(None),
        is_active: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
        last_login_at: Set(None),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap()
}

async fn insert_chapter(db: &sea_orm::DatabaseConnection, project_id: i64) -> chapter::Model {
    let now = Utc::now().naive_utc();
    chapter::ActiveModel {
        project_id: Set(project_id),
        outline_id: Set(None),
        chapter_number: Set(1),
        title: Set(Some("第一章".to_string())),
        content: Set("章节正文".to_string()),
        word_count: Set(4),
        status: Set("draft".to_string()),
        summary: Set(None),
        style_tags: Set(None),
        analysis_data: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap()
}

async fn insert_plan(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
    chapter_id: i64,
    metadata: Value,
) -> chapter_video_prompt::Model {
    let now = Utc::now().naive_utc();
    chapter_video_prompt::ActiveModel {
        project_id: Set(project_id),
        chapter_id: Set(chapter_id),
        style: Set(Some("cinematic".to_string())),
        prompt_type: Set("frame_segment_plan".to_string()),
        workflow_mode: Set("shared_segment_plan".to_string()),
        shot_number: Set(0),
        title: Set(Some("共享片段规划".to_string())),
        scene_summary: Set(None),
        visual_prompt: Set("{}".to_string()),
        motion_prompt: Set(None),
        negative_prompt: Set(None),
        duration_secs: Set(6),
        aspect_ratio: Set(Some("16:9".to_string())),
        reference_image_ids_json: Set(None),
        status: Set("completed".to_string()),
        generated_video_id: Set(None),
        metadata_json: Set(Some(metadata)),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap()
}

async fn insert_completed_video(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
    chapter_id: i64,
    metadata: Value,
    label: &str,
) -> generated_video::Model {
    let video = a4n_db::video::create_generated_video_record(
        db,
        CreateGeneratedVideoRecordDraftInput {
            project_id,
            chapter_id: Some(chapter_id),
            video_type: a4n_domain::video_workflow::VIDEO_TYPE_CHAPTER.to_string(),
            workflow_mode: Some("chat_video".to_string()),
            prompt: "测试视频".to_string(),
            negative_prompt: None,
            model: "test-model".to_string(),
            width: 1280,
            height: 720,
            duration_secs: 6.0,
            fps: 24,
            source_video_id: None,
            source_image_id: None,
            provider_job_id: None,
            metadata_json: Some(metadata),
        },
    )
    .await
    .unwrap();
    let mut active: generated_video::ActiveModel = video.into();
    active.status = Set(a4n_domain::video_workflow::VIDEO_STATUS_COMPLETED.to_string());
    active.file_path = Set(Some(format!("projects/{project_id}/videos/{label}.mp4")));
    active.update(db).await.unwrap()
}

#[tokio::test]
async fn assembly_push_reservation_rejects_concurrency_and_holds_package_drain() {
    use a4n_api_contract::video::{
        CreateAssemblyPushRecordInput, VideoAssemblyPushApplicationPort,
    };
    use a4n_db::package::{
        ensure_host_package_states, host_package_state, package_workload_snapshot,
        start_package_lifecycle,
    };
    use a4n_error::AppError;

    let db = a4n_migration::test_support::connect_test_database().await;
    let owner = insert_user(&db).await;
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: owner.id,
            title: "成片推送排空".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let chapter = insert_chapter(&db, project.id).await;
    let source = insert_completed_video(
        &db,
        project.id,
        chapter.id,
        json!({"shot_number": 1}),
        "assembly-source",
    )
    .await;
    ensure_host_package_states(&db, &["video".into()])
        .await
        .unwrap();
    let handle = DbHandle::new(Arc::new(db.clone()));
    let application = VideoRecordApplication::new(handle.clone());
    let input = CreateAssemblyPushRecordInput {
        project_id: project.id,
        chapter_id: chapter.id,
        workflow_mode: "chat_video".into(),
        end_video_id: None,
    };
    let (first, second) = tokio::join!(
        application.create_assembly_push_record(owner.id, input.clone()),
        application.create_assembly_push_record(owner.id, input.clone()),
    );
    let (reserved, refused) = match (first, second) {
        (Ok(reserved), Err(refused)) | (Err(refused), Ok(reserved)) => (reserved, refused),
        outcomes => panic!("expected exactly one reservation: {outcomes:?}"),
    };
    assert_eq!(reserved.clips[0].video_id, source.id);
    assert_eq!(reserved.push_index, 1);
    assert!(
        matches!(refused, AppError::InvalidState { current, .. } if current == "assembly_push_running")
    );
    let update_prompt = |expected_updated_at| {
        a4n_db::video::update_generated_video_record(
            &db,
            source.id,
            UpdateGeneratedVideoRecordInput {
                prompt: Some("更新后的片段提示词".into()),
                expected_updated_at: Some(expected_updated_at),
                ..Default::default()
            },
        )
    };
    let error = update_prompt(source.updated_at.and_utc().to_rfc3339())
        .await
        .unwrap_err();
    assert!(error.to_string().contains("已推送到成片后处理"));
    let favorite = a4n_db::video::update_generated_video_record(
        &db,
        source.id,
        UpdateGeneratedVideoRecordInput {
            is_favorite: Some(true),
            expected_updated_at: Some(source.updated_at.and_utc().to_rfc3339()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(favorite.is_favorite);
    assert_eq!(favorite.prompt, source.prompt);
    let snapshot = package_workload_snapshot(&db, "video").await.unwrap();
    assert_eq!(snapshot.assembly_push_ids, [reserved.record_id]);
    assert!(
        package_workload_snapshot(&db, "canvas")
            .await
            .unwrap()
            .is_empty()
    );

    let version = host_package_state(&db, "video")
        .await
        .unwrap()
        .unwrap()
        .status_version;
    start_package_lifecycle(
        &db,
        "test-disable-video",
        "video",
        "disable",
        None,
        owner.id,
        version,
    )
    .await
    .unwrap();
    let blocked = application
        .create_assembly_push_record(owner.id, input)
        .await
        .unwrap_err();
    assert!(
        blocked.to_string().contains("operation_in_progress"),
        "{blocked}"
    );
    assert_eq!(
        a4n_db::video::recover_stale_generated_videos_without_provider_job(&handle)
            .await
            .unwrap(),
        1
    );
    assert!(
        package_workload_snapshot(&db, "video")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        update_prompt(favorite.updated_at.and_utc().to_rfc3339())
            .await
            .unwrap()
            .prompt,
        "更新后的片段提示词",
    );
}

#[tokio::test]
async fn postprocess_record_requires_the_prepared_base_version() {
    use a4n_api_contract::video::{
        AssemblyPostprocessEditRecordInput, AssemblyPostprocessOperation,
        PrepareAssemblyPostprocessEditInput, VideoAssemblyPostprocessApplicationPort,
    };
    use a4n_domain::video_workflow::{VIDEO_STATUS_COMPLETED, VIDEO_TYPE_ASSEMBLY_PUSH};

    let db = a4n_migration::test_support::connect_test_database().await;
    let owner = insert_user(&db).await;
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: owner.id,
            title: "后处理版本链".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let chapter = insert_chapter(&db, project.id).await;
    let source = insert_completed_video(&db, project.id, chapter.id, json!({}), "clip").await;
    let push = insert_completed_video(
        &db,
        project.id,
        chapter.id,
        json!({
            "assembly_push": {
                "status": "pending", "push_index": 1, "source_video_ids": [source.id]
            }
        }),
        "push",
    )
    .await;
    let mut push_row: generated_video::ActiveModel = push.into();
    push_row.video_type = Set(VIDEO_TYPE_ASSEMBLY_PUSH.into());
    let push = push_row.update(&db).await.unwrap();
    let app = VideoRecordApplication::new(DbHandle::new(Arc::new(db.clone())));
    let plan = app
        .prepare_assembly_postprocess_edit(
            owner.id,
            PrepareAssemblyPostprocessEditInput {
                push_video_id: push.id,
                operation: AssemblyPostprocessOperation::Delete,
                source_video_id: None,
                has_uploaded_source: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(plan.base.id, push.id);
    let input = AssemblyPostprocessEditRecordInput {
        project_id: project.id,
        push_video_id: push.id,
        expected_base_video_id: plan.base.id,
        expected_base_updated_at: plan.base.updated_at,
        operation: AssemblyPostprocessOperation::Delete,
        at_secs: None,
        start_secs: Some(1.0),
        end_secs: Some(2.0),
        source_video_id: None,
        source_file_name: None,
        source_duration_secs: None,
    };
    let first = app
        .create_assembly_postprocess_edit_record(owner.id, input.clone())
        .await
        .unwrap();
    assert_eq!(first.video.source_video_id, Some(push.id));
    assert_eq!(first.video.duration_secs, 5.0);
    let mut first_row: generated_video::ActiveModel =
        generated_video::Entity::find_by_id(first.video.id)
            .one(&db)
            .await
            .unwrap()
            .unwrap()
            .into();
    first_row.status = Set(VIDEO_STATUS_COMPLETED.into());
    first_row.update(&db).await.unwrap();

    let err = app
        .create_assembly_postprocess_edit_record(owner.id, input)
        .await
        .unwrap_err();
    assert!(
        matches!(err, a4n_error::AppError::InvalidArgument(message) if message.contains("基底视频已变化"))
    );
    let rows =
        a4n_db::video::read_models::generated_videos_for_chapter(&db, project.id, chapter.id)
            .await
            .unwrap();
    assert_eq!(rows.len(), 3);
}

#[tokio::test]
async fn saved_recipe_edit_checks_scope_and_references_before_writing() {
    use a4n_worker_contract::{WorkerError, WorkerErrorCode};

    let db = a4n_migration::test_support::connect_test_database().await;
    let owner = insert_user(&db).await;
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: owner.id,
            title: "修改片段执行方案".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let chapter = insert_chapter(&db, project.id).await;
    let plan = insert_plan(&db, project.id, chapter.id, json!({})).await;
    let recipes =
        default_video_segment_recipes(&[segment(1), segment(2)], "cinematic", "zh_cn").unwrap();
    let mut recipe = recipes[0].clone();
    recipe.video_library_image_ids = vec![i64::MAX];
    let state = VideoRecordWorker::new(db.clone(), VIDEO_RECORD_WORKER_ID, "test").state;
    let request = |scope| {
        user_request(
            owner.id,
            scope,
            VIDEO_PROMPT_RECIPE_UPDATE_OPERATION,
            UpdateChapterVideoSegmentRecipeInput {
                prompt_id: plan.id,
                recipe: recipe.clone(),
            },
        )
    };

    let wrong_scope: WorkerError = state
        .update_chapter_video_segment_recipe(request(project.id + 1))
        .await
        .unwrap_err()
        .into();
    assert_eq!(wrong_scope.code, WorkerErrorCode::InvalidRequest);
    let mut service_request = request(project.id);
    service_request.principal = WorkerPrincipal {
        kind: WorkerPrincipalKind::Service,
        subject: "runtime".into(),
    };
    let not_user: WorkerError = state
        .update_chapter_video_segment_recipe(service_request)
        .await
        .unwrap_err()
        .into();
    assert_eq!(not_user.code, WorkerErrorCode::Unauthorized);
    let missing_image: WorkerError = state
        .update_chapter_video_segment_recipe(request(project.id))
        .await
        .unwrap_err()
        .into();
    assert_eq!(missing_image.code, WorkerErrorCode::NotFound);
    assert!(missing_image.message.contains("参考图片不存在"));
    let stored = chapter_video_prompt::Entity::find_by_id(plan.id)
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.metadata_json, plan.metadata_json);
    assert_eq!(stored.updated_at, plan.updated_at);
}

fn selection_request(
    user_id: i64,
    project_id: i64,
    chapter_id: i64,
    plan_id: i64,
    video_id: i64,
) -> WorkerEnvelope<VideoSegmentSelectionInput> {
    user_request(
        user_id,
        project_id,
        VIDEO_RECORD_SELECT_SEGMENT_OPERATION,
        VideoSegmentSelectionInput {
            project_id,
            chapter_id,
            video_id,
            input: a4n_video_record_worker_contract::SelectSegmentVideoInput {
                segment_plan_prompt_id: plan_id,
                target_segment: a4n_api_contract::video::VideoSegmentTarget {
                    source_shot_id: "stable-shot".to_string(),
                    segment_index_in_shot: 2,
                },
            },
        },
    )
}

fn user_request<T>(
    user_id: i64,
    project_id: i64,
    operation: &str,
    payload: T,
) -> WorkerEnvelope<T> {
    WorkerEnvelope {
        schema_version: WORKER_SCHEMA_VERSION,
        request_id: format!("{operation}-{project_id}"),
        trace_id: "video-record-test".to_string(),
        principal: WorkerPrincipal {
            kind: WorkerPrincipalKind::User,
            subject: user_id.to_string(),
        },
        operation_id: operation.to_string(),
        idempotency_key: format!("{operation}-{project_id}"),
        project_id: Some(project_id),
        root_project_id: None,
        target_revision: None,
        runtime_config_snapshot_ref: None,
        lease: WorkerLease {
            worker_id: VIDEO_RECORD_WORKER_ID.to_string(),
            epoch: 1,
            fence_token: "test-fence".to_string(),
            expires_at: "9999-12-31T23:59:59Z".to_string(),
        },
        payload,
    }
}

pub(super) fn segment(segment_number: i32) -> VideoSegmentPlanV2 {
    let index = segment_number;
    serde_json::from_value(json!({
        "schema_version": "video_segment_plan_v2",
        "segment_number": segment_number,
        "source_shot_id": "stable-shot",
        "segment_index_in_shot": index,
        "shot_segment_count": 2,
        "covered_beat_ids": [],
        "title": format!("片段 {segment_number}"),
        "scene_summary": "场景",
        "blocking_summary": "调度",
        "spatial_anchors": [],
        "emotion_action_goals": [],
        "video_intent": {"hook":"h","audience_effect":"a","rhythm":"r","visual_priority":"v"},
        "emotional_arc": {"start":"s","turn":"t","end":"e","function":"f"},
        "performance_plan": {"movement_path":"m","body_performance":"b","gaze_and_hands":"g","pause_or_reaction":"p","camera_relationship":"c","time_blocks":[],"action_script":[]},
        "material_coverage": {"required_entities":[],"missing_or_weak_references":[],"risk_note":"r"},
        "transition_to_next": null,
        "source_span_ids": ["span-1"],
        "duration_secs": 6,
        "aspect_ratio": "16:9",
        "reference_image_ids": []
    }))
    .unwrap()
}
