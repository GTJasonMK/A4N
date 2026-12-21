use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use a4n_domain::galgame::{
    GALGAME_RUNTIME_MAX_STEPS, GALGAME_STORY_GRAPH_SCHEMA_VERSION, GalgameLineType, StoryEdgeKind,
    StoryExpression, StoryGraph, StoryNodeKind, StorySourceRef, StoryStateOperation,
    StoryStateVariable, StoryValue,
};

pub fn validate_story_graph(graph: &StoryGraph) -> Result<(), String> {
    if graph.schema_version != GALGAME_STORY_GRAPH_SCHEMA_VERSION {
        return Err(format!(
            "schema_version 必须是 {GALGAME_STORY_GRAPH_SCHEMA_VERSION}"
        ));
    }
    if graph.id.trim().is_empty() || graph.project_id <= 0 || graph.source_snapshot_id <= 0 {
        return Err("图身份和来源快照必须有效".into());
    }
    if graph.revision <= 0 {
        return Err("revision 必须大于 0".into());
    }
    let nodes = unique_ids(graph.nodes.iter().map(|node| node.id.as_str()), "节点")?;
    let edges = unique_ids(graph.edges.iter().map(|edge| edge.id.as_str()), "边")?;
    let terminals = unique_ids(
        graph.terminal_node_ids.iter().map(String::as_str),
        "终止节点",
    )?;
    if !nodes.contains(&graph.entry_node_id) {
        return Err("entry_node_id 不存在".into());
    }
    validate_state_variables(&graph.state_variables)?;
    let variable_kinds = state_variable_kinds(graph);
    let node_by_id = graph
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect::<HashMap<_, _>>();
    let mut outgoing_counts = HashMap::<&str, usize>::new();
    let mut incoming_counts = HashMap::<&str, usize>::new();
    let mut adjacency = HashMap::<&str, Vec<(&str, StoryEdgeKind)>>::new();
    let mut narrative_line_ids = HashSet::new();
    for node in &graph.nodes {
        if node.id.trim().is_empty() || node.title.trim().is_empty() {
            return Err("节点 id 和 title 不能为空".into());
        }
        if let Some(source) = &node.primary_source {
            validate_source(source)?;
        }
        for source in &node.source_refs {
            validate_source(source)?;
        }
        for source in node.primary_source.iter().chain(node.source_refs.iter()) {
            if source.source_snapshot_id != graph.source_snapshot_id {
                return Err(format!("节点来源快照与图不一致: {}", node.id));
            }
        }
        validate_state_snapshot(&node.state_before, &variable_kinds)?;
        validate_state_snapshot(&node.state_after, &variable_kinds)?;
        validate_operations(&node.state_operations, &variable_kinds)?;
        unique_ids(node.lines.iter().map(|line| line.id.as_str()), "叙事行")?;
        for line in &node.lines {
            if !narrative_line_ids.insert(line.id.as_str()) {
                return Err(format!("叙事行 id 必须在整张图中唯一: {}", line.id));
            }
            if GalgameLineType::parse(&line.line_type).is_none() {
                return Err(format!("叙事行类型无效: {}", line.line_type));
            }
            if line
                .speaker_profile_id
                .is_some_and(|profile_id| profile_id <= 0)
            {
                return Err(format!("叙事行角色档案 id 必须为正整数: {}", line.id));
            }
        }
        let line_orders = node
            .lines
            .iter()
            .map(|line| line.display_order)
            .collect::<HashSet<_>>();
        if node.lines.iter().any(|line| line.display_order < 0)
            || line_orders.len() != node.lines.len()
        {
            return Err(format!("节点台词顺序不能小于 0: {}", node.id));
        }
    }
    for edge in &graph.edges {
        if !nodes.contains(&edge.from_node_id) || !nodes.contains(&edge.to_node_id) {
            return Err(format!("边引用了不存在的节点: {}", edge.id));
        }
        if edge.from_port.trim().is_empty()
            || edge.to_port.trim().is_empty()
            || edge.display_order < 0
        {
            return Err(format!("边端口或顺序无效: {}", edge.id));
        }
        if edge.from_node_id == edge.to_node_id && edge.kind != StoryEdgeKind::LoopBack {
            return Err(format!("只有 loop_back 边可以自环: {}", edge.id));
        }
        validate_boolean_expression(edge.guard.as_ref(), &variable_kinds)?;
        validate_operations(&edge.state_operations, &variable_kinds)?;
        *outgoing_counts
            .entry(edge.from_node_id.as_str())
            .or_default() += 1;
        *incoming_counts.entry(edge.to_node_id.as_str()).or_default() += 1;
        adjacency
            .entry(edge.from_node_id.as_str())
            .or_default()
            .push((edge.to_node_id.as_str(), edge.kind));
    }
    let branch_ids = unique_ids(
        graph.branch_groups.iter().map(|group| group.id.as_str()),
        "分叉组",
    )?;
    let mut branch_edge_ids = HashSet::new();
    let mut branch_fork_ids = HashSet::new();
    for branch in &graph.branch_groups {
        let Some(fork) = node_by_id.get(branch.fork_node_id.as_str()) else {
            return Err(format!("分叉组引用了不存在的 fork 节点: {}", branch.id));
        };
        if !matches!(fork.kind, StoryNodeKind::Fork | StoryNodeKind::Choice) {
            return Err(format!("分叉组来源必须是 fork/choice 节点: {}", branch.id));
        }
        if !branch_fork_ids.insert(branch.fork_node_id.as_str()) {
            return Err(format!(
                "每个分叉节点只能有一个分叉组: {}",
                branch.fork_node_id
            ));
        }
        if branch.options.len() < 2 {
            return Err(format!("分叉组至少需要两个选项: {}", branch.id));
        }
        unique_ids(
            branch.options.iter().map(|option| option.id.as_str()),
            "分支选项",
        )?;
        for option in &branch.options {
            let Some(edge) = graph.edges.iter().find(|edge| edge.id == option.edge_id) else {
                return Err(format!("分支选项引用了不存在的边: {}", option.id));
            };
            if edge.kind != StoryEdgeKind::Choice
                || edge.from_node_id != branch.fork_node_id
                || edge.branch_group_id.as_deref() != Some(branch.id.as_str())
            {
                return Err(format!("分支选项与 Choice 边不一致: {}", option.id));
            }
            if !branch_edge_ids.insert(option.edge_id.as_str()) {
                return Err(format!("Choice 边被多个分支选项引用: {}", option.edge_id));
            }
            if option.label.trim().is_empty() {
                return Err(format!("分支选项文本不能为空: {}", option.id));
            }
            validate_boolean_expression(option.condition.as_ref(), &variable_kinds)?;
            validate_operations(&option.state_operations, &variable_kinds)?;
        }
        if let Some(join) = &branch.join_node_id
            && !node_by_id
                .get(join.as_str())
                .is_some_and(|node| node.kind == StoryNodeKind::Join)
        {
            return Err(format!(
                "分叉组 join_node_id 必须引用 Join 节点: {}",
                branch.id
            ));
        }
    }
    for edge in &graph.edges {
        match edge.kind {
            StoryEdgeKind::Choice => {
                let Some(group_id) = edge.branch_group_id.as_deref() else {
                    return Err(format!("Choice 边缺少分叉组: {}", edge.id));
                };
                if !branch_ids.contains(group_id) || !branch_edge_ids.contains(edge.id.as_str()) {
                    return Err(format!("Choice 边未被对应分叉组选项引用: {}", edge.id));
                }
            }
            _ if edge.branch_group_id.is_some() => {
                return Err(format!("非 Choice 边不能引用分叉组: {}", edge.id));
            }
            _ => {}
        }
    }
    for node in &graph.nodes {
        if matches!(node.kind, StoryNodeKind::Fork | StoryNodeKind::Choice)
            && !graph
                .branch_groups
                .iter()
                .any(|group| group.fork_node_id == node.id)
        {
            return Err(format!("Fork/Choice 节点缺少显式分叉组: {}", node.id));
        }
    }
    unique_ids(
        graph.loop_groups.iter().map(|group| group.id.as_str()),
        "循环组",
    )?;
    let declared_loop_edges = graph
        .loop_groups
        .iter()
        .map(|group| group.back_edge_id.as_str())
        .collect::<HashSet<_>>();
    for edge in graph
        .edges
        .iter()
        .filter(|edge| edge.kind == StoryEdgeKind::LoopBack)
    {
        if !declared_loop_edges.contains(edge.id.as_str()) {
            return Err(format!("loop_back 边未归属任何 LoopGroup: {}", edge.id));
        }
    }
    let mut declared_loop_edge_ids = HashSet::new();
    for group in &graph.loop_groups {
        for (name, node_id) in [
            ("entry_node_id", &group.entry_node_id),
            ("body_exit_node_id", &group.body_exit_node_id),
            ("back_to_node_id", &group.back_to_node_id),
            ("exit_node_id", &group.exit_node_id),
        ] {
            if !nodes.contains(node_id) {
                return Err(format!("循环组 {name} 不存在: {}", group.id));
            }
        }
        if !edges.contains(&group.back_edge_id) {
            return Err(format!("循环组 back_edge 不存在: {}", group.id));
        }
        if !declared_loop_edge_ids.insert(group.back_edge_id.as_str()) {
            return Err(format!(
                "loop_back 边重复归属循环组: {}",
                group.back_edge_id
            ));
        }
        let back_edge = graph
            .edges
            .iter()
            .find(|edge| edge.id == group.back_edge_id)
            .expect("checked above");
        if back_edge.kind != StoryEdgeKind::LoopBack
            || back_edge.from_node_id != group.body_exit_node_id
            || back_edge.to_node_id != group.back_to_node_id
            || group.back_to_node_id != group.entry_node_id
        {
            return Err(format!("循环组 back_edge 与循环边界不一致: {}", group.id));
        }
        if !graph.edges.iter().any(|edge| {
            edge.from_node_id == group.body_exit_node_id
                && edge.to_node_id == group.exit_node_id
                && edge.kind != StoryEdgeKind::LoopBack
        }) {
            return Err(format!(
                "循环组 body_exit 必须能连接到 exit_node: {}",
                group.id
            ));
        }
        if !graph.edges.iter().any(|edge| {
            edge.from_node_id == group.entry_node_id
                && edge.to_node_id == group.body_exit_node_id
                && edge.kind != StoryEdgeKind::LoopBack
        }) {
            return Err(format!("循环组 entry 必须连接到 body_exit: {}", group.id));
        }
        if node_by_id[group.entry_node_id.as_str()].kind != StoryNodeKind::LoopEntry
            || node_by_id[group.exit_node_id.as_str()].kind != StoryNodeKind::LoopExit
        {
            return Err(format!(
                "循环组必须使用 LoopEntry 和 LoopExit 节点: {}",
                group.id
            ));
        }
        if group
            .max_iterations
            .is_none_or(|limit| !(1..=GALGAME_RUNTIME_MAX_STEPS).contains(&limit))
        {
            return Err(format!(
                "循环组 max_iterations 必须在 1..={GALGAME_RUNTIME_MAX_STEPS} 范围内: {}",
                group.id,
            ));
        }
        validate_boolean_expression(Some(&group.guard), &variable_kinds)?;
        validate_operations(&group.state_operations, &variable_kinds)?;
    }
    for node in &graph.nodes {
        if (node.kind == StoryNodeKind::LoopEntry
            && !graph
                .loop_groups
                .iter()
                .any(|group| group.entry_node_id == node.id))
            || (node.kind == StoryNodeKind::LoopExit
                && !graph
                    .loop_groups
                    .iter()
                    .any(|group| group.exit_node_id == node.id))
        {
            return Err(format!("循环边界节点必须属于 LoopGroup: {}", node.id));
        }
        let outgoing = outgoing_counts
            .get(node.id.as_str())
            .copied()
            .unwrap_or_default();
        let incoming = incoming_counts
            .get(node.id.as_str())
            .copied()
            .unwrap_or_default();
        let outgoing_edges = graph.outgoing_edges(&node.id);
        let incoming_edges = graph
            .edges
            .iter()
            .filter(|edge| edge.to_node_id == node.id)
            .collect::<Vec<_>>();
        let is_entry = node.id == graph.entry_node_id;
        if (node.kind == StoryNodeKind::Terminal) != (outgoing == 0) {
            return Err(format!(
                "只有无输出节点可以是 Terminal，且所有终点必须显式标记: {}",
                node.id
            ));
        }
        match node.kind {
            StoryNodeKind::Terminal => {
                let expected_inputs = if is_entry { 0 } else { 1 };
                if incoming != expected_inputs {
                    return Err(format!("终止节点必须只有一个输入: {}", node.id));
                }
            }
            StoryNodeKind::Fork | StoryNodeKind::Choice => {
                let option_count = graph
                    .branch_groups
                    .iter()
                    .find(|group| group.fork_node_id == node.id)
                    .map_or(0, |group| group.options.len());
                let expected_inputs = if is_entry { 0 } else { 1 };
                if incoming != expected_inputs
                    || outgoing != option_count
                    || outgoing_edges
                        .iter()
                        .any(|edge| edge.kind != StoryEdgeKind::Choice)
                {
                    return Err(format!(
                        "分叉节点必须有至多一个输入，且所有输出都属于显式分支组: {}",
                        node.id
                    ));
                }
            }
            StoryNodeKind::Join => {
                if is_entry || incoming < 2 || outgoing != 1 {
                    return Err(format!(
                        "Join 节点必须有至少两个输入、一个输出，且不能是入口: {}",
                        node.id
                    ));
                }
            }
            StoryNodeKind::LoopEntry => {
                let loop_back_inputs = incoming_edges
                    .iter()
                    .filter(|edge| edge.kind == StoryEdgeKind::LoopBack)
                    .count();
                let expected_inputs = if is_entry { 1 } else { 2 };
                if incoming != expected_inputs || loop_back_inputs != 1 || outgoing != 1 {
                    return Err(format!(
                        "LoopEntry 必须有一个循环回边、一个循环体输出和至多一个外部输入: {}",
                        node.id
                    ));
                }
            }
            StoryNodeKind::LoopExit => {
                if is_entry || incoming != 1 || outgoing != 1 {
                    return Err(format!("LoopExit 必须有一个输入和一个输出: {}", node.id));
                }
            }
            StoryNodeKind::Narrative | StoryNodeKind::ChapterBoundary => {
                let body_exit = graph
                    .loop_groups
                    .iter()
                    .find(|group| group.body_exit_node_id == node.id);
                let expected_outgoing = if body_exit.is_some() { 2 } else { 1 };
                let expected_inputs = if is_entry { 0 } else { 1 };
                if incoming != expected_inputs || outgoing != expected_outgoing {
                    return Err(format!(
                        "普通节点必须单进单出；循环体出口必须单进、双出: {}",
                        node.id
                    ));
                }
                if let Some(group) = body_exit {
                    let has_back_edge = outgoing_edges
                        .iter()
                        .any(|edge| edge.id == group.back_edge_id);
                    let has_exit_edge = outgoing_edges.iter().any(|edge| {
                        edge.to_node_id == group.exit_node_id
                            && edge.kind != StoryEdgeKind::LoopBack
                    });
                    if !has_back_edge || !has_exit_edge {
                        return Err(format!(
                            "循环体出口必须连接循环回边和 LoopExit: {}",
                            node.id
                        ));
                    }
                }
            }
        }
    }
    let actual_terminals = graph
        .nodes
        .iter()
        .filter(|node| node.kind == StoryNodeKind::Terminal)
        .map(|node| node.id.as_str())
        .collect::<HashSet<_>>();
    if actual_terminals.len() != terminals.len()
        || !actual_terminals
            .iter()
            .all(|node_id| terminals.contains(*node_id))
    {
        return Err("terminal_node_ids 必须完整且只包含 Terminal 节点".into());
    }
    reject_unmarked_cycles(&adjacency)?;
    let mut reachable = HashSet::new();
    let mut pending = vec![graph.entry_node_id.as_str()];
    while let Some(node_id) = pending.pop() {
        if !reachable.insert(node_id) {
            continue;
        }
        pending.extend(
            adjacency
                .get(node_id)
                .into_iter()
                .flatten()
                .map(|(next, _)| *next),
        );
    }
    if reachable.len() != graph.nodes.len() {
        return Err("存在从 entry_node_id 不可达的节点".into());
    }
    Ok(())
}

