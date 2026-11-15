//! Test-only access to the production search/fusion/formatting implementation.

use a4n_rag_core::vector_store::{SearchResult, VectorStore};
use a4n_rag_core::{fusion::fuse_weighted_rag_results, validation::validate_query_vectors};
use serde_json::{Value, json};

use super::{PreparedGenerationRagSearch, formatting::format_generation_rag_context};

pub(crate) async fn search(
    store: &dyn VectorStore,
    mut prepared: PreparedGenerationRagSearch,
    mut vectors: Vec<Vec<f32>>,
    method: &str,
) -> Result<Value, String> {
    validate_query_vectors(
        &vectors,
        prepared.queries.len(),
        prepared.embedding_identity.dimension,
    )
    .map_err(|error| error.to_string())?;
    if matches!(method, "B1" | "B2" | "A_single") {
        prepared.queries.truncate(1);
        vectors.truncate(1);
    }
    if matches!(method, "B1" | "B2" | "A_raw") {
        prepared.filter.data_types = Some(vec!["chapter".into()]);
    }
    if method == "A_raw" {
        let mut retained = Vec::new();
        for (query, vector) in prepared.queries.into_iter().zip(vectors) {
            if !query.text.starts_with("伏笔:") {
                retained.push((query, vector));
            }
        }
        (prepared.queries, vectors) = retained.into_iter().unzip();
    }
    let mut batches: Vec<(f32, Vec<SearchResult>)> = Vec::new();
    for (query, vector) in prepared.queries.iter().zip(vectors) {
        let rows = if method == "B1" {
            store
                .query(
                    &prepared.project_id.to_string(),
                    vector,
                    24,
                    Some(prepared.filter.clone()),
                )
                .await
        } else {
            store
                .hybrid_search(
                    &prepared.project_id.to_string(),
                    &query.text,
                    vector,
                    24,
                    Some(prepared.filter.clone()),
                )
                .await
        }
        .map_err(|error| error.to_string())?;
        batches.push((query.weight, rows));
    }
    let raw = serde_json::to_value(&batches).map_err(|error| error.to_string())?;
    let results = if matches!(method, "B1" | "B2") {
        batches
            .into_iter()
            .next()
            .map(|(_, results)| results)
            .unwrap_or_default()
    } else if method == "A_time" {
        fuse_weighted_rag_results(batches, |_| 1.0)
    } else {
        super::fusion::fuse_generation_rag_results(batches, prepared.chapter_number)
    };
    let context = format_generation_rag_context(&results, prepared.chapter_number);
    Ok(json!({"batches": raw, "ranked": results, "context": context}))
}

pub(crate) fn replay(batches: Vec<(f32, Vec<SearchResult>)>, chapter: i32) -> Value {
    let results = super::fusion::fuse_generation_rag_results(batches, chapter);
    json!({"context": format_generation_rag_context(&results, chapter), "ranked": results})
}

#[tokio::test]
async fn vector_baseline_keeps_similarity_order_and_temporal_ablation_changes_only_fusion() {
    use super::query::GenerationRagQuery;
    use a4n_embedding_provider_contract::EmbeddingModelIdentity;
    use a4n_rag_core::{
        memory_store::MemoryVectorStore,
        vector_store::{EmbeddingRecord, SearchFilter},
    };

    let store = MemoryVectorStore::new();
    store
        .add_embeddings(
            "9",
            vec![
                EmbeddingRecord {
                    id: "older".into(),
                    embedding: vec![1.0, 0.0],
                    content: "钥匙保管".into(),
                    metadata: json!({"chapter_number": 1, "data_type": "chapter", "title": "旧事"}),
                },
                EmbeddingRecord {
                    id: "recent".into(),
                    embedding: vec![0.9, 0.1],
                    content: "钥匙保管".into(),
                    metadata: json!({"chapter_number": 7, "data_type": "chapter", "title": "新事"}),
                },
            ],
        )
        .await
        .unwrap();
    let prepared = || PreparedGenerationRagSearch {
        project_id: 9,
        chapter_number: 8,
        queries: vec![GenerationRagQuery {
            text: "钥匙保管".into(),
            weight: 1.0,
        }],
        filter: SearchFilter {
            equals: None,
            chapter_range: Some((1, 7)),
            data_types: None,
        },
        embedding_identity: EmbeddingModelIdentity {
            backend: "test".into(),
            model: "test".into(),
            dimension: 2,
        },
    };
    let baseline = search(&store, prepared(), vec![vec![1.0, 0.0]], "B1")
        .await
        .unwrap();
    assert_eq!(baseline["ranked"][0]["id"], "older");
    let full = search(&store, prepared(), vec![vec![1.0, 0.0]], "M")
        .await
        .unwrap();
    let no_time = search(&store, prepared(), vec![vec![1.0, 0.0]], "A_time")
        .await
        .unwrap();
    assert_eq!(full["ranked"][0]["id"], "recent");
    assert_eq!(no_time["ranked"][0]["id"], "older");
    assert!(
        search(&store, prepared(), vec![vec![1.0]], "M")
            .await
            .is_err()
    );
}
