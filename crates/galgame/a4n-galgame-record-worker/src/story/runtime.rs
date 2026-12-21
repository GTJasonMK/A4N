//! Execution of story graph revisions already validated by the repository.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use a4n_domain::galgame::{
    GALGAME_RUNTIME_MAX_STEPS, StoryBranchOption, StoryEdge, StoryEdgeKind, StoryExpression,
    StoryGraph, StoryRuntimeState, StoryStateOperation, StoryValue,
};

pub(super) fn start(graph: &StoryGraph) -> Result<StoryRuntimeState, String> {
    let mut state = StoryRuntimeState {
        graph_id: graph.id.clone(),
        graph_revision: graph.revision,
        current_node_id: graph.entry_node_id.clone(),
        variables: graph
            .state_variables
            .iter()
            .map(|variable| (variable.key.clone(), variable.default_value.clone()))
            .collect(),
        player_knowledge: BTreeSet::new(),
        visited_counts: BTreeMap::from([(graph.entry_node_id.clone(), 1)]),
        loop_stack: Vec::new(),
        loop_iterations: BTreeMap::new(),
        step_index: 0,
    };
    let entry = graph
        .nodes
        .iter()
        .find(|node| node.id == graph.entry_node_id)
        .expect("graph validation checked entry node");
    apply_operations(
        &mut state.variables,
        &mut state.player_knowledge,
        &entry.state_operations,
    )?;
    Ok(state)
}

pub(super) fn available_edges<'a>(
    state: &StoryRuntimeState,
    graph: &'a StoryGraph,
) -> Result<Vec<&'a StoryEdge>, String> {
    ensure_graph(state, graph)?;
    Ok(graph
        .outgoing_edges(&state.current_node_id)
        .into_iter()
        .filter(|edge| edge_available(graph, edge, state))
        .collect())
}

pub(super) fn advance(
    state: &mut StoryRuntimeState,
    graph: &StoryGraph,
    edge_id: &str,
) -> Result<(), String> {
    let available = available_edges(state, graph)?;
    let edge = available
        .into_iter()
        .find(|edge| edge.id == edge_id)
        .ok_or_else(|| format!("边不可用或条件不满足: {edge_id}"))?;
    if state.step_index >= GALGAME_RUNTIME_MAX_STEPS {
        return Err(format!("运行步数超过上限: {GALGAME_RUNTIME_MAX_STEPS}"));
    }
    let mut next_state = state.clone();
    apply_operations(
        &mut next_state.variables,
        &mut next_state.player_knowledge,
        &edge.state_operations,
    )?;
    if let Some(option) = branch_option_for_edge(graph, &edge.id) {
        apply_operations(
            &mut next_state.variables,
            &mut next_state.player_knowledge,
            &option.state_operations,
        )?;
    }
    if edge.kind == StoryEdgeKind::LoopBack {
        let group = graph
            .loop_groups
            .iter()
            .find(|group| group.back_edge_id == edge.id)
            .expect("graph validation checked loop group");
        apply_operations(
            &mut next_state.variables,
            &mut next_state.player_knowledge,
            &group.state_operations,
        )?;
        *next_state
            .loop_iterations
            .entry(group.id.clone())
            .or_default() += 1;
        if next_state.loop_stack.last() != Some(&group.id) {
            next_state.loop_stack.push(group.id.clone());
        }
    }
    for group in &graph.loop_groups {
        if group.exit_node_id == edge.to_node_id && next_state.loop_stack.last() == Some(&group.id)
        {
            next_state.loop_stack.pop();
        }
    }
    next_state.current_node_id = edge.to_node_id.clone();
    next_state.step_index += 1;
    *next_state
        .visited_counts
        .entry(next_state.current_node_id.clone())
        .or_default() += 1;
    let target_node = graph
        .nodes
        .iter()
        .find(|node| node.id == next_state.current_node_id)
        .expect("graph validation checked edge target");
    apply_operations(
        &mut next_state.variables,
        &mut next_state.player_knowledge,
        &target_node.state_operations,
    )?;
    *state = next_state;
    Ok(())
}

fn ensure_graph(state: &StoryRuntimeState, graph: &StoryGraph) -> Result<(), String> {
    if state.graph_id != graph.id || state.graph_revision != graph.revision {
        return Err("运行状态所属图版本与当前图不一致".into());
    }
    if state.step_index > GALGAME_RUNTIME_MAX_STEPS {
        return Err(format!("运行状态步数超过上限: {}", state.step_index));
    }
    if !graph
        .nodes
        .iter()
        .any(|node| node.id == state.current_node_id)
    {
        return Err(format!("当前节点不存在: {}", state.current_node_id));
    }
    if state.variables.len() != graph.state_variables.len()
        || graph.state_variables.iter().any(|variable| {
            state
                .variables
                .get(&variable.key)
                .is_none_or(|value| value.kind() != variable.value_kind.as_str())
        })
    {
        return Err("运行状态包含缺失或类型不匹配的状态变量".into());
    }
    let node_ids = graph
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .collect::<HashSet<_>>();
    if state
        .visited_counts
        .iter()
        .any(|(node_id, count)| !node_ids.contains(node_id.as_str()) || *count == 0)
    {
        return Err("运行状态访问记录包含无效节点".into());
    }
    if state
        .visited_counts
        .get(&state.current_node_id)
        .is_none_or(|count| *count == 0)
        || state
            .player_knowledge
            .iter()
            .any(|key| key.trim().is_empty())
    {
        return Err("运行状态当前节点或知识状态无效".into());
    }
    let loop_ids = graph
        .loop_groups
        .iter()
        .map(|group| group.id.as_str())
        .collect::<HashSet<_>>();
    if state
        .loop_stack
        .iter()
        .any(|id| !loop_ids.contains(id.as_str()))
        || state.loop_iterations.iter().any(|(id, count)| {
            let Some(group) = graph.loop_groups.iter().find(|group| group.id == *id) else {
                return true;
            };
            *count == 0 || group.max_iterations.is_some_and(|limit| *count > limit)
        })
    {
        return Err("运行状态包含无效的循环记录".into());
    }
    Ok(())
}

