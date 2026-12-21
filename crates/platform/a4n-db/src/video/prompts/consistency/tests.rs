use super::sync::{generated_prompt_status, validate_prompt_sync_draft};
use super::*;
use a4n_db_models::models::{
    chapter::{chapter, chapter_video_prompt},
    generation::{generation_run, generation_run_target},
    project::source_snapshot_chapter,
};
use a4n_domain::generation::RecordCompletedGenerationRunInput;
use a4n_domain::video_prompt::{
    ChapterVideoPromptPatch, ChapterVideoPromptRecord, ChapterVideoPromptRecordFields,
    ChapterVideoPromptSyncDraft, ChapterVideoPromptSyncPolicy, PreparedVideoPromptGenerationTrace,
};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait,
    PaginatorTrait, QueryFilter, Set, Statement, TransactionTrait,
};
use serde_json::{Value, json};

use crate::video::VideoDbError;
use crate::video::prompts::record_mapping::chapter_video_prompt_record_from_model;

async fn setup_db() -> DatabaseConnection {
    let db = a4n_migration::test_support::connect_test_database().await;
    let owner = crate::auth::create_user(
        &db,
        "video-prompt-test-owner",
        "video-prompt-test-owner@example.test",
        "test-password",
        a4n_domain::auth::ROLE_USER,
    )
    .await
    .expect("video prompt test owner must be created");
    assert_eq!(owner.id, 1);
    db
}

fn prompt_record(prompt: &chapter_video_prompt::Model) -> ChapterVideoPromptRecord {
    chapter_video_prompt_record_from_model(prompt.clone())
}

async fn insert_project(db: &impl crate::DbExecutor) -> i64 {
    crate::project::create_project_record(
        db,
        crate::project::CreateProjectRecordInput {
            user_id: 1,
            title: "视频提示词事务测试".to_string(),
            description: String::new(),
            project_type: "novel_long".to_string(),
        },
    )
    .await
    .unwrap()
    .id
}

async fn insert_chapter(db: &impl crate::DbExecutor, project_id: i64) -> chapter::Model {
    let now = chrono::Utc::now().naive_utc();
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

async fn insert_prompt(
    db: &impl crate::DbExecutor,
    project_id: i64,
    chapter_id: i64,
) -> chapter_video_prompt::Model {
    let now = chrono::Utc::now().naive_utc();
    chapter_video_prompt::ActiveModel {
        project_id: Set(project_id),
        chapter_id: Set(chapter_id),
        style: Set(Some("电影感写实".to_string())),
        prompt_type: Set("video_prompt".to_string()),
        workflow_mode: Set("boundary_frames".to_string()),
        shot_number: Set(1),
        title: Set(Some("镜头一".to_string())),
        scene_summary: Set(Some("雨夜对峙".to_string())),
        visual_prompt: Set("原始提示词".to_string()),
        motion_prompt: Set(Some("慢推镜头".to_string())),
        negative_prompt: Set(None),
        duration_secs: Set(6),
        aspect_ratio: Set(Some("16:9".to_string())),
        reference_image_ids_json: Set(None),
        status: Set("completed".to_string()),
        generated_video_id: Set(None),
        metadata_json: Set(Some(json!({
            "prompt_output_language": "zh_cn",
            "video_execution_identity": {"duration_secs": 6}
        }))),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap()
}

#[tokio::test]
async fn stale_video_prompt_write_keeps_the_winning_window_value() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let prompt = insert_prompt(&db, project_id, chapter.id).await;
    let stale_version = prompt.updated_at.to_string();

    let updated = update_chapter_video_prompt_with_policy_expected(
        &db,
        prompt.id,
        ChapterVideoPromptPatch {
            visual_prompt: Some("窗口 B 的最新提示词".to_string()),
            ..Default::default()
        },
        true,
        &stale_version,
    )
    .await
    .expect("current version update");
    assert_eq!(updated.visual_prompt, "窗口 B 的最新提示词");

    let stale = update_chapter_video_prompt_with_policy_expected(
        &db,
        prompt.id,
        ChapterVideoPromptPatch {
            visual_prompt: Some("窗口 A 的旧提示词".to_string()),
            ..Default::default()
        },
        true,
        &stale_version,
    )
    .await;
    assert!(matches!(stale, Err(VideoDbError::InvalidArgument(_))));
    let persisted = chapter_video_prompt::Entity::find_by_id(prompt.id)
        .one(&db)
        .await
        .unwrap()
        .expect("video prompt");
    assert_eq!(persisted.visual_prompt, "窗口 B 的最新提示词");
}

#[tokio::test]
async fn concurrent_video_prompt_write_reads_the_version_after_project_lock() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let prompt = insert_prompt(&db, project_id, chapter.id).await;
    let stale_version = prompt.updated_at.to_string();
    let holder = db.begin().await.unwrap();
    crate::project::project_write_identity_for_update(&holder, project_id)
        .await
        .unwrap()
        .expect("project row lock");

    let update_db = db.clone();
    let prompt_id = prompt.id;
    let stale_update = tokio::spawn(async move {
        update_chapter_video_prompt_with_policy_expected(
            &update_db,
            prompt_id,
            ChapterVideoPromptPatch {
                visual_prompt: Some("窗口 A 的旧提示词".to_string()),
                ..Default::default()
            },
            true,
            &stale_version,
        )
        .await
    });
    wait_for_database_lock_wait(&db).await;

    let mut winner: chapter_video_prompt::ActiveModel =
        chapter_video_prompt::Entity::find_by_id(prompt.id)
            .one(&holder)
            .await
            .unwrap()
            .expect("video prompt")
            .into();
    winner.visual_prompt = Set("窗口 B 在锁内提交的最新提示词".to_string());
    winner.updated_at = Set(chrono::Utc::now().naive_utc() + chrono::Duration::seconds(1));
    winner.update(&holder).await.unwrap();
    holder.commit().await.unwrap();

    assert!(matches!(
        stale_update.await.unwrap(),
        Err(VideoDbError::InvalidArgument(_))
    ));
    let persisted = chapter_video_prompt::Entity::find_by_id(prompt.id)
        .one(&db)
        .await
        .unwrap()
        .expect("video prompt");
    assert_eq!(persisted.visual_prompt, "窗口 B 在锁内提交的最新提示词");
}

