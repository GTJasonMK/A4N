use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde_json::Value;

use super::{
    CanvasGraphRecordDocument, CanvasNodeRecord, CanvasNodeRefKind, CanvasTextAssetRecord,
    canvas_config_i64,
};
use crate::source_text_hash;

pub const CANVAS_TEXT_ASSET_SNAPSHOT_KEY: &str = "canvas_text_asset_snapshot";

pub fn source_canvas_text_asset_id(node: &CanvasNodeRecord) -> Result<Option<i64>, String> {
    if let Some(id) = node
        .ref_type
        .as_deref()
        .filter(|value| *value == CanvasNodeRefKind::CanvasTextAsset.as_str())
        .and(node.ref_id)
    {
        return Ok(Some(id));
    }
    canvas_config_i64(&node.config_json, "canvas_text_asset_id")
}

pub fn canvas_source_snapshot_node_ids(
    document: &CanvasGraphRecordDocument,
    target_node_id: Option<i64>,
) -> Result<BTreeSet<i64>, String> {
    let Some(target_node_id) = target_node_id else {
        return Ok(document.nodes.iter().map(|node| node.id).collect());
    };
    if !document.nodes.iter().any(|node| node.id == target_node_id) {
        return Err(format!("画布节点不存在: {target_node_id}"));
    }
    let mut incoming = BTreeMap::<i64, Vec<i64>>::new();
    for edge in &document.edges {
        incoming
            .entry(edge.target_node_id)
            .or_default()
            .push(edge.source_node_id);
    }
    let mut visited = BTreeSet::new();
    let mut pending = VecDeque::from([target_node_id]);
    while let Some(node_id) = pending.pop_front() {
        if visited.insert(node_id) {
            pending.extend(incoming.get(&node_id).into_iter().flatten().copied());
        }
    }
    Ok(visited)
}

pub fn validate_canvas_text_asset_snapshot(
    snapshot: Option<&Value>,
    document: &CanvasGraphRecordDocument,
    node_ids: &BTreeSet<i64>,
) -> Result<Vec<CanvasTextAssetRecord>, String> {
    let required_asset_ids = referenced_canvas_text_asset_ids(document, node_ids)?;
    let Some(snapshot) = snapshot else {
        if required_asset_ids.is_empty() {
            return Ok(Vec::new());
        }
        return Err("该画布运行缺少不可变文本素材快照，无法安全续跑；请重新运行工作流".to_string());
    };

    let assets = serde_json::from_value::<Vec<CanvasTextAssetRecord>>(snapshot.clone())
        .map_err(|error| format!("画布工作流文本素材快照无效: {error}"))?;
    let mut assets_by_id = BTreeMap::new();
    for mut asset in assets {
        if asset.id <= 0
            || asset.project_id != document.graph.project_id
            || !is_canvas_text_asset_version_valid(&asset)
        {
            return Err(format!(
                "画布工作流文本素材快照字段无效: asset_id={}",
                asset.id
            ));
        }
        asset.versions.clear();
        if assets_by_id.insert(asset.id, asset).is_some() {
            return Err("画布工作流文本素材快照包含重复素材".to_string());
        }
    }
    for asset_id in required_asset_ids {
        if !assets_by_id.contains_key(&asset_id) {
            return Err(format!("画布工作流文本素材快照缺少引用素材: {asset_id}"));
        }
    }
    Ok(assets_by_id.into_values().collect())
}

pub fn is_canvas_text_asset_version_valid(asset: &CanvasTextAssetRecord) -> bool {
    asset.current_version > 0
        && !asset.content.trim().is_empty()
        && asset.content_hash == source_text_hash(&asset.content)
}

pub fn referenced_canvas_text_asset_ids(
    document: &CanvasGraphRecordDocument,
    node_ids: &BTreeSet<i64>,
) -> Result<BTreeSet<i64>, String> {
    let mut asset_ids = BTreeSet::new();
    for node in document
        .nodes
        .iter()
        .filter(|node| node_ids.contains(&node.id))
    {
        if let Some(asset_id) = source_canvas_text_asset_id(node)? {
            if asset_id <= 0 {
                return Err(format!(
                    "画布节点 {} 引用了无效的文本素材编号: {asset_id}",
                    node.id
                ));
            }
            asset_ids.insert(asset_id);
        }
    }
    Ok(asset_ids)
}
