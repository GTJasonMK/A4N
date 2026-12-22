//! 尾帧 port。

use super::*;
use a4n_domain::{
    image::{IMAGE_GENERATION_SOURCE_VIDEO_TAIL_FRAME_CAPTURE, IMAGE_TYPE_VIDEO_TAIL_FRAME},
    media::CreateGeneratedImageRecordDraftInput,
    source_spans::metadata_source_content_sha256,
};
use async_trait::async_trait;

#[async_trait]
impl VideoTailFrameApplicationPort for crate::OrchestratorContext {
    async fn create_video_tail_frame(
        &self,
        input: VideoTailFrameInput,
    ) -> Result<VideoTailFrameSummary, AppError> {
        let video = self.required_video_record(input.video_id).await?;
        let chapter_id = video.chapter_id.ok_or_else(|| {
            AppError::InvalidArgument(format!(
                "视频 #{} 缺少 chapter_id，无法登记真实尾帧",
                video.id
            ))
        })?;
        let shot_number = video_shot_number(&video).map_err(AppError::InvalidArgument)?;
        if input.file_path.trim().is_empty() {
            return Err(AppError::InvalidArgument(
                "真实尾帧文件路径不能为空".to_string(),
            ));
        }
        if input.file_size <= 0 {
            return Err(AppError::InvalidArgument(
                "真实尾帧文件大小必须大于 0".to_string(),
            ));
        }
        let source = video
            .metadata_json
            .as_ref()
            .and_then(|metadata| metadata.get("source"))
            .cloned();
        let image = self
            .create_generated_image_record(CreateGeneratedImageRecordDraftInput {
                project_id: video.project_id,
                image_type: IMAGE_TYPE_VIDEO_TAIL_FRAME.to_string(),
                file_path: input.file_path,
                prompt: format!("视频 #{} 第 {} 段真实尾帧采集", video.id, shot_number),
                model: "ffmpeg".to_string(),
                width: video.width.max(1),
                height: video.height.max(1),
                file_size: Some(input.file_size),
                chapter_id: Some(chapter_id),
                panel_id: None,
                metadata_json: Some(serde_json::json!({
                    "generation_context": {
                        "source": IMAGE_GENERATION_SOURCE_VIDEO_TAIL_FRAME_CAPTURE,
                        "video_id": video.id,
                        "shot_number": shot_number,
                        "source_content_sha256": metadata_source_content_sha256(
                            video.metadata_json.as_ref()
                        ),
                    },
                    "source": source,
                })),
                created_at: None,
            })
            .await?;
        Ok(VideoTailFrameSummary {
            image_id: image.id,
            file_path: image.file_path,
            shot_number,
        })
    }

    async fn delete_video_tail_frame_assets(&self, video_id: i64) -> Result<(), AppError> {
        self.delete_video_tail_frame_records(video_id).await
    }
}
