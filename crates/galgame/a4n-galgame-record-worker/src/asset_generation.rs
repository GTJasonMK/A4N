use a4n_api_contract::{
    galgame::{
        GalgameAssetGenerationItem, GalgameAssetGenerationSummary, RunGalgameAssetGenerationInput,
    },
    image_generation::GenerateGalgameImageInput,
    portrait::GeneratePortraitInput,
};
use a4n_db::{
    DbExecutor, TransactionTrait,
    galgame::{
        GalgameGenerationRecordError, GalgameMediaBindingResult, GalgamePortraitSpecTargetInput,
        GalgameTargetContext,
    },
};
use a4n_domain::galgame::{
    GALGAME_ENTITY_CHARACTER_PROFILE, GALGAME_ENTITY_LINE, GALGAME_ENTITY_SCENE,
    GALGAME_EXPRESSIONS, GALGAME_TARGET_BACKGROUND, GALGAME_TARGET_CG,
    GALGAME_TARGET_PORTRAIT_EXPRESSION, GalgameCgImportance, GalgameGenerationTargetKind,
    GalgameMediaRole, GalgameMediaTargetKind, GalgamePromptArtifactUpsertInput,
    GalgameTargetEntityKind,
};
use a4n_domain::generation::{GenerationSpecRecord, PromptArtifactRecord};
use a4n_domain::media::{
    CreateMediaAssetRecordInput, MEDIA_KIND_IMAGE, MEDIA_ORIGIN_GENERATED, MEDIA_STATUS_COMPLETED,
    MediaProvenanceRecordInput,
};
use a4n_domain::workflow::{
    WORKFLOW_STATUS_COMPLETED, WORKFLOW_STATUS_FAILED, WORKFLOW_STATUS_RUNNING,
};
use a4n_error::AppError;
use a4n_galgame_core::errors::{galgame_asset_plan_spec_record_error, galgame_media_record_error};
use a4n_galgame_core::rules::GALGAME_ASSET_TARGET_KINDS;
use a4n_galgame_host_contract::GalgameAssetGenerationHostPort;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

use crate::GalgameRecordWorker;

const GALGAME_PORTRAIT_VARIANT_STYLE: &str =
    "Galgame 视觉小说角色立绘表情差分；必须保持参考图中的角色身份、服装、体型比例和美术风格一致。";

impl GalgameRecordWorker {
    pub(crate) async fn run_asset_generation(
        &self,
        host: &mut dyn GalgameAssetGenerationHostPort,
        user_id: i64,
        input: RunGalgameAssetGenerationInput,
    ) -> Result<GalgameAssetGenerationSummary, AppError> {
        self.verify_project_access(
            user_id,
            input.project_id,
            a4n_domain::collaboration::ProjectAccessRole::Editor,
        )
        .await?;
        validate_input(&input)?;
        let specs = a4n_db::galgame::galgame_asset_generation_specs(
            self.database.executor(),
            input.project_id,
            GALGAME_ASSET_TARGET_KINDS,
            &input.generation_spec_ids,
            input.limit,
        )
        .await
        .map_err(galgame_asset_plan_spec_record_error)?;
        let mut summary = GalgameAssetGenerationSummary {
            project_id: input.project_id,
            generated_count: 0,
            skipped_completed_count: 0,
            items: Vec::with_capacity(specs.len()),
        };
        for spec in specs {
            let (item, generated) = match spec.target_kind.as_str() {
                GALGAME_TARGET_BACKGROUND | GALGAME_TARGET_CG => {
                    run_visual_spec(self, host, &input, &spec).await?
                }
                GALGAME_TARGET_PORTRAIT_EXPRESSION => {
                    run_portrait_spec(self, host, &input, &spec).await?
                }
                other => {
                    return Err(AppError::InvalidArgument(format!(
                        "Galgame 资产生成不支持 target_kind: spec_id={}, target_kind={other}",
                        spec.id
                    )));
                }
            };
            if generated {
                summary.generated_count += 1;
            } else {
                summary.skipped_completed_count += 1;
            }
            summary.items.push(item);
        }
        Ok(summary)
    }
}

struct GalgameVisualSpecPlan {
    target_entity_id: i64,
    target_kind: GalgameGenerationTargetKind,
    target: GalgameMediaTargetKind,
    role: GalgameMediaRole,
    prompt_kind: &'static str,
    image_type: &'static str,
}