fn validate_source(source: &StorySourceRef) -> Result<(), String> {
    for (name, value) in [
        ("root_project_id", source.root_project_id),
        ("source_snapshot_id", source.source_snapshot_id),
        (
            "source_snapshot_chapter_id",
            source.source_snapshot_chapter_id,
        ),
    ] {
        if value <= 0 {
            return Err(format!("{name} 必须大于 0"));
        }
    }
    if let Some(source_chapter_id) = source.source_chapter_id
        && source_chapter_id <= 0
    {
        return Err("source_chapter_id 必须大于 0".into());
    }
    if source.source_span_ids.iter().any(|id| id.trim().is_empty()) {
        return Err("source_span_ids 不能包含空值".into());
    }
    Ok(())
}

fn unique_ids<'a, I>(ids: I, label: &str) -> Result<HashSet<String>, String>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut result = HashSet::new();
    for id in ids {
        if id.trim().is_empty() || !result.insert(id.to_string()) {
            return Err(format!("{label} id 不能为空且不能重复: {id}"));
        }
    }
    Ok(result)
}

fn validate_state_variables(variables: &[StoryStateVariable]) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    for variable in variables {
        if variable.key.trim().is_empty() || !ids.insert(&variable.key) {
            return Err(format!("状态变量 key 不能为空且不能重复: {}", variable.key));
        }
        if variable.default_value.kind() != variable.value_kind {
            return Err(format!(
                "状态变量默认值类型不匹配: key={}, expected={}, actual={}",
                variable.key,
                variable.value_kind,
                variable.default_value.kind()
            ));
        }
    }
    Ok(())
}