async fn wait_for_database_lock_wait(db: &DatabaseConnection) {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let waiting: i64 = db
                .query_one(Statement::from_string(
                    DbBackend::Postgres,
                    "SELECT COUNT(*)::BIGINT AS waiting FROM pg_stat_activity \
                     WHERE datname = current_database() AND pid <> pg_backend_pid() \
                     AND wait_event_type = 'Lock'",
                ))
                .await
                .expect("read database lock waits")
                .expect("pg_stat_activity row")
                .try_get("", "waiting")
                .expect("lock wait count");
            if waiting > 0 {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("stale update waits for the project write lock");
}

fn completed_run_input(
    project_id: i64,
) -> crate::generation::RecordCompletedGenerationRunWithCheckpointInput {
    crate::generation::RecordCompletedGenerationRunWithCheckpointInput {
        run: RecordCompletedGenerationRunInput {
            project_id,
            workflow: "video_prompt_generation".to_string(),
            step_key: "video_prompt_update_transaction_test".to_string(),
            title: "视频提示词事务测试".to_string(),
            model_kind: "llm".to_string(),
            provider: None,
            model: None,
            prompt_template_names_json: None,
            prompt_template_hashes_json: None,
            rendered_messages_json: None,
            rendered_prompts_json: None,
            input_variables_json: None,
            source_refs_json: None,
            media_refs_json: None,
            request_json: None,
            response_summary_json: None,
            targets: Vec::new(),
        },
        checkpoint: crate::generation::GenerationRunCheckpointContext {
            parsed_output_json: Some(json!({"existing": true})),
            artifact_refs_json: Some(json!({
                "targets": [{
                    "target_kind": "existing",
                    "target_table": "existing_table",
                    "target_id": 9,
                }]
            })),
            ..Default::default()
        },
    }
}

fn update_input(visual_prompt: &str) -> ChapterVideoPromptPatch {
    ChapterVideoPromptPatch {
        visual_prompt: Some(visual_prompt.to_string()),
        ..Default::default()
    }
}

fn stage_metadata(source_hash: &str) -> serde_json::Value {
    json!({
        "prompt_output_language": "zh_cn",
        "source": {"content_sha256": source_hash},
        "video_execution_identity": {
            "contract_epoch": 1,
            "source_content_sha256": source_hash,
            "style_sha256": "style",
            "duration_secs": 6,
            "aspect_ratio": "16:9",
            "segment_plan_prompt_id": 10,
            "source_shot_id": "shot-1",
            "segment_index_in_shot": 1,
            "segment_sha256": "segment-1",
            "segment_recipe_fingerprint": "recipe-1"
        }
    })
}

async fn update_prompt_stage(
    db: &impl crate::DbExecutor,
    prompt: chapter_video_prompt::Model,
    prompt_type: &str,
    workflow_mode: &str,
    metadata_json: serde_json::Value,
) -> chapter_video_prompt::Model {
    let mut active: chapter_video_prompt::ActiveModel = prompt.into();
    active.prompt_type = Set(prompt_type.to_string());
    active.workflow_mode = Set(workflow_mode.to_string());
    active.metadata_json = Set(Some(metadata_json));
    active.update(db).await.unwrap()
}

fn sync_draft(
    project_id: i64,
    chapter_id: i64,
    prompt_type: &str,
    workflow_mode: &str,
    shot_number: i32,
) -> ChapterVideoPromptSyncDraft {
    ChapterVideoPromptSyncDraft {
        fields: ChapterVideoPromptRecordFields {
            project_id,
            chapter_id,
            style: Some("测试风格".to_string()),
            prompt_type: prompt_type.to_string(),
            workflow_mode: workflow_mode.to_string(),
            shot_number,
            title: Some(format!("镜头 {shot_number}")),
            scene_summary: None,
            visual_prompt: format!("提示词 {shot_number}"),
            motion_prompt: None,
            negative_prompt: None,
            duration_secs: 6,
            aspect_ratio: Some("16:9".to_string()),
            reference_image_ids_json: Some(json!([])),
            metadata_json: Some(json!({
                "contract_version": "test",
                "source": {"content_sha256": "same-source"}
            })),
        },
        generation_trace: None,
    }
}

#[tokio::test]
async fn prompt_dependency_query_preserves_chain_fields() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let current = insert_prompt(&db, project_id, chapter.id).await;
    let sibling = insert_prompt(&db, project_id, chapter.id).await;

    let rows = crate::video::chapter_video_prompt_sibling_dependency_records(
        &db, project_id, chapter.id, current.id,
    )
    .await
    .expect("dependency candidate query must succeed");

    assert_eq!(
        rows.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![sibling.id]
    );
    assert_eq!(rows[0].project_id, project_id);
    assert_eq!(rows[0].chapter_id, chapter.id);
    assert_eq!(rows[0].style.as_deref(), Some("电影感写实"));
    assert_eq!(rows[0].prompt_type, "video_prompt");
    assert_eq!(rows[0].workflow_mode, "boundary_frames");
    assert_eq!(rows[0].aspect_ratio.as_deref(), Some("16:9"));
    assert_eq!(
        rows[0].metadata_json.as_ref().and_then(|metadata| {
            metadata
                .get("prompt_output_language")
                .and_then(serde_json::Value::as_str)
        }),
        Some("zh_cn")
    );
}