impl GalgameVisualSpecPlan {
    fn from_spec(spec: &GenerationSpecRecord) -> Result<Self, AppError> {
        let target_entity_id = spec.target_entity_id.ok_or_else(|| {
            AppError::InvalidArgument(format!(
                "Galgame 视觉生成意图缺少 target_entity_id: {}",
                spec.id
            ))
        })?;
        if target_entity_id <= 0 {
            return Err(AppError::InvalidArgument(format!(
                "Galgame 视觉生成意图 target_entity_id 无效: {}",
                spec.id
            )));
        }
        match (spec.target_kind.as_str(), spec.target_entity_kind.as_str()) {
            (GALGAME_TARGET_BACKGROUND, GALGAME_ENTITY_SCENE) => Ok(Self {
                target_entity_id,
                target_kind: GalgameGenerationTargetKind::GalgameBackground,
                target: GalgameMediaTargetKind::GalgameScene,
                role: GalgameMediaRole::Background,
                prompt_kind: "background_image_prompt",
                image_type: "galgame_background",
            }),
            (GALGAME_TARGET_CG, GALGAME_ENTITY_LINE) => Ok(Self {
                target_entity_id,
                target_kind: GalgameGenerationTargetKind::GalgameCg,
                target: GalgameMediaTargetKind::GalgameLine,
                role: GalgameMediaRole::Cg,
                prompt_kind: "event_cg_prompt",
                image_type: "galgame_cg",
            }),
            _ => Err(AppError::InvalidArgument(format!(
                "Galgame 视觉生成只支持背景/CG spec: spec_id={}, target={}/{}",
                spec.id, spec.target_kind, spec.target_entity_kind
            ))),
        }
    }

    fn target_entity_kind(&self) -> GalgameTargetEntityKind {
        match self.target {
            GalgameMediaTargetKind::GalgameScene => GalgameTargetEntityKind::GalgameScene,
            GalgameMediaTargetKind::GalgameLine => GalgameTargetEntityKind::GalgameLine,
        }
    }
}

async fn run_visual_spec(
    worker: &GalgameRecordWorker,
    host: &mut dyn GalgameAssetGenerationHostPort,
    input: &RunGalgameAssetGenerationInput,
    spec: &GenerationSpecRecord,
) -> Result<(GalgameAssetGenerationItem, bool), AppError> {
    let plan = GalgameVisualSpecPlan::from_spec(spec)?;
    let db = worker.database.executor();
    let target_context = a4n_db::galgame::galgame_media_target_context(
        db,
        input.project_id,
        plan.target.as_str(),
        plan.target_entity_id,
    )
    .await
    .map_err(galgame_media_record_error)?;
    validate_visual_spec(spec, &plan, &target_context)?;
    if let Some(item) = completed_visual(worker, spec, &plan).await? {
        return Ok((item, false));
    }
    let item = run_asset_attempt(db, spec.id, async {
        let prompt = upsert_prompt(db, host, spec, &plan).await?;
        let image_id = host
            .generate_visual_image(GenerateGalgameImageInput {
                project_id: input.project_id,
                source_snapshot_id: target_context.source_snapshot_id,
                prompt: prompt.prompt_text,
                image_type: plan.image_type.to_string(),
                config_id: input.config_id,
                width: input.width,
                height: input.height,
                chapter_id: spec.source_chapter_id,
                generation_spec_id: spec.id,
                target_kind: plan.target_kind.to_string(),
                target_entity_kind: plan.target_entity_kind().to_string(),
                target_entity_id: plan.target_entity_id,
                workflow_run_id: None,
            })
            .await?;
        let binding = persist_visual_asset(worker, spec, &plan, prompt.id, image_id).await?;
        Ok(GalgameAssetGenerationItem {
            generation_spec_id: spec.id,
            target_kind: plan.target_kind,
            target_entity_kind: plan.target_entity_kind(),
            target_entity_id: plan.target_entity_id,
            status: WORKFLOW_STATUS_COMPLETED.to_string(),
            prompt_artifact_id: Some(prompt.id),
            generated_image_id: Some(image_id),
            portrait_id: None,
            media_asset_id: Some(binding.asset.id),
            binding_id: Some(binding.binding.id),
        })
    })
    .await?;
    Ok((item, true))
}

