mod deletion;
mod mutations;
mod queries;
mod validation;

#[cfg(test)]
mod tests;

pub use deletion::ImageReferenceCleanupIds;
pub(crate) use deletion::clear_generated_image_references_record;
pub use deletion::delete_generated_image_record_with_cleanup;
pub use deletion::delete_generated_image_record_with_cleanup_effects;
#[cfg(any(feature = "manga-storage", test))]
pub(crate) use deletion::delete_generated_image_record_with_cleanup_in;
pub(crate) use deletion::{
    delete_manga_chapter_image_records_in, delete_manga_page_image_records_in,
    manga_page_image_ids_for_deletion,
};
pub use mutations::update_generated_image_record;
pub(in crate::video::generated_images) use queries::generated_image_records_by_ids;
pub use queries::{
    generated_image_by_id, generated_image_ids_by_ids, generated_images_by_ids,
    generated_images_for_chapter, generated_images_for_project, generated_images_for_projects,
    generated_images_for_projects_chapter_by_id_desc,
};
