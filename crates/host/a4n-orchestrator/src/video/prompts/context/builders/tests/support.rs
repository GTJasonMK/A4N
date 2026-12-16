use std::borrow::Cow;
use std::future::Future;
use std::path::Path;

use a4n_prompt_engine::TeraPromptEngine;
use serde_json::{Value, json};

use a4n_domain::prompt_language::PromptOutputLanguage;
use a4n_prompt::rendering::PromptRenderer;
use a4n_video_contract::prompt_text::VIDEO_PROMPT_DIALOGUE_BEAT_FIELDS;
use a4n_video_host_contract::prompt_context::{
    FinalPromptMode, FramePromptMode, PreparedVideoPromptContext,
};

use super::{
    FinalVideoPromptContext, FramePromptContext, VideoPlanningPromptContext,
    build_segment_plan_for_shot_user, render_strict_json_user_prompt, test_video_preparation,
};

const PROJECT_ID: i64 = 1;

trait FutureResultExt<T, E>: Future<Output = Result<T, E>> + Sized {
    fn expect(self, message: &str) -> T
    where
        E: std::fmt::Debug,
    {
        futures::executor::block_on(self).expect(message)
    }

    fn expect_err(self, message: &str) -> E
    where
        T: std::fmt::Debug,
    {
        futures::executor::block_on(self).expect_err(message)
    }
}

impl<F, T, E> FutureResultExt<T, E> for F where F: Future<Output = Result<T, E>> + Sized {}

fn planning_context<'a>(
    prompt_renderer: &'a dyn PromptRenderer,
    style: &'a str,
) -> VideoPlanningPromptContext<'a> {
    VideoPlanningPromptContext {
        preparation: test_video_preparation(),
        prompt_renderer,
        project_id: PROJECT_ID,
        chapter_summary: None,
        style,
    }
}

macro_rules! final_video_context {
    (
        $prompt_renderer:expr,
        $segment_plan:expr,
        $frame_prompts:expr,
        $current_segment:expr,
        $previous_completed_shot:expr,
        $available_assets:expr,
        $style:expr,
        $prompt_output_language:expr,
        $duration_secs:expr,
        $aspect_ratio:expr,
        $reference_ids:expr $(,)?
    ) => {
        FinalVideoPromptContext {
            common: FramePromptContext {
                preparation: test_video_preparation(),
                prompt_renderer: $prompt_renderer,
                project_id: PROJECT_ID,
                chapter_summary: None,
                chapter_analysis: None,
                segment_plan: $segment_plan,
                available_assets: $available_assets,
                style: $style,
                prompt_output_language: $prompt_output_language,
                aspect_ratio: $aspect_ratio,
                reference_ids: $reference_ids,
            },
            frame_prompts: $frame_prompts,
            current_segment: $current_segment,
            previous_completed_shot: $previous_completed_shot,
            duration_secs: $duration_secs,
        }
    };
}

macro_rules! frame_prompt_context {
    (
        $prompt_renderer:expr,
        $segment_plan:expr,
        $available_assets:expr,
        $style:expr,
        $prompt_output_language:expr,
        $aspect_ratio:expr,
        $reference_ids:expr $(,)?
    ) => {
        FramePromptContext {
            preparation: test_video_preparation(),
            prompt_renderer: $prompt_renderer,
            project_id: PROJECT_ID,
            chapter_summary: None,
            chapter_analysis: None,
            segment_plan: $segment_plan,
            available_assets: $available_assets,
            style: $style,
            prompt_output_language: $prompt_output_language,
            aspect_ratio: $aspect_ratio,
            reference_ids: $reference_ids,
        }
    };
}

fn prompt_renderer() -> TeraPromptEngine {
    let prompts_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../prompts");
    TeraPromptEngine::from_directory(&prompts_dir).expect("prompts should load")
}

fn video_user_payload(user: &str) -> Value {
    let payload = user
        .split_once("\n\n输入：\n")
        .map(|(_, payload)| payload)
        .expect("video user prompt should include payload delimiter");
    serde_json::from_str(payload.trim()).expect("video user payload should be JSON")
}

fn video_user_cache_prefix(user: &str) -> &str {
    user.split_once("\n\n输入：\n")
        .map(|(prefix, _)| prefix)
        .expect("video user prompt should include payload delimiter")
}

fn contains_json_key(value: &Value, target: &str) -> bool {
    match value {
        Value::Array(items) => items.iter().any(|item| contains_json_key(item, target)),
        Value::Object(object) => {
            object.contains_key(target)
                || object
                    .values()
                    .any(|value| contains_json_key(value, target))
        }
        _ => false,
    }
}
