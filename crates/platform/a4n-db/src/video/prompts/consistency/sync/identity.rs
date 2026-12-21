use a4n_db_models::models::chapter::chapter_video_prompt;
use a4n_domain::video_prompt::ChapterVideoPromptSyncDraft;
use serde_json::Value;
use std::collections::BTreeSet;

type PromptExecutionIdentity = (i64, String, i32, String, String);
pub(super) type PromptIdentity = (
    String,
    String,
    Option<i32>,
    Option<String>,
    Option<PromptExecutionIdentity>,
);
pub(super) type PromptScope = (
    String,
    String,
    Option<String>,
    Option<PromptExecutionIdentity>,
);

pub(super) fn prompt_execution_identity(
    metadata: Option<&Value>,
) -> Option<PromptExecutionIdentity> {
    let identity = metadata?.get("video_execution_identity")?;
    let segment_plan_prompt_id = identity
        .get("segment_plan_prompt_id")?
        .as_i64()
        .filter(|value| *value > 0)?;
    let source_shot_id = identity.get("source_shot_id")?.as_str()?.trim();
    if source_shot_id.is_empty() {
        return None;
    }
    let segment_index_in_shot = identity
        .get("segment_index_in_shot")?
        .as_i64()
        .and_then(|value| i32::try_from(value).ok())
        .filter(|value| *value > 0)?;
    let segment_sha256 = identity.get("segment_sha256")?.as_str()?.trim();
    if segment_sha256.is_empty() {
        return None;
    }
    let recipe_fingerprint = identity.get("segment_recipe_fingerprint")?.as_str()?.trim();
    if recipe_fingerprint.is_empty() {
        return None;
    }
    Some((
        segment_plan_prompt_id,
        source_shot_id.to_string(),
        segment_index_in_shot,
        segment_sha256.to_string(),
        recipe_fingerprint.to_string(),
    ))
}

pub(super) fn prompt_identity_for_sync_draft(
    draft: &ChapterVideoPromptSyncDraft,
) -> PromptIdentity {
    prompt_sync_identity(
        &draft.fields.workflow_mode,
        &draft.fields.prompt_type,
        draft.fields.shot_number,
        draft.fields.metadata_json.as_ref(),
    )
}

pub(super) fn prompt_identity_for_sync_row(row: &chapter_video_prompt::Model) -> PromptIdentity {
    prompt_sync_identity(
        &row.workflow_mode,
        &row.prompt_type,
        row.shot_number,
        row.metadata_json.as_ref(),
    )
}

fn prompt_sync_identity(
    workflow_mode: &str,
    prompt_type: &str,
    shot_number: i32,
    metadata: Option<&Value>,
) -> PromptIdentity {
    let execution_identity = prompt_execution_identity(metadata);
    // 同一片段内的首尾帧仍各有独立帧号。
    let use_frame_number =
        execution_identity.is_none() || prompt_type == chapter_video_prompt::PROMPT_TYPE_FRAME;
    (
        workflow_mode.to_string(),
        prompt_type.to_string(),
        use_frame_number.then_some(shot_number),
        prompt_sync_output_language_identity(prompt_type, metadata),
        execution_identity,
    )
}

pub(super) fn prompt_scope_for_sync_draft(draft: &ChapterVideoPromptSyncDraft) -> PromptScope {
    prompt_sync_scope(
        &draft.fields.workflow_mode,
        &draft.fields.prompt_type,
        draft.fields.metadata_json.as_ref(),
    )
}

fn prompt_scope_for_sync_row(row: &chapter_video_prompt::Model) -> PromptScope {
    prompt_sync_scope(
        &row.workflow_mode,
        &row.prompt_type,
        row.metadata_json.as_ref(),
    )
}

fn prompt_sync_scope(
    workflow_mode: &str,
    prompt_type: &str,
    metadata: Option<&Value>,
) -> PromptScope {
    (
        workflow_mode.to_string(),
        prompt_type.to_string(),
        prompt_sync_output_language_identity(prompt_type, metadata),
        prompt_execution_identity(metadata),
    )
}

fn prompt_sync_output_language_identity(
    prompt_type: &str,
    metadata: Option<&Value>,
) -> Option<String> {
    if !a4n_domain::prompt_language::prompt_type_uses_prompt_output_language(prompt_type) {
        return None;
    }
    Some(
        a4n_domain::prompt_language::PromptOutputLanguage::from_metadata(metadata)
            .expect("prompt sync identity must be built after output-language validation")
            .as_str()
            .to_string(),
    )
}

pub(super) fn should_prefer_existing_prompt(
    candidate: &chapter_video_prompt::Model,
    current: &chapter_video_prompt::Model,
) -> bool {
    let candidate_linked = candidate.generated_video_id.is_some();
    let current_linked = current.generated_video_id.is_some();
    if candidate_linked != current_linked {
        return candidate_linked;
    }
    candidate.updated_at > current.updated_at || candidate.id < current.id
}

