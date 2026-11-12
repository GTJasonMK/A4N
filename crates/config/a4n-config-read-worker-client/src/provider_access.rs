use a4n_api_contract::provider_catalog::*;
use a4n_config_read_worker_contract::*;

impl ConfigReadWorkerClient {
    async fn user_command<I: serde::Serialize, O: serde::de::DeserializeOwned>(
        &self, user_id: i64, operation: &str, input: I,
    ) -> Result<O, AppError> {
        self.command(a4n_worker_client::user_principal(user_id)?, operation, input).await
    }
}
