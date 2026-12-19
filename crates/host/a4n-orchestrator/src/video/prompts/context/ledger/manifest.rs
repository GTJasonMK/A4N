use super::{LlmContextManifest, VideoContextManifestInput, record_prompt_dependencies};
use a4n_error::AppError;
use a4n_video_record_worker::model_request::build_video_context_packs;

pub(in crate::video) async fn build_video_context_manifest(
    input: VideoContextManifestInput<'_>,
) -> Result<LlmContextManifest, AppError> {
    let VideoContextManifestInput {
        prompt_renderer,
        project_id,
        variables,
        source,
        prompt_names,
        previous_outputs,
        project_context,
        dynamic_user_content,
    } = input;
    let mut manifest = build_video_context_packs(
        source.content,
        previous_outputs,
        project_context,
        dynamic_user_content,
    )?;
    record_prompt_dependencies(
        &mut manifest,
        prompt_renderer,
        project_id,
        variables,
        prompt_names,
    )
    .await?;
    Ok(manifest)
}