#[tokio::test]
async fn prompt_mutability_batch_preserves_later_stage_guard() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let frame = update_prompt_stage(
        &db,
        insert_prompt(&db, project_id, chapter.id).await,
        chapter_video_prompt::PROMPT_TYPE_FRAME,
        chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
        stage_metadata("same-source"),
    )
    .await;
    let video = update_prompt_stage(
        &db,
        insert_prompt(&db, project_id, chapter.id).await,
        chapter_video_prompt::PROMPT_TYPE_VIDEO,
        chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
        stage_metadata("same-source"),
    )
    .await;

    let downstream = prompt_downstream_dependencies(&db, frame.id).await.unwrap();
    assert_eq!(downstream.prompt_ids, vec![video.id]);
    assert!(downstream.image_ids.is_empty());

    let frame_record = prompt_record(&frame);
    let error = ensure_chapter_video_prompt_stages_mutable(&db, &[frame_record], "编辑")
        .await
        .expect_err("a later video prompt must keep the frame prompt immutable");
    assert!(matches!(
        error,
        VideoDbError::InvalidArgument(message)
            if message.contains("后续视频提示词")
                && message.contains("不能编辑边界帧提示词")
    ));
    assert!(
        chapter_video_prompt::Entity::find_by_id(video.id)
            .one(&db)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn prompt_mutability_batch_preserves_segment_plan_guard() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let plan_metadata = json!({
        "source": {"content_sha256": "same-source"},
        "video_execution_identity": {
            "contract_epoch": 1,
            "source_content_sha256": "same-source",
            "style_sha256": "style",
            "duration_secs": 6,
            "aspect_ratio": "16:9",
            "segment_identities": [{
                "source_shot_id": "shot-1",
                "segment_index_in_shot": 1,
                "segment_sha256": "segment-1"
            }]
        }
    });
    let plan = update_prompt_stage(
        &db,
        insert_prompt(&db, project_id, chapter.id).await,
        chapter_video_prompt::PROMPT_TYPE_FRAME_SEGMENT_PLAN,
        chapter_video_prompt::WORKFLOW_MODE_SHARED_SEGMENT_PLAN,
        plan_metadata,
    )
    .await;
    let mut video_metadata = stage_metadata("same-source");
    video_metadata["video_execution_identity"]["segment_plan_prompt_id"] = json!(plan.id);
    let _video = update_prompt_stage(
        &db,
        insert_prompt(&db, project_id, chapter.id).await,
        chapter_video_prompt::PROMPT_TYPE_VIDEO,
        chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
        video_metadata,
    )
    .await;

    let plan_record = prompt_record(&plan);
    let error = ensure_chapter_video_prompt_stages_mutable(&db, &[plan_record], "编辑")
        .await
        .expect_err("a later video must keep the segment plan immutable");
    assert!(matches!(
        error,
        VideoDbError::InvalidArgument(message)
            if message.contains("后续视频提示词")
                && message.contains("不能编辑视频片段规划")
    ));
}

#[tokio::test]
async fn prompt_mutability_batch_keeps_non_ignored_later_video_guard() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let frame = update_prompt_stage(
        &db,
        insert_prompt(&db, project_id, chapter.id).await,
        chapter_video_prompt::PROMPT_TYPE_FRAME,
        chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
        stage_metadata("same-source"),
    )
    .await;
    let ignored_video = update_prompt_stage(
        &db,
        insert_prompt(&db, project_id, chapter.id).await,
        chapter_video_prompt::PROMPT_TYPE_VIDEO,
        chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
        stage_metadata("same-source"),
    )
    .await;
    let second_video = update_prompt_stage(
        &db,
        insert_prompt(&db, project_id, chapter.id).await,
        chapter_video_prompt::PROMPT_TYPE_VIDEO,
        chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
        stage_metadata("same-source"),
    )
    .await;

    let frame_record = prompt_record(&frame);
    let error = ensure_chapter_video_prompt_stages_mutable_ignoring(
        &db,
        &[frame_record],
        "编辑",
        &std::collections::BTreeSet::from([ignored_video.id]),
    )
    .await
    .expect_err("an unignored later video must keep the frame prompt immutable");
    assert!(matches!(
        error,
        VideoDbError::InvalidArgument(message)
            if message.contains("后续视频提示词")
                && message.contains("不能编辑边界帧提示词")
    ));
    assert!(
        chapter_video_prompt::Entity::find_by_id(second_video.id)
            .one(&db)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn prompt_mutability_batch_preserves_generated_frame_guard() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let frame = update_prompt_stage(
        &db,
        insert_prompt(&db, project_id, chapter.id).await,
        chapter_video_prompt::PROMPT_TYPE_FRAME,
        chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
        stage_metadata("frame-source"),
    )
    .await;
    let image = crate::video::create_generated_image_record(
        &db,
        a4n_domain::media::CreateGeneratedImageRecordDraftInput {
            project_id,
            image_type: "video_key_frame".to_string(),
            file_path: "images/batch-guard.png".to_string(),
            prompt: "frame".to_string(),
            model: "test".to_string(),
            width: 512,
            height: 512,
            file_size: Some(1),
            chapter_id: Some(chapter.id),
            panel_id: None,
            metadata_json: Some(json!({
                "generation_context": {
                    "source": "video_boundary_frame_prompt",
                    "prompt_id": frame.id
                }
            })),
            created_at: None,
        },
    )
    .await
    .unwrap();

    let frame_record = prompt_record(&frame);
    let error = ensure_chapter_video_prompt_stages_mutable(&db, &[frame_record], "删除")
        .await
        .expect_err("a generated frame image must keep its prompt immutable");
    assert!(matches!(
        error,
        VideoDbError::InvalidArgument(message)
            if message.contains("边界帧图片")
                && message.contains(&format!("#{}", image.id))
                && message.contains("不能删除边界帧提示词")
    ));
}

