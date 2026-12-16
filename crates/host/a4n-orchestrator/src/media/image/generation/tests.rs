use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use super::image_operation_key;
use a4n_api_contract::image_generation::ImageGenerationOperation;
use a4n_api_contract::manga::MangaReferenceBindingSummary;
use a4n_db::{
    DatabaseConnection,
    project::{
        CreateCanvasProjectParams, CreateDerivedProjectParams, DerivedChapterScope,
        create_canvas_project_record, create_derived_project_record,
    },
};
use a4n_db_models::models::{
    ai::generated_image,
    chapter::{chapter, chapter_manga_prompt},
    generation::{generation_run, workflow_checkpoint, workflow_run},
    media::image_publication,
    project::novel_project,
    task::cleanup_outbox,
};
use a4n_domain::{
    media::{GeneratedImageRecord, GeneratedMediaArtifactFile},
    project::ProjectKind,
};
use a4n_error::AppError;
use a4n_image_contract::{ImageGenerationRequest, ImageReference};
use a4n_image_host_contract::{
    ImageGenerationHostPort, ImageGenerationProgress, ImageGenerationProviderInput,
    ImageGenerationProviderOutput, PersistGeneratedImageFileInput, PersistedGeneratedImageFile,
    PrepareGeneratedImageFileInput, PreparedGeneratedImageFile,
};
use a4n_provider_contract::ImageProviderConfig;
use async_trait::async_trait;
use base64::Engine as _;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter, Set,
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{
    OrchestratorContext,
    media::{BatchImageExecutionItem, BatchImageGenerationApplicationInput},
    test_support::TestOrchestratorBuilder,
};

use super::{
    ImageGenerationExecutionInput, ImageGenerationPostCommitAction, ImageGenerationWorkflowBinding,
    application::{check_progress_cancelled, collect_bound_reference_images},
    image_generation_request_trace_json,
    trace::test_image_request_aspect_ratio,
};

const PNG_1X1_B64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";

fn png_1x1_bytes() -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(PNG_1X1_B64)
        .expect("测试 PNG 应有效")
}

#[test]
fn cancelled_image_progress_preserves_cancelled_error() {
    let token = CancellationToken::new();
    token.cancel();

    let error = check_progress_cancelled(&ImageGenerationProgress::new(None, Some(&token)))
        .expect_err("已取消的图片任务必须返回 cancelled");

    assert!(matches!(error, AppError::Cancelled));
}

#[test]
fn profile_image_inputs_enforce_documented_contract() {
    let object_error = serde_json::from_value::<super::ObjectProfileImageInput>(json!({
        "object_profile_id": 1,
        "style": "写实",
        "set_primary": true
    }))
    .expect_err("object profile input must reject unknown fields");
    assert!(object_error.to_string().contains("unknown field"));

    let scene_error = serde_json::from_value::<super::SceneProfileImageInput>(json!({
        "scene_profile_id": 1,
        "style": "写实",
        "legacy_style_id": "old"
    }))
    .expect_err("scene profile input must reject unknown fields");
    assert!(scene_error.to_string().contains("unknown field"));

    let object = serde_json::from_value::<super::ObjectProfileImageInput>(json!({
        "object_profile_id": 1,
        "chapter_id": 2,
        "style": "写实",
        "config_id": 3,
        "style_template_id": "template",
        "style_template_name": "模板",
        "style_template_version": "1",
        "custom_style": null
    }))
    .expect("documented object profile fields should parse");
    assert_eq!(object.object_profile_id, 1);
    assert_eq!(object.chapter_id, Some(2));

    let scene = serde_json::from_value::<super::SceneProfileImageInput>(json!({
        "scene_profile_id": 4,
        "chapter_id": null,
        "style": null,
        "config_id": null,
        "style_template_id": null,
        "style_template_name": null,
        "style_template_version": null,
        "custom_style": "手绘"
    }))
    .expect("documented scene profile fields should parse");
    assert_eq!(scene.scene_profile_id, 4);
    assert_eq!(scene.custom_style.as_deref(), Some("手绘"));
}

#[test]
fn manga_page_reference_bindings_allow_empty_slots_and_use_bound_assets() {
    let host = TestImageGenerationHost::default();
    let mut bindings = serde_json::from_value::<Vec<MangaReferenceBindingSummary>>(json!([{
        "character_name": "林岚",
        "bound_asset": null
    }]))
    .expect("valid binding fixture");

    let references = collect_bound_reference_images(&host, &[], &bindings)
        .expect("没有系统图或用户图时仍允许生成");
    assert!(references.is_empty());

    bindings[0].bound_asset = Some(a4n_domain::manga::MangaBoundReferenceAsset {
        asset_kind: a4n_domain::manga::MangaReferenceAssetKind::CharacterPortrait,
        asset_id: 4,
        image_path: "portraits/lin-lan.png".to_string(),
    });
    bindings[0]
        .user_added_assets
        .push(a4n_domain::manga::MangaBoundReferenceAsset {
            asset_kind: a4n_domain::manga::MangaReferenceAssetKind::GeneratedImage,
            asset_id: 7,
            image_path: "generated/lin-lan.png".to_string(),
        });
    let discovered = [a4n_domain::manga::MangaPageReferenceImageV1 {
        asset: a4n_domain::manga::MangaBoundReferenceAsset {
            asset_kind: a4n_domain::manga::MangaReferenceAssetKind::GeneratedImage,
            asset_id: 9,
            image_path: "generated/stairwell.png".to_string(),
        },
        target_kind: a4n_domain::manga::MangaPageReferenceTargetKind::Scene,
        target_name: "楼梯间".to_string(),
        description: "昏暗的楼梯间，右侧有窄窗".to_string(),
        usage: "保持楼梯间结构和窗户位置一致".to_string(),
    }];
    let references = collect_bound_reference_images(&host, &discovered, &bindings)
        .expect("系统发现图和用户补充图都应传入生成请求");
    assert_eq!(references.len(), 3);
    assert_eq!(references[0].label, "参考图 1 · 林岚");
    assert_eq!(references[1].label, "参考图 2 · 楼梯间");
    assert_eq!(references[2].label, "参考图 3 · 林岚 用户 1");
}

#[derive(Default)]
struct TestImageGenerationHost {
    generate_calls: AtomicUsize,
    persist_calls: AtomicUsize,
    validate_calls: AtomicUsize,
    remove_calls: AtomicUsize,
    removed_paths: Mutex<Vec<String>>,
    fail_generate: bool,
    fail_generate_call: Option<usize>,
    fail_persist: bool,
    fail_validate: bool,
    fail_remove: bool,
    inspected_sha256: Option<String>,
    delete_workflow_on_generate: Option<Arc<DatabaseConnection>>,
}

#[async_trait]
impl ImageGenerationHostPort for TestImageGenerationHost {
    async fn resolve_image_config(
        &self,
        _config_id: Option<i64>,
    ) -> Result<ImageProviderConfig, AppError> {
        Ok(image_provider_config())
    }

    fn runtime_config_snapshot(&self) -> Option<Value> {
        Some(json!({"profile": "image-generation-test"}))
    }

    fn read_reference_image(
        &self,
        label: &str,
        _relative_path: &str,
    ) -> Result<ImageReference, AppError> {
        Ok(ImageReference {
            label: label.to_string(),
            data_uri: "data:image/png;base64,AQ==".to_string(),
        })
    }

