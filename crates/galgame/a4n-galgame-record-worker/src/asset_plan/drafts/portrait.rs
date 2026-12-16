use std::collections::BTreeSet;

use serde_json::{Value, json};

use a4n_api_contract::galgame::GalgameLine;

pub(in crate::asset_plan) struct GalgamePortraitAssetDraft {
    pub(in crate::asset_plan) canonical_key: String,
    pub(in crate::asset_plan) profile_id: i64,
    pub(in crate::asset_plan) variant_key: String,
    pub(in crate::asset_plan) expression: String,
    pub(in crate::asset_plan) pose: String,
    pub(in crate::asset_plan) position_samples: BTreeSet<String>,
    pub(in crate::asset_plan) source_line_ids: BTreeSet<i64>,
    pub(in crate::asset_plan) text_anchor_ids: BTreeSet<i64>,
    pub(in crate::asset_plan) source_labels: BTreeSet<String>,
}

impl GalgamePortraitAssetDraft {
    pub(in crate::asset_plan) fn add_line_sample(
        &mut self,
        line: &GalgameLine,
        scene_anchor_ids: &BTreeSet<i64>,
    ) {
        self.source_line_ids.insert(line.id);
        if let Some(position) = line.position {
            self.position_samples.insert(position.to_string());
        }
        if let Some(text_anchor_id) = line.text_anchor_id {
            self.text_anchor_ids.insert(text_anchor_id);
        } else {
            self.text_anchor_ids
                .extend(scene_anchor_ids.iter().copied());
        }
    }

    pub(in crate::asset_plan) fn params_json(&self) -> Value {
        json!({
            "canonical_key": self.canonical_key,
            "asset_kind": "portrait_expression",
            "character_profile_id": self.profile_id,
            "expression": self.expression,
            "pose": self.pose,
            "position_samples": self.position_samples.iter().cloned().collect::<Vec<_>>(),
            "source_line_ids": self.source_line_ids.iter().copied().collect::<Vec<_>>(),
        })
    }
}

pub(in crate::asset_plan) struct GalgamePortraitVariant {
    pub(in crate::asset_plan) key: String,
    pub(in crate::asset_plan) expression: String,
    pub(in crate::asset_plan) pose: String,
}

pub(in crate::asset_plan) fn portrait_variant(
    line: &GalgameLine,
) -> Option<GalgamePortraitVariant> {
    let expression = line
        .expression
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())?;
    let pose = line
        .pose
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())?;
    Some(GalgamePortraitVariant {
        key: format!("expression:{expression}:pose:{pose}"),
        expression: expression.to_string(),
        pose: pose.to_string(),
    })
}
