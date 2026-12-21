//! 视频提示词完整性检查及 Video Worker 的写入规则。

pub async fn lock_chapter_video_prompt_scope<C>(
    db: &C,
    chapter_id: i64,
) -> Result<String, crate::video::VideoDbError>
where
    C: sea_orm::ConnectionTrait,
{
    use crate::video::VideoDbError;
    use a4n_db_models::models::chapter::chapter;
    use sea_orm::{DbBackend, EntityTrait, QuerySelect};

    let query = chapter::Entity::find_by_id(chapter_id)
        .select_only()
        .column(chapter::Column::Content);
    let query = if db.get_database_backend() == DbBackend::Sqlite {
        query
    } else {
        query.lock_exclusive()
    };
    query
        .into_tuple::<String>()
        .one(db)
        .await
        .map_err(VideoDbError::Database)?
        .ok_or_else(|| VideoDbError::NotFound(format!("章节不存在: {chapter_id}")))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum PromptStage {
    SegmentPlan,
    FramePrompt,
    Video,
}

mod dependencies;
pub(crate) use dependencies::generated_frame_images_for_prompts;
pub use dependencies::{
    delete_chapter_video_prompts_with_policy, ensure_chapter_video_prompt_stage_mutable,
    ensure_chapter_video_prompt_stage_mutable_ignoring, ensure_chapter_video_prompt_stages_mutable,
    ensure_chapter_video_prompt_stages_mutable_ignoring,
    ensure_chapter_video_prompt_stages_mutable_skipping_generated_images,
    prepare_frame_prompt_image, prompt_downstream_dependencies,
};

mod sync;
pub(crate) use sync::sync_chapter_video_prompts_in_transaction;
#[cfg(test)]
pub use sync::sync_chapter_video_prompts_with_generation_runs;

mod update;
pub use update::{
    sync_chapter_video_prompt_metadata_after_update,
    update_chapter_video_prompt_with_generation_run_checkpoint_expected,
    update_chapter_video_prompt_with_policy_expected,
    update_chapter_video_segment_plan_in_transaction, update_chapter_video_segment_recipe,
};

#[cfg(test)]
mod tests;