fn validate_state_snapshot(
    snapshot: &BTreeMap<String, StoryValue>,
    variables: &HashMap<&str, &str>,
) -> Result<(), String> {
    for (key, value) in snapshot {
        let Some(expected_kind) = variables.get(key.as_str()) else {
            return Err(format!("节点状态快照引用未声明变量: {key}"));
        };
        if *expected_kind != value.kind() {
            return Err(format!(
                "节点状态快照类型不匹配: key={key}, expected={expected_kind}, actual={}",
                value.kind()
            ));
        }
    }
    Ok(())
}

fn validate_boolean_expression(
    expression: Option<&StoryExpression>,
    variables: &HashMap<&str, &str>,
) -> Result<(), String> {
    let Some(expression) = expression else {
        return Ok(());
    };
    if expression_kind(expression, variables)? != "bool" {
        return Err("条件表达式必须返回 bool".into());
    }
    Ok(())
}

fn expression_kind<'a>(
    expression: &'a StoryExpression,
    variables: &'a HashMap<&str, &str>,
) -> Result<&'a str, String> {
    match expression {
        StoryExpression::True | StoryExpression::False => Ok("bool"),
        StoryExpression::HasKnowledge(key) => {
            if key.trim().is_empty() {
                return Err("HasKnowledge 的 key 不能为空".into());
            }
            Ok("bool")
        }
        StoryExpression::Constant(value) => Ok(value.kind()),
        StoryExpression::Variable(key) => variables
            .get(key.as_str())
            .copied()
            .ok_or_else(|| format!("表达式引用了未声明状态变量: {key}")),
        StoryExpression::Not(inner) => {
            require_expression_kind(inner, variables, "bool")?;
            Ok("bool")
        }
        StoryExpression::All(items) | StoryExpression::Any(items) => {
            for item in items {
                require_expression_kind(item, variables, "bool")?;
            }
            Ok("bool")
        }
        StoryExpression::Equals(left, right) | StoryExpression::NotEquals(left, right) => {
            let left_kind = expression_kind(left, variables)?;
            let right_kind = expression_kind(right, variables)?;
            if left_kind != right_kind {
                return Err(format!(
                    "相等比较的表达式类型不一致: left={left_kind}, right={right_kind}"
                ));
            }
            Ok("bool")
        }
        StoryExpression::GreaterThan(left, right) | StoryExpression::LessThan(left, right) => {
            require_expression_kind(left, variables, "int")?;
            require_expression_kind(right, variables, "int")?;
            Ok("bool")
        }
    }
}

