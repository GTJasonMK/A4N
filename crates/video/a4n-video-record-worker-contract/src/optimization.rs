use a4n_video_host_contract::prompt_optimization::{
    BeginVideoPromptOptimization, VideoPromptOptimizationModelOutput,
    VideoPromptOptimizationRequest, VideoPromptOptimizationRun,
};
use a4n_worker_contract::{WorkerError, WorkerResponse};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::VideoPromptMutationOutcome;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum VideoOptimizationWorkerFrame {
    Prepare(Box<VideoPromptOptimizationRequest>),
    Begin(Box<BeginVideoPromptOptimization>),
    Model,
    Validation(Result<(), WorkerError>),
    Result(Box<WorkerResponse<VideoPromptMutationOutcome>>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum VideoOptimizationHostFrame {
    Prepare(Value),
    Begin(VideoPromptOptimizationRun),
    Validate(String),
    Model(VideoPromptOptimizationModelOutput),
}
