//! Shared project cleanup and the repositories used by the optional Galgame Worker.

mod cleanup;
pub(crate) use cleanup::{
    GalgameScriptCleanupResult, delete_galgame_script_records_for_project,
    delete_galgame_story_graph_revisions, delete_galgame_story_runtime_states_for_project,
    delete_galgame_target_generation_media_graph_record, galgame_portrait_spec_references_lines,
};
#[cfg(any(feature = "galgame-storage", test))]
use cleanup::{
    delete_galgame_line_generation_media_graph_record,
    delete_galgame_line_visual_generation_media_graph_record,
    delete_galgame_scene_visual_generation_media_graph_record,
};

#[cfg(test)]
use a4n_db_models::models::media::media_asset;
#[cfg(any(feature = "galgame-storage", test))]
use a4n_db_models::models::{
    ai::generated_image,
    character::{character_portrait, protagonist_profile},
    galgame::galgame_scene,
    generation::{generation_spec, prompt_artifact},
    project::{novel_project, source_snapshot_profile},
};
#[cfg(any(feature = "galgame-storage", test))]
use a4n_domain::{
    galgame::{
        GALGAME_ENTITY_LINE, GALGAME_ENTITY_SCENE, GalgamePromptArtifactUpsertInput,
        LINE_TYPE_CHOICE as GALGAME_LINE_TYPE_CHOICE,
        SCENE_ENTRY_BRANCH as GALGAME_SCENE_ENTRY_BRANCH,
        SCENE_ENTRY_MAIN as GALGAME_SCENE_ENTRY_MAIN,
    },
    media::{MEDIA_KIND_IMAGE, MEDIA_STATUS_COMPLETED},
    project::ProjectKind,
};
#[cfg(any(feature = "galgame-storage", test))]
use chrono::Utc;
#[cfg(test)]
use sea_orm::DbErr;
#[cfg(any(feature = "galgame-storage", test))]
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
#[cfg(test)]
use std::collections::BTreeSet;

#[cfg(any(feature = "galgame-storage", test))]
const GALGAME_SPEC_STATUS_DRAFT: &str = "draft";
#[cfg(any(feature = "galgame-storage", test))]
const GALGAME_SPEC_SOURCE_CONTEXT_SNAPSHOT_BACKED: &str = "snapshot_backed";
#[cfg(any(feature = "galgame-storage", test))]
const GALGAME_SPEC_REF_INSERT_CHUNK_SIZE: usize = 1000;

#[cfg(any(feature = "galgame-storage", test))]
fn require_galgame_media_text<'a>(
    value: &'a str,
    field: &str,
) -> Result<&'a str, GalgameMediaRecordError> {
    let value = value.trim();
    if value.is_empty() {
        return Err(GalgameMediaRecordError::InvalidArgument(format!(
            "{field} 不能为空"
        )));
    }
    Ok(value)
}

#[cfg(any(feature = "galgame-storage", test))]
fn validate_galgame_generation_id(
    value: i64,
    field: &str,
) -> Result<(), GalgameGenerationRecordError> {
    if value <= 0 {
        return Err(GalgameGenerationRecordError::InvalidArgument(format!(
            "{field} 必须是正整数"
        )));
    }
    Ok(())
}

#[cfg(any(feature = "galgame-storage", test))]
fn require_galgame_generation_text<'a>(
    value: &'a str,
    field: &str,
) -> Result<&'a str, GalgameGenerationRecordError> {
    let value = value.trim();
    if value.is_empty() {
        return Err(GalgameGenerationRecordError::InvalidArgument(format!(
            "{field} 不能为空"
        )));
    }
    Ok(value)
}