async fn run_portrait_spec(
    worker: &GalgameRecordWorker,
    host: &mut dyn GalgameAssetGenerationHostPort,
    input: &RunGalgameAssetGenerationInput,
    spec: &GenerationSpecRecord,
) -> Result<(GalgameAssetGenerationItem, bool), AppError> {
    let plan = GalgamePortraitSpecPlan::from_spec(spec)?;
    let db = worker.database.executor();
    let profile = a4n_db::galgame::galgame_portrait_spec_target_profile(
        db,
        spec,
        &GalgamePortraitSpecTargetInput {
            profile_id: plan.profile_id,
            expression: plan.expression.clone(),
            pose: plan.pose.clone(),
            position_samples: plan.position_samples.clone(),
            source_line_ids: plan.source_line_ids.clone(),
        },
    )
    .await
    .map_err(galgame_generation_record_error)?;
    if let Some(item) = completed_portrait(worker, spec, &plan).await? {
        return Ok((item, false));
    }
    let portrait_id = run_asset_attempt(db, spec.id, async {
        let reference_image_ids =
            a4n_db::galgame::primary_galgame_portrait_reference_image_ids(db, &profile)
                .await
                .map_err(galgame_generation_record_error)?;
        let portrait_id = host
            .generate_portrait_image(
                spec.id,
                GeneratePortraitInput {
                    project_id: spec.root_project_id,
                    character_name: profile.name,
                    style: Some(GALGAME_PORTRAIT_VARIANT_STYLE.to_string()),
                    expression: Some(plan.expression.clone()),
                    pose: Some(plan.pose.clone()),
                    reference_image_ids,
                    width: input.width,
                    height: input.height,
                },
            )
            .await?;
        mark_asset_status(db, spec.id, WORKFLOW_STATUS_COMPLETED).await?;
        Ok(portrait_id)
    })
    .await?;
    Ok((portrait_item(spec, &plan, portrait_id), true))
}

async fn run_asset_attempt<T>(
    db: &impl DbExecutor,
    spec_id: i64,
    attempt: impl Future<Output = Result<T, AppError>>,
) -> Result<T, AppError> {
    mark_asset_status(db, spec_id, WORKFLOW_STATUS_RUNNING).await?;
    let error = match attempt.await {
        Ok(item) => return Ok(item),
        Err(error) => error,
    };
    if let Err(status_error) = mark_asset_status(db, spec_id, WORKFLOW_STATUS_FAILED).await {
        return Err(AppError::InvalidState {
            current: error.to_string(),
            operation: format!("记录 Galgame 素材执行失败状态：{status_error}"),
        });
    }
    Err(error)
}

async fn mark_asset_status(
    db: &impl DbExecutor,
    spec_id: i64,
    status: &str,
) -> Result<(), AppError> {
    a4n_db::galgame::mark_galgame_generation_spec_status_record(db, spec_id, status)
        .await
        .map_err(galgame_generation_record_error)
}

fn galgame_generation_record_error(error: GalgameGenerationRecordError) -> AppError {
    match error {
        GalgameGenerationRecordError::NotFound(message) => AppError::NotFound(message),
        GalgameGenerationRecordError::InvalidArgument(message) => {
            AppError::InvalidArgument(message)
        }
        GalgameGenerationRecordError::Database(error) => AppError::database(error),
    }
}

async fn upsert_prompt(
    db: &impl DbExecutor,
    host: &mut dyn GalgameAssetGenerationHostPort,
    spec: &GenerationSpecRecord,
    plan: &GalgameVisualSpecPlan,
) -> Result<PromptArtifactRecord, AppError> {
    if let Some(existing) = a4n_db::galgame::galgame_prompt_artifact_by_generation_spec(db, spec.id)
        .await
        .map_err(galgame_generation_record_error)?
        && existing.edited_by_user
    {
        return Ok(existing);
    }
    let variables = visual_prompt_variables(spec, plan)?;
    let prompt_text = host
        .render_image_prompt(plan.target_kind, variables)
        .await?
        .trim()
        .to_string();
    if prompt_text.is_empty() {
        return Err(AppError::InvalidArgument(format!(
            "Galgame 图像提示词模板渲染为空: spec_id={}, prompt_kind={}",
            spec.id, plan.prompt_kind
        )));
    }
    a4n_db::galgame::upsert_galgame_prompt_artifact_record(
        db,
        GalgamePromptArtifactUpsertInput {
            generation_spec_id: spec.id,
            prompt_kind: plan.prompt_kind.to_string(),
            prompt_text,
            renderer_version: "galgame_asset_generation_v1".to_string(),
        },
    )
    .await
    .map_err(galgame_generation_record_error)
}

