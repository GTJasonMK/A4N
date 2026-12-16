use a4n_domain::video_timeline::VideoTimelineGap;
use a4n_domain::{VideoAspectRatio, image::validate_reference_image_id_list};
use a4n_error::AppError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// 插入规划生成输入；只生成草稿，不修改共享原生片段规划。
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct VideoInsertedSegmentGenerationOptions {
    #[schemars(range(min = 1))]
    pub timeline_id: i64,
    #[schemars(range(min = 1))]
    pub expected_timeline_revision: i64,
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub previous_item_id: Option<i64>,
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub next_item_id: Option<i64>,
    #[schemars(length(min = 1))]
    pub user_prompt: String,
    pub style: String,
    pub prompt_output_language: String,
    #[schemars(range(min = 1, max = 60))]
    pub duration_secs: i32,
    pub duration_secs_options: Vec<i32>,
    pub aspect_ratio: String,
    #[serde(default)]
    pub reference_image_ids: Vec<i64>,
    #[serde(default)]
    pub allow_without_visual_anchor: bool,
}

impl VideoInsertedSegmentGenerationOptions {
    pub fn gap(&self) -> VideoTimelineGap {
        VideoTimelineGap {
            previous_item_id: self.previous_item_id,
            next_item_id: self.next_item_id,
        }
    }

    pub fn validate(&self) -> Result<(), AppError> {
        if self.timeline_id <= 0 || self.expected_timeline_revision <= 0 {
            return Err(AppError::InvalidArgument(
                "插入片段必须提供有效的时间线 ID 和 revision".to_string(),
            ));
        }
        self.gap()
            .validate()
            .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
        if self.user_prompt.trim().is_empty() {
            return Err(AppError::InvalidArgument(
                "插入片段用户提示词不能为空".to_string(),
            ));
        }
        if self.style.trim().is_empty() {
            return Err(AppError::InvalidArgument(
                "插入片段 style 不能为空".to_string(),
            ));
        }
        if !(1..=60).contains(&self.duration_secs) {
            return Err(AppError::InvalidArgument(
                "插入片段 duration_secs 必须在 1 到 60 秒之间".to_string(),
            ));
        }
        if self.duration_secs_options.is_empty()
            || self
                .duration_secs_options
                .iter()
                .any(|duration| !(1..=60).contains(duration))
        {
            return Err(AppError::InvalidArgument(
                "插入片段 duration_secs_options 不能为空且必须全部在 1 到 60 秒之间".to_string(),
            ));
        }
        if !self.duration_secs_options.contains(&self.duration_secs) {
            return Err(AppError::InvalidArgument(
                "插入片段 duration_secs 必须包含在 duration_secs_options 中".to_string(),
            ));
        }
        if self.aspect_ratio.parse::<VideoAspectRatio>().is_err() {
            return Err(AppError::InvalidArgument(format!(
                "插入片段 aspect_ratio 无效：{}，必须是 {}",
                self.aspect_ratio,
                VideoAspectRatio::supported_values()
            )));
        }
        validate_reference_image_id_list(&self.reference_image_ids)
            .map_err(AppError::InvalidArgument)
    }
}
