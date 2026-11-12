pub use a4n_video::{
    ARK_VIDEO_BACKEND, CLIPROXY_OPENAI_VIDEO_BACKEND, GEMINI_VEO_VIDEO_BACKEND,
    NEWAPI_VIDEO_BACKEND, OPENAI_CHAT_VIDEO_BACKEND, OPENAI_COMPATIBLE_VIDEO_BACKEND,
    SEEDANCE2_VIDEO_BACKEND,
};

#[cfg(test)]
mod tests;

use a4n_provider_contract::VideoProviderConfig;
use a4n_video::VideoConfigParams;
use a4n_video::{
    VideoDurationCapability, duration_capability_for_params,
    validate_video_duration_for_params_secs,
};

pub fn duration_capability_for_provider_config(
    cfg: &VideoProviderConfig,
) -> Result<VideoDurationCapability, String> {
    duration_capability_for_params(&video_config_params(cfg)?)
}

pub fn validate_video_duration_for_provider_config_secs(
    cfg: &VideoProviderConfig,
    duration_secs: i32,
) -> Result<(), String> {
    validate_video_duration_for_params_secs(&video_config_params(cfg)?, duration_secs)
}

fn video_config_params(cfg: &VideoProviderConfig) -> Result<VideoConfigParams, String> {
    Ok(VideoConfigParams {
        name: cfg.name.clone(),
        backend: cfg.backend.clone(),
        base_url: cfg
            .base_url
            .clone()
            .ok_or_else(|| "视频生成配置缺少 base_url".to_string())?,
        api_key_encrypted: cfg.api_key.clone(),
        model: cfg.model.clone(),
        max_concurrent: cfg.max_concurrent,
        default_width: cfg.default_width,
        default_height: cfg.default_height,
        default_duration_secs: cfg.default_duration_secs,
        min_duration_secs: cfg.min_duration_secs,
        max_duration_secs: cfg.max_duration_secs,
        duration_mode: cfg.duration_mode.clone(),
        supported_durations_json: cfg.supported_durations_json.clone(),
        default_fps: cfg.default_fps,
    })
}
