use a4n_api_contract::video::UpdateGeneratedVideoInput;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const VIDEO_PLAYBACK_OPERATION: &str = "media.video.playback";
pub const VIDEO_REFERENCE_IMAGES_OPERATION: &str = "media.video.reference_images";
pub const VIDEO_UPDATE_OPERATION: &str = "media.video.update";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoIdInput {
    pub video_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoUpdateInput {
    pub video_id: i64,
    pub input: UpdateGeneratedVideoInput,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoReferenceImagesInput {
    pub project_id: i64,
    pub chapter_id: Option<i64>,
    pub reference_image_ids_json: Option<Value>,
}
