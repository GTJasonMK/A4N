pub(in crate::manga) mod mapping;
mod mutations;
mod queries;
mod references;

#[cfg(any(feature = "manga-workflow", test))]
pub use mutations::{
    MangaPageImagePublication, publish_manga_page_image, publish_manga_page_image_in_transaction,
};
pub use mutations::{
    delete_manga_page_by_number, delete_manga_prompts_by_chapter,
    update_manga_page_prompt_image_prompt, update_manga_page_prompt_image_prompt_expected,
    update_manga_page_prompt_layout, update_manga_page_prompt_layout_expected,
};
pub(in crate::manga) use queries::page_prompts_query;
pub use queries::{
    manga_page_prompt_by_id, manga_page_prompt_for_image_generation,
    manga_page_prompt_statuses_by_chapter, manga_page_prompt_statuses_by_chapters,
    manga_page_prompts_by_chapter, manga_page_prompts_for_update,
};
pub use references::manga_reference_bound_asset;
