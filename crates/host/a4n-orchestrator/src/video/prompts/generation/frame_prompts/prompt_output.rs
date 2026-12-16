use std::{borrow::Cow, collections::HashSet};

use a4n_video_host_contract::prompt_output::{
    FramePromptOutputKind, ValidateVideoPromptOutputInput, VideoPromptOutputValidation,
};

use super::{
    AppError, PromptOutputLanguage, RenderOrRestoreJsonWithValidationInput,
    RenderedVideoPromptTrace, VideoFramePrompt, VideoFramePromptDefaults,
    render_or_restore_json_using, serialize_video_value,
};

pub(super) async fn render_or_restore_frame_prompt(
    input: RenderOrRestoreJsonWithValidationInput<'_, '_, '_, '_>,
    kind: FramePromptOutputKind<'_>,
    defaults: VideoFramePromptDefaults<'_>,
    allowed_reference_ids: &HashSet<i64>,
    prompt_output_language: PromptOutputLanguage,
) -> Result<(RenderedVideoPromptTrace, VideoFramePrompt), AppError> {
    let service = input.service;
    let project_id = input.project_id;
    let checkpoint_context = input.checkpoint_context;
    let store_first_frame_array = matches!(kind, FramePromptOutputKind::FirstFrame);
    render_or_restore_json_using(
        input,
        |raw| {
            let response = service.video_preparation.validate_video_prompt_output(
                ValidateVideoPromptOutputInput {
                    project_id,
                    prompt_output_language: prompt_output_language.as_str().into(),
                    validation: VideoPromptOutputValidation::Frame {
                        kind: kind.clone(),
                        output: Cow::Owned(raw.to_owned()),
                        defaults: defaults.clone(),
                        allowed_reference_ids: Cow::Borrowed(allowed_reference_ids),
                    },
                },
            );
            async move {
                serde_json::from_value(response.await?)
                    .map_err(|error| AppError::Internal(error.into()))
            }
        },
        |frame| {
            if store_first_frame_array {
                serialize_video_value(&[frame], checkpoint_context)
            } else {
                serialize_video_value(frame, checkpoint_context)
            }
        },
    )
    .await
}