fn require_expression_kind<'a>(
    expression: &'a StoryExpression,
    variables: &'a HashMap<&str, &str>,
    expected_kind: &str,
) -> Result<(), String> {
    let actual_kind = expression_kind(expression, variables)?;
    if actual_kind != expected_kind {
        return Err(format!(
            "表达式类型错误: expected={expected_kind}, actual={actual_kind}"
        ));
    }
    Ok(())
}

fn validate_operations(
    operations: &[StoryStateOperation],
    variables: &HashMap<&str, &str>,
) -> Result<(), String> {
    for operation in operations {
        let (key, expected_kind) = match operation {
            StoryStateOperation::Set { key, value } => (key, value.kind()),
            StoryStateOperation::Increment { key, .. } => (key, "int"),
            StoryStateOperation::AddKnowledge { key }
            | StoryStateOperation::RemoveKnowledge { key } => {
                if key.trim().is_empty() {
                    return Err("知识状态 key 不能为空".into());
                }
                continue;
            }
        };
        let Some(actual_kind) = variables.get(key.as_str()) else {
            return Err(format!("状态操作引用了未声明变量: {key}"));
        };
        if *actual_kind != expected_kind {
            return Err(format!(
                "状态操作类型不匹配: key={key}, expected={actual_kind}, actual={expected_kind}"
            ));
        }
    }
    Ok(())
}

