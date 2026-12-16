mod config;
mod generation;
mod references;
mod sizes;

pub use config::{
    CreateImageConfigParams, IMAGE_PROVIDER_CAPABILITIES, ImageProviderCapabilities,
    image_backend_api_key, image_backend_requires_api_key, image_backend_supports_reference_images,
    image_provider_capabilities, validate_image_config_params,
};
pub use generation::{
    IMAGE_GENERATION_SOURCE_VIDEO_BOUNDARY_FRAME_PROMPT,
    IMAGE_GENERATION_SOURCE_VIDEO_FIRST_FRAME_PROMPT,
    IMAGE_GENERATION_SOURCE_VIDEO_STORYBOARD_PROMPT,
    IMAGE_GENERATION_SOURCE_VIDEO_TAIL_FRAME_CAPTURE, IMAGE_TYPE_CANVAS, IMAGE_TYPE_CANVAS_FRAME,
    IMAGE_TYPE_DIRECTOR_STORYBOARD_FRAME, IMAGE_TYPE_OBJECT_MATERIAL, IMAGE_TYPE_SCENE_MATERIAL,
    IMAGE_TYPE_VIDEO_KEY_FRAME, IMAGE_TYPE_VIDEO_START_FRAME, IMAGE_TYPE_VIDEO_STORYBOARD_FRAME,
    IMAGE_TYPE_VIDEO_TAIL_FRAME, VideoFrameImageGenerationContext, image_generation_prompt_id,
    image_generation_shot_number, image_generation_source, image_generation_source_hash,
    image_generation_step_key, is_system_managed_image_type, is_video_frame_prompt_image_type,
    video_frame_image_generation_context,
};
pub use references::{
    batch_item_reference_image_ids, reference_image_ids, validate_reference_image_id_list,
    validate_reference_image_ids,
};
pub use sizes::{
    DEFAULT_IMAGE_SIZES, ImageSize, default_image_sizes, ensure_image_size_supported,
    image_sizes_from_json, image_sizes_to_json, validate_image_sizes,
};

pub const OPENAI_COMPATIBLE_IMAGE_BACKEND: &str =
    crate::provider_access::ModelAdapter::OpenaiCompatibleImage.backend_id();
pub const OPENAI_COMPATIBLE_IMAGE_EDIT_BACKEND: &str =
    crate::provider_access::ModelAdapter::OpenaiCompatibleImageEdit.backend_id();
pub const OPENAI_CHAT_IMAGE_BACKEND: &str =
    crate::provider_access::ModelAdapter::OpenaiChatImage.backend_id();
pub const CLIPROXY_IMAGE_BACKEND: &str =
    crate::provider_access::ModelAdapter::CliproxyImage.backend_id();
pub const STABLE_DIFFUSION_IMAGE_BACKEND: &str =
    crate::provider_access::ModelAdapter::StableDiffusion.backend_id();
pub const COMFYUI_IMAGE_BACKEND: &str = crate::provider_access::ModelAdapter::Comfyui.backend_id();
pub const CLIPROXY_MAX_REFERENCE_IMAGES: usize = 3;

