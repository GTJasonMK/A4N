mod artifact_reads;
#[cfg(any(feature = "manga-storage", test))]
mod artifacts;
#[cfg(any(feature = "manga-storage", test))]
mod page_artifacts;
#[cfg(any(feature = "manga-storage", test))]
mod records;
#[cfg(any(feature = "manga-storage", test))]
mod sources;
#[cfg(any(feature = "manga-storage", test))]
mod sync;
mod types;

pub(crate) mod workflows;
pub use a4n_db_models::models::chapter::chapter_manga_prompt::MANGA_PAGE_PROMPT_TYPE;
pub use artifact_reads::{manga_pipeline_artifact, manga_pipeline_artifacts_by_chapters};
#[cfg(any(feature = "manga-storage", test))]
pub use artifacts::{
    MangaPipelineArtifactDeletionPlan, MangaPipelineArtifactProjectionReset,
    MangaPipelineArtifactProjectionUpdate, create_manga_pipeline_artifact,
    delete_manga_pipeline_artifact, manga_pipeline_artifact_deletion_plan,
    manga_pipeline_artifact_metadata_by_chapter, manga_pipeline_artifacts_by_chapter,
    save_manga_pipeline_artifact_with_projection, upsert_manga_pipeline_artifact,
};
#[cfg(any(feature = "manga-storage", test))]
pub use page_artifacts::{parse_manga_page_adaptation, parse_manga_page_storyboard};
#[cfg(any(feature = "manga-storage", test))]
pub use records::{
    MangaPageImagePublication, delete_manga_page_by_number, delete_manga_prompts_by_chapter,
    manga_page_prompt_by_id, manga_page_prompt_for_image_generation,
    manga_page_prompt_statuses_by_chapter, manga_page_prompt_statuses_by_chapters,
    manga_page_prompts_by_chapter, manga_page_prompts_for_update, manga_reference_bound_asset,
    publish_manga_page_image, publish_manga_page_image_in_transaction,
    update_manga_page_prompt_image_prompt, update_manga_page_prompt_image_prompt_expected,
    update_manga_page_prompt_layout, update_manga_page_prompt_layout_expected,
};
#[cfg(any(feature = "manga-storage", test))]
pub use sources::{
    current_manga_page_source, manga_reference_candidate_images, required_page_stage_payload,
    validate_page_artifact_chain_to_storyboard,
};
#[cfg(any(feature = "manga-storage", test))]
pub use sync::{sync_manga_page_prompts_by_chapter, upsert_manga_page_prompt};
pub use types::MangaPromptRecordError;
#[cfg(any(feature = "manga-storage", test))]
pub use types::{MangaPipelineDbError, MangaPromptUpdatedAt};
pub(in crate::manga) use types::{manga_record_database, require_positive_manga_id};
#[cfg(any(feature = "manga-storage", test))]
pub(in crate::manga) use types::{
    manga_video_error, require_manga_text, validate_manga_page_number,
    validate_manga_page_prompt_layout,
};
#[cfg(feature = "manga-storage")]
pub use workflows::begin_manga_pipeline_workflow;
#[cfg(any(feature = "manga-storage", test))]
pub use workflows::{
    lock_generated_manga_artifact_write, lock_manual_manga_artifact_write, resumable_manga_workflow,
};

pub async fn current_manga_preprocessing_input_fingerprint(
    db: &impl crate::DbExecutor,
    project_id: i64,
    content_sha256: &str,
    chapter_number: i32,
) -> Result<String, crate::project::ProjectFamilyDbError> {
    use a4n_domain::manga::{manga_preprocessing_input_fingerprint, manga_reference_assets_json};

    let portraits = crate::project::manga_character_portrait_refs(db, project_id).await?;
    Ok(manga_preprocessing_input_fingerprint(
        content_sha256,
        chapter_number,
        &manga_reference_assets_json(&portraits),
    ))
}

#[cfg(test)]
mod tests;