fn visual_prompt_variables(
    spec: &GenerationSpecRecord,
    plan: &GalgameVisualSpecPlan,
) -> Result<HashMap<String, Value>, AppError> {
    let scene = required_object(&spec.params_json, "scene", spec.id)?;
    required_string(scene, "title", "scene.title", spec.id)?;
    let mut variables = HashMap::new();
    variables.insert("params".to_string(), spec.params_json.clone());
    variables.insert("scene".to_string(), scene.clone());
    variables.insert(
        "source".to_string(),
        spec.params_json
            .get("source")
            .cloned()
            .unwrap_or(Value::Null),
    );
    variables.insert(
        "canonical_key".to_string(),
        spec.params_json
            .get("canonical_key")
            .cloned()
            .unwrap_or(Value::Null),
    );
    if plan.target_kind == GalgameGenerationTargetKind::GalgameCg {
        let line = required_object(&spec.params_json, "line", spec.id)?;
        required_string(line, "text", "line.text", spec.id)?;
        let cg_note = required_string(&spec.params_json, "cg_note", "cg_note", spec.id)?;
        let cg_importance = required_cg_importance(&spec.params_json, spec.id)?;
        variables.insert("line".to_string(), line.clone());
        variables.insert("cg_note".to_string(), Value::String(cg_note.to_string()));
        variables.insert(
            "cg_importance".to_string(),
            Value::String(cg_importance.to_string()),
        );
    }
    Ok(variables)
}

async fn completed_visual(
    worker: &GalgameRecordWorker,
    spec: &GenerationSpecRecord,
    plan: &GalgameVisualSpecPlan,
) -> Result<Option<GalgameAssetGenerationItem>, AppError> {
    if spec.status != WORKFLOW_STATUS_COMPLETED {
        return Ok(None);
    }
    let records = a4n_db::galgame::completed_galgame_visual_binding_records(
        worker.database.executor(),
        spec,
        plan.target_entity_kind().as_str(),
        plan.target_entity_id,
        plan.role.as_str(),
    )
    .await
    .map_err(galgame_media_record_error)?;
    let path = records
        .asset
        .file_path
        .as_deref()
        .ok_or_else(|| AppError::InvalidState {
            current: "galgame_asset_generation".to_string(),
            operation: format!("已完成 spec 缺少文件路径: {}", spec.id),
        })?;
    a4n_storage::canonicalize_data_file_path(&worker.data_dir, path, "Galgame 视觉媒体文件")
        .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
    validate_request_snapshot(
        spec,
        plan.target_entity_id,
        records.asset.id,
        records.provenance.request_snapshot_json.as_ref(),
    )?;
    Ok(Some(GalgameAssetGenerationItem {
        generation_spec_id: spec.id,
        target_kind: plan.target_kind,
        target_entity_kind: plan.target_entity_kind(),
        target_entity_id: plan.target_entity_id,
        status: WORKFLOW_STATUS_COMPLETED.to_string(),
        prompt_artifact_id: records.provenance.prompt_artifact_id,
        generated_image_id: None,
        portrait_id: None,
        media_asset_id: Some(records.asset.id),
        binding_id: Some(records.binding.id),
    }))
}

async fn completed_portrait(
    worker: &GalgameRecordWorker,
    spec: &GenerationSpecRecord,
    plan: &GalgamePortraitSpecPlan,
) -> Result<Option<GalgameAssetGenerationItem>, AppError> {
    if spec.status != WORKFLOW_STATUS_COMPLETED {
        return Ok(None);
    }
    let portrait = a4n_db::galgame::completed_galgame_portrait_record(
        worker.database.executor(),
        spec,
        plan.profile_id,
        &plan.expression,
        &plan.pose,
    )
    .await
    .map_err(galgame_generation_record_error)?;
    a4n_storage::canonicalize_data_file_path(
        &worker.data_dir,
        &portrait.image_path,
        "Galgame 立绘差分",
    )
    .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
    Ok(Some(portrait_item(spec, plan, portrait.id)))
}

