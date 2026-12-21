#[cfg(any(feature = "video-storage", test))]
mod deletion;
#[cfg(any(feature = "video-storage", test))]
mod persistence;
mod rules;
mod update;

#[cfg(any(feature = "video-storage", test))]
pub(crate) use deletion::delete_chapter_video_prompt_records;
#[cfg(any(feature = "video-storage", test))]
pub(crate) use persistence::replace_chapter_video_prompt_record;
#[cfg(any(feature = "video-storage", test))]
pub(crate) use rules::ensure_chapter_video_prompt_not_running;
pub use update::update_chapter_video_prompt_record;

#[cfg(test)]
pub(super) use rules::validate_chapter_video_prompt_duration;
