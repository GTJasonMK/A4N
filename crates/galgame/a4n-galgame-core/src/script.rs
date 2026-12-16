use std::collections::{HashMap, HashSet};

use a4n_api_contract::galgame::{
    GalgameChoice, GalgameLine, GalgameMediaAsset, GalgameMediaBinding, GalgameMediaBindingSummary,
    GalgameScene, GalgameSceneDetail, GalgameScriptDetail, GalgameSpeakerProfile,
    GalgameTextAnchorSummary,
};
use a4n_db::{
    DbExecutor,
    galgame::{
        GalgameMediaAssetReadRecord, GalgameMediaBindingReadRecord,
        GalgamePipelinePromptSpeakerProfileRecord, GalgameScriptDetailChoiceRecord,
        GalgameScriptDetailReadModel, GalgameScriptDetailSceneRecord,
    },
    project::{ProjectFamilyContext, derived_project_family_context},
};
use a4n_domain::galgame::{
    GalgameLineRecord, GalgameLineType, GalgameMediaRole, GalgameMediaTargetKind,
    GalgameSceneEntryKind, GalgameStagePositionV2,
};
use a4n_domain::project::ProjectKind;
use a4n_error::AppError;

use crate::{
    errors::galgame_story_graph_record_error,
    rules::{parse_and_validate_presentation_projection, validate_line_semantics},
};

pub async fn load_galgame_context(
    db: &impl DbExecutor,
    project_id: i64,
) -> Result<ProjectFamilyContext, AppError> {
    crate::rules::validate_positive_id(project_id, "project_id")?;
    let context = derived_project_family_context(db, project_id).await?;
    if context.project.project_kind != ProjectKind::Galgame.as_str() {
        return Err(AppError::InvalidArgument(format!(
            "项目不是 Galgame 派生项目: {project_id}"
        )));
    }
    Ok(context)
}

pub async fn find_script_detail(
    db: &impl DbExecutor,
    context: &ProjectFamilyContext,
) -> Result<Option<GalgameScriptDetail>, AppError> {
    let project_id = context.project.id;
    let read_model = a4n_db::galgame::galgame_script_detail_read_model(db, project_id).await?;
    let Some(read_model) = read_model else {
        return Ok(None);
    };
    let mut detail = galgame_script_detail_from_read_model(read_model)?;
    if let Some(record) = a4n_db::galgame::current_galgame_story_graph(db, project_id)
        .await
        .map_err(galgame_story_graph_record_error)?
    {
        let is_stale = record.status == "stale"
            || context.project.source_snapshot_id != Some(record.source_snapshot_id);
        detail.story_graph_status = Some(if is_stale {
            "stale".into()
        } else {
            record.status
        });
        detail.story_graph = Some(record.graph);
    }
    Ok(Some(detail))
}

pub fn galgame_speaker_profiles_from_prompt_records(
    profiles: &[GalgamePipelinePromptSpeakerProfileRecord],
) -> Vec<GalgameSpeakerProfile> {
    profiles
        .iter()
        .map(|profile| GalgameSpeakerProfile {
            id: profile.id,
            name: profile.name.clone(),
        })
        .collect()
}

