use a4n_db::galgame::{
    PersistGalgameChoiceRecordInput, PersistGalgameLineRecordInput, PersistGalgameSceneRecordInput,
    PersistGalgameScriptRecordInput,
};
use a4n_db::project::ProjectFamilyContext;
use a4n_domain::{galgame::StoryGraph, media_authoring::AuthoringDocumentRef};
use a4n_error::AppError;
use a4n_galgame_core::pipeline::persist::{
    GalgamePersistChoice, GalgamePersistLine, GalgamePersistScene, GalgameScriptPersistPlan,
};
use a4n_galgame_core::rules::{normalize_optional_text, normalize_position, required_text};
use serde_json::json;

pub(super) fn galgame_script_record_input(
    context: &ProjectFamilyContext,
    plan: GalgameScriptPersistPlan,
    branch_plan: AuthoringDocumentRef,
    expected_story_graph_revision: i64,
    story_graph: StoryGraph,
) -> Result<PersistGalgameScriptRecordInput, AppError> {
    let scenes = plan
        .scenes
        .into_iter()
        .map(galgame_scene_record_input)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PersistGalgameScriptRecordInput {
        project_id: context.project.id,
        root_project_id: context.root_project.id,
        source_snapshot_id: context.source_snapshot.id,
        branch_plan: Some(branch_plan),
        title: context.project.title.clone(),
        style_config_json: json!({
            "pipeline": "galgame_v1",
        }),
        status: "ready".into(),
        scenes,
        expected_story_graph_revision,
        story_graph,
    })
}

fn galgame_scene_record_input(
    scene: GalgamePersistScene,
) -> Result<PersistGalgameSceneRecordInput, AppError> {
    let lines = scene
        .lines
        .into_iter()
        .map(galgame_line_record_input)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PersistGalgameSceneRecordInput {
        scene_index: scene.scene_index,
        source_snapshot_chapter_id: scene.source_snapshot_chapter_id,
        adaptation_plan_id: scene
            .adaptation_source
            .as_ref()
            .map(|source| source.plan_id),
        adaptation_plan_revision: scene
            .adaptation_source
            .as_ref()
            .map(|source| source.plan_revision),
        adaptation_unit_id: scene.adaptation_source.map(|source| source.unit_id),
        title: required_text(&scene.title, "scene.title")?.to_string(),
        location: normalize_optional_text(scene.location),
        time_of_day: normalize_optional_text(scene.time_of_day),
        participants_json: scene.participants_json,
        background_note: normalize_optional_text(scene.background_note),
        entry_kind: scene.entry_kind,
        next_scene_index: scene.next_scene_index,
        lines,
    })
}

fn galgame_line_record_input(
    line: GalgamePersistLine,
) -> Result<PersistGalgameLineRecordInput, AppError> {
    let choices = line
        .choices
        .into_iter()
        .map(galgame_choice_record_input)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PersistGalgameLineRecordInput {
        line_index: line.line_index,
        line_type: line.line_type,
        speaker_profile_id: line.speaker_profile_id,
        text: required_text(&line.text, "line.text")?.to_string(),
        expression: normalize_optional_text(line.expression),
        pose: normalize_optional_text(line.pose),
        position: normalize_position(line.position)?,
        presentation_json: line.presentation_json,
        text_anchor_id: line.text_anchor_id,
        choices,
    })
}

fn galgame_choice_record_input(
    choice: GalgamePersistChoice,
) -> Result<PersistGalgameChoiceRecordInput, AppError> {
    Ok(PersistGalgameChoiceRecordInput {
        option_index: choice.option_index,
        option_text: required_text(&choice.option_text, "choice.option_text")?.to_string(),
        target_scene_index: choice.target_scene_index,
    })
}
