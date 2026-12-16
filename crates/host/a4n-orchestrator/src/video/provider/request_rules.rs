//! 视频 provider 请求：参考图 ID、provider 媒体合同、提示词元数据纯规则（无 DB、无 Host）。

use a4n_video_contract::chapter_generation::ProviderGenerationWorkflow;

/// CLIProxy / Grok 参考图数量上限。
pub const MAX_CLIPROXY_VIDEO_REFERENCE_IMAGES: usize = 7;

/// 解析 data URL 的 MIME；非 data URL 返回 `Ok(None)`。
fn data_url_mime(value: &str) -> Result<Option<String>, String> {
    let value = value.trim();
    let Some(rest) = value.strip_prefix("data:") else {
        return Ok(None);
    };
    let Some((mime, _)) = rest.split_once(";base64,") else {
        return Err(
            "New API 视频首帧 image data URL 格式无效，必须是 data:image/png;base64,... 或 data:image/jpeg;base64,..."
                .to_string(),
        );
    };
    let mime = mime.trim().to_ascii_lowercase();
    if mime.is_empty() {
        return Err("New API 视频首帧 image data URL 缺少 MIME 类型".to_string());
    }
    Ok(Some(mime))
}

/// New API 的内联首帧（包括待读取的本地图片）仅允许 PNG/JPEG。
pub fn ensure_newapi_first_frame_image_supported(
    image: Option<&a4n_video::VideoMediaSource>,
) -> Result<(), String> {
    let mime = match image {
        None => None,
        Some(a4n_video::VideoMediaSource::Url { url }) => data_url_mime(url)?,
        Some(a4n_video::VideoMediaSource::Artifact { artifact }) => {
            Some(artifact.content_type.clone())
        }
    };
    let Some(mime) = mime else {
        return Ok(());
    };
    match mime.as_str() {
        "image/png" | "image/jpeg" => Ok(()),
        other => Err(format!(
            "New API 视频首帧 image 仅支持 PNG/JPEG data URL，当前首帧是 {other}；请先使用 PNG/JPEG 图片作为首帧。素材参考图、WebP/GIF 或参考板不能放进 New API 的首帧 image 字段"
        )),
    }
}