fn portrait_item(
    spec: &GenerationSpecRecord,
    plan: &GalgamePortraitSpecPlan,
    portrait_id: i64,
) -> GalgameAssetGenerationItem {
    GalgameAssetGenerationItem {
        generation_spec_id: spec.id,
        target_kind: GalgameGenerationTargetKind::PortraitExpression,
        target_entity_kind: GalgameTargetEntityKind::CharacterProfile,
        target_entity_id: plan.profile_id,
        status: WORKFLOW_STATUS_COMPLETED.to_string(),
        prompt_artifact_id: None,
        generated_image_id: None,
        portrait_id: Some(portrait_id),
        media_asset_id: None,
        binding_id: None,
    }
}

async fn persist_visual_asset(
    worker: &GalgameRecordWorker,
    spec: &GenerationSpecRecord,
    plan: &GalgameVisualSpecPlan,
    prompt_artifact_id: i64,
    image_id: i64,
) -> Result<GalgameMediaBindingResult, AppError> {
    let db = worker.database.executor();
    let generated = a4n_db::galgame::galgame_generated_image_by_id(db, image_id, spec.project_id)
        .await
        .map_err(galgame_generation_record_error)?;
    let generated_file_path = generated.file_path.trim();
    let (_, file_size, checksum) = a4n_storage::inspect_data_file_facts(
        &worker.data_dir,
        generated_file_path,
        "Galgame 视觉媒体文件",
    )
    .map_err(AppError::InvalidArgument)?
    .ok_or_else(|| AppError::NotFound(format!("Galgame 生成图片文件不存在: {image_id}")))?;
    let tx = db.begin().await?;
    let asset = a4n_db::media::create_media_asset_with_provenance_read_model(
        &tx,
        CreateMediaAssetRecordInput {
            project_id: spec.project_id,
            root_project_id: spec.root_project_id,
            source_snapshot_id: spec.source_snapshot_id,
            source_chapter_id: spec.source_chapter_id,
            source_snapshot_chapter_id: spec.source_snapshot_chapter_id,
            media_kind: MEDIA_KIND_IMAGE.to_owned(),
            origin: MEDIA_ORIGIN_GENERATED.to_owned(),
            file_path: Some(generated_file_path.to_owned()),
            thumbnail_path: None,
            width: Some(generated.width),
            height: Some(generated.height),
            duration_secs: None,
            fps: None,
            file_size: Some(file_size),
            checksum: Some(checksum),
            status: MEDIA_STATUS_COMPLETED.to_owned(),
            error_message: None,
            provenance: MediaProvenanceRecordInput {
                generation_spec_id: Some(spec.id),
                prompt_artifact_id: Some(prompt_artifact_id),
                provider_job_id: None,
                source_media_asset_id: None,
                source_external_path: Some(
                    a4n_domain::GeneratedMediaReference::Image(generated.id).to_string(),
                ),
                imported_from_user: false,
                request_snapshot_json: Some(json!({
                    "source": "galgame_asset_generation",
                    "generated_image_id": generated.id,
                    "image_type": generated.image_type,
                    "model": generated.model,
                    "prompt": generated.prompt,
                    "metadata_json": generated.metadata_json,
                    "target_kind": spec.target_kind,
                    "target_entity_kind": spec.target_entity_kind,
                    "target_entity_id": plan.target_entity_id,
                })),
            },
        },
    )
    .await
    .map_err(crate::media_records::media_record_error)?;
    let binding = a4n_db::galgame::bind_galgame_media_records(
        &tx,
        spec.project_id,
        asset.id,
        plan.target.as_str(),
        plan.target_entity_id,
        plan.role.as_str(),
        MEDIA_KIND_IMAGE,
    )
    .await
    .map_err(galgame_media_record_error)?;
    mark_asset_status(&tx, spec.id, WORKFLOW_STATUS_COMPLETED).await?;
    tx.commit().await?;
    Ok(binding)
}

