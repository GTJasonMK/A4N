use a4n_canvas_contract::{
    CanvasImageImportApplicationPort, CanvasImageImportApplicationResult,
    CanvasImageImportHostInput, CanvasImageImportHostPort, CanvasMediaImportAuthorizationPort,
    CanvasNodeWorkerPort, CanvasVideoImportApplicationPort, CanvasVideoImportApplicationResult,
    CanvasVideoImportHostInput, CanvasVideoImportHostPort,
    media_node::{
        CanvasImportedMediaRecord, CanvasMediaRegistrationError, RegisterCanvasImportedMediaInput,
    },
};
use a4n_domain::project::ProjectSourceMode;
use a4n_error::AppError;
use async_trait::async_trait;

use crate::OrchestratorContext;

#[async_trait]
impl CanvasImageImportApplicationPort for OrchestratorContext {
    async fn import_image(
        &self,
        host_port: &dyn CanvasImageImportHostPort,
        worker: &dyn CanvasNodeWorkerPort,
        user_id: i64,
        input: CanvasImageImportHostInput,
    ) -> Result<CanvasImageImportApplicationResult, AppError> {
        self.authorize_canvas_import(input.project_id, user_id)
            .await?;
        let project_id = input.project_id;
        let image = host_port.import_canvas_image(input).await?;
        let asset = match worker
            .register_imported_media(
                user_id,
                RegisterCanvasImportedMediaInput {
                    project_id,
                    record: CanvasImportedMediaRecord::Image(image.id),
                },
            )
            .await
        {
            Ok(asset) => asset,
            Err(CanvasMediaRegistrationError::OutcomeUnknown(primary)) => return Err(primary),
            Err(CanvasMediaRegistrationError::Rejected(primary)) => {
                if let Err(cleanup) = self
                    .delete_generated_image_for_user_validated(user_id, image.id)
                    .await
                {
                    return Err(crate::errors::app_error_with_secondary(
                        primary,
                        format!("画布导入图片媒体资产登记失败后的补偿删除也失败：{cleanup}"),
                    ));
                }
                return Err(primary);
            }
        };
        Ok(CanvasImageImportApplicationResult { image, asset })
    }
}

#[async_trait]
impl CanvasVideoImportApplicationPort for OrchestratorContext {
    async fn import_video(
        &self,
        host_port: &dyn CanvasVideoImportHostPort,
        worker: &dyn CanvasNodeWorkerPort,
        user_id: i64,
        input: CanvasVideoImportHostInput,
    ) -> Result<CanvasVideoImportApplicationResult, AppError> {
        self.authorize_canvas_import(input.project_id, user_id)
            .await?;
        let project_id = input.project_id;
        let video_id = host_port.import_canvas_video(input).await?;
        let asset = match worker
            .register_imported_media(
                user_id,
                RegisterCanvasImportedMediaInput {
                    project_id,
                    record: CanvasImportedMediaRecord::Video(video_id),
                },
            )
            .await
        {
            Ok(asset) => asset,
            Err(CanvasMediaRegistrationError::OutcomeUnknown(primary)) => return Err(primary),
            Err(CanvasMediaRegistrationError::Rejected(primary)) => {
                if let Err(cleanup) = host_port.delete_canvas_video(video_id).await {
                    return Err(crate::errors::app_error_with_secondary(
                        primary,
                        format!("画布导入视频媒体资产登记失败后的补偿删除也失败：{cleanup}"),
                    ));
                }
                return Err(primary);
            }
        };
        let video = self.required_video_record(video_id).await?;
        Ok(CanvasVideoImportApplicationResult {
            video: crate::video::generated_video_summary(&video),
            asset,
        })
    }
}

impl OrchestratorContext {
    pub(super) async fn authorize_canvas_import(
        &self,
        project_id: i64,
        user_id: i64,
    ) -> Result<(), AppError> {
        if project_id <= 0 {
            return Err(AppError::InvalidArgument(
                "项目 ID 必须是正整数".to_string(),
            ));
        }
        self.verify_project_permission(
            project_id,
            user_id,
            a4n_domain::collaboration::ProjectAccessRole::Editor,
        )
        .await?;
        let project = self
            .project_by_id(project_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("项目不存在: {project_id}")))?;
        if project
            .source_mode()
            .map_err(|error| AppError::InvalidArgument(format!("项目 {}: {error}", project.id)))?
            != ProjectSourceMode::Freeform
        {
            return Err(AppError::InvalidArgument(
                "画布媒体导入只支持独立画布项目".to_string(),
            ));
        }
        Ok(())
    }
}

#[async_trait]
impl CanvasMediaImportAuthorizationPort for OrchestratorContext {
    async fn authorize_import(&self, user_id: i64, project_id: i64) -> Result<(), AppError> {
        self.authorize_canvas_import(project_id, user_id).await
    }
}
