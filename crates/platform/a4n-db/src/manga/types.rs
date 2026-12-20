#[cfg(any(feature = "manga-storage", test))]
mod contracts;
mod errors;
mod rules;

#[cfg(any(feature = "manga-storage", test))]
pub use contracts::MangaPromptUpdatedAt;
#[cfg(any(feature = "manga-storage", test))]
pub use errors::MangaPipelineDbError;
pub use errors::MangaPromptRecordError;

pub(in crate::manga) use errors::manga_record_database;
#[cfg(any(feature = "manga-storage", test))]
pub(in crate::manga) use errors::manga_video_error;
pub(in crate::manga) use rules::require_positive_manga_id;
#[cfg(any(feature = "manga-storage", test))]
pub(in crate::manga) use rules::{
    require_manga_text, validate_manga_page_number, validate_manga_page_prompt_layout,
};
