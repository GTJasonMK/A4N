use std::collections::{BTreeMap, VecDeque};

use crate::canvas::CanvasDbError;

#[cfg(any(feature = "canvas-storage", test))]
use super::super::types::CanvasGraphRecordInput;
use a4n_domain::canvas::CanvasGraphRecordDocument;

pub fn validate_canvas_record_document_is_dag(
    document: &CanvasGraphRecordDocument,
) -> Result<(), CanvasDbError> {
    canvas_record_topological_node_ids(document).map(drop)
}

pub fn canvas_record_topological_node_ids(
    document: &CanvasGraphRecordDocument,
) -> Result<Vec<i64>, CanvasDbError> {
    let mut indegree = BTreeMap::<i64, usize>::new();
    let mut outgoing = BTreeMap::<i64, Vec<i64>>::new();
    for node in &document.nodes {
        indegree.insert(node.id, 0);
        outgoing.insert(node.id, Vec::new());
    }
    for edge in &document.edges {
        let targets = outgoing.get_mut(&edge.source_node_id).ok_or_else(|| {
            CanvasDbError::InvalidArgument(format!(
                "画布连线引用不存在的源节点: {}",
                edge.source_node_id
            ))
        })?;
        let indegree = indegree.get_mut(&edge.target_node_id).ok_or_else(|| {
            CanvasDbError::InvalidArgument(format!(
                "画布连线引用不存在的目标节点: {}",
                edge.target_node_id
            ))
        })?;
        *indegree += 1;
        targets.push(edge.target_node_id);
    }
    topological_order(indegree, outgoing)
}

#[cfg(any(feature = "canvas-storage", test))]
pub(super) fn validate_canvas_graph_record_is_dag(
    input: &CanvasGraphRecordInput,
) -> Result<(), CanvasDbError> {
    let mut indegree = BTreeMap::<String, usize>::new();
    let mut outgoing = BTreeMap::<String, Vec<String>>::new();
    for node in &input.nodes {
        let client_id = node.client_id.trim().to_string();
        indegree.insert(client_id.clone(), 0);
        outgoing.insert(client_id, Vec::new());
    }
    for edge in &input.edges {
        let source = edge.source_client_id.trim().to_string();
        let target = edge.target_client_id.trim().to_string();
        if let Some(value) = indegree.get_mut(&target) {
            *value += 1;
        }
        outgoing.entry(source).or_default().push(target);
    }
    topological_order(indegree, outgoing).map(drop)
}

fn topological_order<T>(
    mut indegree: BTreeMap<T, usize>,
    outgoing: BTreeMap<T, Vec<T>>,
) -> Result<Vec<T>, CanvasDbError>
where
    T: Clone + Ord,
{
    let mut queue = indegree
        .iter()
        .filter(|(_, degree)| **degree == 0)
        .map(|(node, _)| node.clone())
        .collect::<VecDeque<_>>();
    let mut order = Vec::with_capacity(indegree.len());
    while let Some(node) = queue.pop_front() {
        for target in outgoing.get(&node).into_iter().flatten() {
            if let Some(degree) = indegree.get_mut(target) {
                *degree -= 1;
                if *degree == 0 {
                    queue.push_back(target.clone());
                }
            }
        }
        order.push(node);
    }
    if order.len() != indegree.len() {
        return Err(CanvasDbError::InvalidArgument(
            "画布暂只支持有向无环图，当前连线存在环路".to_string(),
        ));
    }
    Ok(order)
}