    async fn generate_image(
        &self,
        input: ImageGenerationProviderInput,
        _progress: &ImageGenerationProgress<'_>,
    ) -> Result<ImageGenerationProviderOutput, AppError> {
        let call = self.generate_calls.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(database) = &self.delete_workflow_on_generate {
            workflow_run::Entity::delete_by_id(input.workflow_run_id)
                .exec(database.as_ref())
                .await?;
        }
        if self.fail_generate || self.fail_generate_call == Some(call) {
            return Err(AppError::InvalidState {
                current: "provider".to_string(),
                operation: "测试 provider 失败".to_string(),
            });
        }
        Ok(ImageGenerationProviderOutput {
            bytes: png_1x1_bytes(),
            format: "png".to_string(),
            model: "test-provider-model".to_string(),
        })
    }

    fn prepare_generated_image_file(
        &self,
        input: PrepareGeneratedImageFileInput<'_>,
    ) -> Result<PreparedGeneratedImageFile, AppError> {
        let final_path = format!(
            "projects/{}/images/{}_{}_{}.{}",
            input.project_id,
            input.image_type,
            input.file_extra.unwrap_or("main"),
            input.publication_id,
            input.format
        );
        Ok(PreparedGeneratedImageFile {
            staging_path: format!("{final_path}.part"),
            final_path,
        })
    }

    fn persist_generated_image_file(
        &self,
        input: PersistGeneratedImageFileInput<'_>,
        prepared: &PreparedGeneratedImageFile,
    ) -> Result<PersistedGeneratedImageFile, AppError> {
        self.persist_calls.fetch_add(1, Ordering::SeqCst);
        if self.fail_persist {
            return Err(AppError::InvalidState {
                current: "file".to_string(),
                operation: "测试图片写入失败".to_string(),
            });
        }
        Ok(PersistedGeneratedImageFile {
            relative_path: prepared.final_path.clone(),
            file_size: i64::try_from(input.bytes.len())
                .map_err(|_| AppError::InvalidArgument("测试图片过大".to_string()))?,
        })
    }

    fn validate_generated_image_file(
        &self,
        _relative_path: &str,
        _label: &str,
    ) -> Result<(), AppError> {
        self.validate_calls.fetch_add(1, Ordering::SeqCst);
        if self.fail_validate {
            return Err(AppError::InvalidState {
                current: "checkpoint".to_string(),
                operation: "测试断点文件校验失败".to_string(),
            });
        }
        Ok(())
    }

    fn inspect_generated_image_file(
        &self,
        _relative_path: &str,
        _label: &str,
    ) -> Result<GeneratedMediaArtifactFile, AppError> {
        Ok(GeneratedMediaArtifactFile {
            content_type: "image/png".to_string(),
            sha256: self.inspected_sha256.clone().unwrap_or_else(|| {
                use sha2::Digest;
                format!("{:x}", sha2::Sha256::digest(png_1x1_bytes()))
            }),
            byte_size: png_1x1_bytes().len() as u64,
        })
    }

    async fn remove_generated_image_file(
        &self,
        relative_path: &str,
        _label: &str,
    ) -> Result<(), AppError> {
        self.remove_calls.fetch_add(1, Ordering::SeqCst);
        self.removed_paths
            .lock()
            .expect("removed paths lock")
            .push(relative_path.to_string());
        if self.fail_remove {
            return Err(AppError::InvalidState {
                current: "file".to_string(),
                operation: "测试图片清理失败".to_string(),
            });
        }
        Ok(())
    }
}

async fn setup_context() -> (Arc<DatabaseConnection>, OrchestratorContext, i64) {
    let database = Arc::new(a4n_migration::test_support::connect_test_database().await);
    let suffix = Uuid::new_v4().simple().to_string();
    let user = a4n_db::auth::create_user_summary(
        database.as_ref(),
        &format!("image-test-{suffix}"),
        &format!("image-test-{suffix}@example.test"),
        "test-password-123",
        "user",
    )
    .await
    .expect("图片测试用户应创建成功");
    let context = TestOrchestratorBuilder::new(Arc::clone(&database))
        .build()
        .await;
    (database, context, user.id)
}

async fn insert_project(database: &DatabaseConnection, user_id: i64) -> i64 {
    create_canvas_project_record(
        database,
        user_id,
        CreateCanvasProjectParams {
            title: "Image Generation application 测试项目".to_string(),
            description: String::new(),
        },
    )
    .await
    .expect("测试项目应创建成功")
    .id
}

async fn image_workflow_and_checkpoint(
    database: &DatabaseConnection,
    project_id: i64,
) -> (workflow_run::Model, workflow_checkpoint::Model) {
    let workflow = workflow_run::Entity::find()
        .filter(workflow_run::Column::ProjectId.eq(project_id))
        .filter(workflow_run::Column::WorkflowKind.eq("image_generation"))
        .one(database)
        .await
        .expect("应可读取 workflow")
        .expect("图片 workflow 应存在");
    let checkpoint = workflow_checkpoint::Entity::find()
        .filter(workflow_checkpoint::Column::WorkflowRunId.eq(workflow.id))
        .one(database)
        .await
        .expect("应可读取 workflow checkpoint")
        .expect("图片 workflow checkpoint 应存在");
    (workflow, checkpoint)
}

fn bind_existing_item(
    input: &mut ImageGenerationExecutionInput,
    workflow: &workflow_run::Model,
    checkpoint: &workflow_checkpoint::Model,
) {
    input.workflow = ImageGenerationWorkflowBinding::ExistingItem {
        workflow_run_id: workflow.id,
        step_key: checkpoint.step_key.clone(),
        step_order: checkpoint.step_order,
        fingerprint_json: checkpoint
            .input_fingerprint_json
            .clone()
            .expect("checkpoint 指纹应存在"),
    };
}

fn image_provider_config() -> ImageProviderConfig {
    ImageProviderConfig {
        identity: a4n_test_support::provider_http::provider_identity(
            "openai-compatible-image",
            "http://127.0.0.1:47645",
        ),
        id: 7,
        name: "测试图片配置".to_string(),
        backend: "test-image-provider".to_string(),
        base_url: Some("http://127.0.0.1:47645".to_string()),
        api_key: None,
        model: "configured-image-model".to_string(),
        max_concurrent: 1,
        supported_sizes_json: json!([
            {"width": 1024, "height": 576},
            {"width": 1024, "height": 1536}
        ]),
        pricing: Default::default(),
    }
}

fn image_request() -> ImageGenerationRequest {
    ImageGenerationRequest {
        prompt: "雨夜中的仓库入口，电影感构图".to_string(),
        width: 1024,
        height: 576,
        model: "requested-image-model".to_string(),
        reference_images: vec![ImageReference {
            label: "角色参考".to_string(),
            data_uri: "data:image/png;base64,AAECAwQ=".to_string(),
        }],
    }
}

fn execution_input(project_id: i64, requested_by_user_id: i64) -> ImageGenerationExecutionInput {
    ImageGenerationExecutionInput {
        requested_by_user_id,
        project_id,
        chapter_id: None,
        image_type: "scene".to_string(),
        command: "image_scene".to_string(),
        file_extra: Some("scene-1".to_string()),
        file_context: "场景图片".to_string(),
        config: image_provider_config(),
        request: image_request(),
        width: 1024,
        height: 576,
        panel_id: Some("scene-1".to_string()),
        metadata_json: Some(json!({
            "reference_image_ids": [11, 12],
            "source": "test",
        })),
        runtime_config_snapshot: Some(json!({
            "backend": "sidecar",
            "max_concurrent": 1,
        })),
        workflow: ImageGenerationWorkflowBinding::Owned,
        post_commit: ImageGenerationPostCommitAction::None,
    }
}

