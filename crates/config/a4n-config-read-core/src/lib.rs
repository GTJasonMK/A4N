//! Shared provider configuration policy, resolution and API projections.

pub mod provider_access;
pub mod settings;

#[cfg(test)]
mod tests;

use std::str::FromStr;

use a4n_api_contract::config::{
    EmbeddingConfigSummary, ImageConfigSummary, LlmConfigSummary, VideoConfigSummary,
    VideoDurationMode,
};
use a4n_domain::config::{
    EmbeddingConfigReadRecord, ImageConfigReadRecord, LlmConfigReadRecord, ModelConfigRecord,
    StoredProviderModel, VideoConfigReadRecord,
};
use a4n_domain::provider_access::ProviderExecutionIdentity;
use a4n_error::AppError;
use a4n_provider_contract::{
    EmbeddingProviderConfig, ImageProviderConfig, LlmProviderConfig, VideoProviderConfig,
};
use serde_json::Value;

fn pricing_from_json(value: &Value) -> Result<a4n_domain::cost::PricingPlan, AppError> {
    let pricing: a4n_domain::cost::PricingPlan =
        serde_json::from_value(value.clone()).map_err(|error| AppError::InvalidState {
            current: error.to_string(),
            operation: "读取 Provider 价格计划".to_string(),
        })?;
    pricing.validate().map_err(|error| AppError::InvalidState {
        current: error,
        operation: "校验 Provider 价格计划".to_string(),
    })
}

pub fn llm_provider_config(
    model: LlmConfigReadRecord,
    identity: ProviderExecutionIdentity,
) -> Result<LlmProviderConfig, AppError> {
    Ok(LlmProviderConfig {
        identity,
        id: model.id,
        name: model.name,
        provider: model.provider,
        base_url: model.base_url,
        api_key: model.api_key_encrypted,
        model: model.model,
        max_concurrent: model.max_concurrent,
        timeout_secs: model.timeout_secs,
        max_context_tokens: model.max_context_tokens,
        max_output_tokens: model.max_output_tokens,
        agent_protocol: model.agent_protocol,
        extra_body_json: model.extra_body_json,
        pricing: pricing_from_json(&model.pricing_json)?,
    })
}

pub fn embedding_provider_config(
    model: EmbeddingConfigReadRecord,
    identity: ProviderExecutionIdentity,
) -> Result<EmbeddingProviderConfig, AppError> {
    Ok(EmbeddingProviderConfig {
        identity,
        id: model.id,
        name: model.name,
        backend: model.backend,
        base_url: model.base_url,
        api_key: model.api_key_encrypted,
        model: model.model,
        dimension: model.dimension,
        batch_size: model.batch_size,
        local_model_path: model.local_model_path,
        pricing: pricing_from_json(&model.pricing_json)?,
    })
}

pub fn image_provider_config(
    model: ImageConfigReadRecord,
    identity: ProviderExecutionIdentity,
) -> Result<ImageProviderConfig, AppError> {
    Ok(ImageProviderConfig {
        identity,
        id: model.id,
        name: model.name,
        backend: model.backend,
        base_url: model.base_url,
        api_key: model.api_key_encrypted,
        model: model.model,
        max_concurrent: model.max_concurrent,
        supported_sizes_json: model.supported_sizes_json,
        pricing: pricing_from_json(&model.pricing_json)?,
    })
}

pub use image_provider_config as image_connectivity_config;

pub fn video_provider_config(
    model: VideoConfigReadRecord,
    identity: ProviderExecutionIdentity,
) -> Result<VideoProviderConfig, AppError> {
    Ok(VideoProviderConfig {
        identity,
        id: model.id,
        name: model.name,
        backend: model.backend,
        base_url: model.base_url,
        api_key: model.api_key_encrypted,
        model: model.model,
        max_concurrent: model.max_concurrent,
        default_width: model.default_width,
        default_height: model.default_height,
        default_duration_secs: model.default_duration_secs,
        min_duration_secs: model.min_duration_secs,
        max_duration_secs: model.max_duration_secs,
        duration_mode: model.duration_mode,
        supported_durations_json: model.supported_durations_json,
        default_fps: model.default_fps,
        is_default: model.is_default,
        pricing: pricing_from_json(&model.pricing_json)?,
    })
}

fn summary_access(
    stored: &StoredProviderModel,
) -> (bool, a4n_domain::provider_access::ServiceLimits) {
    let service = &stored.service;
    let available = stored.provider_enabled
        && service.enabled
        && (!service.adapter.requires_connection()
            || stored.record.access().connection_id.is_some() && stored.base_url.is_some())
        && (!service.api_key_required || stored.has_api_key);
    (
        available,
        provider_access::effective_service_limits(service),
    )
}