fn loop_edge_allowed(graph: &StoryGraph, edge: &StoryEdge, state: &StoryRuntimeState) -> bool {
    if edge.kind != StoryEdgeKind::LoopBack {
        return true;
    }
    let Some(group) = graph
        .loop_groups
        .iter()
        .find(|group| group.back_edge_id == edge.id)
    else {
        return false;
    };
    if !expression_matches(Some(&group.guard), state) {
        return false;
    }
    group.max_iterations.is_none_or(|limit| {
        state
            .loop_iterations
            .get(&group.id)
            .copied()
            .unwrap_or_default()
            < limit
    })
}

fn edge_available(graph: &StoryGraph, edge: &StoryEdge, state: &StoryRuntimeState) -> bool {
    expression_matches(edge.guard.as_ref(), state)
        && loop_edge_allowed(graph, edge, state)
        && branch_option_for_edge(graph, &edge.id)
            .is_none_or(|option| expression_matches(option.condition.as_ref(), state))
}

fn branch_option_for_edge<'a>(
    graph: &'a StoryGraph,
    edge_id: &str,
) -> Option<&'a StoryBranchOption> {
    graph
        .branch_groups
        .iter()
        .flat_map(|group| &group.options)
        .find(|option| option.edge_id == edge_id)
}

fn expression_matches(expression: Option<&StoryExpression>, state: &StoryRuntimeState) -> bool {
    let Some(expression) = expression else {
        return true;
    };
    match expression {
        StoryExpression::True => true,
        StoryExpression::False => false,
        StoryExpression::Variable(key) => state
            .variables
            .get(key)
            .is_some_and(|value| matches!(value, StoryValue::Bool(true))),
        StoryExpression::Constant(StoryValue::Bool(value)) => *value,
        StoryExpression::Constant(_) => false,
        StoryExpression::Not(inner) => !expression_matches(Some(inner), state),
        StoryExpression::All(items) => items
            .iter()
            .all(|item| expression_matches(Some(item), state)),
        StoryExpression::Any(items) => items
            .iter()
            .any(|item| expression_matches(Some(item), state)),
        StoryExpression::HasKnowledge(key) => state.player_knowledge.contains(key),
        StoryExpression::Equals(left, right) => {
            evaluate_value(left, state) == evaluate_value(right, state)
        }
        StoryExpression::NotEquals(left, right) => {
            evaluate_value(left, state) != evaluate_value(right, state)
        }
        StoryExpression::GreaterThan(left, right) => compare_ints(left, right, state, |a, b| a > b),
        StoryExpression::LessThan(left, right) => compare_ints(left, right, state, |a, b| a < b),
    }
}

fn evaluate_value(expression: &StoryExpression, state: &StoryRuntimeState) -> Option<StoryValue> {
    match expression {
        StoryExpression::Variable(key) => state.variables.get(key).cloned(),
        StoryExpression::Constant(value) => Some(value.clone()),
        _ => None,
    }
}

fn compare_ints(
    left: &StoryExpression,
    right: &StoryExpression,
    state: &StoryRuntimeState,
    predicate: impl FnOnce(i64, i64) -> bool,
) -> bool {
    match (evaluate_value(left, state), evaluate_value(right, state)) {
        (Some(StoryValue::Int(left)), Some(StoryValue::Int(right))) => predicate(left, right),
        _ => false,
    }
}

fn apply_operations(
    variables: &mut BTreeMap<String, StoryValue>,
    knowledge: &mut BTreeSet<String>,
    operations: &[StoryStateOperation],
) -> Result<(), String> {
    for operation in operations {
        match operation {
            StoryStateOperation::Set { key, value } => {
                variables.insert(key.clone(), value.clone());
            }
            StoryStateOperation::Increment { key, amount } => {
                let Some(StoryValue::Int(value)) = variables.get_mut(key) else {
                    return Err(format!("无法递增非整数状态变量: {key}"));
                };
                *value = value
                    .checked_add(*amount)
                    .ok_or_else(|| format!("状态变量递增溢出: {key}"))?;
            }
            StoryStateOperation::AddKnowledge { key } => {
                knowledge.insert(key.clone());
            }
            StoryStateOperation::RemoveKnowledge { key } => {
                knowledge.remove(key);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
