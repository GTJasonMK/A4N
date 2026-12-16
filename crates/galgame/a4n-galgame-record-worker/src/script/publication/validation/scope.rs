use std::collections::{BTreeMap, BTreeSet};

use a4n_db::galgame::{
    GalgamePersistValidationScopeReadModel, GalgamePersistValidationSourceSnapshotChapterRecord,
    GalgamePersistValidationSpeakerProfileRecord, GalgamePersistValidationTextAnchorRecord,
};
use a4n_error::AppError;
use a4n_galgame_core::pipeline::persist::GalgameScriptPersistPlan;
use serde_json::Value;

pub(in crate::script::publication) struct GalgamePersistValidationScope {
    pub(super) source_snapshot_chapters:
        BTreeMap<i64, GalgamePersistValidationSourceSnapshotChapterRecord>,
    pub(super) speaker_profiles: BTreeMap<i64, GalgamePersistValidationSpeakerProfileRecord>,
    pub(super) text_anchors: BTreeMap<i64, GalgamePersistValidationTextAnchorRecord>,
}

impl GalgamePersistValidationScope {
    pub(in crate::script::publication) async fn load(
        db: &impl a4n_db::ConnectionTrait,
        plan: &GalgameScriptPersistPlan,
    ) -> Result<Self, AppError> {
        let mut source_snapshot_chapter_ids = BTreeSet::new();
        let mut speaker_profile_ids = BTreeSet::new();
        let mut text_anchor_ids = BTreeSet::new();

        for scene in &plan.scenes {
            if scene.source_snapshot_chapter_id > 0 {
                source_snapshot_chapter_ids.insert(scene.source_snapshot_chapter_id);
            }
            collect_participant_profile_ids(&scene.participants_json, &mut speaker_profile_ids);
            for line in &scene.lines {
                if let Some(speaker_profile_id) = line.speaker_profile_id
                    && speaker_profile_id > 0
                {
                    speaker_profile_ids.insert(speaker_profile_id);
                }
                if let Some(text_anchor_id) = line.text_anchor_id
                    && text_anchor_id > 0
                {
                    text_anchor_ids.insert(text_anchor_id);
                }
            }
        }

        let read_model = a4n_db::galgame::galgame_persist_validation_scope_read_model(
            db,
            &source_snapshot_chapter_ids.into_iter().collect::<Vec<_>>(),
            &speaker_profile_ids.into_iter().collect::<Vec<_>>(),
            &text_anchor_ids.into_iter().collect::<Vec<_>>(),
        )
        .await
        .map_err(AppError::from)?;
        Ok(Self::from_read_model(read_model))
    }

    fn from_read_model(read_model: GalgamePersistValidationScopeReadModel) -> Self {
        Self {
            source_snapshot_chapters: read_model
                .source_snapshot_chapters
                .into_iter()
                .map(|chapter| (chapter.id, chapter))
                .collect(),
            speaker_profiles: read_model
                .speaker_profiles
                .into_iter()
                .map(|profile| (profile.id, profile))
                .collect(),
            text_anchors: read_model
                .text_anchors
                .into_iter()
                .map(|anchor| (anchor.id, anchor))
                .collect(),
        }
    }
}

fn collect_participant_profile_ids(value: &Value, profile_ids: &mut BTreeSet<i64>) {
    let Some(items) = value.as_array() else {
        return;
    };
    for item in items {
        let Some(object) = item.as_object() else {
            continue;
        };
        if let Some(profile_id) = object
            .get("character_profile_id")
            .and_then(Value::as_i64)
            .filter(|profile_id| *profile_id > 0)
        {
            profile_ids.insert(profile_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persist_validation_scope_read_model_indexes_records() {
        let scope = GalgamePersistValidationScope::from_read_model(
            GalgamePersistValidationScopeReadModel {
                source_snapshot_chapters: vec![
                    GalgamePersistValidationSourceSnapshotChapterRecord {
                        id: 20,
                        snapshot_id: 1,
                    },
                ],
                speaker_profiles: vec![GalgamePersistValidationSpeakerProfileRecord {
                    id: 7,
                    project_id: 1,
                }],
                text_anchors: vec![GalgamePersistValidationTextAnchorRecord {
                    id: 100,
                    project_id: 1,
                    source_snapshot_id: Some(20),
                    source_snapshot_chapter_id: Some(20),
                }],
            },
        );

        assert!(scope.source_snapshot_chapters.contains_key(&20));
        assert!(scope.speaker_profiles.contains_key(&7));
        assert!(scope.text_anchors.contains_key(&100));
    }
}