#[tokio::test]
async fn prompt_mutability_batch_can_skip_generated_frame_guard() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let frame = update_prompt_stage(
        &db,
        insert_prompt(&db, project_id, chapter.id).await,
        chapter_video_prompt::PROMPT_TYPE_FRAME,
        chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
        stage_metadata("frame-source"),
    )
    .await;
    crate::video::create_generated_image_record(
        &db,
        a4n_domain::media::CreateGeneratedImageRecordDraftInput {
            project_id,
            image_type: "video_key_frame".to_string(),
            file_path: "images/skip-batch-guard.png".to_string(),
            prompt: "frame".to_string(),
            model: "test".to_string(),
            width: 512,
            height: 512,
            file_size: Some(1),
            chapter_id: Some(chapter.id),
            panel_id: None,
            metadata_json: Some(json!({
                "generation_context": {
                    "source": "video_boundary_frame_prompt",
                    "prompt_id": frame.id
                }
            })),
            created_at: None,
        },
    )
    .await
    .unwrap();

    let frame_record = prompt_record(&frame);
    ensure_chapter_video_prompt_stages_mutable_skipping_generated_images(
        &db,
        &[frame_record],
        "删除",
    )
    .await
    .expect("boundary synchronization intentionally skips prompts with generated images");
}

#[tokio::test]
async fn prompt_delete_batch_preserves_generated_frame_guard() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let first = update_prompt_stage(
        &db,
        insert_prompt(&db, project_id, chapter.id).await,
        chapter_video_prompt::PROMPT_TYPE_FRAME,
        chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
        stage_metadata("frame-source"),
    )
    .await;
    let second = update_prompt_stage(
        &db,
        insert_prompt(&db, project_id, chapter.id).await,
        chapter_video_prompt::PROMPT_TYPE_FRAME,
        chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
        stage_metadata("frame-source"),
    )
    .await;
    let image = crate::video::create_generated_image_record(
        &db,
        a4n_domain::media::CreateGeneratedImageRecordDraftInput {
            project_id,
            image_type: "video_key_frame".to_string(),
            file_path: "images/delete-batch-guard.png".to_string(),
            prompt: "frame".to_string(),
            model: "test".to_string(),
            width: 512,
            height: 512,
            file_size: Some(1),
            chapter_id: Some(chapter.id),
            panel_id: None,
            metadata_json: Some(json!({
                "generation_context": {
                    "source": "video_boundary_frame_prompt",
                    "prompt_id": second.id
                }
            })),
            created_at: None,
        },
    )
    .await
    .unwrap();

    let error = delete_chapter_video_prompts_with_policy(&db, &[first.id, second.id], false)
        .await
        .expect_err("a generated image must keep its frame prompt immutable");
    assert!(matches!(
        error,
        VideoDbError::InvalidArgument(message)
            if message.contains("边界帧图片")
                && message.contains(&format!("#{}", image.id))
                && message.contains("不能删除边界帧提示词")
    ));
    assert_eq!(
        chapter_video_prompt::Entity::find()
            .filter(chapter_video_prompt::Column::Id.is_in([first.id, second.id]))
            .count(&db)
            .await
            .unwrap(),
        2
    );
}

#[tokio::test]
async fn prompt_delete_batch_ignores_deleted_downstream_dependency() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let frame = update_prompt_stage(
        &db,
        insert_prompt(&db, project_id, chapter.id).await,
        chapter_video_prompt::PROMPT_TYPE_FRAME,
        chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
        stage_metadata("same-source"),
    )
    .await;
    let video = update_prompt_stage(
        &db,
        insert_prompt(&db, project_id, chapter.id).await,
        chapter_video_prompt::PROMPT_TYPE_VIDEO,
        chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
        stage_metadata("same-source"),
    )
    .await;

    let deleted = delete_chapter_video_prompts_with_policy(&db, &[frame.id, video.id], false)
        .await
        .expect("dependencies inside the deletion batch must be ignored");
    assert_eq!(deleted, 2);
    assert_eq!(
        chapter_video_prompt::Entity::find()
            .filter(chapter_video_prompt::Column::Id.is_in([frame.id, video.id]))
            .count(&db)
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn prompt_mutability_batch_rejects_mixed_chapters() {
    let db = setup_db().await;
    let first_project_id = insert_project(&db).await;
    let first_chapter = insert_chapter(&db, first_project_id).await;
    let second_project_id = insert_project(&db).await;
    let second_chapter = insert_chapter(&db, second_project_id).await;
    let first = insert_prompt(&db, first_project_id, first_chapter.id).await;
    let second = insert_prompt(&db, second_project_id, second_chapter.id).await;

    let prompt_records = [prompt_record(&first), prompt_record(&second)];
    let error = ensure_chapter_video_prompt_stages_mutable(&db, &prompt_records, "编辑")
        .await
        .expect_err("batch mutability must have one project/chapter scope");
    assert!(matches!(
        error,
        VideoDbError::InvalidArgument(message)
            if message == "批量视频提示词可变性校验必须属于同一项目章节"
    ));
}

#[tokio::test]
async fn prompt_candidate_query_returns_only_chain_fields() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let prompt = insert_prompt(&db, project_id, chapter.id).await;
    let mut frame: chapter_video_prompt::ActiveModel = prompt.into();
    frame.prompt_type = Set(chapter_video_prompt::PROMPT_TYPE_FRAME.to_string());
    frame.workflow_mode = Set(chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES.to_string());
    frame.shot_number = Set(2);
    frame.metadata_json = Set(Some(json!({
        "prompt_output_language": "zh_cn",
        "contract_version": "boundary-frame",
        "source_prompt_type": chapter_video_prompt::PROMPT_TYPE_FRAME_SEGMENT_PLAN,
        "video_execution_identity": {"segment_sha256": "segment-2"}
    })));
    let frame = frame.update(&db).await.unwrap();

    let rows = crate::video::chapter_video_boundary_frame_prompt_candidates(
        &db, project_id, chapter.id, 2, 2,
    )
    .await
    .expect("candidate query must hydrate its narrow record");

    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, frame.id);
    assert_eq!(rows[0].prompt_type, chapter_video_prompt::PROMPT_TYPE_FRAME);
    assert_eq!(
        rows[0].workflow_mode,
        chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES
    );
    assert_eq!(rows[0].shot_number, 2);
    assert_eq!(
        rows[0].metadata_json.as_ref().and_then(|metadata| {
            metadata
                .get("video_execution_identity")
                .and_then(|identity| identity.get("segment_sha256"))
                .and_then(serde_json::Value::as_str)
        }),
        Some("segment-2")
    );
}