struct GalgamePortraitSpecPlan {
    profile_id: i64,
    expression: String,
    pose: String,
    position_samples: Vec<String>,
    source_line_ids: Vec<i64>,
}
impl GalgamePortraitSpecPlan {
    fn from_spec(spec: &GenerationSpecRecord) -> Result<Self, AppError> {
        let profile_id = spec.target_entity_id.ok_or_else(|| {
            AppError::InvalidArgument(format!(
                "Galgame 立绘差分生成意图缺少 target_entity_id: {}",
                spec.id
            ))
        })?;
        if profile_id <= 0
            || spec.target_kind != GALGAME_TARGET_PORTRAIT_EXPRESSION
            || spec.target_entity_kind != GALGAME_ENTITY_CHARACTER_PROFILE
        {
            return Err(AppError::InvalidArgument(format!(
                "Galgame 立绘差分目标无效: spec_id={}",
                spec.id
            )));
        }
        if let Some(param_profile_id) = spec
            .params_json
            .get("character_profile_id")
            .and_then(Value::as_i64)
            && param_profile_id != profile_id
        {
            return Err(AppError::InvalidArgument(format!(
                "Galgame 立绘差分参数 character_profile_id 与 target_entity_id 不一致: spec_id={}",
                spec.id
            )));
        }
        let expression = owned_string(&spec.params_json, "expression").ok_or_else(|| {
            AppError::InvalidArgument(format!("Galgame 立绘差分缺少 expression: {}", spec.id))
        })?;
        if !GALGAME_EXPRESSIONS.contains(&expression.as_str()) {
            return Err(AppError::InvalidArgument(format!(
                "Galgame 立绘差分 expression 无效: {}",
                spec.id
            )));
        }
        let pose = owned_string(&spec.params_json, "pose").ok_or_else(|| {
            AppError::InvalidArgument(format!("Galgame 立绘差分缺少 pose: {}", spec.id))
        })?;
        let variant = format!("expression:{expression}:pose:{pose}");
        let expected = format!(
            "galgame:{}:portrait:{}:{}",
            spec.project_id, profile_id, variant
        );
        if required_string(&spec.params_json, "canonical_key", "canonical_key", spec.id)?
            != expected
        {
            return Err(AppError::InvalidArgument(format!(
                "Galgame 立绘差分 canonical_key 无效: {}",
                spec.id
            )));
        }
        Ok(Self {
            profile_id,
            expression,
            pose,
            position_samples: required_string_array(
                &spec.params_json,
                "position_samples",
                spec.id,
            )?,
            source_line_ids: required_i64_array(&spec.params_json, "source_line_ids", spec.id)?,
        })
    }
}

fn validate_visual_spec(
    spec: &GenerationSpecRecord,
    plan: &GalgameVisualSpecPlan,
    target: &GalgameTargetContext,
) -> Result<(), AppError> {
    if spec.project_id != target.project_id
        || spec.root_project_id != target.root_project_id
        || spec.source_snapshot_id != Some(target.source_snapshot_id)
        || spec.source_chapter_id != Some(target.source_chapter_id)
        || spec.source_snapshot_chapter_id != Some(target.source_snapshot_chapter_id)
    {
        return Err(AppError::InvalidArgument(format!(
            "Galgame 视觉生成意图上下文与目标不一致: {}",
            spec.id
        )));
    }
    match plan.target_kind {
        GalgameGenerationTargetKind::GalgameBackground => {
            let expected = format!(
                "galgame:{}:background:scene:{}",
                spec.project_id, plan.target_entity_id
            );
            validate_string_equals(spec, &spec.params_json, "canonical_key", &expected)?;
            let scene = required_object(&spec.params_json, "scene", spec.id)?;
            validate_i64_equals(spec, scene, "id", plan.target_entity_id)?;
            let source = required_object(&spec.params_json, "source", spec.id)?;
            validate_i64_equals(
                spec,
                source,
                "source_snapshot_chapter_id",
                target.source_snapshot_chapter_id,
            )?;
            validate_i64_equals(spec, source, "source_chapter_id", target.source_chapter_id)?;
        }
        GalgameGenerationTargetKind::GalgameCg => {
            let line_id = target.line_id.ok_or_else(|| {
                AppError::InvalidArgument(format!("CG 目标缺少 line_id: {}", spec.id))
            })?;
            let expected = format!("galgame:{}:cg:line:{line_id}", spec.project_id);
            validate_string_equals(spec, &spec.params_json, "canonical_key", &expected)?;
            let line = required_object(&spec.params_json, "line", spec.id)?;
            validate_i64_equals(spec, line, "id", line_id)?;
            let scene = required_object(&spec.params_json, "scene", spec.id)?;
            validate_i64_equals(spec, scene, "id", target.scene_id)?;
            required_string(&spec.params_json, "cg_note", "cg_note", spec.id)?;
            required_cg_importance(&spec.params_json, spec.id)?;
        }
        GalgameGenerationTargetKind::PortraitExpression => {
            return Err(AppError::InvalidArgument(format!(
                "不支持的 Galgame 视觉 target_kind: spec_id={}, target_kind={}",
                spec.id, plan.target_kind
            )));
        }
    }
    Ok(())
}

