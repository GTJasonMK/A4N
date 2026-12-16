use a4n_api_contract::{
    image_generation::MangaReferenceImageOptions,
    manga::{
        MANGA_REFERENCE_IMAGE_TYPE, MangaRecordApplicationPort, MangaReferenceImageInput,
        PublishMangaReferenceImageInput,
    },
};

impl OrchestratorContext {
    pub(in crate::media::image::generation) async fn generate_manga_reference_image_validated(
        &self,
        host: &dyn ImageGenerationHostPort,
        records: &dyn MangaRecordApplicationPort,
        user_id: i64,
        project_id: i64,
        options: MangaReferenceImageOptions,
        progress: &ImageGenerationProgress<'_>,
    ) -> Result<GeneratedImageSummary, AppError> {
        let request = MangaReferenceImageInput { project_id, options };
        let plan = records.prepare_reference_image(user_id, request.clone()).await?;
        progress.progress(0, 3, "正在准备参考图生成请求");
        check_progress_cancelled(progress)?;
        let mut prepared = self
            .prepare_direct_image(
                host,
                DirectImagePlan {
                    project_id,
                    prompt: plan.prompt,
                    image_type: MANGA_REFERENCE_IMAGE_TYPE.into(),
                    config_id: None,
                    width: request.options.width,
                    height: request.options.height,
                    chapter_id: Some(plan.chapter_id),
                    source_snapshot_id: None,
                    panel_id: None,
                    workflow: ImageGenerationWorkflowBinding::Owned,
                    metadata_json: Some(plan.metadata),
                    command: "image_manga_reference".into(),
                    file_extra: None,
                    file_context: "漫画参考图文件".into(),
                },
                ImageChapterBindingAccess::Writable,
            )
            .await?;
        prepared.preview.request.reference_images =
            collect_bound_reference_images(host, &[], &plan.character_references)?;
        if !prepared.preview.request.reference_images.is_empty() {
            ensure_batch_reference_image_backend(&prepared.preview.config.backend)
                .map_err(AppError::InvalidArgument)?;
        }
        progress.progress(1, 3, "正在生成参考图");
        let image = self
            .execute_prepared_direct_image(host, user_id, prepared, progress)
            .await?
            .summary;
        check_progress_cancelled(progress)?;
        let binding = records
            .publish_reference_image(
                user_id,
                PublishMangaReferenceImageInput {
                    request,
                    image_id: image.id,
                },
            )
            .await;
        if let Err(error) = binding {
            if matches!(error, AppError::Cancelled) {
                return Err(error);
            }
            return Err(AppError::InvalidState {
                current: format!(
                    "参考图 #{} 已保存至素材库，但自动绑定失败：{error}",
                    image.id
                ),
                operation: "请刷新页面后从素材库选择该图片".into(),
            });
        }
        progress.progress(3, 3, "参考图已生成并绑定到发现需求");
        Ok(image)
    }
}
