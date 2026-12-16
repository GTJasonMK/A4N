//! 按 workflow_mode 分发 video application 的 generate/preview 入口。

use a4n_domain::video_prompt as chapter_video_prompt;
use a4n_domain::video_prompt::ChapterVideoPromptRecord;
use a4n_video_host_contract::frame_generation::FramePromptKind;

use super::{
    AppError, ChapterVideoPromptStageInput, OrchestratorContext, VideoPromptChunk,
    VideoPromptProgress, generate_chapter_frame_prompt_chain,
};

fn unsupported_workflow_mode(kind: &str, mode: &str) -> AppError {
    AppError::InvalidArgument(format!("不支持的{kind} workflow_mode: {mode}"))
}

impl OrchestratorContext {
    /// 按 stage.workflow_mode 分发章节帧提示词生成。
    pub(in crate::video) async fn generate_chapter_frame_prompts_for_mode(
        &self,
        input: ChapterVideoPromptStageInput<'_, '_>,
        chunks: Option<VideoPromptChunk<'_>>,
        progress: Option<VideoPromptProgress<'_>>,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        let kind = match input.workflow_mode {
            chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES => FramePromptKind::Boundary,
            chapter_video_prompt::WORKFLOW_MODE_FIRST_FRAME_CHAIN => FramePromptKind::FirstFrame,
            chapter_video_prompt::WORKFLOW_MODE_STORYBOARD => FramePromptKind::Storyboard,
            chapter_video_prompt::WORKFLOW_MODE_CHAT_VIDEO => {
                return Err(AppError::InvalidArgument(
                    "Chat 方案不生成帧提示词，请直接生成当前片段的最终提示词".to_string(),
                ));
            }
            other => return Err(unsupported_workflow_mode("帧提示词生成", other)),
        };
        generate_chapter_frame_prompt_chain(self, kind, input, chunks, progress).await
    }
}