fn validate_string_equals(
    spec: &GenerationSpecRecord,
    value: &Value,
    field: &str,
    expected: &str,
) -> Result<(), AppError> {
    let actual = required_string(value, field, field, spec.id)?;
    if actual == expected {
        Ok(())
    } else {
        Err(AppError::InvalidArgument(format!(
            "Galgame 视觉生成意图 {field} 与目标不一致: spec_id={}, actual={}, expected={expected}",
            spec.id, actual
        )))
    }
}

fn validate_i64_equals(
    spec: &GenerationSpecRecord,
    value: &Value,
    field: &str,
    expected: i64,
) -> Result<(), AppError> {
    let actual = required_i64(value, field, spec.id)?;
    if actual == expected {
        Ok(())
    } else {
        Err(AppError::InvalidArgument(format!(
            "Galgame 视觉生成意图参数 {field} 与目标不一致: spec_id={}, actual={}, expected={expected}",
            spec.id, actual
        )))
    }
}

fn validate_request_snapshot(
    spec: &GenerationSpecRecord,
    target_id: i64,
    media_asset_id: i64,
    snapshot: Option<&Value>,
) -> Result<(), AppError> {
    let request = snapshot
        .and_then(Value::as_object)
        .ok_or_else(|| AppError::InvalidState {
            current: "galgame_asset_generation".to_string(),
            operation: format!(
                "完成媒体缺少 request_snapshot_json: spec_id={}, media_asset_id={}",
                spec.id, media_asset_id
            ),
        })?;
    if request.get("source").and_then(Value::as_str) != Some("galgame_asset_generation")
        || request.get("target_kind").and_then(Value::as_str) != Some(spec.target_kind.as_str())
        || request.get("target_entity_kind").and_then(Value::as_str)
            != Some(spec.target_entity_kind.as_str())
        || request.get("target_entity_id").and_then(Value::as_i64) != Some(target_id)
    {
        return Err(AppError::InvalidState {
            current: "galgame_asset_generation".to_string(),
            operation: format!("完成媒体来源与 spec 不一致: {}", spec.id),
        });
    }
    Ok(())
}

fn required_object<'a>(value: &'a Value, field: &str, id: i64) -> Result<&'a Value, AppError> {
    value
        .get(field)
        .filter(|value| value.is_object())
        .ok_or_else(|| {
            AppError::InvalidArgument(format!("Galgame 参数 {} 必须是对象: spec_id={id}", field))
        })
}
fn required_string<'a>(
    value: &'a Value,
    field: &str,
    path: &str,
    id: i64,
) -> Result<&'a str, AppError> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| {
            AppError::InvalidArgument(format!("Galgame 参数 {} 无效: spec_id={id}", path))
        })
}
fn owned_string(value: &Value, field: &str) -> Option<String> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}
fn required_i64(value: &Value, field: &str, id: i64) -> Result<i64, AppError> {
    value
        .get(field)
        .and_then(Value::as_i64)
        .filter(|v| *v > 0)
        .ok_or_else(|| {
            AppError::InvalidArgument(format!("Galgame 参数 {} 无效: spec_id={id}", field))
        })
}
fn required_i64_array(value: &Value, field: &str, id: i64) -> Result<Vec<i64>, AppError> {
    let a = value
        .get(field)
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| {
            AppError::InvalidArgument(format!(
                "Galgame 参数 {} 必须是非空数组: spec_id={id}",
                field
            ))
        })?;
    let mut seen = HashSet::new();
    a.iter()
        .map(|v| {
            let n = v.as_i64().filter(|n| *n > 0).ok_or_else(|| {
                AppError::InvalidArgument(format!(
                    "Galgame 参数 {} 必须是正整数数组: spec_id={id}",
                    field
                ))
            })?;
            if !seen.insert(n) {
                return Err(AppError::InvalidArgument(format!(
                    "Galgame 参数 {} 不能重复: spec_id={id}",
                    field
                )));
            }
            Ok(n)
        })
        .collect()
}
fn required_string_array(value: &Value, field: &str, id: i64) -> Result<Vec<String>, AppError> {
    value
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| {
            AppError::InvalidArgument(format!("Galgame 参数 {} 必须是数组: spec_id={id}", field))
        })?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
                .ok_or_else(|| {
                    AppError::InvalidArgument(format!(
                        "Galgame 参数 {} 必须是字符串数组: spec_id={id}",
                        field
                    ))
                })
        })
        .collect()
}
fn required_cg_importance(value: &Value, id: i64) -> Result<GalgameCgImportance, AppError> {
    let importance = required_string(value, "cg_importance", "cg_importance", id)?;
    GalgameCgImportance::parse(importance)
        .ok_or_else(|| AppError::InvalidArgument(format!("cg_importance 无效: spec_id={id}")))
}