#[tokio::test]
async fn segment_recipe_update_writes_only_the_locked_plan_metadata() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let original = insert_prompt(&db, project_id, chapter.id).await;
    let (segment, recipe) = segment_recipe_fixture();

    let mut active: chapter_video_prompt::ActiveModel = original.clone().into();
    active.style = Set(Some("cinematic".to_string()));
    active.prompt_type = Set("frame_segment_plan".to_string());
    active.workflow_mode = Set("shared_segment_plan".to_string());
    active.shot_number = Set(0);
    active.metadata_json = Set(Some(json!({
        "video_execution_identity": {
            "source_content_sha256": a4n_domain::source_text_hash(&chapter.content)
        },
        "segments": [segment],
        "segment_recipes": [recipe.clone()]
    })));
    let plan = active.update(&db).await.unwrap();

    let mut updated: a4n_video_contract::VideoSegmentExecutionRecipeV1 =
        serde_json::from_value(recipe).unwrap();
    updated.workflow_mode = a4n_video_contract::VideoSegmentWorkflowModeV1::Storyboard;
    updated.guidance_mode = a4n_video_contract::VideoSegmentGuidanceModeV1::SystemFrames;
    let recipes = update_chapter_video_segment_recipe(&db, plan.id, updated)
        .await
        .unwrap();

    assert_eq!(recipes.len(), 1);
    assert_eq!(
        recipes[0].workflow_mode,
        a4n_video_contract::VideoSegmentWorkflowModeV1::Storyboard
    );
    let stored = chapter_video_prompt::Entity::find_by_id(plan.id)
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.visual_prompt, original.visual_prompt);
    assert_eq!(
        stored.metadata_json.unwrap()["segment_recipes"][0]["workflow_mode"],
        "storyboard"
    );
}

#[tokio::test]
async fn segment_recipe_update_uses_derived_video_snapshot_content() {
    let db = setup_db().await;
    let root_project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, root_project_id).await;
    let source_content = chapter.content.clone();
    let derived = crate::project::create_derived_project_record(
        &db,
        1,
        crate::project::CreateDerivedProjectParams {
            root_project_id,
            derived_kind: crate::project::PROJECT_KIND_VIDEO.to_string(),
            title: "视频派生项目快照测试".to_string(),
            description: String::new(),
            chapter_scope: crate::project::DerivedChapterScope {
                start_chapter: 1,
                end_chapter: 1,
            },
        },
    )
    .await
    .unwrap();
    let snapshot = source_snapshot_chapter::Entity::find()
        .filter(source_snapshot_chapter::Column::SnapshotId.eq(derived.source_snapshot_id.unwrap()))
        .filter(source_snapshot_chapter::Column::SourceChapterId.eq(chapter.id))
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(snapshot.content, source_content);

    let mut changed_chapter: chapter::ActiveModel = chapter.clone().into();
    changed_chapter.content = Set("父文本项目已更新".to_string());
    changed_chapter.word_count = Set(8);
    changed_chapter.update(&db).await.unwrap();

    let original = insert_prompt(&db, derived.id, chapter.id).await;
    let (segment, recipe) = segment_recipe_fixture();
    let mut active: chapter_video_prompt::ActiveModel = original.into();
    active.style = Set(Some("cinematic".to_string()));
    active.prompt_type = Set("frame_segment_plan".to_string());
    active.workflow_mode = Set("shared_segment_plan".to_string());
    active.shot_number = Set(0);
    active.metadata_json = Set(Some(json!({
        "video_execution_identity": {
            "source_content_sha256": a4n_domain::source_text_hash(&snapshot.content)
        },
        "segments": [segment],
        "segment_recipes": [recipe]
    })));
    let plan = active.update(&db).await.unwrap();

    let recipes = update_chapter_video_segment_recipe(
        &db,
        plan.id,
        serde_json::from_value(plan.metadata_json.as_ref().unwrap()["segment_recipes"][0].clone())
            .unwrap(),
    )
    .await
    .unwrap();

    assert_eq!(recipes.len(), 1);
    assert_eq!(recipes[0].segment_number, 1);
}

