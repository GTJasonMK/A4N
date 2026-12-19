use a4n_domain::workflow::UpsertWorkflowRunInput;
use a4n_llm_context::ContextAwareJsonPromptDraft;
use a4n_video_host_contract::prompt_optimization::{
    VideoPromptOptimizationModelOutput, VideoPromptOptimizationRun,
};
use a4n_worker_contract::{WorkerError, WorkerResponse};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::VideoPromptMutationOutcome;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum VideoOptimizationWorkerFrame {
    Prepare(Box<ContextAwareJsonPromptDraft>),
    Begin(Box<UpsertWorkflowRunInput>),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workflow_registration_reply_roundtrips() {
        let host = VideoOptimizationHostFrame::Begin(VideoPromptOptimizationRun {
            workflow_run_id: 7,
            input_fingerprint_sha256: "fingerprint".into(),
        });
        let encoded = serde_json::to_vec(&host).expect("encode workflow registration reply");
        let decoded: VideoOptimizationHostFrame = serde_json::from_slice(&encoded).unwrap();
        let VideoOptimizationHostFrame::Begin(run) = decoded else {
            panic!("expected workflow registration reply");
        };
        assert_eq!(run.workflow_run_id, 7);
        assert_eq!(run.input_fingerprint_sha256, "fingerprint");
    }
}
