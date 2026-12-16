//! Embedding configuration and request metadata shared with the sidecar adapter.

mod contracts;
#[cfg(feature = "embedded-embedding")]
mod embedded;
#[cfg(feature = "embedded-embedding")]
mod factory;

pub(crate) use contracts::model_identity_from_config;
#[cfg(feature = "local-embedding")]
pub(crate) use contracts::resolve_fastembed_cache_dir;
pub(crate) use contracts::{positive_usize, required_text};
#[cfg(feature = "embedded-embedding")]
pub(crate) use embedded::DynamicEmbeddingProvider;
#[cfg(feature = "embedded-embedding")]
pub(crate) use factory::make_provider_from_model;

pub(crate) fn embedding_request_snapshot(
    model: &str,
    texts: &[String],
    batch_size: usize,
) -> Option<serde_json::Value> {
    if texts.is_empty() || batch_size == 0 {
        return None;
    }
    let requests = texts
        .chunks(batch_size)
        .map(|input| serde_json::json!({ "model": model, "input": input }))
        .collect::<Vec<_>>();
    if requests.len() == 1 {
        requests.into_iter().next()
    } else {
        Some(serde_json::json!({ "requests": requests }))
    }
}

#[cfg(test)]
mod tests;