fn segment_recipe_fixture() -> (serde_json::Value, serde_json::Value) {
    let segment = json!({
        "schema_version": "video_segment_plan_v2",
        "segment_number": 1,
        "source_shot_id": "shot-1",
        "segment_index_in_shot": 1,
        "shot_segment_count": 1,
        "covered_beat_ids": [],
        "title": "片段 1",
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
    });
    let recipe = json!({
        "schema_version": "video_segment_execution_recipe_v1",
        "segment_number": 1,
        "workflow_mode": "chat_video",
        "style": "cinematic",
        "prompt_output_language": "zh_cn",
        "duration_secs": 6,
        "duration_secs_options": [6],
        "aspect_ratio": "16:9",
        "reference_image_ids": [],
        "video_library_image_ids": [],
        "guidance_mode": "none",
        "guidance_reference_image_ids": [],
        "continuity_source_video_id": null,
        "reference_media": null,
        "adopted_video_id": null
    });
    (segment, recipe)
}

#[test]
fn prompt_sync_only_marks_shared_upstream_prompts_completed() {
    assert_eq!(generated_prompt_status("frame_segment_plan"), "completed");
    assert_eq!(generated_prompt_status("video_prompt"), "pending");
}

#[tokio::test]
async fn prompt_sync_empty_drafts_returns_before_database_access() {
    let rows = sync_chapter_video_prompts_with_generation_runs(
        &DatabaseConnection::Disconnected,
        1,
        Vec::new(),
        ChapterVideoPromptSyncPolicy::default(),
    )
    .await
    .expect("empty prompt sync should not access the database");

    assert!(rows.is_empty());
}

#[tokio::test]
async fn prompt_sync_batch_inserts_new_rows_in_draft_order() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let drafts = (1..=3)
        .map(|shot_number| {
            sync_draft(
                project_id,
                chapter.id,
                "frame_segment_plan",
                "shared_segment_plan",
                shot_number,
            )
        })
        .collect::<Vec<_>>();

    let rows = sync_chapter_video_prompts_with_generation_runs(
        &db,
        chapter.id,
        drafts,
        ChapterVideoPromptSyncPolicy::default(),
    )
    .await
    .unwrap();

    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows.iter().map(|row| row.shot_number).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert!(rows.windows(2).all(|pair| pair[0].id < pair[1].id));
    assert_eq!(
        chapter_video_prompt::Entity::find()
            .filter(chapter_video_prompt::Column::ChapterId.eq(chapter.id))
            .count(&db)
            .await
            .unwrap(),
        3
    );
}

#[tokio::test]
async fn prompt_sync_batch_preserves_duplicate_draft_rows() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let draft = sync_draft(
        project_id,
        chapter.id,
        "frame_segment_plan",
        "shared_segment_plan",
        1,
    );

    let rows = sync_chapter_video_prompts_with_generation_runs(
        &db,
        chapter.id,
        vec![draft.clone(), draft],
        ChapterVideoPromptSyncPolicy::default(),
    )
    .await
    .unwrap();

    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0].id, rows[1].id);
    assert_eq!(
        chapter_video_prompt::Entity::find()
            .filter(chapter_video_prompt::Column::ChapterId.eq(chapter.id))
            .count(&db)
            .await
            .unwrap(),
        2
    );
}

#[test]
fn prompt_sync_video_prompt_requires_shared_segment_plan_source() {
    let mut valid = sync_draft(1, 2, "video_prompt", "first_frame_chain", 1);
    valid.fields.metadata_json = Some(json!({
        "prompt_output_language": "zh_cn",
        "source_prompt_type": "frame_segment_plan",
        "source": {"content_sha256": "same-source"},
        "video_execution_identity": {
            "segment_plan_prompt_id": 10,
            "segment_number": 1,
            "source_shot_id": "shot-1",
            "segment_index_in_shot": 1,
            "segment_sha256": "segment-1",
            "segment_recipe_fingerprint": "recipe-1"
        }
    }));
    validate_prompt_sync_draft(1, 2, &valid).unwrap();

    let mut invalid = valid;
    invalid.fields.metadata_json = Some(json!({
        "prompt_output_language": "zh_cn",
        "source_prompt_type": "unknown_segment_plan",
        "source": {"content_sha256": "same-source"},
        "video_execution_identity": {
            "segment_plan_prompt_id": 10,
            "segment_number": 1,
            "source_shot_id": "shot-1",
            "segment_index_in_shot": 1,
            "segment_sha256": "segment-1",
            "segment_recipe_fingerprint": "recipe-1"
        }
    }));
    let err = validate_prompt_sync_draft(1, 2, &invalid)
        .expect_err("video_prompt must use shared segment source");
    assert!(
        matches!(&err, VideoDbError::InvalidArgument(message) if message.contains("source_prompt_type=frame_segment_plan")),
        "unexpected error: {err}"
    );
}