#[test]
fn image_request_trace_records_aspect_ratio_and_redacts_reference_payload() {
    let request = image_request();
    let trace = image_generation_request_trace_json(&image_provider_config(), &request);
    let serialized = serde_json::to_string(&trace).expect("trace 应可序列化");

    assert_eq!(test_image_request_aspect_ratio(1024, 576), "16:9");
    assert_eq!(trace["request"]["aspect_ratio"], "16:9");
    assert_eq!(trace["request"]["reference_image_count"], 1);
    assert_eq!(
        trace["request"]["reference_images"][0]["media_type"],
        "image/png"
    );
    assert_eq!(
        trace["request"]["reference_images"][0]["data_uri_length"],
        request.reference_images[0].data_uri.len()
    );
    assert!(
        trace["request"]["reference_images"][0]["data_uri_sha256"]
            .as_str()
            .is_some_and(|value| value.len() == 64)
    );
    assert!(!serialized.contains(&request.reference_images[0].data_uri));
}

#[tokio::test]
async fn image_generation_preflight_restores_publication_before_provider_and_repairs_checkpoint() {
    let (database, context, input, publication) = publication_without_call_checkpoint().await;
    let host = TestImageGenerationHost {
        fail_generate: true,
        ..Default::default()
    };
    let outcome = context
        .run_image_generation_validated(&host, input, &ImageGenerationProgress::none())
        .await
        .expect("已发布图片必须在调用 Provider 前恢复");
    assert!(outcome.restored);
    assert_eq!(Some(outcome.summary.id), publication.image_id);
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 0);
    assert_eq!(host.persist_calls.load(Ordering::SeqCst), 0);
    let (_, checkpoint) =
        image_workflow_and_checkpoint(database.as_ref(), publication.project_id).await;
    assert_eq!(
        checkpoint.checkpoint_json.unwrap()["generated_image_id"],
        outcome.summary.id
    );
}

#[tokio::test]
async fn image_generation_preflight_rejects_conflicting_retired_or_damaged_publications() {
    for case in [
        "identity",
        "pending_identity",
        "reclaiming",
        "reclaimed",
        "file_facts",
    ] {
        let (database, context, mut input, publication) =
            publication_without_call_checkpoint().await;
        let mut active: image_publication::ActiveModel = publication.clone().into();
        match case {
            "identity" => input.request.prompt.push_str("changed"),
            "pending_identity" => {
                active.status = Set(a4n_domain::media::IMAGE_PUBLICATION_STATUS_PENDING.into());
                input.request.prompt.push_str("changed");
            }
            "reclaiming" => {
                active.status = Set(a4n_domain::media::IMAGE_PUBLICATION_STATUS_RECLAIMING.into())
            }
            "reclaimed" => {
                active.status = Set(a4n_domain::media::IMAGE_PUBLICATION_STATUS_RECLAIMED.into())
            }
            "file_facts" => active.expected_sha256 = Set("f".repeat(64)),
            _ => unreachable!(),
        }
        let stored = active.update(database.as_ref()).await.unwrap();
        let host = TestImageGenerationHost::default();
        let error = context
            .run_image_generation_validated(&host, input, &ImageGenerationProgress::none())
            .await
            .expect_err("可提前发现的发布冲突必须阻止生成");
        assert_eq!(
            host.generate_calls.load(Ordering::SeqCst),
            0,
            "{case}: {error}"
        );
        assert_eq!(host.persist_calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            image_publication::Entity::find_by_id(&publication.publication_id)
                .one(database.as_ref())
                .await
                .unwrap()
                .unwrap(),
            stored
        );
    }
}

#[tokio::test]
async fn image_generation_preflight_rejects_permission_and_closed_workflow_before_provider() {
    let (database, context, mut input, _) = publication_without_call_checkpoint().await;
    let host = TestImageGenerationHost::default();
    let user_id = input.requested_by_user_id;
    input.requested_by_user_id = i64::MAX;
    assert!(
        context
            .run_image_generation_validated(&host, input.clone(), &ImageGenerationProgress::none())
            .await
            .is_err()
    );
    input.requested_by_user_id = user_id;
    let ImageGenerationWorkflowBinding::ExistingItem {
        workflow_run_id, ..
    } = &input.workflow
    else {
        panic!("fixture must keep its workflow open");
    };
    context
        .mark_workflow_status(
            *workflow_run_id,
            "cancelled",
            false,
            Some("test cancellation"),
        )
        .await
        .unwrap();
    assert!(
        context
            .run_image_generation_validated(&host, input, &ImageGenerationProgress::none())
            .await
            .is_err()
    );
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 0);
    assert_eq!(host.persist_calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        workflow_checkpoint::Entity::find()
            .count(database.as_ref())
            .await
            .unwrap(),
        0
    );
}

async fn publication_without_call_checkpoint() -> (
    Arc<DatabaseConnection>,
    OrchestratorContext,
    ImageGenerationExecutionInput,
    image_publication::Model,
) {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let mut input = execution_input(project_id, user_id);
    let started = context
        .begin_image_generation_workflow_validated(
            project_id,
            input.chapter_id,
            &input.command,
            &input.image_type,
            input.panel_id.as_deref(),
            &image_generation_request_trace_json(&input.config, &input.request),
            input.metadata_json.as_ref(),
            false,
        )
        .await
        .unwrap();
    let workflow_run_id = started.workflow_run.id;
    input.workflow = ImageGenerationWorkflowBinding::ExistingItem {
        workflow_run_id,
        step_key: started.step_key,
        step_order: 1,
        fingerprint_json: started.fingerprint_json,
    };
    let image = context
        .run_image_generation_validated(
            &TestImageGenerationHost::default(),
            input.clone(),
            &ImageGenerationProgress::none(),
        )
        .await
        .unwrap();
    let publication = image_publication::Entity::find()
        .filter(image_publication::Column::ImageId.eq(image.summary.id))
        .one(database.as_ref())
        .await
        .unwrap()
        .unwrap();
    workflow_checkpoint::Entity::delete_many()
        .filter(workflow_checkpoint::Column::WorkflowRunId.eq(workflow_run_id))
        .exec(database.as_ref())
        .await
        .unwrap();
    (database, context, input, publication)
}

