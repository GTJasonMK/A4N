use std::borrow::Cow;

use a4n_error::AppError;
use a4n_video_host_contract::preparation::{
    MAX_VIDEO_LIBRARY_IMAGE_IDS, MAX_VIDEO_PROMPT_REFERENCE_IMAGE_IDS as MAX_REFERENCE_IMAGE_IDS,
    VideoPromptMaterialSource,
};
use serde_json::Value;

use crate::VideoRecordApplication;

#[derive(Debug)]
pub(super) struct PrepareVideoPromptMaterialsInput<'a> {
    pub project_id: i64,
    pub chapter_id: i64,
    pub source: VideoPromptMaterialSource<'a>,
    pub reference_image_ids: Cow<'a, [i64]>,
    pub video_library_image_ids: Cow<'a, [i64]>,
    pub scope: VideoPromptMaterialScope,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum VideoPromptMaterialScope {
    Chapter { include_project_context: bool },
    UpdatedReferences,
}

#[derive(Debug, Clone)]
pub(super) struct PreparedVideoPromptMaterials {
    pub chapter_number: i32,
    pub project_context: Option<Value>,
    pub available_assets: Value,
}

mod candidates;
mod library;
mod project_context;
mod projection;
mod relevance;
#[cfg(test)]
mod tests;

const MAX_AUTO_PROFILE_ASSETS: usize = 24;
const MAX_AVAILABLE_VIDEO_ASSETS: usize = 48;
const SELECTION_REASON_REFERENCE: &str = "reference";
const SELECTION_REASON_MANUAL_LIBRARY: &str = "manual_library";
const SELECTION_REASON_CHAPTER_MATERIAL: &str = "chapter_material";
const SELECTION_REASON_PROFILE_PRIMARY: &str = "profile_primary";
const SELECTION_REASON_PROFILE_FAVORITE: &str = "profile_favorite";
const SELECTION_REASON_PROFILE_LATEST: &str = "profile_latest";

impl VideoRecordApplication {
    pub(super) async fn prepare_chapter_prompt_materials(
        &self,
        user_id: i64,
        input: PrepareVideoPromptMaterialsInput<'_>,
    ) -> Result<PreparedVideoPromptMaterials, AppError> {
        let PrepareVideoPromptMaterialsInput {
            project_id,
            chapter_id,
            source,
            reference_image_ids,
            video_library_image_ids,
            scope,
        } = input;
        self.verify_editor(project_id, user_id).await?;
        let db = self.database.connection();
        let chapter_number =
            a4n_db::video::video_chapter_number_in_project(db, project_id, chapter_id).await?;
        if matches!(scope, VideoPromptMaterialScope::Chapter { .. }) {
            a4n_db::video::ensure_video_reference_images_available_record(
                db,
                project_id,
                chapter_id,
                Some(&serde_json::json!(reference_image_ids)),
            )
            .await?;
        }
        let (available_assets, project_context) = tokio::try_join!(
            self.video_library_image_context(
                project_id,
                chapter_id,
                chapter_number,
                &source,
                &reference_image_ids,
                &video_library_image_ids,
            ),
            async {
                if matches!(
                    scope,
                    VideoPromptMaterialScope::Chapter {
                        include_project_context: true
                    }
                ) {
                    self.chapter_video_project_context(project_id, source.analysis.as_deref())
                        .await
                } else {
                    Ok(None)
                }
            },
        )?;
        Ok(PreparedVideoPromptMaterials {
            chapter_number,
            project_context,
            available_assets,
        })
    }
}