#[tokio::test]
async fn prompt_sync_trace_failure_rolls_back_stale_delete_and_insert() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let fields = sync_draft(
        project_id,
        chapter.id,
        "frame_segment_plan",
        "shared_segment_plan",
        1,
    )
    .fields;
    let now = chrono::Utc::now().naive_utc();
    let old = chapter_video_prompt::ActiveModel {
        project_id: Set(fields.project_id),
        chapter_id: Set(fields.chapter_id),
        style: Set(fields.style),
        prompt_type: Set(fields.prompt_type),
        workflow_mode: Set(fields.workflow_mode),
        shot_number: Set(fields.shot_number),
        title: Set(fields.title),
        scene_summary: Set(fields.scene_summary),
        visual_prompt: Set(fields.visual_prompt),
        motion_prompt: Set(fields.motion_prompt),
        negative_prompt: Set(fields.negative_prompt),
        duration_secs: Set(fields.duration_secs),
        aspect_ratio: Set(fields.aspect_ratio),
        reference_image_ids_json: Set(fields.reference_image_ids_json),
        status: Set("completed".to_string()),
        generated_video_id: Set(None),
        metadata_json: Set(fields.metadata_json),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&db)
    .await
    .unwrap();
    let mut replacement = sync_draft(
        project_id,
        chapter.id,
        "frame_segment_plan",
        "shared_segment_plan",
        2,
    );
    replacement.generation_trace = Some(PreparedVideoPromptGenerationTrace {
        prompt_name: " ".to_string(),
        request_json: json!({"messages": []}),
        response_text: "trace failure".to_string(),
        workflow_run_id: None,
        usage_json: None,
    });

    let err = sync_chapter_video_prompts_with_generation_runs(
        &db,
        chapter.id,
        vec![replacement],
        ChapterVideoPromptSyncPolicy::default(),
    )
    .await
    .unwrap_err();

    assert!(
        matches!(&err, VideoDbError::InvalidArgument(message) if message.contains("step_key")),
        "unexpected error: {err}"
    );
    assert!(
        chapter_video_prompt::Entity::find_by_id(old.id)
            .one(&db)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(
        chapter_video_prompt::Entity::find()
            .filter(chapter_video_prompt::Column::ProjectId.eq(project_id))
            .filter(chapter_video_prompt::Column::ChapterId.eq(chapter.id))
            .filter(chapter_video_prompt::Column::ShotNumber.eq(2))
            .count(&db)
            .await
            .unwrap(),
        0
    );
    assert_eq!(generation_run::Entity::find().count(&db).await.unwrap(), 0);
}

#[tokio::test]
async fn prompt_sync_trace_existing_output_remains_idempotent() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let mut draft = sync_draft(
        project_id,
        chapter.id,
        "frame_segment_plan",
        "shared_segment_plan",
        1,
    );
    draft.generation_trace = Some(PreparedVideoPromptGenerationTrace {
        prompt_name: "trace-step".to_string(),
        request_json: json!({"messages": [{"role": "user", "content": "same"}]}),
        response_text: "same output".to_string(),
        workflow_run_id: None,
        usage_json: None,
    });

    sync_chapter_video_prompts_with_generation_runs(
        &db,
        chapter.id,
        vec![draft.clone()],
        ChapterVideoPromptSyncPolicy::default(),
    )
    .await
    .expect("first trace sync must succeed");
    sync_chapter_video_prompts_with_generation_runs(
        &db,
        chapter.id,
        vec![draft],
        ChapterVideoPromptSyncPolicy::default(),
    )
    .await
    .expect("repeated trace sync must remain idempotent");

    assert_eq!(generation_run::Entity::find().count(&db).await.unwrap(), 1);
    assert_eq!(
        generation_run_target::Entity::find()
            .count(&db)
            .await
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn prompt_update_checkpoint_commits_all_records_together() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let prompt = insert_prompt(&db, project_id, chapter.id).await;

    let updated = update_chapter_video_prompt_with_generation_run_checkpoint_expected(
        &db,
        prompt.id,
        update_input("  更新后的提示词  "),
        None,
        false,
        Some(&prompt.updated_at.to_string()),
        completed_run_input(project_id),
    )
    .await
    .unwrap();

    assert_eq!(updated.visual_prompt, "更新后的提示词");
    let run = generation_run::Entity::find()
        .filter(generation_run::Column::ProjectId.eq(project_id))
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(run.status, "completed");
    assert_eq!(
        run.parsed_output_json
            .as_ref()
            .and_then(|value| value.get("existing"))
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        run.parsed_output_json
            .as_ref()
            .and_then(|value| value.get("chapter_video_prompt"))
            .and_then(|value| value.get("chapter_video_prompt_id"))
            .and_then(Value::as_i64),
        Some(prompt.id)
    );
    assert_eq!(
        run.artifact_refs_json
            .as_ref()
            .and_then(|value| value.get("targets"))
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(2)
    );
    let target = generation_run_target::Entity::find()
        .filter(generation_run_target::Column::GenerationRunId.eq(run.id))
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(target.target_kind, "chapter_video_prompt");
    assert_eq!(target.target_table, "chapter_video_prompt");
    assert_eq!(target.target_id, prompt.id);
}

#[tokio::test]
async fn segment_plan_metadata_update_uses_updated_at_cas() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let prompt = insert_prompt(&db, project_id, chapter.id).await;
    let mut shared: chapter_video_prompt::ActiveModel = prompt.into();
    shared.prompt_type = Set(chapter_video_prompt::PROMPT_TYPE_FRAME_SEGMENT_PLAN.into());
    shared.workflow_mode = Set(chapter_video_prompt::WORKFLOW_MODE_SHARED_SEGMENT_PLAN.into());
    shared.shot_number = Set(0);
    let prompt = crate::video::read_models::chapter_video_prompt_from_model(
        shared.update(&db).await.unwrap(),
    );
    let mut metadata = prompt.metadata_json.clone().unwrap();
    metadata["segments"] = json!([{"title": "已编辑"}]);

    let tx = db.begin().await.unwrap();
    let updated = update_chapter_video_segment_plan_in_transaction(&tx, &prompt, metadata.clone())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(updated.metadata_json, Some(metadata.clone()));
    assert_eq!(
        serde_json::from_str::<Value>(&updated.visual_prompt).unwrap(),
        json!({"segments": [{"title": "已编辑"}]})
    );

    metadata["segments"] = json!([{"title": "过期编辑"}]);
    let tx = db.begin().await.unwrap();
    let error = update_chapter_video_segment_plan_in_transaction(&tx, &prompt, metadata)
        .await
        .unwrap_err();
    tx.rollback().await.unwrap();
    assert!(matches!(
        error,
        VideoDbError::InvalidArgument(message)
            if message == "片段规划已被其他操作修改，请刷新后重试"
    ));
    let persisted = chapter_video_prompt::Entity::find_by_id(prompt.id)
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(persisted.metadata_json, updated.metadata_json);
    assert_eq!(persisted.visual_prompt, updated.visual_prompt);
}