#[tokio::test]
async fn independent_image_calls_do_not_reuse_or_revive_previous_publications() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let host = TestImageGenerationHost::default();
    let input = execution_input(project_id, user_id);
    let progress = ImageGenerationProgress::none();
    let first = context
        .run_image_generation_validated(&host, input.clone(), &progress)
        .await
        .unwrap();
    let second = context
        .run_image_generation_validated(&host, input.clone(), &progress)
        .await
        .unwrap();
    assert_ne!(first.summary.id, second.summary.id);
    assert_ne!(first.summary.file_path, second.summary.file_path);
    assert!(!second.restored);

    a4n_db::video::delete_generated_image_record_with_cleanup(database.as_ref(), second.summary.id)
        .await
        .unwrap();
    use a4n_db_models::models::media::image_publication;
    let deleted = image_publication::Entity::find()
        .filter(image_publication::Column::ImageId.eq(second.summary.id))
        .one(database.as_ref())
        .await
        .unwrap()
        .unwrap();
    a4n_db::video::mark_image_publication_reclaimed(
        database.as_ref(),
        &deleted.publication_id,
        deleted.version,
        None,
    )
    .await
    .unwrap();

    let third = context
        .run_image_generation_validated(&host, input, &progress)
        .await
        .expect("删除旧图片后，相同请求必须能以新的发布意图生成");
    assert_ne!(third.summary.id, second.summary.id);
    assert!(!third.restored);
    let deleted = image_publication::Entity::find_by_id(deleted.publication_id)
        .one(database.as_ref())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        deleted.status,
        a4n_domain::media::IMAGE_PUBLICATION_STATUS_RECLAIMED
    );
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 3);
    assert_eq!(host.persist_calls.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn completed_image_reuse_matches_the_original_request() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let host = TestImageGenerationHost::default();
    let mut input = execution_input(project_id, user_id);
    input.workflow = ImageGenerationWorkflowBinding::ReuseCompleted;
    let progress = ImageGenerationProgress::none();
    let first = context
        .run_image_generation_validated(&host, input.clone(), &progress)
        .await
        .unwrap();
    let reused = context
        .run_image_generation_validated(&host, input.clone(), &progress)
        .await
        .unwrap();
    assert!(reused.restored);
    assert_eq!(reused.summary.id, first.summary.id);
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 1);

    input.request.prompt.push_str(" revised");
    let revised = context
        .run_image_generation_validated(&host, input, &progress)
        .await
        .unwrap();
    assert!(!revised.restored);
    assert_ne!(revised.summary.id, first.summary.id);
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn same_workflow_image_steps_have_distinct_publications_and_replay_independently() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let host = TestImageGenerationHost::default();
    let mut input = execution_input(project_id, user_id);
    let started = context
        .begin_image_generation_workflow_validated(
            project_id,
            input.chapter_id,
            &input.command,
            &input.image_type,
            input.panel_id.as_deref(),
            &image_generation_request_trace_json(&input.config, &input.request),
            input.metadata_json.as_ref(),
            false,
        )
        .await
        .unwrap();
    let progress = ImageGenerationProgress::none();
    let mut images = Vec::new();
    for step in [1, 2, 1] {
        input.workflow = ImageGenerationWorkflowBinding::ExistingItem {
            workflow_run_id: started.workflow_run.id,
            step_key: format!("image_batch.item.{step}"),
            step_order: step,
            fingerprint_json: started.fingerprint_json.clone(),
        };
        images.push(
            context
                .run_image_generation_validated(&host, input.clone(), &progress)
                .await
                .unwrap(),
        );
    }
    assert_ne!(images[0].summary.id, images[1].summary.id);
    assert_eq!(images[0].summary.id, images[2].summary.id);
    assert!(images[2].restored);
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 2);
    assert_eq!(host.persist_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn image_generation_application_persists_complete_trace() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let host = TestImageGenerationHost::default();

    let outcome = context
        .run_image_generation_validated(
            &host,
            execution_input(project_id, user_id),
            &ImageGenerationProgress::none(),
        )
        .await
        .expect("单图完整 application 应成功");

    assert!(!outcome.restored);
    assert_eq!(outcome.summary.project_id, project_id);
    assert_eq!(outcome.summary.model, "test-provider-model");
    assert_eq!((outcome.summary.width, outcome.summary.height), (1, 1));
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 1);
    assert_eq!(host.persist_calls.load(Ordering::SeqCst), 1);
    assert_eq!(host.remove_calls.load(Ordering::SeqCst), 1);

    let image = generated_image::Entity::find_by_id(outcome.summary.id)
        .one(database.as_ref())
        .await
        .expect("应可读取生成图片")
        .expect("生成图片应存在");
    let runs = generation_run::Entity::find()
        .filter(generation_run::Column::ProjectId.eq(project_id))
        .all(database.as_ref())
        .await
        .expect("应可读取 generation run");
    let workflow = workflow_run::Entity::find()
        .filter(workflow_run::Column::ProjectId.eq(project_id))
        .filter(workflow_run::Column::WorkflowKind.eq("image_generation"))
        .one(database.as_ref())
        .await
        .expect("应可读取 workflow")
        .expect("图片 workflow 应存在");
    let checkpoints = workflow_checkpoint::Entity::find()
        .filter(workflow_checkpoint::Column::WorkflowRunId.eq(workflow.id))
        .all(database.as_ref())
        .await
        .expect("应可读取 workflow checkpoint");
    let metadata = image.metadata_json.expect("生成 metadata 应存在");

    assert_eq!((image.width, image.height), (1, 1));
    assert_eq!(metadata["metadata_schema_version"], 1);
    assert_eq!(metadata["reference_image_ids"], json!([11, 12]));
    assert_eq!(metadata["generation"]["command"], "image_scene");
    assert_eq!(metadata["generation"]["width"], 1);
    assert_eq!(metadata["generation"]["height"], 1);
    assert_eq!(
        metadata["generation"]["runtime_config_snapshot"]["backend"],
        "sidecar"
    );
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].workflow, "image_generation");
    assert_eq!(runs[0].status, "completed");
    assert_eq!(runs[0].workflow_run_id, Some(workflow.id));
    assert_eq!(
        runs[0].media_refs_json,
        Some(json!({"reference_image_ids": [11, 12]}))
    );
    assert_eq!(workflow.status, "completed");
    assert_eq!(checkpoints.len(), 1);
    assert_eq!(checkpoints[0].step_key, "image_generation.image_scene");
    assert_eq!(checkpoints[0].status, "completed");
}

#[tokio::test]
async fn batch_image_generation_keeps_successes_after_item_failure() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let host = TestImageGenerationHost {
        fail_generate_call: Some(1),
        ..Default::default()
    };
    let items = (0..2)
        .map(|index| BatchImageExecutionItem {
            index,
            request: image_request(),
            image_type: "scene".to_string(),
            chapter_id: None,
            panel_id: Some(format!("scene-{index}")),
            metadata_json: None,
            config: image_provider_config(),
        })
        .collect();

    let outcome = context
        .run_batch_image_generation_validated(
            &host,
            BatchImageGenerationApplicationInput {
                requested_by_user_id: user_id,
                project_id,
                requests: vec![json!({"prompt": "first"}), json!({"prompt": "second"})],
                items,
                runtime_config_snapshot: None,
            },
            &ImageGenerationProgress::none(),
        )
        .await
        .expect("best-effort batch 应保留后续成功项");

    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        outcome.succeeded(),
        1,
        "批量项失败: first_error={:?}, failed={:?}, items={}",
        outcome.first_error,
        outcome.failed_item_keys,
        outcome.items.len()
    );
    assert_eq!(outcome.failed_item_keys, ["image-request-1"]);
    assert_eq!(outcome.items[0].item_key, "image-request-2");
}