#[cfg(any(feature = "galgame-storage", test))]
mod types;
#[cfg(any(feature = "galgame-storage", test))]
pub use types::{
    CompletedGalgameVisualBindingRecords, GalgameAssetPlanSpecRecordError,
    GalgameAssetPlanningReadModel, GalgameAssetPlanningSceneRecord,
    GalgameAssetPlanningSourceChapterRecord, GalgameCompletedVisualAssetRecord,
    GalgameCompletedVisualBindingRecord, GalgameContextRecordError, GalgameGenerationRecordError,
    GalgameGenerationSpecUpsert, GalgameGenerationSpecUpsertOutcome, GalgameLineRecordError,
    GalgameLineReorderRecordError, GalgameMediaAssetReadRecord, GalgameMediaBindingReadModel,
    GalgameMediaBindingReadRecord, GalgameMediaBindingResult, GalgameMediaRecordError,
    GalgamePersistValidationScopeReadModel, GalgamePersistValidationSourceSnapshotChapterRecord,
    GalgamePersistValidationSpeakerProfileRecord, GalgamePersistValidationTextAnchorRecord,
    GalgamePipelinePromptChapterRecord, GalgamePipelinePromptChapterSourceRecord,
    GalgamePipelinePromptContextRecord, GalgamePipelinePromptSpeakerProfileRecord,
    GalgamePipelinePromptTextAnchorRecord, GalgamePortraitSpecTargetInput,
    GalgamePortraitSpecTargetProfile, GalgameProjectRecordError, GalgameSceneRecordError,
    GalgameScriptDetailChoiceRecord, GalgameScriptDetailReadModel, GalgameScriptDetailSceneRecord,
    GalgameScriptDetailScriptRecord, GalgameScriptRecordError, GalgameStoryGraphRecordError,
    GalgameStoryRuntimeRecordError, GalgameTargetContext, InsertGalgameLineRecordInput,
    PersistGalgameChoiceRecordInput, PersistGalgameLineRecordInput, PersistGalgameSceneRecordInput,
    PersistGalgameScriptRecordInput, ReplaceGalgameChoiceRecordInput, UpdateGalgameLineRecordInput,
    UpdateGalgameSceneRecordInput,
};
#[cfg(any(feature = "galgame-storage", test))]
pub(in crate::galgame) use types::{
    GalgameGenerationSpecEntityRefRecordInput, GalgameGenerationSpecRefsRecordInput,
    GalgameGenerationSpecTextAnchorRefRecordInput,
};

#[cfg(any(feature = "galgame-storage", test))]
mod read_models;
#[cfg(any(feature = "galgame-storage", test))]
pub use read_models::{
    galgame_asset_planning_read_model, galgame_line_in_project_record,
    galgame_persist_validation_scope_read_model, galgame_pipeline_prompt_context_record,
    galgame_scene_in_project_record, galgame_script_detail_read_model,
    galgame_speaker_profile_records, validate_galgame_speaker_profile_in_root_project,
    validate_galgame_text_anchor_in_source_snapshot,
};

#[cfg(any(feature = "galgame-storage", test))]
mod generation_specs;
#[cfg(any(feature = "galgame-storage", test))]
pub use generation_specs::{
    completed_galgame_portrait_record, galgame_asset_generation_specs,
    galgame_generation_spec_content_changed, galgame_portrait_spec_target_profile,
    galgame_prompt_artifact_by_generation_spec, galgame_webgal_portraits,
    mark_galgame_generation_spec_status_record, primary_galgame_portrait_reference_image_ids,
    upsert_galgame_asset_plan_spec_records_transaction, upsert_galgame_prompt_artifact_record,
};
#[cfg(test)]
pub(in crate::galgame) use generation_specs::{
    validate_galgame_asset_generation_spec_query, validate_galgame_portrait_spec_target_input,
};

#[cfg(any(feature = "galgame-storage", test))]
mod media;
#[cfg(any(feature = "galgame-storage", test))]
pub use media::{
    bind_galgame_media_records, completed_galgame_visual_binding_records,
    galgame_generated_image_by_id, galgame_media_target_context, unbind_galgame_media_records,
    validate_galgame_portrait_position_samples,
};
#[cfg(any(feature = "galgame-storage", test))]
pub(in crate::galgame) use media::{
    galgame_media_binding_read_model, validate_galgame_media_target_ids,
    validate_galgame_portrait_spec_family_context, validate_galgame_portrait_spec_source_chapter,
    validate_galgame_portrait_spec_source_lines,
};
#[cfg(test)]
pub(in crate::galgame) use media::{
    validate_completed_visual_asset, validate_galgame_media_asset_id,
    validate_galgame_media_asset_source_context,
};

#[cfg(any(feature = "galgame-storage", test))]
mod script_records;
#[cfg(any(feature = "galgame-storage", test))]
pub use script_records::{
    delete_galgame_line_with_generation_media_graph_record, insert_galgame_line_record_transaction,
    reorder_galgame_line_records_transaction, replace_galgame_choice_records_transaction,
    replace_galgame_script_in_transaction, update_galgame_line_with_generation_cleanup_record,
    update_galgame_scene_with_generation_cleanup_record,
};
#[cfg(any(feature = "galgame-storage", test))]
use script_records::{line_record, scene_record};

#[cfg(any(feature = "galgame-storage", test))]
mod story_graph;
#[cfg(any(feature = "galgame-storage", test))]
use story_graph::save_galgame_story_graph_revision_in_transaction;
#[cfg(any(feature = "galgame-storage", test))]
pub use story_graph::{
    GalgameStoryGraphRecord, current_galgame_story_graph, save_galgame_story_graph_revision,
    validate_story_graph,
};

#[cfg(any(feature = "galgame-storage", test))]
mod story_runtime_state;
#[cfg(any(feature = "galgame-storage", test))]
pub use story_runtime_state::{
    GalgameStoryRuntimeRecord, advance_galgame_story_runtime_state,
    create_galgame_story_runtime_state, galgame_story_runtime_state,
};

#[cfg(test)]
mod tests;