fn validate_input(input: &RunGalgameAssetGenerationInput) -> Result<(), AppError> {
    if input.project_id <= 0 {
        return Err(AppError::InvalidArgument("项目 ID 必须大于 0".to_string()));
    }
    if input.width <= 0 || input.height <= 0 {
        return Err(AppError::InvalidArgument(
            "图片 width 和 height 必须大于 0".to_string(),
        ));
    }
    if input.limit.is_some_and(|limit| limit == 0) {
        return Err(AppError::InvalidArgument("limit 必须大于 0".to_string()));
    }
    let mut seen = HashSet::new();
    for spec_id in &input.generation_spec_ids {
        if *spec_id <= 0 {
            return Err(AppError::InvalidArgument(
                "generation_spec_ids 必须全部是正整数".to_string(),
            ));
        }
        if !seen.insert(*spec_id) {
            return Err(AppError::InvalidArgument(format!(
                "generation_spec_ids 不能包含重复 ID: {spec_id}"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn spec(
        target_kind: &str,
        target_entity_kind: &str,
        target_entity_id: Option<i64>,
        params: Value,
    ) -> GenerationSpecRecord {
        let now = chrono::Utc::now().naive_utc();
        GenerationSpecRecord {
            id: 1,
            project_id: 10,
            root_project_id: 10,
            source_context_kind: Some("chapter".to_string()),
            source_snapshot_id: Some(20),
            source_chapter_id: Some(30),
            source_snapshot_chapter_id: Some(40),
            canvas_text_asset_id: None,
            target_kind: target_kind.to_string(),
            target_entity_kind: target_entity_kind.to_string(),
            target_entity_id,
            status: WORKFLOW_STATUS_RUNNING.to_string(),
            source_version_hash: "hash".to_string(),
            params_json: params,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn visual_plan_rejects_unknown_target_pair() {
        let result = GalgameVisualSpecPlan::from_spec(&spec(
            "unknown",
            GALGAME_ENTITY_SCENE,
            Some(2),
            json!({}),
        ));
        assert!(matches!(result, Err(AppError::InvalidArgument(_))));
    }

    #[test]
    fn visual_prompt_variables_require_scene_title() {
        let value = spec(
            GALGAME_TARGET_BACKGROUND,
            GALGAME_ENTITY_SCENE,
            Some(2),
            json!({"scene": {}}),
        );
        let plan = GalgameVisualSpecPlan::from_spec(&value).expect("background plan");
        assert!(visual_prompt_variables(&value, &plan).is_err());
    }

    #[test]
    fn portrait_plan_requires_canonical_variant_key() {
        let value = spec(
            GALGAME_TARGET_PORTRAIT_EXPRESSION,
            GALGAME_ENTITY_CHARACTER_PROFILE,
            Some(7),
            json!({
                "expression": "smile",
                "pose": "standing",
                "canonical_key": "wrong",
                "source_line_ids": [1],
                "position_samples": ["left"]
            }),
        );
        assert!(GalgamePortraitSpecPlan::from_spec(&value).is_err());
    }

    #[test]
    fn cg_importance_is_required_and_rejects_unknown_values() {
        assert!(required_cg_importance(&json!({"cg_importance": "critical"}), 1).is_ok());
        assert!(required_cg_importance(&json!({}), 1).is_err());
        assert!(required_cg_importance(&json!({"cg_importance": "invalid"}), 1).is_err());
    }
}
