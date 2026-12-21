use a4n_db::galgame::validate_story_graph;
use a4n_domain::galgame::{
    GALGAME_STORY_GRAPH_SCHEMA_VERSION, StoryBranchGroup, StoryLoopGroup, StoryNode, StoryNodeKind,
    StoryStateVariable,
};

use super::*;

fn initial_state(graph: &StoryGraph) -> StoryRuntimeState {
    validate_story_graph(graph).unwrap();
    start(graph).unwrap()
}

fn graph_with_loop() -> StoryGraph {
    StoryGraph {
        schema_version: GALGAME_STORY_GRAPH_SCHEMA_VERSION.into(),
        id: "graph-1".into(),
        project_id: 1,
        source_snapshot_id: 2,
        revision: 1,
        entry_node_id: "start".into(),
        terminal_node_ids: vec!["end".into()],
        nodes: vec![
            node("start", StoryNodeKind::Narrative),
            node("loop-entry", StoryNodeKind::LoopEntry),
            node("body", StoryNodeKind::Narrative),
            node("loop-exit", StoryNodeKind::LoopExit),
            node("end", StoryNodeKind::Terminal),
        ],
        edges: vec![
            edge("e1", "start", "loop-entry", StoryEdgeKind::Sequence),
            edge("e2", "loop-entry", "body", StoryEdgeKind::Sequence),
            edge("loop", "body", "loop-entry", StoryEdgeKind::LoopBack),
            edge("exit", "body", "loop-exit", StoryEdgeKind::Sequence),
            edge("finish", "loop-exit", "end", StoryEdgeKind::Sequence),
        ],
        branch_groups: Vec::new(),
        loop_groups: vec![StoryLoopGroup {
            id: "loop-1".into(),
            entry_node_id: "loop-entry".into(),
            body_exit_node_id: "body".into(),
            back_edge_id: "loop".into(),
            back_to_node_id: "loop-entry".into(),
            exit_node_id: "loop-exit".into(),
            guard: StoryExpression::True,
            state_operations: Vec::new(),
            max_iterations: Some(3),
        }],
        state_variables: Vec::new(),
    }
}

fn node(id: &str, kind: StoryNodeKind) -> StoryNode {
    StoryNode {
        id: id.into(),
        kind,
        title: id.into(),
        summary: id.into(),
        primary_source: None,
        source_refs: Vec::new(),
        lines: Vec::new(),
        state_before: BTreeMap::new(),
        state_after: BTreeMap::new(),
        state_operations: Vec::new(),
        media_intents: Vec::new(),
        layout_x: 0.0,
        layout_y: 0.0,
    }
}

fn edge(id: &str, from: &str, to: &str, kind: StoryEdgeKind) -> StoryEdge {
    StoryEdge {
        id: id.into(),
        from_node_id: from.into(),
        to_node_id: to.into(),
        from_port: "out".into(),
        to_port: "in".into(),
        kind,
        branch_group_id: None,
        guard: None,
        state_operations: Vec::new(),
        display_order: 0,
    }
}

#[test]
fn explicit_loop_is_valid_and_runtime_can_advance() {
    let graph = graph_with_loop();
    let mut runtime = initial_state(&graph);
    advance(&mut runtime, &graph, "e1").unwrap();
    advance(&mut runtime, &graph, "e2").unwrap();
    advance(&mut runtime, &graph, "loop").unwrap();
    advance(&mut runtime, &graph, "e2").unwrap();
    advance(&mut runtime, &graph, "exit").unwrap();
    advance(&mut runtime, &graph, "finish").unwrap();
    assert_eq!(runtime.current_node_id, "end");
}

#[test]
fn loop_iteration_limit_cannot_exceed_runtime_step_limit() {
    let mut graph = graph_with_loop();
    graph.loop_groups[0].max_iterations = Some(GALGAME_RUNTIME_MAX_STEPS + 1);

    let error = validate_story_graph(&graph)
        .expect_err("a loop limit above the runtime cap cannot be saved");

    assert!(error.contains("max_iterations 必须在 1..=10000 范围内"));
}

#[test]
fn loop_limit_counts_back_edges_and_stops_exactly_at_limit() {
    let graph = graph_with_loop();
    let mut runtime = initial_state(&graph);
    advance(&mut runtime, &graph, "e1").unwrap();
    for _ in 0..3 {
        advance(&mut runtime, &graph, "e2").unwrap();
        advance(&mut runtime, &graph, "loop").unwrap();
    }
    advance(&mut runtime, &graph, "e2").unwrap();
    assert_eq!(runtime.loop_iterations["loop-1"], 3);
    assert!(
        !available_edges(&runtime, &graph)
            .unwrap()
            .iter()
            .any(|edge| edge.id == "loop")
    );
}

