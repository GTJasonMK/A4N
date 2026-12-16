use crate::video::{ChapterVideoPromptStageInput, OrchestratorContext};

pub(in crate::video::prompts::generation::frame_prompts) struct SharedSegmentPlanInput<'a, 'source>
{
    pub service: &'a OrchestratorContext,
    pub stage: ChapterVideoPromptStageInput<'a, 'source>,
}
