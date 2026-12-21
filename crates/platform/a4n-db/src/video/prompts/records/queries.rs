mod basic;
mod collections;
#[cfg(any(feature = "video-storage", test))]
mod related;
#[cfg(any(feature = "video-storage", test))]
mod sync;
mod workflow;

#[cfg(any(feature = "video-storage", test))]
pub(crate) use basic::chapter_video_prompt_record;
pub use basic::{
    chapter_video_prompt_by_id, chapter_video_prompt_scope_by_id,
    chapter_video_prompt_video_binding_records_for_chapter, chapter_video_prompts_for_chapter,
    completed_shared_segment_plan_id_for_source_hash,
};
pub use collections::{chapter_video_prompt_ids_for_types, chapter_video_prompt_records_for_types};
#[cfg(any(feature = "video-storage", test))]
pub(crate) use related::{
    chapter_video_prompt_dependency_records, chapter_video_prompt_previous_frame_candidates,
    chapter_video_prompt_sibling_dependency_records, chapter_video_prompt_sibling_records,
};
#[cfg(any(feature = "video-storage", test))]
pub(crate) use sync::chapter_video_prompt_sync_candidates;
pub use workflow::{
    chapter_video_prompt_segment_plan_records, chapter_video_prompt_workflow_records,
    chapter_video_prompt_workflow_shot_records,
};
