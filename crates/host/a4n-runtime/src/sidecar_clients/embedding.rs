mod contracts;
mod download;
mod provider;

pub(crate) use contracts::embedding_package;
pub(crate) use download::{
    delete_embedding_model, download_embedding_model_events, embedding_model_download_info,
    list_embedding_models, prepare_embedding_connectivity_test, test_embedding_config_via_sidecar,
};
pub(crate) use provider::create_embedding_provider;

#[cfg(test)]
mod tests;
