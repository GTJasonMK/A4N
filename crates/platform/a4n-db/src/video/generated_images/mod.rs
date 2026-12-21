use a4n_domain::media::CreateGeneratedImageRecordDraftInput;
use chrono::NaiveDateTime;
use serde_json::Value;

use super::{
    VideoDbError, lock_generated_media_project, normalize_optional_video_record_text,
    required_video_record_text, validate_positive_video_ids,
};

mod create;
mod publication;
mod records;
mod references;

pub use create::create_generated_image_record;
pub(crate) use publication::reclaim_image_publications_for_deleted_images;
pub(crate) use publication::reclaim_pending_image_publications_for_project;
pub use publication::{
    ImagePublicationRequest, create_image_publication_intent,
    create_image_publication_intent_record, image_publication_by_id, image_publication_by_image_id,
    image_publication_record_by_id, image_publication_record_by_image_id,
    image_publication_recovery_records, image_publication_recovery_records_for_model,
    image_publications_for_recovery, image_publications_for_recovery_for_model,
    mark_image_publication_reclaimed, mark_image_publication_reclaimed_record,
    mark_image_publication_reclaiming, mark_image_publication_reclaiming_record,
    publish_image_publication, publish_image_publication_with_generation_run_checkpoint,
    update_image_publication_metadata, update_image_publication_metadata_record,
    validate_image_publication_record_request, validate_image_publication_request,
};
pub use records::ImageReferenceCleanupIds;
pub(crate) use records::clear_generated_image_references_record;
pub use records::delete_generated_image_record_with_cleanup_effects;
#[cfg(any(feature = "manga-storage", test))]
pub(crate) use records::delete_generated_image_record_with_cleanup_in;
pub use records::{
    delete_generated_image_record_with_cleanup, generated_image_by_id, generated_image_ids_by_ids,
    generated_images_by_ids, generated_images_for_chapter, generated_images_for_project,
    generated_images_for_projects, generated_images_for_projects_chapter_by_id_desc,
    update_generated_image_record,
};
pub(crate) use records::{
    delete_manga_chapter_image_records_in, delete_manga_page_image_records_in,
    manga_page_image_ids_for_deletion,
};
#[cfg(any(feature = "video-storage", test))]
pub(crate) use references::validated_video_reference_image_records_batch;
pub(crate) use references::video_project_record;
pub use references::{
    VideoProjectIdentity, delete_video_tail_frame_assets,
    ensure_image_chapter_belongs_to_project_record, ensure_video_chapter_belongs_to_project_record,
    ensure_video_reference_images_available_record, validated_video_reference_image_records,
    video_asset_project_ids_record, video_chapter_number_in_project, video_chapter_record,
    video_reference_candidate_image_records,
};
use references::{
    normalize_optional_image_record_text, required_image_record_text,
    validate_generated_image_ai_score, validate_positive_image_i32, validate_positive_image_i64,
};

pub(in crate::video::generated_images) struct CreateGeneratedImageRecordInput {
    pub project_id: i64,
    pub image_type: String,
    pub file_path: String,
    pub prompt: String,
    pub model: String,
    pub width: i32,
    pub height: i32,
    pub file_size: Option<i64>,
    pub chapter_id: Option<i64>,
    pub panel_id: Option<String>,
    pub metadata_json: Option<Value>,
    pub created_at: NaiveDateTime,
}