#[tokio::test]
async fn batch_image_retry_reuses_successful_calls_after_partial_failure() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let host = TestImageGenerationHost {
        fail_generate_call: Some(1),
        ..Default::default()
    };
    let batch = || BatchImageGenerationApplicationInput {
        requested_by_user_id: user_id,
        project_id,
        requests: vec![json!({"prompt": "first"}), json!({"prompt": "second"})],
        items: ["first", "second"]
            .into_iter()
            .enumerate()
            .map(|(index, prompt)| {
                let mut request = image_request();
                request.prompt = prompt.into();
                let mut config = image_provider_config();
                config.max_concurrent = 1;
                BatchImageExecutionItem {
                    index,
                    request,
                    image_type: "scene".into(),
                    chapter_id: None,
                    panel_id: None,
                    metadata_json: None,
                    config,
                }
            })
            .collect(),
        runtime_config_snapshot: None,
    };
    let first = context
        .run_batch_image_generation_validated(&host, batch(), &ImageGenerationProgress::none())
        .await
        .unwrap();
    assert_eq!(first.succeeded(), 1);
    assert_eq!(first.failed(), 1);
    let saved_id = first.items[0].summary.id;

    let resumed = context
        .run_batch_image_generation_validated(&host, batch(), &ImageGenerationProgress::none())
        .await
        .unwrap();
    assert_eq!(resumed.succeeded(), 2);
    assert_eq!(resumed.failed(), 0);
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 3);
    assert_eq!(resumed.items[1].summary.id, saved_id);
    assert_eq!(host.persist_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn image_checkpoint_replay_checks_the_published_file_facts() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let mut input = execution_input(project_id, user_id);
    context
        .run_image_generation_validated(
            &TestImageGenerationHost::default(),
            input.clone(),
            &ImageGenerationProgress::none(),
        )
        .await
        .unwrap();
    let (workflow, checkpoint) = image_workflow_and_checkpoint(database.as_ref(), project_id).await;
    bind_existing_item(&mut input, &workflow, &checkpoint);
    let host = TestImageGenerationHost {
        inspected_sha256: Some("f".repeat(64)),
        ..Default::default()
    };
    let error = context
        .run_image_generation_validated(&host, input, &ImageGenerationProgress::none())
        .await
        .expect_err("文件内容变更后不能复用原图片调用断点");
    assert!(error.to_string().contains("文件事实"), "{error}");
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 0);
    assert_eq!(host.persist_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn batch_cancellation_records_the_real_first_error() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let host = TestImageGenerationHost::default();
    let cancel_token = CancellationToken::new();
    cancel_token.cancel();

    let outcome = context
        .run_batch_image_generation_validated(
            &host,
            BatchImageGenerationApplicationInput {
                requested_by_user_id: user_id,
                project_id,
                requests: vec![json!({"prompt": "cancelled"})],
                items: vec![BatchImageExecutionItem {
                    index: 0,
                    request: image_request(),
                    image_type: "scene".to_string(),
                    chapter_id: None,
                    panel_id: None,
                    metadata_json: None,
                    config: image_provider_config(),
                }],
                runtime_config_snapshot: None,
            },
            &ImageGenerationProgress::new(None, Some(&cancel_token)),
        )
        .await
        .expect("批量取消应返回可审计结果");

    assert!(outcome.interrupted);
    assert_eq!(outcome.skipped, 1);
    assert_eq!(outcome.first_error.as_deref(), Some("图片生成已停止"));
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn image_generation_application_restores_without_provider_or_persist() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let input = execution_input(project_id, user_id);
    let first_host = TestImageGenerationHost::default();

    let first = context
        .run_image_generation_validated(
            &first_host,
            input.clone(),
            &ImageGenerationProgress::none(),
        )
        .await
        .expect("首次生成应成功");
    let (workflow, checkpoint) = image_workflow_and_checkpoint(database.as_ref(), project_id).await;
    let mut restore_input = input;
    bind_existing_item(&mut restore_input, &workflow, &checkpoint);
    let restore_host = TestImageGenerationHost::default();
    let restored = context
        .run_image_generation_validated(
            &restore_host,
            restore_input,
            &ImageGenerationProgress::none(),
        )
        .await
        .expect("相同输入应从断点恢复");

    assert!(restored.restored);
    assert_eq!(restored.summary.id, first.summary.id);
    assert_eq!(restore_host.generate_calls.load(Ordering::SeqCst), 0);
    assert_eq!(restore_host.persist_calls.load(Ordering::SeqCst), 0);
    assert_eq!(restore_host.validate_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        generated_image::Entity::find()
            .filter(generated_image::Column::ProjectId.eq(project_id))
            .count(database.as_ref())
            .await
            .expect("应可统计图片"),
        1
    );
}

