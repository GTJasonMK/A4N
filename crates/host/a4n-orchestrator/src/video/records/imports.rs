//! 导入、画布与 trim 记录。

use super::*;
use a4n_domain::media::{GeneratedImageRecord, GeneratedVideoRecord};

impl crate::OrchestratorContext {
    pub async fn prepare_canvas_assembly_validated(
        &self,
        project_id: i64,
        video_ids: Vec<i64>,
        title: Option<&str>,
    ) -> Result<CanvasAssemblyPlan, AppError> {
        if video_ids.is_empty() {
            return Err(AppError::InvalidArgument(
                "AssembleNode 至少需要一个视频片段".to_string(),
            ));
        }
        let mut seen = HashSet::new();
        for &video_id in &video_ids {
            if !seen.insert(video_id) {
                return Err(AppError::InvalidArgument(format!(
                    "AssembleNode 视频片段重复: {video_id}"
                )));
            }
        }
        let videos_by_id = self
            .generated_videos_by_ids(&video_ids)
            .await?
            .into_iter()
            .map(|video| (video.id, video))
            .collect::<std::collections::HashMap<_, _>>();
        let mut sources = Vec::with_capacity(video_ids.len());
        for video_id in video_ids {
            let video = videos_by_id
                .get(&video_id)
                .cloned()
                .ok_or_else(|| AppError::NotFound("视频不存在".to_string()))?;
            if video.project_id != project_id {
                return Err(AppError::InvalidArgument(format!(
                    "视频 #{video_id} 不属于项目 {project_id}"
                )));
            }
            if video.chapter_id.is_some() {
                return Err(AppError::InvalidArgument(format!(
                    "AssembleNode 只支持项目级画布视频: {video_id}"
                )));
            }
            if video.status != a4n_domain::video_workflow::VIDEO_STATUS_COMPLETED {
                return Err(AppError::InvalidArgument(format!(
                    "视频 #{video_id} 尚未完成，不能成片"
                )));
            }
            if video
                .file_path
                .as_deref()
                .map(str::trim)
                .is_none_or(|path| path.is_empty())
            {
                return Err(AppError::InvalidArgument(format!(
                    "视频 #{video_id} 缺少本地文件"
                )));
            }
            sources.push(video);
        }
        let (width, height, fps, duration_secs) =
            assembly_media_properties(sources.iter().map(|video| {
                (
                    video.id,
                    video.duration_secs,
                    video.width,
                    video.height,
                    video.fps,
                )
            }))
            .map_err(AppError::InvalidArgument)?;
        Ok(CanvasAssemblyPlan {
            width,
            height,
            fps,
            duration_secs,
            sources: sources.iter().map(generated_video_summary).collect(),
            title: title
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("画布成片")
                .to_string(),
        })
    }

    pub async fn prepare_canvas_frame_validated(
        &self,
        project_id: i64,
        video_id: i64,
        frame_kind: CanvasFrameKind,
        at_secs: Option<f32>,
    ) -> Result<CanvasFramePlan, AppError> {
        let video = self.required_video_record(video_id).await?;
        if video.project_id != project_id {
            return Err(AppError::InvalidArgument(format!(
                "视频 #{video_id} 不属于项目 {project_id}"
            )));
        }
        if video.chapter_id.is_some() {
            return Err(AppError::InvalidArgument(
                "ExtractFrameNode 只支持项目级画布视频".to_string(),
            ));
        }
        if video
            .file_path
            .as_deref()
            .map(str::trim)
            .is_none_or(|path| path.is_empty())
        {
            return Err(AppError::InvalidArgument(
                "源视频还没有可抽帧的本地文件".to_string(),
            ));
        }
        if video.width <= 0 || video.height <= 0 {
            return Err(AppError::InvalidArgument(format!(
                "源视频尺寸无效：{}x{}",
                video.width, video.height
            )));
        }
        let timestamp = canvas_frame_timestamp(video.duration_secs, frame_kind, at_secs)
            .map_err(AppError::InvalidArgument)?;
        Ok(CanvasFramePlan {
            video: generated_video_summary(&video),
            frame_kind,
            timestamp,
        })
    }