#[test]
fn failed_state_operation_does_not_partially_advance_runtime() {
    let mut graph = graph_with_loop();
    graph.state_variables.push(StoryStateVariable {
        key: "counter".into(),
        value_kind: "int".into(),
        default_value: StoryValue::Int(i64::MAX),
    });
    graph.edges[0]
        .state_operations
        .push(StoryStateOperation::Increment {
            key: "counter".into(),
            amount: 1,
        });
    let mut runtime = initial_state(&graph);
    let before = runtime.clone();
    assert!(advance(&mut runtime, &graph, "e1").is_err());
    assert_eq!(runtime, before);
}

#[test]
fn conditions_reject_type_mismatches() {
    let mut graph = graph_with_loop();
    graph.state_variables.push(StoryStateVariable {
        key: "flag".into(),
        value_kind: "bool".into(),
        default_value: StoryValue::Bool(true),
    });
    graph.edges[0].guard = Some(StoryExpression::GreaterThan(
        Box::new(StoryExpression::Variable("flag".into())),
        Box::new(StoryExpression::Constant(StoryValue::Int(0))),
    ));
    assert!(validate_story_graph(&graph).is_err());
}

#[test]
fn branch_conditions_filter_edges_and_selected_option_updates_state() {
    let mut start = node("start", StoryNodeKind::Narrative);
    start.title = "Start".into();
    let fork = node("fork", StoryNodeKind::Fork);
    let left = node("left", StoryNodeKind::Terminal);
    let right = node("right", StoryNodeKind::Terminal);
    let mut left_edge = edge("left-edge", "fork", "left", StoryEdgeKind::Choice);
    left_edge.branch_group_id = Some("branch".into());
    let mut right_edge = edge("right-edge", "fork", "right", StoryEdgeKind::Choice);
    right_edge.branch_group_id = Some("branch".into());
    let graph = StoryGraph {
        schema_version: GALGAME_STORY_GRAPH_SCHEMA_VERSION.into(),
        id: "branch-graph".into(),
        project_id: 1,
        source_snapshot_id: 2,
        revision: 1,
        entry_node_id: "start".into(),
        terminal_node_ids: vec!["left".into(), "right".into()],
        nodes: vec![start, fork, left, right],
        edges: vec![
            edge("start-edge", "start", "fork", StoryEdgeKind::Sequence),
            left_edge,
            right_edge,
        ],
        branch_groups: vec![StoryBranchGroup {
            id: "branch".into(),
            fork_node_id: "fork".into(),
            options: vec![
                StoryBranchOption {
                    id: "left-option".into(),
                    label: "Left".into(),
                    edge_id: "left-edge".into(),
                    condition: Some(StoryExpression::Variable("allow_left".into())),
                    state_operations: Vec::new(),
                },
                StoryBranchOption {
                    id: "right-option".into(),
                    label: "Right".into(),
                    edge_id: "right-edge".into(),
                    condition: None,
                    state_operations: vec![StoryStateOperation::Set {
                        key: "allow_left".into(),
                        value: StoryValue::Bool(true),
                    }],
                },
            ],
            join_node_id: None,
        }],
        loop_groups: Vec::new(),
        state_variables: vec![StoryStateVariable {
            key: "allow_left".into(),
            value_kind: "bool".into(),
            default_value: StoryValue::Bool(false),
        }],
    };
    let mut runtime = initial_state(&graph);
    advance(&mut runtime, &graph, "start-edge").unwrap();
    assert_eq!(
        available_edges(&runtime, &graph)
            .unwrap()
            .iter()
            .map(|edge| edge.id.as_str())
            .collect::<Vec<_>>(),
        vec!["right-edge"]
    );
    advance(&mut runtime, &graph, "right-edge").unwrap();
    assert_eq!(runtime.variables["allow_left"], StoryValue::Bool(true));
}

#[test]
fn unmarked_cycle_is_rejected() {
    let mut graph = graph_with_loop();
    graph.loop_groups.clear();
    assert!(validate_story_graph(&graph).is_err());
}

#[test]
fn ordinary_nodes_cannot_fan_out_without_a_branch_group() {
    let graph = StoryGraph {
        schema_version: GALGAME_STORY_GRAPH_SCHEMA_VERSION.into(),
        id: "untyped-fork".into(),
        project_id: 1,
        source_snapshot_id: 2,
        revision: 1,
        entry_node_id: "start".into(),
        terminal_node_ids: vec!["left".into(), "right".into()],
        nodes: vec![
            node("start", StoryNodeKind::Narrative),
            node("left", StoryNodeKind::Terminal),
            node("right", StoryNodeKind::Terminal),
        ],
        edges: vec![
            edge("left-edge", "start", "left", StoryEdgeKind::Sequence),
            edge("right-edge", "start", "right", StoryEdgeKind::Sequence),
        ],
        branch_groups: Vec::new(),
        loop_groups: Vec::new(),
        state_variables: Vec::new(),
    };

    assert!(
        validate_story_graph(&graph)
            .unwrap_err()
            .contains("单进单出")
    );
}

#[test]
fn runtime_rejects_graph_revision_mismatch() {
    let graph = graph_with_loop();
    let mut runtime = initial_state(&graph);
    let mut changed = graph.clone();
    changed.revision = 2;
    assert!(advance(&mut runtime, &changed, "e1").is_err());
}