#[tokio::test]
async fn owned_image_retry_reuses_the_call_saved_before_workflow_failure() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let input = execution_input(project_id, user_id);
    let host = TestImageGenerationHost::default();
    let first = context
        .run_image_generation_validated(&host, input.clone(), &ImageGenerationProgress::none())
        .await
        .unwrap();
    let (workflow, _) = image_workflow_and_checkpoint(database.as_ref(), project_id).await;
    let mut failed: workflow_run::ActiveModel = workflow.into();
    failed.status = Set("failed".into());
    failed.can_resume = Set(true);
    failed.error_message = Set(Some("failed after image call checkpoint".into()));
    failed.update(database.as_ref()).await.unwrap();
    let restored = context
        .run_image_generation_validated(&host, input, &ImageGenerationProgress::none())
        .await
        .unwrap();
    assert!(restored.restored);
    assert_eq!(restored.summary.id, first.summary.id);
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 1);
    assert_eq!(host.persist_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn restored_checkpoint_rejects_image_from_another_project() {
    let (database, context, user_id) = setup_context().await;
    let source_project_id = insert_project(database.as_ref(), user_id).await;
    let target_project_id = insert_project(database.as_ref(), user_id).await;
    let host = TestImageGenerationHost::default();

    context
        .run_image_generation_validated(
            &host,
            execution_input(source_project_id, user_id),
            &ImageGenerationProgress::none(),
        )
        .await
        .expect("首次生成应成功");
    let (workflow, checkpoint) =
        image_workflow_and_checkpoint(database.as_ref(), source_project_id).await;
    let mut restore_input = execution_input(target_project_id, user_id);
    bind_existing_item(&mut restore_input, &workflow, &checkpoint);
    let restore_host = TestImageGenerationHost::default();

    let error = context
        .run_image_generation_validated(
            &restore_host,
            restore_input,
            &ImageGenerationProgress::none(),
        )
        .await
        .expect_err("其他项目图片断点必须拒绝");

    assert!(error.to_string().contains("指向其他项目图片"));
    assert_eq!(restore_host.generate_calls.load(Ordering::SeqCst), 0);
    assert_eq!(restore_host.validate_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn restored_checkpoint_rejects_file_path_mismatch() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let host = TestImageGenerationHost::default();

    context
        .run_image_generation_validated(
            &host,
            execution_input(project_id, user_id),
            &ImageGenerationProgress::none(),
        )
        .await
        .expect("首次生成应成功");
    let (workflow, checkpoint) = image_workflow_and_checkpoint(database.as_ref(), project_id).await;
    let mut checkpoint_json = checkpoint
        .checkpoint_json
        .clone()
        .expect("checkpoint payload 应存在");
    checkpoint_json["file_path"] = json!("generated/tampered.png");
    let mut active: workflow_checkpoint::ActiveModel = checkpoint.clone().into();
    active.checkpoint_json = Set(Some(checkpoint_json));
    active
        .update(database.as_ref())
        .await
        .expect("测试 checkpoint 应可更新");
    let mut restore_input = execution_input(project_id, user_id);
    bind_existing_item(&mut restore_input, &workflow, &checkpoint);
    let restore_host = TestImageGenerationHost::default();

    let error = context
        .run_image_generation_validated(
            &restore_host,
            restore_input,
            &ImageGenerationProgress::none(),
        )
        .await
        .expect_err("断点与 DB 图片路径不一致必须拒绝");

    assert!(error.to_string().contains("checkpoint 图片路径不一致"));
    assert_eq!(restore_host.generate_calls.load(Ordering::SeqCst), 0);
    assert_eq!(restore_host.validate_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn restored_checkpoint_requires_host_file_validation() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let host = TestImageGenerationHost::default();

    context
        .run_image_generation_validated(
            &host,
            execution_input(project_id, user_id),
            &ImageGenerationProgress::none(),
        )
        .await
        .expect("首次生成应成功");
    let (workflow, checkpoint) = image_workflow_and_checkpoint(database.as_ref(), project_id).await;
    let mut restore_input = execution_input(project_id, user_id);
    bind_existing_item(&mut restore_input, &workflow, &checkpoint);
    let restore_host = TestImageGenerationHost {
        fail_validate: true,
        ..Default::default()
    };

    let error = context
        .run_image_generation_validated(
            &restore_host,
            restore_input,
            &ImageGenerationProgress::none(),
        )
        .await
        .expect_err("断点物理文件校验失败必须拒绝");

    assert!(error.to_string().contains("测试断点文件校验失败"));
    assert_eq!(restore_host.generate_calls.load(Ordering::SeqCst), 0);
    assert_eq!(restore_host.validate_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn image_generation_application_rejects_non_object_metadata() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let host = TestImageGenerationHost::default();
    let mut input = execution_input(project_id, user_id);
    input.metadata_json = Some(json!(["invalid"]));

    let error = context
        .run_image_generation_validated(&host, input, &ImageGenerationProgress::none())
        .await
        .expect_err("非对象 metadata 必须失败");

    assert!(error.to_string().contains("metadata_json 必须是对象"));
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 0);
    assert_eq!(host.persist_calls.load(Ordering::SeqCst), 0);
    let workflow = workflow_run::Entity::find()
        .filter(workflow_run::Column::ProjectId.eq(project_id))
        .filter(workflow_run::Column::WorkflowKind.eq("image_generation"))
        .one(database.as_ref())
        .await
        .expect("应可读取 workflow")
        .expect("失败 workflow 应存在");
    assert_eq!(workflow.status, "failed");
}

#[tokio::test]
async fn provider_failure_marks_owned_workflow_failed() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let host = TestImageGenerationHost {
        fail_generate: true,
        ..Default::default()
    };

    let error = context
        .run_image_generation_validated(
            &host,
            execution_input(project_id, user_id),
            &ImageGenerationProgress::none(),
        )
        .await
        .expect_err("provider 失败必须显式返回");

    assert!(error.to_string().contains("测试 provider 失败"));
    assert_eq!(host.persist_calls.load(Ordering::SeqCst), 0);
    let workflow = workflow_run::Entity::find()
        .filter(workflow_run::Column::ProjectId.eq(project_id))
        .filter(workflow_run::Column::WorkflowKind.eq("image_generation"))
        .one(database.as_ref())
        .await
        .expect("应可读取 workflow")
        .expect("失败 workflow 应存在");
    assert_eq!(workflow.status, "failed");
    assert!(
        workflow
            .error_message
            .as_deref()
            .is_some_and(|message| message.contains("测试 provider 失败"))
    );
}

#[tokio::test]
async fn cancellation_before_provider_marks_owned_workflow_cancelled() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let host = TestImageGenerationHost::default();
    let cancel_token = CancellationToken::new();
    cancel_token.cancel();
    let progress = ImageGenerationProgress::new(None, Some(&cancel_token));

    let error = context
        .run_image_generation_validated(&host, execution_input(project_id, user_id), &progress)
        .await
        .expect_err("provider 前取消必须显式失败");

    assert!(matches!(error, AppError::Cancelled));
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 0);
    assert_eq!(host.persist_calls.load(Ordering::SeqCst), 0);
    let workflow = workflow_run::Entity::find()
        .filter(workflow_run::Column::ProjectId.eq(project_id))
        .filter(workflow_run::Column::WorkflowKind.eq("image_generation"))
        .one(database.as_ref())
        .await
        .expect("应可读取 workflow")
        .expect("取消 workflow 应存在");
    assert_eq!(workflow.status, "cancelled");
}

#[tokio::test]
async fn primary_and_finalize_failures_are_both_returned() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let host = TestImageGenerationHost {
        delete_workflow_on_generate: Some(Arc::clone(&database)),
        ..Default::default()
    };

    let error = context
        .run_image_generation_validated(
            &host,
            execution_input(project_id, user_id),
            &ImageGenerationProgress::none(),
        )
        .await
        .expect_err("主错误和 finalize 错误必须同时返回");
    let message = error.to_string();

    assert!(message.contains("工作流终态写入失败"));
    assert!(message.contains("未找到") || message.contains("数据库"));
    assert_eq!(host.persist_calls.load(Ordering::SeqCst), 1);
    assert_eq!(host.remove_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        generated_image::Entity::find()
            .filter(generated_image::Column::ProjectId.eq(project_id))
            .count(database.as_ref())
            .await
            .expect("应可统计已提交图片"),
        1
    );
}

#[tokio::test]
async fn persist_failure_removes_staging_via_cleanup_outbox() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let host = TestImageGenerationHost {
        fail_persist: true,
        ..Default::default()
    };
    let input = execution_input(project_id, user_id);

    context
        .run_image_generation_validated(&host, input, &ImageGenerationProgress::none())
        .await
        .expect_err("图片写入失败必须显式返回");

    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 1);
    assert_eq!(host.persist_calls.load(Ordering::SeqCst), 1);
    assert_eq!(host.remove_calls.load(Ordering::SeqCst), 1);
    assert!(
        host.removed_paths
            .lock()
            .expect("removed paths lock")
            .first()
            .is_some_and(|path| path.ends_with(".part"))
    );
}

#[tokio::test]
async fn persist_and_file_cleanup_failures_are_both_returned() {
    let (database, context, user_id) = setup_context().await;
    let project_id = insert_project(database.as_ref(), user_id).await;
    let host = TestImageGenerationHost {
        fail_persist: true,
        fail_remove: true,
        ..Default::default()
    };
    let input = execution_input(project_id, user_id);

    let error = context
        .run_image_generation_validated(&host, input, &ImageGenerationProgress::none())
        .await
        .expect_err("图片写入和暂存清理双失败必须显式返回");
    let AppError::InvalidState { current, operation } = error else {
        panic!("双失败必须合并为 InvalidState");
    };

    assert!(!current.trim().is_empty());
    assert!(current.contains("测试图片写入失败"));
    assert!(operation.contains("清理图片暂存文件失败"));
    assert!(operation.contains("测试图片清理失败"));
    assert_eq!(host.remove_calls.load(Ordering::SeqCst), 1);
}

