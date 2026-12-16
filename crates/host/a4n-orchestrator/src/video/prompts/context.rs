use a4n_domain::source_spans::{ChapterSourceContext, source_metadata_with_flags};
use serde_json::Value;

use super::super::ChapterVideoSourceContext;

pub(in crate::video) const VIDEO_CONTEXT_BUILDER_ASSEMBLY_CALL_KEY: &str =
    "video::prompt_context::builders";

mod builders;
pub(in crate::video) use builders::render_strict_json_user_prompt;
mod ledger;
mod validation;

#[cfg(test)]
pub(in crate::video) use self::builders::{
    FinalVideoPromptContext, FramePromptContext, test_video_preparation,
};
pub(in crate::video) use self::builders::{
    VideoPlanningPromptContext, build_segment_plan_for_shot_user,
};
pub(in crate::video) use self::ledger::{
    VIDEO_PREVIOUS_OUTPUT_SHOOTING_SCRIPT, VideoContextManifestInput, VideoContextPreviousOutput,
    build_final_video_context_manifest, build_video_context_manifest,
};
pub(in crate::video) use self::validation::validate_prompt_options;
pub(in crate::video) use self::validation::validate_prompt_options_with_reference_limit;

pub(in crate::video) fn video_source_metadata(source: &ChapterVideoSourceContext<'_>) -> Value {
    source_metadata_with_flags(
        ChapterSourceContext {
            content: source.content,
        },
        [
            (
                "summary_present",
                source.summary.map(str::trim).is_some_and(|s| !s.is_empty()),
            ),
            ("analysis_present", source.analysis.is_some()),
        ],
    )
}