#[tokio::test]
async fn prompt_update_checkpoint_project_mismatch_rolls_back_prompt() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let prompt = insert_prompt(&db, project_id, chapter.id).await;

    let err = update_chapter_video_prompt_with_generation_run_checkpoint_expected(
        &db,
        prompt.id,
        update_input("不应提交的提示词"),
        None,
        false,
        Some(&prompt.updated_at.to_string()),
        completed_run_input(project_id + 999),
    )
    .await
    .unwrap_err();

    assert!(matches!(
        err,
        VideoDbError::InvalidArgument(message)
            if message == "视频提示词生成运行记录 project_id 与提示词资产不一致"
    ));
    let stored = chapter_video_prompt::Entity::find_by_id(prompt.id)
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.visual_prompt, prompt.visual_prompt);
    assert_eq!(generation_run::Entity::find().count(&db).await.unwrap(), 0);
}

#[tokio::test]
async fn prompt_update_checkpoint_invalid_parsed_output_rolls_back_prompt() {
    let db = setup_db().await;
    let project_id = insert_project(&db).await;
    let chapter = insert_chapter(&db, project_id).await;
    let prompt = insert_prompt(&db, project_id, chapter.id).await;
    let mut generation_run = completed_run_input(project_id);
    generation_run.checkpoint.parsed_output_json = Some(json!("invalid"));

    let err = update_chapter_video_prompt_with_generation_run_checkpoint_expected(
        &db,
        prompt.id,
        update_input("不应提交的提示词"),
        None,
        false,
        Some(&prompt.updated_at.to_string()),
        generation_run,
    )
    .await
    .unwrap_err();

    assert!(matches!(
        err,
        VideoDbError::InvalidArgument(message)
            if message == "视频提示词生成运行记录 parsed_output_json 必须是对象"
    ));
    let stored = chapter_video_prompt::Entity::find_by_id(prompt.id)
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.visual_prompt, prompt.visual_prompt);
    assert_eq!(generation_run::Entity::find().count(&db).await.unwrap(), 0);
}

#[test]
fn frame_prompt_metadata_sync_preserves_unedited_fields() {
    let metadata = json!({
        "boundary_frame": {
            "title": "旧标题",
            "frame_prompt": "旧提示词",
            "negative_prompt": "旧负面词",
            "duration_secs": 4,
            "reference_image_ids": [1]
        }
    });

    let synced = sync_chapter_video_prompt_metadata_after_update(
        "frame_prompt",
        Some(metadata),
        " 新提示词 ",
        Some(" 新负面词 "),
        6,
        Some(&json!([2, 3])),
    )
    .unwrap()
    .unwrap();
    let frame = synced
        .get("boundary_frame")
        .and_then(Value::as_object)
        .unwrap();
    assert_eq!(frame.get("frame_prompt"), Some(&json!("新提示词")));
    assert_eq!(frame.get("negative_prompt"), Some(&json!("新负面词")));
    assert_eq!(frame.get("duration_secs"), Some(&json!(6)));
    assert_eq!(frame.get("reference_image_ids"), Some(&json!([2, 3])));
    assert_eq!(frame.get("title"), Some(&json!("旧标题")));
}

#[test]
fn video_prompt_metadata_sync_updates_request_duration() {
    let synced = sync_chapter_video_prompt_metadata_after_update(
        "video_prompt",
        Some(json!({
            "video_execution_identity": {
                "duration_secs": 6,
                "source_content_sha256": "source"
            }
        })),
        "提示词",
        None,
        10,
        None,
    )
    .unwrap()
    .unwrap();

    assert_eq!(
        synced["video_execution_identity"]["duration_secs"],
        json!(10)
    );
}

#[test]
fn inserted_video_prompt_metadata_sync_does_not_rewrite_recipe_identity() {
    let recipe = json!({
        "schema_version": "video_segment_execution_recipe_v1",
        "segment_number": 1,
        "workflow_mode": "boundary_frames",
        "style": "电影感",
        "prompt_output_language": "zh_cn",
        "duration_secs": 6,
        "duration_secs_options": [6],
        "aspect_ratio": "16:9",
        "reference_image_ids": [],
        "video_library_image_ids": [],
        "guidance_mode": "none",
        "guidance_reference_image_ids": [],
        "continuity_source_video_id": null,
        "reference_media": null,
        "adopted_video_id": null
    });
    let metadata = json!({
        "source_prompt_type": "inserted_segment",
        "segment_recipe": recipe,
        "video_execution_identity": {"duration_secs": 6}
    });

    let synced = sync_chapter_video_prompt_metadata_after_update(
        "video_prompt",
        Some(metadata.clone()),
        "提示词",
        None,
        6,
        None,
    )
    .unwrap()
    .unwrap();
    assert_eq!(synced, metadata);

    assert!(
        sync_chapter_video_prompt_metadata_after_update(
            "video_prompt",
            Some(metadata),
            "提示词",
            None,
            10,
            None,
        )
        .is_err()
    );
}