async fn insert_manga_page_fixture(
    database: &DatabaseConnection,
) -> (
    i64,
    chapter::Model,
    chapter_manga_prompt::Model,
    generated_image::Model,
) {
    let now = chrono::Utc::now().naive_utc();
    let root_project = novel_project::ActiveModel {
        user_id: Set(1),
        title: Set("漫画根文本项目".to_string()),
        description: Set("漫画页面测试".to_string()),
        project_type: Set("novel_long".to_string()),
        project_kind: Set("text".to_string()),
        source_sync_status: Set("current".to_string()),
        status: Set("writing".to_string()),
        current_chapter: Set(1),
        avatar_svg: Set(None),
        avatar_animal: Set(None),
        raw_blueprint: Set(None),
        import_analysis_progress: Set(None),
        export_config: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(database)
    .await
    .expect("漫画根文本项目应创建成功");
    let chapter = chapter::ActiveModel {
        project_id: Set(root_project.id),
        outline_id: Set(None),
        chapter_number: Set(1),
        title: Set(Some("测试章节".to_string())),
        content: Set("漫画页面测试正文".to_string()),
        word_count: Set(8),
        status: Set("completed".to_string()),
        summary: Set(None),
        style_tags: Set(None),
        analysis_data: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(database)
    .await
    .expect("测试章节应创建成功");
    let derived_project = create_derived_project_record(
        database,
        1,
        CreateDerivedProjectParams {
            root_project_id: root_project.id,
            derived_kind: ProjectKind::Comic.as_str().to_string(),
            title: "漫画派生项目".to_string(),
            description: String::new(),
            chapter_scope: DerivedChapterScope {
                start_chapter: 1,
                end_chapter: 1,
            },
        },
    )
    .await
    .expect("漫画派生项目应创建成功");
    let project_id = derived_project.id;
    let old_image = generated_image::ActiveModel {
        project_id: Set(project_id),
        image_type: Set("manga_page".to_string()),
        file_path: Set(format!("projects/{project_id}/images/old-page1.png")),
        prompt: Set("旧漫画页提示词".to_string()),
        model: Set("old-model".to_string()),
        width: Set(1024),
        height: Set(1536),
        file_size: Set(Some(10)),
        ai_score: Set(None),
        is_favorite: Set(false),
        chapter_id: Set(Some(chapter.id)),
        panel_id: Set(Some("page1".to_string())),
        metadata_json: Set(Some(json!({"page_number": 1}))),
        created_at: Set(now),
        ..Default::default()
    }
    .insert(database)
    .await
    .expect("旧漫画页图片应创建成功");
    let page_prompt = chapter_manga_prompt::ActiveModel {
        chapter_id: Set(chapter.id),
        project_id: Set(project_id),
        page_number: Set(1),
        prompt_type: Set("page_generation".to_string()),
        image_prompt: Set("新漫画页提示词".to_string()),
        dialogue_text: Set(None),
        characters_in_frame: Set(None),
        layout: Set(Some(json!({"page_number": 1}))),
        generated_image_id: Set(Some(old_image.id)),
        status: Set("generating".to_string()),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(database)
    .await
    .expect("漫画页提示词应创建成功");
    (project_id, chapter, page_prompt, old_image)
}

fn manga_page_execution_input(
    project_id: i64,
    requested_by_user_id: i64,
    chapter_id: i64,
    page_prompt_id: i64,
    expected_prompt_updated_at: chrono::NaiveDateTime,
) -> ImageGenerationExecutionInput {
    let mut input = execution_input(project_id, requested_by_user_id);
    input.chapter_id = Some(chapter_id);
    input.image_type = "manga_page".to_string();
    input.command = "generate_manga_page".to_string();
    input.file_extra = Some("page1".to_string());
    input.file_context = "漫画第 1 页".to_string();
    input.panel_id = Some("page1".to_string());
    input.width = 1024;
    input.height = 1536;
    input.request.width = 1024;
    input.request.height = 1536;
    input.post_commit = ImageGenerationPostCommitAction::MangaPage {
        page_prompt_id,
        page_number: 1,
        expected_prompt_updated_at,
    };
    input
}

#[tokio::test]
async fn snapshot_image_preflight_reads_retired_source_and_rejects_live_binding() {
    let (database, context, _) = setup_context().await;
    let (project_id, source, _, _) = insert_manga_page_fixture(database.as_ref()).await;
    let mut retired: chapter::ActiveModel = source.clone().into();
    retired.status = Set("deleted".to_string());
    retired.content = Set(String::new());
    retired.update(database.as_ref()).await.unwrap();
    assert!(
        a4n_db::project::chapter_by_id(database.as_ref(), source.id)
            .await
            .unwrap()
            .is_none()
    );
    let host = TestImageGenerationHost::default();
    let input = a4n_api_contract::image_generation::GenerateSceneImageInput {
        project_id,
        chapter_id: Some(source.id),
        prompt: "冻结来源的车站画面".to_string(),
        config_id: None,
        width: 1024,
        height: 576,
    };
    context
        .prepare_scene_image_request_validated(&host, 1, input.clone())
        .await
        .expect("a derived image must resolve its frozen chapter after a root reset");
    let error = context
        .prepare_scene_image_request_validated(
            &host,
            1,
            a4n_api_contract::image_generation::GenerateSceneImageInput {
                project_id: source.project_id,
                ..input
            },
        )
        .await
        .expect_err("retired chapters are not current text project bindings");
    assert!(error.to_string().contains("不存在"));
}

#[tokio::test]
async fn manga_page_post_commit_binds_empty_page_and_removes_orphan_image() {
    let (database, context, user_id) = setup_context().await;
    let (project_id, chapter, page_prompt, old_image) =
        insert_manga_page_fixture(database.as_ref()).await;
    let mut empty_page: chapter_manga_prompt::ActiveModel = page_prompt.clone().into();
    empty_page.generated_image_id = Set(None);
    empty_page.update(database.as_ref()).await.unwrap();
    let host = TestImageGenerationHost::default();

    let outcome = context
        .run_image_generation_validated(
            &host,
            manga_page_execution_input(
                project_id,
                user_id,
                chapter.id,
                page_prompt.id,
                page_prompt.updated_at,
            ),
            &ImageGenerationProgress::none(),
        )
        .await
        .expect("漫画页 post-commit 应成功");

    let updated_prompt = chapter_manga_prompt::Entity::find_by_id(page_prompt.id)
        .one(database.as_ref())
        .await
        .expect("应可读取漫画页提示词")
        .expect("漫画页提示词应存在");
    let old_image_row = generated_image::Entity::find_by_id(old_image.id)
        .one(database.as_ref())
        .await
        .expect("应可查询旧图片");
    let new_image_row = generated_image::Entity::find_by_id(outcome.summary.id)
        .one(database.as_ref())
        .await
        .expect("应可查询新图片");

    assert_eq!(updated_prompt.generated_image_id, Some(outcome.summary.id));
    assert_eq!(updated_prompt.status, "completed");
    assert!(old_image_row.is_none());
    assert!(new_image_row.is_some());
    assert_eq!(host.remove_calls.load(Ordering::SeqCst), 1);
    let cleanup = cleanup_outbox::Entity::find()
        .all(database.as_ref())
        .await
        .unwrap();
    assert!(cleanup.iter().any(|record| {
        record.dedupe_key.starts_with(&format!(
            "manga-page-image-replacement:{}:",
            outcome.summary.id
        )) && record.payload_json["paths"] == json!([old_image.file_path])
    }));
}

#[tokio::test]
async fn manga_page_retries_cleanup_without_regenerating() {
    let (database, context, user_id) = setup_context().await;
    let (project_id, chapter, page_prompt, old_image) =
        insert_manga_page_fixture(database.as_ref()).await;
    let mut empty: chapter_manga_prompt::ActiveModel = page_prompt.into();
    empty.generated_image_id = Set(None);
    let empty = empty.update(database.as_ref()).await.unwrap();
    database
        .execute_unprepared(
            r#"
        CREATE FUNCTION fixture_reject_manga_image_cleanup() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            RAISE EXCEPTION 'fixture rejects old image cleanup';
        END;
        $$;
        CREATE TRIGGER fixture_reject_manga_image_cleanup BEFORE DELETE ON generated_image
        FOR EACH ROW WHEN (OLD.model = 'old-model')
        EXECUTE FUNCTION fixture_reject_manga_image_cleanup();
    "#,
        )
        .await
        .unwrap();

    let host = TestImageGenerationHost::default();
    let input =
        manga_page_execution_input(project_id, user_id, chapter.id, empty.id, empty.updated_at);
    let result = context
        .run_image_generation_validated(&host, input.clone(), &ImageGenerationProgress::none())
        .await;
    database
        .execute_unprepared("DROP FUNCTION fixture_reject_manga_image_cleanup() CASCADE")
        .await
        .unwrap();
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("fixture rejects old image cleanup")
    );
    let current = chapter_manga_prompt::Entity::find_by_id(empty.id)
        .one(database.as_ref())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(current, empty);
    let saved = generated_image::Entity::find()
        .filter(generated_image::Column::ProjectId.eq(project_id))
        .filter(generated_image::Column::Id.ne(old_image.id))
        .one(database.as_ref())
        .await
        .unwrap()
        .expect("provider image remains available to resume");
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 1);

    let resumed = context
        .run_image_generation_validated(&host, input, &ImageGenerationProgress::none())
        .await
        .unwrap();
    assert!(resumed.restored);
    assert_eq!(resumed.summary.id, saved.id);
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 1);
    let page = chapter_manga_prompt::Entity::find_by_id(empty.id)
        .one(database.as_ref())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(page.generated_image_id, Some(saved.id));
    assert!(
        generated_image::Entity::find_by_id(old_image.id)
            .one(database.as_ref())
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn manga_page_old_request_cannot_restore_an_image_after_the_prompt_was_cleared() {
    let (database, context, user_id) = setup_context().await;
    let (project_id, chapter, page_prompt, old_image) =
        insert_manga_page_fixture(database.as_ref()).await;
    let input = manga_page_execution_input(
        project_id,
        user_id,
        chapter.id,
        page_prompt.id,
        page_prompt.updated_at,
    );
    let mut cleared: chapter_manga_prompt::ActiveModel = page_prompt.clone().into();
    cleared.generated_image_id = Set(None);
    cleared.image_prompt = Set(String::new());
    cleared.updated_at = Set(page_prompt.updated_at + chrono::Duration::seconds(1));
    let cleared = cleared.update(database.as_ref()).await.unwrap();
    let host = TestImageGenerationHost::default();
    let error = context
        .run_image_generation_validated(&host, input, &ImageGenerationProgress::none())
        .await
        .unwrap_err();
    assert!(error.to_string().contains("提示词已变化"), "{error}");
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        chapter_manga_prompt::Entity::find_by_id(page_prompt.id)
            .one(database.as_ref())
            .await
            .unwrap()
            .unwrap(),
        cleared
    );
    let images = generated_image::Entity::find()
        .filter(generated_image::Column::ProjectId.eq(project_id))
        .all(database.as_ref())
        .await
        .unwrap();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].id, old_image.id);
    assert!(
        cleanup_outbox::Entity::find()
            .all(database.as_ref())
            .await
            .unwrap()
            .iter()
            .any(|intent| {
                intent
                    .payload_json
                    .to_string()
                    .contains(&format!("projects/{project_id}/images/"))
            })
    );
}