/// 将 DB 剧本详情严格投影为唯一 Host 合同。
pub fn galgame_script_detail_from_read_model(
    read_model: GalgameScriptDetailReadModel,
) -> Result<GalgameScriptDetail, AppError> {
    let GalgameScriptDetailReadModel {
        script,
        speaker_profiles,
        text_anchors,
        media_bindings,
        scenes,
        lines,
        choices,
    } = read_model;
    let scene_ids = scenes.iter().map(|scene| scene.id).collect::<HashSet<_>>();
    let mut line_scene = HashMap::new();
    let mut lines_by_scene = HashMap::<i64, Vec<GalgameLineRecord>>::new();
    for line in lines {
        if !scene_ids.contains(&line.scene_id) {
            return Err(invalid_read_model(format!(
                "Galgame 行 {} 引用了详情中不存在的场 {}",
                line.id, line.scene_id
            )));
        }
        line_scene.insert(line.id, line.scene_id);
        lines_by_scene.entry(line.scene_id).or_default().push(line);
    }
    let mut choices_by_scene = HashMap::<i64, Vec<GalgameScriptDetailChoiceRecord>>::new();
    for choice in choices {
        let scene_id = line_scene.get(&choice.line_id).copied().ok_or_else(|| {
            invalid_read_model(format!(
                "Galgame choice {} 引用了详情中不存在的行 {}",
                choice.id, choice.line_id
            ))
        })?;
        choices_by_scene.entry(scene_id).or_default().push(choice);
    }
    let assets = media_bindings
        .assets
        .into_iter()
        .map(|asset| (asset.id, asset))
        .collect::<HashMap<_, _>>();
    let media_bindings = galgame_media_binding_summaries(media_bindings.bindings, &assets)?;
    let text_anchors = text_anchors
        .into_iter()
        .map(|anchor| GalgameTextAnchorSummary {
            id: anchor.id,
            source_snapshot_chapter_id: anchor.source_snapshot_chapter_id,
            paragraph_index: anchor.paragraph_index,
            start_offset: anchor.start_offset,
            end_offset: anchor.end_offset,
            quote: anchor.quote,
        })
        .collect();
    let scenes = scenes
        .into_iter()
        .map(|scene| {
            let scene_id = scene.id;
            Ok(GalgameSceneDetail {
                scene: galgame_scene_from_detail_record(scene)?,
                lines: lines_by_scene
                    .remove(&scene_id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(galgame_line_from_record)
                    .collect::<Result<_, _>>()?,
                choices: choices_by_scene
                    .remove(&scene_id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(galgame_choice_from_detail_record)
                    .collect(),
            })
        })
        .collect::<Result<_, AppError>>()?;
    Ok(GalgameScriptDetail {
        id: script.id,
        root_project_id: script.root_project_id,
        title: script.title,
        speaker_profiles: galgame_speaker_profiles_from_prompt_records(&speaker_profiles),
        text_anchors,
        media_bindings,
        scenes,
        story_graph: None,
        story_graph_status: None,
    })
}

pub fn galgame_scene_from_record(
    scene: a4n_domain::galgame::GalgameSceneRecord,
) -> Result<GalgameScene, AppError> {
    galgame_scene_from_detail_record(GalgameScriptDetailSceneRecord {
        id: scene.id,
        source_snapshot_chapter_id: scene.source_snapshot_chapter_id,
        adaptation_plan_id: scene.adaptation_plan_id,
        adaptation_unit_id: scene.adaptation_unit_id,
        scene_index: scene.scene_index,
        title: scene.title,
        location: scene.location,
        time_of_day: scene.time_of_day,
        background_note: scene.background_note,
        entry_kind: scene.entry_kind,
        next_scene_id: scene.next_scene_id,
    })
}

fn galgame_scene_from_detail_record(
    scene: GalgameScriptDetailSceneRecord,
) -> Result<GalgameScene, AppError> {
    let entry_kind = GalgameSceneEntryKind::parse(&scene.entry_kind).ok_or_else(|| {
        invalid_read_model(format!(
            "Galgame 场 {} entry_kind 无效: {}",
            scene.id, scene.entry_kind
        ))
    })?;
    Ok(GalgameScene {
        id: scene.id,
        source_snapshot_chapter_id: scene.source_snapshot_chapter_id,
        adaptation_plan_id: scene.adaptation_plan_id,
        adaptation_unit_id: scene.adaptation_unit_id,
        scene_index: scene.scene_index,
        title: scene.title,
        location: scene.location,
        time_of_day: scene.time_of_day,
        background_note: scene.background_note,
        entry_kind,
        next_scene_id: scene.next_scene_id,
    })
}

pub fn galgame_line_from_record(line: GalgameLineRecord) -> Result<GalgameLine, AppError> {
    let line_type = GalgameLineType::parse(&line.line_type).ok_or_else(|| {
        invalid_read_model(format!(
            "Galgame 行 {} line_type 无效: {}",
            line.id, line.line_type
        ))
    })?;
    let presentation = parse_and_validate_presentation_projection(
        &line.presentation_json,
        line.speaker_profile_id,
        line.expression.as_deref(),
        line.pose.as_deref(),
        line.position.as_deref(),
        &format!("Galgame 行 {}", line.id),
    )
    .map_err(|error| invalid_read_model(error.to_string()))?;
    presentation
        .validate_source_identity(line.text_anchor_id)
        .map_err(invalid_read_model)?;
    let expression = line.expression.clone();
    let pose = line.pose.clone();
    let position = line.position.clone();
    validate_line_semantics(
        line_type.as_str(),
        line.speaker_profile_id,
        expression.as_deref(),
        pose.as_deref(),
    )
    .map_err(|error| invalid_read_model(format!("Galgame 行 {}: {error}", line.id)))?;
    let position = position
        .as_deref()
        .map(|value| {
            GalgameStagePositionV2::parse(value).ok_or_else(|| {
                invalid_read_model(format!("Galgame 行 {} position 无效: {value}", line.id))
            })
        })
        .transpose()?;
    Ok(GalgameLine {
        id: line.id,
        scene_id: line.scene_id,
        line_index: line.line_index,
        line_type,
        speaker_profile_id: line.speaker_profile_id,
        text: line.text,
        expression,
        pose,
        position,
        presentation_json: presentation,
        text_anchor_id: line.text_anchor_id,
    })
}

pub fn galgame_choice_from_record(
    choice: a4n_domain::galgame::GalgameChoiceRecord,
) -> GalgameChoice {
    galgame_choice_from_parts(
        choice.id,
        choice.line_id,
        choice.option_index,
        choice.option_text,
        choice.target_scene_id,
    )
}

fn galgame_choice_from_detail_record(choice: GalgameScriptDetailChoiceRecord) -> GalgameChoice {
    galgame_choice_from_parts(
        choice.id,
        choice.line_id,
        choice.option_index,
        choice.option_text,
        choice.target_scene_id,
    )
}

fn galgame_choice_from_parts(
    id: i64,
    line_id: i64,
    option_index: i32,
    option_text: String,
    target_scene_id: Option<i64>,
) -> GalgameChoice {
    GalgameChoice {
        id,
        line_id,
        option_index,
        option_text,
        target_scene_id,
    }
}

pub fn galgame_media_binding_summary(
    binding: GalgameMediaBindingReadRecord,
    asset: GalgameMediaAssetReadRecord,
) -> Result<GalgameMediaBindingSummary, AppError> {
    galgame_media_binding_summary_parts(
        binding.id,
        binding.media_asset_id,
        binding.target_kind,
        binding.target_id,
        binding.role,
        asset.id,
        asset.media_kind,
        asset.file_path,
        asset.thumbnail_path,
    )
}

pub fn galgame_media_binding_summaries(
    bindings: Vec<GalgameMediaBindingReadRecord>,
    assets: &HashMap<i64, GalgameMediaAssetReadRecord>,
) -> Result<Vec<GalgameMediaBindingSummary>, AppError> {
    bindings
        .into_iter()
        .map(|binding| {
            let asset = assets
                .get(&binding.media_asset_id)
                .cloned()
                .ok_or_else(|| {
                    invalid_read_model(format!(
                        "Galgame 媒体绑定 {} 引用了不存在的资产 {}",
                        binding.id, binding.media_asset_id
                    ))
                })?;
            galgame_media_binding_summary_parts(
                binding.id,
                binding.media_asset_id,
                binding.target_kind,
                binding.target_id,
                binding.role,
                asset.id,
                asset.media_kind,
                asset.file_path,
                asset.thumbnail_path,
            )
        })
        .collect()
}

fn galgame_media_binding_summary_parts(
    binding_id: i64,
    media_asset_id: i64,
    target_kind_value: String,
    target_id: i64,
    role_value: String,
    asset_id: i64,
    media_kind: String,
    file_path: Option<String>,
    thumbnail_path: Option<String>,
) -> Result<GalgameMediaBindingSummary, AppError> {
    let target_kind = GalgameMediaTargetKind::parse(&target_kind_value).ok_or_else(|| {
        invalid_read_model(format!(
            "Galgame 媒体绑定 {} target_kind 无效: {}",
            binding_id, target_kind_value
        ))
    })?;
    let role = GalgameMediaRole::parse(&role_value).ok_or_else(|| {
        invalid_read_model(format!(
            "Galgame 媒体绑定 {} role 无效: {}",
            binding_id, role_value
        ))
    })?;
    Ok(GalgameMediaBindingSummary {
        binding: GalgameMediaBinding {
            id: binding_id,
            media_asset_id,
            target_kind,
            target_id,
            role,
        },
        asset: GalgameMediaAsset {
            id: asset_id,
            media_kind,
            file_path,
            thumbnail_path,
        },
    })
}

fn invalid_read_model(operation: impl Into<String>) -> AppError {
    AppError::InvalidState {
        current: "galgame_read_model".to_string(),
        operation: operation.into(),
    }
}