pub(super) fn should_keep_unmatched_prompt(
    row: &chapter_video_prompt::Model,
    draft_scopes: &BTreeSet<PromptScope>,
) -> bool {
    let row_scope = prompt_scope_for_sync_row(row);
    if super::preservation::is_sync_frame_prompt_type(&row.prompt_type)
        && row_scope.3.is_some()
        && !draft_scopes
            .iter()
            .any(|scope| scope.0 == row_scope.0 && scope.1 == row_scope.1 && scope.3 == row_scope.3)
    {
        return true;
    }
    if a4n_domain::prompt_language::prompt_type_uses_prompt_output_language(&row.prompt_type) && {
        draft_scopes.iter().any(|scope| {
            scope.0 == row_scope.0
                && scope.1 == row_scope.1
                && scope.2 != row_scope.2
                && scope.3 == row_scope.3
        })
    } {
        return true;
    }
    row.prompt_type == chapter_video_prompt::PROMPT_TYPE_VIDEO
        && (row.generated_video_id.is_some()
            || matches!(
                row.status.as_str(),
                chapter_video_prompt::STATUS_RUNNING | chapter_video_prompt::STATUS_COMPLETED
            ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn prompt_sync_identity_separates_card_execution_chains() {
        let first = json!({
            "prompt_output_language": "zh_cn",
            "video_execution_identity": {
                "segment_plan_prompt_id": 10,
                "segment_number": 1,
                "source_shot_id": "shot-1",
                "segment_index_in_shot": 1,
                "segment_sha256": "segment-1",
                "segment_recipe_fingerprint": "recipe-1"
            }
        });
        let second = json!({
            "prompt_output_language": "zh_cn",
            "video_execution_identity": {
                "segment_plan_prompt_id": 10,
                "segment_number": 2,
                "source_shot_id": "shot-2",
                "segment_index_in_shot": 1,
                "segment_sha256": "segment-2",
                "segment_recipe_fingerprint": "recipe-2"
            }
        });

        assert_ne!(
            prompt_sync_identity("boundary_frames", "frame_prompt", 2, Some(&first)),
            prompt_sync_identity("boundary_frames", "frame_prompt", 2, Some(&second)),
        );
        assert_ne!(
            prompt_sync_scope("boundary_frames", "frame_prompt", Some(&first)),
            prompt_sync_scope("boundary_frames", "frame_prompt", Some(&second)),
        );

        let mut renumbered = first.clone();
        renumbered["video_execution_identity"]["segment_number"] = json!(8);
        assert_eq!(
            prompt_sync_identity("boundary_frames", "frame_prompt", 1, Some(&first)),
            prompt_sync_identity("boundary_frames", "frame_prompt", 1, Some(&renumbered)),
        );
        assert_ne!(
            prompt_sync_identity("boundary_frames", "frame_prompt", 1, Some(&first)),
            prompt_sync_identity("boundary_frames", "frame_prompt", 2, Some(&first)),
        );
        assert_eq!(
            prompt_sync_identity("storyboard", "storyboard_prompt", 1, Some(&first)),
            prompt_sync_identity("storyboard", "storyboard_prompt", 8, Some(&renumbered)),
        );
    }

    #[test]
    fn unmatched_frame_cleanup_is_limited_to_its_execution_scope() {
        let metadata = json!({
            "prompt_output_language": "zh_cn",
            "video_execution_identity": {
                "segment_plan_prompt_id": 10,
                "source_shot_id": "shot-1",
                "segment_index_in_shot": 1,
                "segment_sha256": "segment-1",
                "segment_recipe_fingerprint": "recipe-1"
            }
        });
        let row = serde_json::from_value(json!({
            "id": 1, "project_id": 1, "chapter_id": 1,
            "prompt_type": "frame_prompt", "workflow_mode": "boundary_frames",
            "shot_number": 2, "visual_prompt": "尾帧", "duration_secs": 6,
            "status": "pending", "metadata_json": metadata,
            "created_at": "2026-11-15T00:00:00", "updated_at": "2026-11-15T00:00:00"
        }))
        .unwrap();
        let mut draft_metadata = metadata.clone();
        let scopes = BTreeSet::from([prompt_sync_scope(
            "boundary_frames",
            "frame_prompt",
            Some(&draft_metadata),
        )]);
        assert!(!should_keep_unmatched_prompt(&row, &scopes));

        draft_metadata["prompt_output_language"] = json!("en");
        let scopes = BTreeSet::from([prompt_sync_scope(
            "boundary_frames",
            "frame_prompt",
            Some(&draft_metadata),
        )]);
        assert!(should_keep_unmatched_prompt(&row, &scopes));

        draft_metadata["prompt_output_language"] = json!("zh_cn");
        for (field, value) in [
            ("source_shot_id", "shot-2"),
            ("segment_recipe_fingerprint", "recipe-2"),
        ] {
            let mut other = draft_metadata.clone();
            other["video_execution_identity"][field] = json!(value);
            let scopes = BTreeSet::from([prompt_sync_scope(
                "boundary_frames",
                "frame_prompt",
                Some(&other),
            )]);
            assert!(should_keep_unmatched_prompt(&row, &scopes));
        }
    }
}
