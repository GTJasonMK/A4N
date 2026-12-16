use a4n_canvas_host_contract::{
    CanvasVideoGenerationHostPort, CanvasVideoProviderInput, PreparedCanvasVideoFile,
};
use a4n_media_contract::{MediaRoot, VideoProbeProperties};
use a4n_video_host_contract::{
    CanvasVideoImageInput, CanvasVideoPreviewHostPort, CanvasVideoResolvedImages,
};
use async_trait::async_trait;

use crate::actions::video_generation::media::canvas_video_file_paths;

use super::*;

#[async_trait]
impl CanvasVideoPreviewHostPort for RuntimeVideoProviderHostPort<'_> {
    async fn resolve_video_config_for_preview(
        &self,
        config_id: Option<i64>,
    ) -> Result<VideoProviderConfig, AppError> {
        self.resolve_config(config_id).await
    }

    async fn resolve_canvas_video_images_for_preview(
        &self,
        input: CanvasVideoImageInput,
    ) -> Result<CanvasVideoResolvedImages, AppError> {
        let transport = self.resolve_image_transport_setting(&input.backend)?;
        let resolved = self
            .resolve_video_image_inputs(ChapterVideoImageInput {
                user_id: input.user_id,
                project_id: input.project_id,
                chapter_id: None,
                mode: input.mode,
                transport,
                reference_image_ids: input.reference_image_ids,
                first_frame_image_id: input.first_frame_image_id,
                last_frame_image_id: input.last_frame_image_id,
            })
            .await?;
        Ok(CanvasVideoResolvedImages {
            first_frame_image_url: resolved.first_frame_image_url,
            last_frame_image_url: resolved.last_frame_image_url,
            reference_image_urls: resolved.reference_image_urls,
        })
    }
}

#[async_trait]
impl CanvasVideoGenerationHostPort for RuntimeVideoProviderHostPort<'_> {
    async fn submit_canvas_video(
        &self,
        input: CanvasVideoProviderInput,
    ) -> Result<VideoGenerationResult, AppError> {
        self.submit_video(
            VideoProviderRequestInput {
                user_id: input.user_id,
                project_id: input.project_id,
                config: input.config,
                request: input.request,
                provider_idempotency_key_sha256: None,
            },
            Some(input.workflow_run_id),
            None,
        )
        .await
    }

    fn prepare_canvas_video_file(
        &self,
        project_id: i64,
        video_id: i64,
        format: &str,
    ) -> Result<PreparedCanvasVideoFile, AppError> {
        let (staging_path, final_path) =
            canvas_video_file_paths(self.state.data_dir(), project_id, video_id, format)
                .map_err(host_error)?;
        Ok(PreparedCanvasVideoFile {
            staging_path,
            final_path,
        })
    }

    fn write_canvas_video_file(&self, staging_path: &str, bytes: &[u8]) -> Result<(), AppError> {
        if bytes.is_empty() {
            return Err(host_error(
                "画布视频 provider 返回了空文件，无法保存生成结果".into(),
            ));
        }
        a4n_storage::write_new_data_file(self.state.data_dir(), staging_path, bytes, "画布暂存视频")
            .map_err(host_error)
    }

    async fn probe_canvas_video_file(
        &self,
        staging_path: &str,
    ) -> Result<VideoProbeProperties, AppError> {
        self.state
            .probe_media_video_properties(
                &self.state.data_dir().join(staging_path),
                MediaRoot::Data,
                "画布暂存视频",
            )
            .await
            .map_err(host_error)
    }

    fn runtime_config_snapshot(&self) -> Option<Value> {
        self.redacted_runtime_config_snapshot()
    }
}
