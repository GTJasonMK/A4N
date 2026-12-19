use super::{FRAME_SEGMENT_PLAN_CONTRACT_VERSION, NewChapterVideoPrompt};

pub(crate) struct ReusableSegmentPlan {
    pub(super) plan_complete: bool,
    pub(super) draft: NewChapterVideoPrompt,
}

pub(super) const SHARED_SEGMENT_PLAN_TITLE: &str = "视频片段规划";
pub(super) const SHARED_SEGMENT_PLAN_CONTEXT: &str = "视频分段规划";
pub(super) const SHARED_SEGMENT_PLAN_CONTRACT_VERSION: &str = FRAME_SEGMENT_PLAN_CONTRACT_VERSION;