#[tokio::test]
async fn manga_page_late_conflict_only_cleans_loser() {
    let (database, context, user_id) = setup_context().await;
    let (project_id, chapter, page_prompt, old_image) =
        insert_manga_page_fixture(database.as_ref()).await;
    let host = TestImageGenerationHost::default();
    let error = context
        .run_image_generation_validated(
            &host,
            manga_page_execution_input(
                project_id,
                user_id,
                chapter.id,
                page_prompt.id,
                page_prompt.updated_at,
            ),
            &ImageGenerationProgress::none(),
        )
        .await
        .expect_err("模拟生成期间另一请求已绑定图片，post-commit 不得覆盖赢家");
    assert!(error.to_string().contains("请先删除"));
    assert_eq!(host.generate_calls.load(Ordering::SeqCst), 1);
    let current = chapter_manga_prompt::Entity::find_by_id(page_prompt.id)
        .one(database.as_ref())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(current.generated_image_id, Some(old_image.id));
    let images = generated_image::Entity::find()
        .filter(generated_image::Column::ProjectId.eq(project_id))
        .all(database.as_ref())
        .await
        .unwrap();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].id, old_image.id);
    let cleanup = cleanup_outbox::Entity::find()
        .all(database.as_ref())
        .await
        .unwrap();
    let paths = cleanup
        .into_iter()
        .filter_map(|intent| intent.payload_json.get("paths").cloned())
        .flat_map(|paths| serde_json::from_value::<Vec<String>>(paths).unwrap())
        .collect::<Vec<_>>();
    assert!(paths.iter().any(
        |path| path.starts_with(&format!("projects/{project_id}/images/"))
            && path.ends_with(".png")
    ));
    assert!(!paths.contains(&old_image.file_path));
}

#[test]
fn generated_image_summary_contract_remains_json_compatible() {
    let image = GeneratedImageRecord {
        id: 1,
        project_id: 2,
        image_type: "scene".to_string(),
        file_path: "generated/scene.png".to_string(),
        prompt: "测试".to_string(),
        model: "model".to_string(),
        width: 1024,
        height: 576,
        file_size: Some(5),
        ai_score: None,
        is_favorite: false,
        chapter_id: None,
        panel_id: None,
        metadata_json: Some(Value::Object(Default::default())),
        created_at: chrono::NaiveDate::from_ymd_opt(2026, 1, 1)
            .expect("test date")
            .and_hms_opt(0, 0, 0)
            .expect("test time"),
    };
    let summary = super::generated_image_record_summary(&image);

    let value = serde_json::to_value(summary).expect("summary 应可序列化");
    assert_eq!(value["image_type"], "scene");
    assert_eq!(value["width"], 1024);
}

#[test]
fn image_operation_keys_are_stable_and_unique() {
    let operations = [
        ImageGenerationOperation::MangaReference {
            options: a4n_api_contract::image_generation::MangaReferenceImageOptions {
                prompt_id: 1,
                target_kind: a4n_domain::manga::MangaPageReferenceTargetKind::Object,
                target_name: "怀表".into(),
                expected_updated_at: "2026-11-10 00:00:00".into(),
                width: 1024,
                height: 1024,
            },
        },
        ImageGenerationOperation::Scene {
            prompt: "draw".to_string(),
            config_id: None,
            chapter_id: None,
            width: 1024,
            height: 1024,
        },
        ImageGenerationOperation::Page {
            chapter_number: 1,
            page_number: 1,
            width: 1024,
            height: 1024,
        },
        ImageGenerationOperation::Batch { requests: vec![] },
        ImageGenerationOperation::ObjectProfile {
            object_profile_id: 1,
            chapter_id: None,
            style: None,
            config_id: None,
            style_template_id: None,
            style_template_name: None,
            style_template_version: None,
            custom_style: None,
            width: 1024,
            height: 1024,
        },
        ImageGenerationOperation::SceneProfile {
            scene_profile_id: 1,
            chapter_id: None,
            style: None,
            config_id: None,
            style_template_id: None,
            style_template_name: None,
            style_template_version: None,
            custom_style: None,
            width: 1024,
            height: 1024,
        },
    ];
    let keys = operations
        .iter()
        .map(image_operation_key)
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(keys.len(), operations.len());
}
