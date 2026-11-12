use serde_json::Value;

use crate::import_reverse::application::reverse_json::reject_unknown_keys;

pub(in crate::import_reverse::application::apply) fn validate_reverse_blueprint_top_level_keys(
    data: &Value,
) -> Result<(), String> {
    reject_unknown_keys(
        data,
        &[
            "title",
            "genre",
            "style",
            "tone",
            "target_audience",
            "one_sentence_summary",
            "full_synopsis",
            "world_setting",
            "characters",
            "relationships",
        ],
        "reverse_blueprint",
    )
}

#[cfg(test)]
mod tests;