/// provider 图片绑定违规文案列表（空表示通过）。
pub fn provider_image_binding_violation_messages(
    backend: &str,
    workflow: ProviderGenerationWorkflow,
    prompt_reference_image_count: usize,
    newapi_backend: &str,
    cliproxy_backend: &str,
) -> Vec<String> {
    let backend = backend.trim();
    let mut messages = Vec::new();
    if backend == newapi_backend && workflow.uses_storyboard() {
        messages.push(
            "New API 视频接口不支持媒体合同要求的分镜 reference_images；请切换到支持参考图输入的视频 provider。"
                .to_string(),
        );
    } else if backend == newapi_backend
        && matches!(workflow, ProviderGenerationWorkflow::BoundaryFrames)
    {
        messages.push(
            "New API 视频接口只有一个起始帧图片输入槽，但当前媒体合同还要求结束帧；继续请求会静默丢弃结束帧。请重新生成不含结束帧的提示词，或切换到支持结束帧输入的视频 provider。"
                .to_string(),
        );
    }
    if backend == cliproxy_backend && matches!(workflow, ProviderGenerationWorkflow::BoundaryFrames)
    {
        messages.push(
            "CLIProxy / Grok 视频端点没有尾帧输入字段，不能执行首尾帧模式；请切换到支持尾帧输入的视频 provider。"
                .to_string(),
        );
    } else if backend == cliproxy_backend
        && workflow.uses_first_frame_chain()
        && prompt_reference_image_count > 0
    {
        messages.push(format!(
            "CLIProxy / Grok 视频端点不允许首帧 image 与 reference_images 同时发送；当前首帧串联片段还绑定了 {prompt_reference_image_count} 张普通参考图，请移除参考图或切换 provider。"
        ));
    }
    if backend == newapi_backend && prompt_reference_image_count > 0 {
        messages.push(format!(
            "New API 视频接口不支持提示词参考图输入；当前视频提示词绑定了 {prompt_reference_image_count} 张参考图。已阻止生成以避免参考图被丢弃，请移除参考图，或切换到支持参考图输入的视频 provider。"
        ));
    }
    messages
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_domain::video_prompt as chapter_video_prompt;
    use a4n_domain::video_prompt::ChapterVideoPromptRecord;
    use a4n_video::{MAX_CLIPROXY_VIDEO_PROMPT_BYTES, video_provider_prompt};
    use a4n_video_contract::chapter_generation::{
        prompt_provider_workflow_for_recipe, reference_ids_with_storyboard_image,
        required_prompt_source_prompt_type, required_video_execution_identity,
    };
    use serde_json::json;

    #[test]
    fn reference_ids_dedupe_and_order() {
        assert_eq!(
            reference_ids_with_storyboard_image(Some(9), &[9, 8]),
            vec![9, 8]
        );
    }

    #[test]
    fn newapi_first_frame_and_binding_messages() {
        assert!(
            ensure_newapi_first_frame_image_supported(Some(&"data:image/png;base64,abc".into()))
                .is_ok()
        );
        assert!(
            ensure_newapi_first_frame_image_supported(Some(&"data:image/webp;base64,abc".into()))
                .is_err()
        );
        let msgs = provider_image_binding_violation_messages(
            "newapi-video",
            ProviderGenerationWorkflow::BoundaryFrames,
            1,
            "newapi-video",
            "cliproxy-openai-video",
        );
        assert!(msgs.iter().any(|m| m.contains("结束帧")));
        assert!(msgs.iter().any(|m| m.contains("提示词参考图")));
        assert!(
            provider_image_binding_violation_messages(
                "cliproxy-openai-video",
                ProviderGenerationWorkflow::BoundaryFrames,
                0,
                "newapi-video",
                "cliproxy-openai-video",
            )
            .iter()
            .any(|message| message.contains("没有尾帧输入字段"))
        );
        assert!(
            provider_image_binding_violation_messages(
                "cliproxy-openai-video",
                ProviderGenerationWorkflow::FirstFrameChain,
                1,
                "newapi-video",
                "cliproxy-openai-video",
            )
            .iter()
            .any(|message| message.contains("不可") || message.contains("不允许"))
        );
        assert!(
            provider_image_binding_violation_messages(
                "cliproxy-openai-video",
                ProviderGenerationWorkflow::Storyboard,
                3,
                "newapi-video",
                "cliproxy-openai-video",
            )
            .is_empty()
        );
        assert!(
            video_provider_prompt(
                "cliproxy-openai-video",
                &"x".repeat(MAX_CLIPROXY_VIDEO_PROMPT_BYTES + 1),
                None,
            )
            .is_err()
        );
        let multibyte_prompt = "界".repeat(MAX_CLIPROXY_VIDEO_PROMPT_BYTES / 3 + 1);
        assert!(multibyte_prompt.chars().count() < MAX_CLIPROXY_VIDEO_PROMPT_BYTES);
        assert!(video_provider_prompt("cliproxy-openai-video", &multibyte_prompt, None,).is_err());
    }

    #[test]
    fn source_prompt_type_and_identity() {
        use serde_json::json;
        let plan = chapter_video_prompt::PROMPT_TYPE_FRAME_SEGMENT_PLAN;
        assert_eq!(
            required_prompt_source_prompt_type(1, Some(&json!({"source_prompt_type": plan})))
                .unwrap(),
            plan
        );
        assert_eq!(
            required_prompt_source_prompt_type(
                2,
                Some(&json!({"source_prompt_type": "inserted_segment"})),
            )
            .unwrap(),
            "inserted_segment"
        );
        assert!(required_prompt_source_prompt_type(1, Some(&json!({}))).is_err());
        assert!(required_video_execution_identity(1, None).is_err());

        let identity = json!({
            "contract_epoch": a4n_video_contract::VIDEO_EXECUTION_CONTRACT_EPOCH,
            "shooting_script_identity": {
                "record_id": 1,
                "revision": 2,
                "source_revision_key": "source:2",
                "source_content_sha256": "a".repeat(64),
                "script_sha256": "b".repeat(64)
            },
            "frame_set_sha256": "f".repeat(64),
            "source_content_sha256": "a".repeat(64),
            "style_sha256": "1".repeat(64),
            "duration_secs": 4,
            "aspect_ratio": "16:9",
            "prompt_output_language": "zh-CN",
            "source_shot_id": "shot-1",
            "segment_index_in_shot": 1,
            "segment_sha256": "segment-1",
            "segment_plan_prompt_id": 7,
            "segment_recipe_fingerprint": "recipe-1",
            "generation_asset_fingerprint": {}
        });
        let resolved = required_video_execution_identity(
            7,
            Some(&json!({"video_execution_identity": identity.clone()})),
        )
        .unwrap();
        assert_eq!(resolved, identity);
    }

    #[test]
    fn provider_workflow_uses_recipe_instead_of_legacy_metadata() {
        use a4n_video_contract::{
            VIDEO_SEGMENT_EXECUTION_RECIPE_V1, VideoSegmentExecutionRecipeV1,
            VideoSegmentGuidanceModeV1, VideoSegmentWorkflowModeV1,
        };
        use chrono::Utc;

        let now = Utc::now().naive_utc();
        let prompt = ChapterVideoPromptRecord {
            id: 1,
            project_id: 1,
            chapter_id: 1,
            style: Some("cinematic".to_string()),
            prompt_type: "video_prompt".to_string(),
            workflow_mode: "boundary_frames".to_string(),
            shot_number: 1,
            title: None,
            scene_summary: None,
            visual_prompt: "visual".to_string(),
            motion_prompt: None,
            negative_prompt: None,
            duration_secs: 6,
            aspect_ratio: Some("16:9".to_string()),
            reference_image_ids_json: None,
            status: "completed".to_string(),
            generated_video_id: None,
            timeline_item_id: None,
            metadata_json: Some(json!({"guidance_mode": "none"})),
            created_at: now,
            updated_at: now,
        };
        let recipe = VideoSegmentExecutionRecipeV1 {
            schema_version: VIDEO_SEGMENT_EXECUTION_RECIPE_V1.to_string(),
            segment_number: 1,
            workflow_mode: VideoSegmentWorkflowModeV1::BoundaryFrames,
            style: "cinematic".to_string(),
            prompt_output_language: "zh_cn".to_string(),
            duration_secs: 6,
            duration_secs_options: vec![6],
            aspect_ratio: "16:9".to_string(),
            reference_image_ids: Vec::new(),
            video_library_image_ids: Vec::new(),
            guidance_mode: VideoSegmentGuidanceModeV1::SystemFrames,
            guidance_reference_image_ids: Vec::new(),
            continuity_source_video_id: None,
            reference_media: None,
            adopted_video_id: None,
        };

        assert_eq!(
            prompt_provider_workflow_for_recipe(&prompt, &recipe).unwrap(),
            ProviderGenerationWorkflow::BoundaryFrames
        );
    }
}