    pub async fn create_canvas_frame_record_validated(
        &self,
        plan: CanvasFramePlan,
        file_path: String,
        file_size: i64,
    ) -> Result<GeneratedImageSummary, AppError> {
        let image = self
            .create_generated_image_record(
                a4n_domain::media::CreateGeneratedImageRecordDraftInput {
                    project_id: plan.video.project_id,
                    image_type: IMAGE_TYPE_CANVAS_FRAME.to_string(),
                    file_path,
                    prompt: format!("视频 #{} 画布抽帧 {}", plan.video.id, plan.frame_kind),
                    model: "ffmpeg".to_string(),
                    width: plan.video.width,
                    height: plan.video.height,
                    file_size: Some(file_size),
                    chapter_id: None,
                    panel_id: None,
                    metadata_json: Some(serde_json::json!({
                        "canvas_frame": {
                            "source_video_id": plan.video.id,
                            "frame_kind": plan.frame_kind,
                            "at_secs": plan.timestamp,
                            "source_workflow_mode": plan.video.workflow_mode,
                            "extracted_at": Utc::now().to_rfc3339(),
                        },
                        "source": "video_canvas",
                    })),
                    created_at: None,
                },
            )
            .await?;
        Ok(crate::media::generated_image_record_summary(&image))
    }

    /// 将 Runtime 已提取的真实尾帧登记为视频素材。
    /// 文件提取仍属于 Host；记录字段和归属元数据只在 Video application 生成。
    pub async fn create_video_tail_frame_record_validated(
        &self,
        video: &GeneratedVideoRecord,
        chapter_id: i64,
        file_path: String,
        file_size: i64,
    ) -> Result<GeneratedImageRecord, AppError> {
        if video.chapter_id != Some(chapter_id) {
            return Err(AppError::InvalidArgument(format!(
                "视频 #{} 不属于章节 {}，无法登记真实尾帧",
                video.id, chapter_id
            )));
        }
        if file_path.trim().is_empty() {
            return Err(AppError::InvalidArgument(
                "真实尾帧文件路径不能为空".to_string(),
            ));
        }
        if file_size <= 0 {
            return Err(AppError::InvalidArgument(
                "真实尾帧文件大小必须大于 0".to_string(),
            ));
        }
        let shot_number = video_shot_number(video).map_err(AppError::InvalidArgument)?;
        let source = video
            .metadata_json
            .as_ref()
            .and_then(|metadata| metadata.get("source"))
            .cloned();
        self.create_generated_image_record(
            a4n_domain::media::CreateGeneratedImageRecordDraftInput {
                project_id: video.project_id,
                image_type: IMAGE_TYPE_VIDEO_TAIL_FRAME.to_string(),
                file_path,
                prompt: format!("视频 #{} 第 {} 段真实尾帧采集", video.id, shot_number),
                model: "ffmpeg".to_string(),
                width: video.width.max(1),
                height: video.height.max(1),
                file_size: Some(file_size),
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
            },
        )
        .await
    }

    pub async fn create_canvas_assembly_record_validated(
        &self,
        project_id: i64,
        plan: CanvasAssemblyPlan,
    ) -> Result<GeneratedVideoSummary, AppError> {
        let source_video_ids = plan
            .sources
            .iter()
            .map(|video| video.id)
            .collect::<Vec<_>>();
        let record = self
            .create_video_record(a4n_domain::media::CreateGeneratedVideoRecordDraftInput {
                project_id,
                chapter_id: None,
                video_type: a4n_domain::video_workflow::VIDEO_TYPE_CANVAS_ASSEMBLY.to_string(),
                workflow_mode: Some(WORKFLOW_MODE_CANVAS_ASSEMBLY.to_string()),
                prompt: plan.title,
                negative_prompt: None,
                model: "ffmpeg".to_string(),
                width: plan.width,
                height: plan.height,
                duration_secs: plan.duration_secs,
                fps: plan.fps,
                source_video_id: None,
                source_image_id: None,
                provider_job_id: None,
                metadata_json: Some(serde_json::json!({
                    "canvas_assembly": {
                        "source_video_ids": source_video_ids,
                        "clip_count": plan.sources.len(),
                        "assembled_at": Utc::now().to_rfc3339(),
                    },
                    "source": "video_canvas",
                })),
            })
            .await?;
        Ok(generated_video_summary(&record))
    }

    pub async fn required_video_record(
        &self,
        video_id: i64,
    ) -> Result<a4n_domain::media::GeneratedVideoRecord, AppError> {
        self.generated_video_by_id(video_id)
            .await?
            .ok_or_else(|| AppError::NotFound("视频不存在".to_string()))
    }
}