#[inline]
pub fn tail_frame_metadata_belongs_to_video(
    image_type: &str,
    metadata_json: Option<&serde_json::Value>,
    video_id: i64,
) -> bool {
    image_type == IMAGE_TYPE_VIDEO_TAIL_FRAME
        && image_generation_source(metadata_json)
            == Some(IMAGE_GENERATION_SOURCE_VIDEO_TAIL_FRAME_CAPTURE)
        && metadata_json
            .and_then(|metadata| metadata.get("generation_context"))
            .and_then(|context| context.get("video_id"))
            .and_then(serde_json::Value::as_i64)
            == Some(video_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn system_managed_image_types_have_one_canonical_catalog() {
        assert!(is_system_managed_image_type(" project_reference "));
        assert!(is_system_managed_image_type(IMAGE_TYPE_VIDEO_TAIL_FRAME));
        assert!(!is_system_managed_image_type("custom_reference"));
    }

    #[test]
    fn image_configs_reject_invalid_and_credential_leaking_endpoints() {
        let mut params = CreateImageConfigParams {
            name: "test image".to_string(),
            backend: OPENAI_COMPATIBLE_IMAGE_BACKEND.to_string(),
            base_url: "http://api.example/v1".to_string(),
            api_key_encrypted: Some("secret".to_string()),
            model: "image-model".to_string(),
            max_concurrent: 1,
            supported_sizes: vec![ImageSize {
                width: 1024,
                height: 1024,
            }],
        };
        assert!(
            validate_image_config_params(params.clone())
                .unwrap_err()
                .contains("必须使用 HTTPS")
        );

        params.base_url = "not-a-url".to_string();
        assert!(
            validate_image_config_params(params.clone())
                .unwrap_err()
                .contains("不是有效 URL")
        );

        params.base_url = "http://127.0.0.1:7860".to_string();
        assert!(validate_image_config_params(params).is_ok());
    }

    #[test]
    fn reference_image_ids_are_positive_unique_and_ordered() {
        assert_eq!(validate_reference_image_ids(&[3, 5]).unwrap(), vec![3, 5]);
        assert_eq!(
            validate_reference_image_ids(&[]).unwrap(),
            Vec::<i64>::new()
        );

        let err = validate_reference_image_ids(&[0]).unwrap_err();
        assert_eq!(err, "参考图 ID 必须为正整数：0");
        let err = validate_reference_image_ids(&[2, 2]).unwrap_err();
        assert_eq!(err, "参考图包含重复 ID：2");
        assert_eq!(
            validate_reference_image_id_list(&[0]).unwrap_err(),
            "reference_image_ids[0] 必须是正整数"
        );
        assert_eq!(
            validate_reference_image_id_list(&[2, 2]).unwrap_err(),
            "reference_image_ids 包含重复 ID：2"
        );
    }

    #[test]
    fn parses_reference_image_id_json_once_for_all_consumers() {
        assert_eq!(reference_image_ids(None), Ok(Vec::new()));
        assert_eq!(reference_image_ids(Some(&json!([3, 5]))), Ok(vec![3, 5]));
        assert_eq!(
            batch_item_reference_image_ids(&json!({"reference_image_ids": [1, 2]})),
            Ok(vec![1, 2])
        );
        assert_eq!(
            reference_image_ids(Some(&json!([3, 3, "invalid"]))),
            Err("reference_image_ids 包含重复 ID：3".to_string())
        );
        assert_eq!(
            reference_image_ids(Some(&json!([0]))),
            Err("reference_image_ids[0] 必须是正整数".to_string())
        );
    }

    #[test]
    fn image_generation_metadata_has_one_strict_reader() {
        let metadata = json!({
            "generation_context": {
                "prompt_id": 12,
                "source": IMAGE_GENERATION_SOURCE_VIDEO_STORYBOARD_PROMPT,
                "shot_number": 3,
                "source_content_sha256": "abc"
            }
        });
        assert_eq!(image_generation_prompt_id(Some(&metadata)), Some(12));
        assert_eq!(
            image_generation_source(Some(&metadata)),
            Some(IMAGE_GENERATION_SOURCE_VIDEO_STORYBOARD_PROMPT)
        );
        assert_eq!(image_generation_shot_number(Some(&metadata)), Some(3));
        assert_eq!(image_generation_source_hash(Some(&metadata)), Some("abc"));

        let invalid = json!({
            "generation_context": {
                "prompt_id": 0,
                "source": " video_storyboard_prompt ",
                "shot_number": -1,
                "source_content_sha256": " abc "
            }
        });
        assert_eq!(image_generation_prompt_id(Some(&invalid)), None);
        assert_eq!(image_generation_source(Some(&invalid)), None);
        assert_eq!(image_generation_shot_number(Some(&invalid)), None);
        assert_eq!(image_generation_source_hash(Some(&invalid)), None);
    }

    #[test]
    fn video_frame_generation_context_rejects_unknown_and_invalid_sources() {
        let metadata = json!({
            "generation_context": {
                "source": IMAGE_GENERATION_SOURCE_VIDEO_STORYBOARD_PROMPT,
                "prompt_id": 44
            }
        });
        let context = video_frame_image_generation_context(Some(&metadata))
            .expect("context should parse")
            .expect("video frame context should be present");
        assert_eq!(
            context.source,
            IMAGE_GENERATION_SOURCE_VIDEO_STORYBOARD_PROMPT
        );
        assert_eq!(context.generation_label, "分镜成图");
        assert_eq!(context.prompt_id, 44);

        let invalid = json!({
            "generation_context": {
                "source": IMAGE_GENERATION_SOURCE_VIDEO_FIRST_FRAME_PROMPT,
                "prompt_id": "43"
            }
        });
        assert!(
            video_frame_image_generation_context(Some(&invalid))
                .expect_err("prompt_id string must fail")
                .contains("generation_context.prompt_id")
        );
        assert_eq!(
            video_frame_image_generation_context(Some(&json!({
                "generation_context": {
                    "source": IMAGE_GENERATION_SOURCE_VIDEO_TAIL_FRAME_CAPTURE
                }
            })))
            .expect("tail capture is not a prompt image source"),
            None
        );
    }
}