fn state_variable_kinds(graph: &StoryGraph) -> HashMap<&str, &str> {
    graph
        .state_variables
        .iter()
        .map(|variable| (variable.key.as_str(), variable.value_kind.as_str()))
        .collect()
}

fn reject_unmarked_cycles(
    adjacency: &HashMap<&str, Vec<(&str, StoryEdgeKind)>>,
) -> Result<(), String> {
    fn visit<'a>(
        node: &'a str,
        adjacency: &HashMap<&'a str, Vec<(&'a str, StoryEdgeKind)>>,
        visiting: &mut HashSet<&'a str>,
        visited: &mut HashSet<&'a str>,
    ) -> Result<(), String> {
        if !visited.insert(node) {
            return Ok(());
        }
        visiting.insert(node);
        for (next, kind) in adjacency.get(node).into_iter().flatten() {
            if *kind == StoryEdgeKind::LoopBack {
                continue;
            }
            if visiting.contains(next) {
                return Err(format!("发现未声明 LoopGroup 的循环: {node} -> {next}"));
            }
            visit(next, adjacency, visiting, visited)?;
        }
        visiting.remove(node);
        Ok(())
    }

    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    for node in adjacency.keys() {
        visit(node, adjacency, &mut visiting, &mut visited)?;
    }
    Ok(())
}
