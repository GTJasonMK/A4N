pub(in crate::video) const VIDEO_PROMPT_ASSEMBLY_CALL_KEY: &str =
    "video::prompts::generation::llm_chat::build_video_prompt_request";

mod frame_prompts;
mod llm_chat;
pub(in crate::video) mod task;

pub(in crate::video) use self::frame_prompts::{
    generate_inserted_segment_draft, video_segment_execution_identity,
};
use self::llm_chat::{
    RenderedVideoPromptTrace, VideoPromptLlmCallTraceContext, VideoPromptRenderInput,
    VideoPromptStepProgress, build_video_prompt_request_with_call_trace,
    render_and_chat_trace_with_context, report_video_prompt_checkpoint,
    report_video_prompt_item_committed, report_video_prompt_progress,
};
use a4n_progress::{FieldMilestone, ProgressSpan, StructuredJsonProgressSpec};
