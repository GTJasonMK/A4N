use std::{borrow::Cow, collections::HashMap};

#[cfg(test)]
use a4n_domain::prompt_language::PromptOutputLanguage;
use a4n_error::AppError;
use a4n_prompt::rendering::PromptRenderer;
use a4n_video_contract::VideoExecutionShotV3;
#[cfg(test)]
use a4n_video_host_contract::prompt_context::{
    FinalPromptMaterials, FinalPromptMode, FramePromptMaterials, FramePromptMode,
};
use a4n_video_host_contract::{
    preparation::VideoPreparationPort,
    prompt_context::{
        PrepareVideoPromptContextInput, PreparedVideoPromptContext, VideoPromptContext,
    },
};
use serde_json::{Value, json};

use super::VIDEO_CONTEXT_BUILDER_ASSEMBLY_CALL_KEY;

#[derive(Clone, Copy)]
pub(in crate::video) struct VideoPlanningPromptContext<'a> {
    pub preparation: &'a dyn VideoPreparationPort,
    pub prompt_renderer: &'a dyn PromptRenderer,
    pub project_id: i64,
    pub chapter_summary: Option<&'a str>,
    pub style: &'a str,
}

#[cfg(test)]
#[derive(Clone, Copy)]
pub(in crate::video) struct FramePromptContext<'a> {
    pub preparation: &'a dyn VideoPreparationPort,
    pub prompt_renderer: &'a dyn PromptRenderer,
    pub project_id: i64,
    pub chapter_summary: Option<&'a str>,
    pub chapter_analysis: Option<&'a Value>,
    pub segment_plan: &'a Value,
    pub available_assets: &'a Value,
    pub style: &'a str,
    pub prompt_output_language: PromptOutputLanguage,
    pub aspect_ratio: &'a str,
    pub reference_ids: &'a Value,
}

#[cfg(test)]
#[derive(Clone, Copy)]
pub(in crate::video) struct FinalVideoPromptContext<'a> {
    pub common: FramePromptContext<'a>,
    pub frame_prompts: &'a Value,
    pub current_segment: &'a Value,
    pub previous_completed_shot: Option<&'a Value>,
    pub duration_secs: i32,
}

#[cfg(test)]
impl<'a> FramePromptContext<'a> {
    fn materials(self) -> FramePromptMaterials<'a> {
        FramePromptMaterials {
            chapter_summary: self.chapter_summary.map(Cow::Borrowed),
            chapter_analysis: self.chapter_analysis.map(Cow::Borrowed),
            segment_plan: Cow::Borrowed(self.segment_plan),
            available_assets: Cow::Borrowed(self.available_assets),
            style: Cow::Borrowed(self.style),
            prompt_output_language: Cow::Borrowed(self.prompt_output_language.as_str()),
            aspect_ratio: Cow::Borrowed(self.aspect_ratio),
            reference_ids: Cow::Borrowed(self.reference_ids),
        }
    }

    pub(in crate::video) async fn render(
        self,
        mode: FramePromptMode<'_>,
    ) -> Result<String, AppError> {
        render_prompt_context(
            self.preparation,
            self.prompt_renderer,
            self.project_id,
            VideoPromptContext::Frame {
                input: self.materials(),
                mode,
            },
        )
        .await
    }
}

#[cfg(test)]
impl FinalVideoPromptContext<'_> {
    pub(in crate::video) async fn render(self, mode: FinalPromptMode) -> Result<String, AppError> {
        render_prompt_context(
            self.common.preparation,
            self.common.prompt_renderer,
            self.common.project_id,
            VideoPromptContext::Final {
                input: FinalPromptMaterials {
                    common: self.common.materials(),
                    frame_prompts: Cow::Borrowed(self.frame_prompts),
                    current_segment: Cow::Borrowed(self.current_segment),
                    previous_completed_shot: self.previous_completed_shot.map(Cow::Borrowed),
                    duration_secs: self.duration_secs,
                },
                mode,
            },
        )
        .await
    }
}

pub(in crate::video) async fn build_segment_plan_for_shot_user(
    context: VideoPlanningPromptContext<'_>,
    current_shot: &VideoExecutionShotV3,
) -> Result<String, AppError> {
    let director = &current_shot.director_constraints;
    let Value::Object(shot) = serde_json::to_value(current_shot)? else {
        return Err(AppError::InvalidArgument("镜头投影必须为 JSON 对象".into()));
    };
    render_prompt_context(
        context.preparation,
        context.prompt_renderer,
        context.project_id,
        VideoPromptContext::Segment {
            chapter_summary: context.chapter_summary.map(Cow::Borrowed),
            style: Cow::Borrowed(context.style),
            shot,
            duration_secs: director
                .video_duration_secs()
                .map_err(AppError::InvalidArgument)?,
            aspect_ratio: director
                .frame
                .aspect_ratio()
                .map_err(AppError::InvalidArgument)?,
        },
    )
    .await
}

async fn render_prompt_context(
    preparation: &dyn VideoPreparationPort,
    prompt_renderer: &dyn PromptRenderer,
    project_id: i64,
    context: VideoPromptContext<'_>,
) -> Result<String, AppError> {
    let rendered_rules = prompt_renderer
        .render_prompt_for_call(
            VIDEO_CONTEXT_BUILDER_ASSEMBLY_CALL_KEY,
            "chapter_video_builder_rules",
            &HashMap::new(),
            Some(project_id),
        )
        .await?;
    let prepared = preparation
        .prepare_prompt_context(PrepareVideoPromptContextInput {
            project_id,
            rendered_rules,
            context,
        })
        .await?;
    render_strict_json_user_prompt(prompt_renderer, project_id, prepared).await
}

pub(in crate::video) async fn render_strict_json_user_prompt(
    prompt_renderer: &dyn PromptRenderer,
    project_id: i64,
    prepared: PreparedVideoPromptContext,
) -> Result<String, AppError> {
    let variables = HashMap::from([
        ("instruction".to_string(), json!(prepared.instruction)),
        ("payload".to_string(), json!(prepared.payload)),
    ]);
    prompt_renderer
        .render_prompt_for_call(
            VIDEO_CONTEXT_BUILDER_ASSEMBLY_CALL_KEY,
            "chapter_video_user_request",
            &variables,
            Some(project_id),
        )
        .await
}

#[cfg(test)]
pub(in crate::video) fn test_video_preparation() -> &'static dyn VideoPreparationPort {
    use a4n_video_record_worker::VideoRecordApplication;
    use std::sync::{Arc, OnceLock};

    static WORKER: OnceLock<VideoRecordApplication> = OnceLock::new();
    WORKER.get_or_init(|| {
        let database = a4n_db::DbHandle::new(Arc::new(a4n_db::DatabaseConnection::Disconnected));
        VideoRecordApplication::new(database)
    })
}

#[cfg(test)]
mod tests;
