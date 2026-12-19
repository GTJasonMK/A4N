mod artifacts;
mod records;
mod sources;
mod sync;
mod types;
pub(crate) mod workflows;

pub async fn connect_manga_record_worker_database(
    database_url: String,
) -> Result<crate::DbHandle, sea_orm::DbErr> {
    crate::DbHandle::connect(database_url).await
}

pub use a4n_db_models::models::chapter::chapter_manga_prompt::MANGA_PAGE_PROMPT_TYPE;
pub use artifacts::{
    MangaPipelineArtifactDeletionPlan, MangaPipelineArtifactProjectionReset,
    MangaPipelineArtifactProjectionUpdate, create_manga_pipeline_artifact,
    delete_manga_pipeline_artifact, manga_pipeline_artifact, manga_pipeline_artifact_deletion_plan,
    manga_pipeline_artifact_metadata_by_chapter, manga_pipeline_artifacts_by_chapter,
    manga_pipeline_artifacts_by_chapters, save_manga_pipeline_artifact_with_projection,
    upsert_manga_pipeline_artifact,
};
#[cfg(any(feature = "manga-workflow", test))]
pub use records::{
    MangaPageImagePublication, publish_manga_page_image, publish_manga_page_image_in_transaction,
};
pub use records::{
    delete_manga_page_by_number, delete_manga_prompts_by_chapter, manga_page_prompt_by_id,
    manga_page_prompt_for_image_generation, manga_page_prompt_statuses_by_chapter,
    manga_page_prompt_statuses_by_chapters, manga_page_prompts_by_chapter,
    manga_page_prompts_for_update, manga_reference_bound_asset,
    update_manga_page_prompt_image_prompt, update_manga_page_prompt_image_prompt_expected,
    update_manga_page_prompt_layout, update_manga_page_prompt_layout_expected,
};
pub use sources::{
    current_manga_page_source, current_manga_preprocessing_input_fingerprint,
    manga_reference_candidate_images, required_page_stage_payload,
    validate_page_artifact_chain_to_storyboard,
};
pub use sync::{sync_manga_page_prompts_by_chapter, upsert_manga_page_prompt};
pub use types::{MangaPipelineDbError, MangaPromptRecordError, MangaPromptUpdatedAt};
pub(in crate::manga) use types::{
    manga_record_database, manga_video_error, require_manga_text, require_positive_manga_id,
    validate_manga_page_number, validate_manga_page_prompt_layout,
};
#[cfg(feature = "manga-workflow")]
pub use workflows::begin_manga_pipeline_workflow;
pub use workflows::{
    lock_generated_manga_artifact_write, lock_manual_manga_artifact_write, resumable_manga_workflow,
};

#[cfg(test)]
mod tests;
