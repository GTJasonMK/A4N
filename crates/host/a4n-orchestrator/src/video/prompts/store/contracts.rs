#[cfg(test)]
use a4n_domain::video_prompt as chapter_video_prompt;
use a4n_llm_provider_contract::provider::{ChatRequest, UsageInfo};
#[cfg(test)]
use serde_json::Value;

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(in crate::video) enum PromptWorkflowMode {
    SharedSegmentPlan,
    #[cfg(test)]
    BoundaryFrames,
    #[cfg(test)]
    FirstFrameChain,
    #[cfg(test)]
    ChatVideo,
}

#[cfg(test)]
impl PromptWorkflowMode {
    pub(in crate::video) fn as_str(self) -> &'static str {
        match self {
            Self::SharedSegmentPlan => chapter_video_prompt::WORKFLOW_MODE_SHARED_SEGMENT_PLAN,
            #[cfg(test)]
            Self::BoundaryFrames => chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
            #[cfg(test)]
            Self::FirstFrameChain => chapter_video_prompt::WORKFLOW_MODE_FIRST_FRAME_CHAIN,
            #[cfg(test)]
            Self::ChatVideo => chapter_video_prompt::WORKFLOW_MODE_CHAT_VIDEO,
        }
    }
}

#[cfg(test)]
#[derive(Debug, Clone)]
pub(in crate::video) struct NewChapterVideoPrompt {
    pub(super) project_id: i64,
    pub(super) chapter_id: i64,
    pub(super) workflow_mode: PromptWorkflowMode,
    pub(super) style: Option<String>,
    pub(super) prompt_type: String,
    pub(super) shot_number: i32,
    pub(super) title: Option<String>,
    pub(super) scene_summary: Option<String>,
    pub(super) visual_prompt: String,
    pub(super) motion_prompt: Option<String>,
    pub(super) negative_prompt: Option<String>,
    pub(super) duration_secs: i32,
    pub(super) aspect_ratio: Option<String>,
    pub(super) reference_image_ids_json: Option<Value>,
    pub(super) metadata_json: Option<Value>,
    pub(super) generation_trace: Option<VideoPromptGenerationTrace>,
}

#[derive(Debug, Clone)]
pub(in crate::video) struct VideoPromptGenerationTrace {
    pub(in crate::video) prompt_name: String,
    pub(in crate::video) request: ChatRequest,
    pub(in crate::video) response_text: String,
    pub(in crate::video) workflow_run_id: Option<i64>,
    pub(in crate::video) usage: Option<UsageInfo>,
}

#[cfg(test)]
pub(in crate::video) struct NewChapterVideoPromptInput<'a> {
    pub project_id: i64,
    pub chapter_id: i64,
    pub workflow_mode: PromptWorkflowMode,
    pub style: Option<&'a str>,
    pub prompt_type: &'a str,
    pub shot_number: i32,
    pub title: Option<&'a str>,
    pub scene_summary: Option<&'a str>,
    pub visual_prompt: &'a str,
    pub motion_prompt: Option<&'a str>,
    pub negative_prompt: Option<&'a str>,
    pub duration_secs: i32,
    pub aspect_ratio: Option<&'a str>,
    pub reference_image_ids_json: Option<Value>,
    pub metadata_json: Option<Value>,
}

#[cfg(test)]
pub(in crate::video) fn new_prompt_draft(
    input: NewChapterVideoPromptInput<'_>,
) -> NewChapterVideoPrompt {
    let NewChapterVideoPromptInput {
        project_id,
        chapter_id,
        workflow_mode,
        style,
        prompt_type,
        shot_number,
        title,
        scene_summary,
        visual_prompt,
        motion_prompt,
        negative_prompt,
        duration_secs,
        aspect_ratio,
        reference_image_ids_json,
        metadata_json,
    } = input;
    NewChapterVideoPrompt {
        project_id,
        chapter_id,
        workflow_mode,
        style: style.map(ToString::to_string),
        prompt_type: prompt_type.to_string(),
        shot_number,
        title: title.map(ToString::to_string),
        scene_summary: scene_summary.map(ToString::to_string),
        visual_prompt: visual_prompt.to_string(),
        motion_prompt: motion_prompt.map(ToString::to_string),
        negative_prompt: negative_prompt.map(ToString::to_string),
        duration_secs,
        aspect_ratio: aspect_ratio.map(ToString::to_string),
        reference_image_ids_json,
        metadata_json,
        generation_trace: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_prompt_draft_does_not_invent_guidance_mode() {
        let draft = new_prompt_draft(NewChapterVideoPromptInput {
            project_id: 1,
            chapter_id: 2,
            workflow_mode: PromptWorkflowMode::BoundaryFrames,
            style: None,
            prompt_type: "video_prompt",
            shot_number: 1,
            title: None,
            scene_summary: None,
            visual_prompt: "画面",
            motion_prompt: None,
            negative_prompt: None,
            duration_secs: 6,
            aspect_ratio: None,
            reference_image_ids_json: None,
            metadata_json: None,
        });
        assert!(draft.metadata_json.is_none());
    }
}
