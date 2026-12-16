use crate::video::VideoDbError;
use a4n_db_models::models::ai::generated_image;
use a4n_domain::image::{IMAGE_TYPE_VIDEO_TAIL_FRAME, tail_frame_metadata_belongs_to_video};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};
use serde_json::Value;

pub async fn delete_video_tail_frame_assets(
    db: &impl crate::DbExecutor,
    video_id: i64,
) -> Result<(), VideoDbError> {
    let tx = db.begin().await?;
    let images = generated_image::Entity::find()
        .select_only()
        .column(generated_image::Column::Id)
        .column(generated_image::Column::ImageType)
        .column(generated_image::Column::MetadataJson)
        .filter(generated_image::Column::ImageType.eq(IMAGE_TYPE_VIDEO_TAIL_FRAME))
        .into_tuple::<(i64, String, Option<Value>)>()
        .all(&tx)
        .await
        .map_err(VideoDbError::Database)?;
    for (id, image_type, metadata) in images {
        if tail_frame_metadata_belongs_to_video(&image_type, metadata.as_ref(), video_id) {
            crate::video::delete_generated_image_record_with_cleanup(&tx, id).await?;
        }
    }
    tx.commit().await?;
    Ok(())
}
