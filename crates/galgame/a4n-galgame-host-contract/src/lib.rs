//! Runtime-facing Galgame contracts.

pub mod pipeline;
pub mod records;

use a4n_api_contract::{
    galgame::{GalgameAssetGenerationSummary, RunGalgameAssetGenerationInput},
    image_generation::GenerateGalgameImageInput,
    portrait::GeneratePortraitInput,
};
use a4n_domain::galgame::GalgameGenerationTargetKind;
use a4n_error::AppError;
use a4n_worker_contract::WorkerResponse;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

#[async_trait]
pub trait GalgameAssetGenerationHostPort: Send {
    async fn render_image_prompt(
        &mut self,
        target_kind: GalgameGenerationTargetKind,
        variables: HashMap<String, Value>,
    ) -> Result<String, AppError>;

    async fn generate_visual_image(
        &mut self,
        input: GenerateGalgameImageInput,
    ) -> Result<i64, AppError>;

    async fn generate_portrait_image(
        &mut self,
        generation_spec_id: i64,
        input: GeneratePortraitInput,
    ) -> Result<i64, AppError>;
}

#[async_trait]
pub trait GalgameAssetGenerationApplicationPort: Send + Sync {
    async fn run(
        &self,
        host_port: &mut dyn GalgameAssetGenerationHostPort,
        user_id: i64,
        input: RunGalgameAssetGenerationInput,
    ) -> Result<GalgameAssetGenerationSummary, AppError>;
}

pub const GALGAME_ASSET_GENERATE_OPERATION: &str = "galgame.asset.generate";

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "frame",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum GalgameAssetWorkerFrame {
    RenderPrompt {
        target_kind: GalgameGenerationTargetKind,
        variables: HashMap<String, Value>,
    },
    GenerateVisual(GenerateGalgameImageInput),
    GeneratePortrait {
        generation_spec_id: i64,
        input: GeneratePortraitInput,
    },
    Result(WorkerResponse<GalgameAssetGenerationSummary>),
}
