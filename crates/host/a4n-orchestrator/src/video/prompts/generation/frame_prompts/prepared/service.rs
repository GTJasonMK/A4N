use std::collections::HashMap;

use a4n_domain::source_spans::source_spans_for_content;
use a4n_video_host_contract::model_call::video_prompt_variables;
use a4n_video_host_contract::preparation::{
    PrepareVideoPromptMaterialsInput, PreparedVideoPromptMaterials, VideoPromptMaterialScope,
};
use serde_json::{Value, json};

use super::super::{
    AppError, ChapterVideoPromptOptions, ChapterVideoSourceContext, OrchestratorContext,
    video_source_metadata,
};
use super::PreparedVideoPromptInputs;

impl OrchestratorContext {
    pub(in crate::video) async fn prepare_video_prompt_inputs(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
        source: &ChapterVideoSourceContext<'_>,
        variables: &HashMap<String, Value>,
        options: ChapterVideoPromptOptions,
        include_project_context: bool,
    ) -> Result<PreparedVideoPromptInputs, AppError> {
        let source_metadata = video_source_metadata(source);
        let PreparedVideoPromptMaterials {
            chapter_number,
            project_context,
            available_assets,
        } = self
            .video_preparation
            .prepare_prompt_materials(
                user_id,
                PrepareVideoPromptMaterialsInput {
                    project_id,
                    chapter_id,
                    source: (*source).into(),
                    reference_image_ids: options.reference_image_ids.as_slice().into(),
                    video_library_image_ids: options.video_library_image_ids.as_slice().into(),
                    scope: VideoPromptMaterialScope::Chapter {
                        include_project_context,
                    },
                },
            )
            .await?;
        let source_spans = source_spans_for_content(chapter_id, chapter_number, source.content);
        let reference_ids = json!(options.reference_image_ids);
        let vars = video_prompt_variables(
            variables,
            &options.style,
            options.prompt_output_language,
            options.duration_secs,
            &options.aspect_ratio,
            &reference_ids,
            &available_assets,
        );
        let ChapterVideoPromptOptions {
            style,
            prompt_output_language,
            target_narrative_unit_index,
            duration_secs,
            aspect_ratio,
            regenerate_existing,
            workflow_run_id,
            ..
        } = options;
        Ok(PreparedVideoPromptInputs {
            source_metadata,
            source_spans,
            regenerate_existing,
            target_narrative_unit_index,
            style,
            prompt_output_language,
            duration_secs,
            aspect_ratio,
            project_context,
            vars,
            workflow_run_id,
        })
    }
}
