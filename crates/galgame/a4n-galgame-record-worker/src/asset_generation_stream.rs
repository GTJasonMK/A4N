use std::collections::HashMap;

use a4n_api_contract::{
    galgame::RunGalgameAssetGenerationInput, image_generation::GenerateGalgameImageInput,
    portrait::GeneratePortraitInput,
};
use a4n_domain::galgame::GalgameGenerationTargetKind;
use a4n_error::AppError;
use a4n_galgame_host_contract::{
    GALGAME_ASSET_GENERATE_OPERATION, GalgameAssetGenerationHostPort, GalgameAssetWorkerFrame,
    records::GALGAME_RECORD_WORKER_ID,
};
use a4n_worker_contract::{WorkerEnvelope, WorkerResponse};
use a4n_worker_db_adapter::map_app_error;
use a4n_worker_runtime::{accept_worker_stream, worker_frames};
use axum::{
    Json,
    extract::{FromRequest, Request, State},
    response::{IntoResponse, Response},
};
use futures::{SinkExt, StreamExt};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::codec::{Framed, LengthDelimitedCodec};

use crate::GalgameRecordWorker;

pub(super) async fn generate(
    State(worker): State<GalgameRecordWorker>,
    request: Request,
) -> Response {
    accept_worker_stream(
        request,
        |headers| worker.authorized(headers),
        |request| async move {
            Json::<WorkerEnvelope<RunGalgameAssetGenerationInput>>::from_request(request, &())
                .await
                .map(|Json(request)| request)
                .map_err(IntoResponse::into_response)
        },
        {
            let worker = worker.clone();
            move |request: WorkerEnvelope<RunGalgameAssetGenerationInput>, stream| async move {
                let (identity, input) = request.replace_payload(());
                let mut host = StreamHost(worker_frames(stream));
                let result = async {
                    identity.validate_worker_command(
                        GALGAME_ASSET_GENERATE_OPERATION,
                        GALGAME_RECORD_WORKER_ID,
                        "Galgame record worker",
                    )?;
                    let user_id = identity.principal.require_user_id()?;
                    identity.require_project_scope(input.project_id)?;
                    worker
                        .run_asset_generation(&mut host, user_id, input)
                        .await
                        .map_err(map_app_error)
                }
                .await;
                let response = match result {
                    Ok(output) => WorkerResponse::completed_for(&identity, output),
                    Err(error) => WorkerResponse::failed_for(&identity, error.into()),
                };
                if let Err(error) = host.send(GalgameAssetWorkerFrame::Result(response)).await {
                    tracing::debug!(%error, "Galgame 素材生成连接结束");
                }
            }
        },
    )
    .await
}

struct StreamHost<S>(Framed<S, LengthDelimitedCodec>);

impl<S: AsyncRead + AsyncWrite + Unpin> StreamHost<S> {
    async fn send(&mut self, frame: GalgameAssetWorkerFrame) -> Result<(), AppError> {
        self.0.send(serde_json::to_vec(&frame)?.into()).await?;
        Ok(())
    }

    async fn exchange<T: DeserializeOwned>(
        &mut self,
        frame: GalgameAssetWorkerFrame,
    ) -> Result<T, AppError> {
        self.send(frame).await?;
        let frame = self.0.next().await.ok_or(AppError::Cancelled)??;
        serde_json::from_slice::<Result<T, String>>(&frame)?.map_err(|operation| {
            AppError::InvalidState {
                current: "galgame_asset_generation_host".into(),
                operation,
            }
        })
    }
}

#[async_trait::async_trait]
impl<S: AsyncRead + AsyncWrite + Unpin + Send> GalgameAssetGenerationHostPort for StreamHost<S> {
    async fn render_image_prompt(
        &mut self,
        target_kind: GalgameGenerationTargetKind,
        variables: HashMap<String, Value>,
    ) -> Result<String, AppError> {
        self.exchange(GalgameAssetWorkerFrame::RenderPrompt {
            target_kind,
            variables,
        })
        .await
    }

    async fn generate_visual_image(
        &mut self,
        input: GenerateGalgameImageInput,
    ) -> Result<i64, AppError> {
        self.exchange(GalgameAssetWorkerFrame::GenerateVisual(input))
            .await
    }

    async fn generate_portrait_image(
        &mut self,
        generation_spec_id: i64,
        input: GeneratePortraitInput,
    ) -> Result<i64, AppError> {
        self.exchange(GalgameAssetWorkerFrame::GeneratePortrait {
            generation_spec_id,
            input,
        })
        .await
    }
}