pub fn llm_summary(stored: StoredProviderModel) -> Result<LlmConfigSummary, AppError> {
    let (available, effective_limits) = summary_access(&stored);
    let ModelConfigRecord::Llm(model) = &stored.record else {
        return Err(AppError::ConfigError("模型配置模态不一致".into()));
    };
    Ok(LlmConfigSummary {
        available,
        effective_limits,
        binding: model.access.binding(),
        revision: model.access.revision,
        id: model.id,
        name: model.name.clone(),
        provider: model.provider.clone(),
        base_url: model.base_url.clone(),
        has_api_key: stored.has_api_key,
        model: model.model.clone(),
        max_concurrent: model.max_concurrent,
        timeout_secs: model.timeout_secs,
        max_context_tokens: model.max_context_tokens,
        max_output_tokens: model.max_output_tokens,
        agent_protocol: model.agent_protocol.clone(),
        extra_body_json: model.extra_body_json.clone(),
        is_default: model.is_default,
        pricing: pricing_from_json(&model.pricing_json)?,
    })
}

pub fn image_summary(stored: StoredProviderModel) -> Result<ImageConfigSummary, AppError> {
    let (available, effective_limits) = summary_access(&stored);
    let ModelConfigRecord::Image(model) = &stored.record else {
        return Err(AppError::ConfigError("模型配置模态不一致".into()));
    };
    Ok(ImageConfigSummary {
        available,
        effective_limits,
        binding: model.access.binding(),
        revision: model.access.revision,
        id: model.id,
        name: model.name.clone(),
        backend: model.backend.clone(),
        base_url: model
            .base_url
            .clone()
            .ok_or_else(|| AppError::InvalidState {
                current: format!("图片配置 #{} 缺少 base_url", model.id),
                operation: "投影图片配置摘要".to_string(),
            })?,
        has_api_key: stored.has_api_key,
        model: model.model.clone(),
        max_concurrent: model.max_concurrent,
        supported_sizes: a4n_config::image_sizes_from_json(&model.supported_sizes_json).map_err(
            |error| AppError::InvalidState {
                current: error.to_string(),
                operation: "投影图片配置尺寸".to_string(),
            },
        )?,
        is_default: model.is_default,
        pricing: pricing_from_json(&model.pricing_json)?,
    })
}

pub fn video_summary(stored: StoredProviderModel) -> Result<VideoConfigSummary, AppError> {
    let (mut available, mut effective_limits) = summary_access(&stored);
    let ModelConfigRecord::Video(model) = &stored.record else {
        return Err(AppError::ConfigError("模型配置模态不一致".into()));
    };
    let max_duration = effective_limits
        .max_duration_secs
        .map_or(model.max_duration_secs as u32, |max| {
            max.min(model.max_duration_secs as u32)
        });
    effective_limits.max_duration_secs = Some(max_duration);
    available &= model.default_duration_secs <= max_duration as i32
        && model.min_duration_secs <= max_duration as i32;
    Ok(VideoConfigSummary {
        available,
        effective_limits,
        binding: model.access.binding(),
        revision: model.access.revision,
        id: model.id,
        name: model.name.clone(),
        backend: model.backend.clone(),
        base_url: model
            .base_url
            .clone()
            .ok_or_else(|| AppError::InvalidState {
                current: format!("视频配置 #{} 缺少 base_url", model.id),
                operation: "投影视频配置摘要".to_string(),
            })?,
        has_api_key: stored.has_api_key,
        model: model.model.clone(),
        max_concurrent: model.max_concurrent,
        default_width: model.default_width,
        default_height: model.default_height,
        default_duration_secs: model.default_duration_secs,
        min_duration_secs: model.min_duration_secs,
        max_duration_secs: model.max_duration_secs,
        duration_mode: VideoDurationMode::from_str(&model.duration_mode).map_err(|error| {
            AppError::InvalidState {
                current: error.to_string(),
                operation: "投影视频配置 duration_mode".to_string(),
            }
        })?,
        supported_durations_json: model.supported_durations_json.clone(),
        default_fps: model.default_fps,
        is_default: model.is_default,
        pricing: pricing_from_json(&model.pricing_json)?,
    })
}

pub fn embedding_summary(stored: StoredProviderModel) -> Result<EmbeddingConfigSummary, AppError> {
    let (available, effective_limits) = summary_access(&stored);
    let ModelConfigRecord::Embedding(model) = &stored.record else {
        return Err(AppError::ConfigError("模型配置模态不一致".into()));
    };
    Ok(EmbeddingConfigSummary {
        available,
        effective_limits,
        binding: model.access.binding(),
        revision: model.access.revision,
        id: model.id,
        name: model.name.clone(),
        backend: model.backend.clone(),
        base_url: model.base_url.clone(),
        has_api_key: stored.has_api_key,
        model: model.model.clone(),
        dimension: model.dimension,
        batch_size: model.batch_size,
        is_default: model.is_default,
        pricing: pricing_from_json(&model.pricing_json)?,
    })
}
