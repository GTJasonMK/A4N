use a4n_domain::video_prompt::ChapterVideoPromptRecord;
use a4n_error::AppError;
use a4n_video_host_contract::frame_generation::FramePromptKind;

use crate::video::prompts::generation::frame_prompts::validate_prompt_options;
use crate::video::{
    ChapterVideoPromptStageInput, OrchestratorContext, VideoPromptChunk, VideoPromptProgress,
};

use super::frame_model::FrameModelHost;

pub(in crate::video::prompts::generation::frame_prompts) async fn generate_chapter_frame_prompt_chain(
    service: &OrchestratorContext,
    kind: FramePromptKind,
    input: ChapterVideoPromptStageInput<'_, '_>,
    chunks: Option<VideoPromptChunk<'_>>,
    progress: Option<VideoPromptProgress<'_>>,
) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
    let ChapterVideoPromptStageInput {
        user_id,
        project_id,
        chapter_id,
        source,
        prompt_renderer,
        variables,
        options,
        cancel_token,
        ..
    } = input;
    let options = validate_prompt_options(options)?;
    FrameModelHost {
        service,
        project_id,
        chapter_id,
        source,
        prompt_renderer,
        variables,
        options: &options,
        kind,
        cancel_token,
        progress,
        chunks,
    }
    .run(user_id)
    .await
}
