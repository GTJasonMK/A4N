use std::collections::HashSet;

use a4n_api_contract::galgame::{GalgameAssetGenerationSummary, RunGalgameAssetGenerationInput};
use a4n_error::AppError;
use a4n_galgame_host_contract::{
    GALGAME_ASSET_GENERATE_OPERATION, GalgameAssetGenerationApplicationPort,
    GalgameAssetGenerationHostPort, GalgameAssetWorkerFrame, records::GALGAME_RECORD_WORKER_ID,
};
use a4n_worker_client::{
    user_principal_with_scope, validate_command_response, worker_response_payload,
};
use a4n_worker_runtime::worker_frames;
use futures::{SinkExt, StreamExt};
use serde::Serialize;

use super::GalgameRpcClient;
use crate::rpc::map_worker_response_error_for_worker;

#[async_trait::async_trait]
impl GalgameAssetGenerationApplicationPort for GalgameRpcClient {
    async fn run(
        &self,
        host: &mut dyn GalgameAssetGenerationHostPort,
        user_id: i64,
        input: RunGalgameAssetGenerationInput,
    ) -> Result<GalgameAssetGenerationSummary, AppError> {
        let operation = GALGAME_ASSET_GENERATE_OPERATION;
        let project_id = Some(input.project_id);
        let principal =
            user_principal_with_scope(user_id, project_id, "user_id 和 project_id 必须大于 0")?;
        let (transport, envelope) = self
            .0
            .resolve_command(principal, project_id, operation, false)?;
        let stream = transport
            .encode_command(operation, envelope.clone(), &input)
            .map_err(|error| self.0.command_error(error))?
            .open_stream()
            .await
            .map_err(|error| self.0.command_error(error))?;
        let mut stream = worker_frames(stream);
        let mut scope = AssetCallbackScope {
            input: &input,
            selected: input.generation_spec_ids.iter().copied().collect(),
            generated: HashSet::new(),
        };
        loop {
            let frame = tokio::time::timeout(transport.request_timeout(), stream.next())
                .await
                .map_err(|_| AppError::Timeout("等待 Galgame 素材生成 Worker 超时".into()))?
                .ok_or_else(|| AppError::ConfigError("Galgame 素材生成 Worker 已断开".into()))??;
            let reply = match serde_json::from_slice::<GalgameAssetWorkerFrame>(&frame)? {
                GalgameAssetWorkerFrame::RenderPrompt {
                    target_kind,
                    variables,
                } => encode_reply(host.render_image_prompt(target_kind, variables).await)?,
                GalgameAssetWorkerFrame::GenerateVisual(image) => {
                    if image.project_id != input.project_id
                        || image.config_id != input.config_id
                        || image.workflow_run_id.is_some()
                    {
                        return Err(callback_out_of_scope());
                    }
                    scope.authorize(image.generation_spec_id, (image.width, image.height))?;
                    encode_reply(host.generate_visual_image(image).await)?
                }
                GalgameAssetWorkerFrame::GeneratePortrait {
                    generation_spec_id,
                    input: portrait,
                } => {
                    scope.authorize(generation_spec_id, (portrait.width, portrait.height))?;
                    encode_reply(
                        host.generate_portrait_image(generation_spec_id, portrait)
                            .await,
                    )?
                }
                GalgameAssetWorkerFrame::Result(response) => {
                    validate_command_response(&envelope.request_id, &envelope.trace_id, &response)
                        .map_err(|error| AppError::ConfigError(error.to_string()))?;
                    if response.operation.operation_id != operation {
                        return Err(AppError::ConfigError(
                            "Galgame Worker 返回了其他操作的结果".into(),
                        ));
                    }
                    return worker_response_payload(
                        response,
                        GALGAME_RECORD_WORKER_ID,
                        Some(operation),
                        |error| {
                            map_worker_response_error_for_worker(
                                error,
                                GALGAME_RECORD_WORKER_ID,
                                operation,
                            )
                        },
                    );
                }
            };
            stream.send(reply.into()).await?;
        }
    }
}

struct AssetCallbackScope<'a> {
    input: &'a RunGalgameAssetGenerationInput,
    selected: HashSet<i64>,
    generated: HashSet<i64>,
}

impl AssetCallbackScope<'_> {
    fn authorize(&mut self, spec_id: i64, size: (i32, i32)) -> Result<(), AppError> {
        if spec_id <= 0
            || size != (self.input.width, self.input.height)
            || (!self.selected.is_empty() && !self.selected.contains(&spec_id))
            || self
                .input
                .limit
                .is_some_and(|limit| self.generated.len() >= limit)
            || !self.generated.insert(spec_id)
        {
            return Err(callback_out_of_scope());
        }
        Ok(())
    }
}

fn callback_out_of_scope() -> AppError {
    AppError::Forbidden("Galgame Worker 成图回调超出本次请求范围".into())
}

fn encode_reply<T: Serialize>(reply: Result<T, AppError>) -> Result<Vec<u8>, AppError> {
    Ok(serde_json::to_vec(
        &reply.map_err(|error| error.to_string()),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paid_callbacks_must_belong_to_the_requested_assets_and_dimensions() {
        let input = RunGalgameAssetGenerationInput {
            project_id: 1,
            generation_spec_ids: vec![2, 3, 4],
            config_id: None,
            width: 1024,
            height: 768,
            limit: Some(2),
        };
        let mut scope = AssetCallbackScope {
            input: &input,
            selected: input.generation_spec_ids.iter().copied().collect(),
            generated: HashSet::new(),
        };
        assert!(scope.authorize(5, (1024, 768)).is_err());
        assert!(scope.authorize(2, (1024, 1024)).is_err());
        assert!(scope.authorize(2, (1024, 768)).is_ok());
        assert!(scope.authorize(2, (1024, 768)).is_err());
        assert!(scope.authorize(3, (1024, 768)).is_ok());
        assert!(scope.authorize(4, (1024, 768)).is_err());
    }
}
