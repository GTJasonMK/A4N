use crate::structured_llm::StructuredLlmProgress;
use a4n_error::AppError;
use a4n_service_protocol::ProgressEvent;

use crate::generation::generation_finish_reason_text;
use crate::generation::stream::{
    LlmGenerationRequest, map_generation_error_to_app, provider_usage,
};
use crate::generation::structured_stream::execute_structured_llm_generation;
use crate::video::VideoPromptProgressUpdate;

use super::contracts::{StreamVideoPromptInput, StreamedVideoPromptResult};

pub(in crate::video::prompts::generation::llm_chat) async fn stream_chat_with_video_cancel(
    input: StreamVideoPromptInput<'_, '_, '_, '_>,
) -> Result<StreamedVideoPromptResult, AppError> {
    let StreamVideoPromptInput {
        service,
        request,
        cancel_token,
        step,
        progress,
        chunks,
        structured_progress,
    } = input;
    let mut report = |event: ProgressEvent| {
        let current = u32::try_from(event.current.unwrap_or(step.current.into()))
            .map_err(|_| AppError::InvalidArgument("视频进度超出 u32 范围".into()))?;
        let mut update = VideoPromptProgressUpdate::progress(
            current.max(step.current),
            step.total,
            event.message,
        );
        update.stage_code = event.stage_code;
        update.phase_kind = event.phase_kind;
        if let Some(report) = progress.as_deref_mut() {
            report(update)?;
        }
        Ok(())
    };
    let mut index = 0_u32;
    let mut delta = |text: &str| {
        if let Some(report) = chunks.as_deref_mut() {
            report(text, index);
        }
        index = index
            .checked_add(1)
            .ok_or_else(|| AppError::InvalidArgument("视频流序号超过 u32 上限".into()))?;
        Ok(())
    };
    let output = execute_structured_llm_generation(
        service.llm_backend(),
        LlmGenerationRequest {
            request,
            stream_id: "main".into(),
            cancellation: cancel_token.cloned().unwrap_or_default(),
            checkpoint: None,
            usage_base: None,
        },
        structured_progress
            .zip(step.span)
            .map(|(spec, span)| StructuredLlmProgress { spec, span }),
        &mut report,
        Some(&mut delta),
        None,
    )
    .await
    .map_err(map_generation_error_to_app)?;
    Ok(StreamedVideoPromptResult {
        content: output.content,
        usage: output
            .usage
            .as_ref()
            .map(provider_usage)
            .transpose()
            .map_err(map_generation_error_to_app)?,
        finish_reason: Some(generation_finish_reason_text(output.finish_reason)),
    })
}
