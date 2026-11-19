use std::collections::HashMap;

use a4n_prompt_contract::{
    PromptAssemblyBlock, PromptAssemblyBlockKind, PromptAssemblyConfig, PromptAssemblySnapshot,
    PromptAssemblySource,
};
use serde_json::json;

use super::support::make_entry;
use crate::tera_engine::TeraPromptEngine;

#[test]
fn renders_enabled_template_custom_and_variable_blocks_in_order() {
    let engine = TeraPromptEngine::with_defaults(vec![
        make_entry("base", "Base {{ topic }}"),
        make_entry("detail", "Detail {{ topic }}"),
    ])
    .unwrap();
    let snapshot = PromptAssemblySnapshot {
        call_key: "test.call".into(),
        prompt_name: "base".into(),
        config: PromptAssemblyConfig {
            output_contract: None,
            blocks: vec![
                PromptAssemblyBlock {
                    id: "base".into(),
                    title: String::new(),
                    kind: PromptAssemblyBlockKind::Template,
                    value: "base".into(),
                    enabled: true,
                },
                PromptAssemblyBlock {
                    id: "disabled".into(),
                    title: String::new(),
                    kind: PromptAssemblyBlockKind::Template,
                    value: "detail".into(),
                    enabled: false,
                },
                PromptAssemblyBlock {
                    id: "custom".into(),
                    title: String::new(),
                    kind: PromptAssemblyBlockKind::Custom,
                    value: "Extra {{ topic }}".into(),
                    enabled: true,
                },
                PromptAssemblyBlock {
                    id: "variable".into(),
                    title: String::new(),
                    kind: PromptAssemblyBlockKind::Variable,
                    value: "topic".into(),
                    enabled: true,
                },
            ],
        },
        source: PromptAssemblySource::Global,
    };
    let variables = HashMap::from([("topic".to_string(), json!("arrival"))]);

    let rendered = engine
        .render_assembled(&snapshot, &variables, None)
        .expect("valid assembly should render");

    assert_eq!(rendered, "Base arrival\n\nExtra arrival\n\narrival");
}

#[test]
fn rejects_unavailable_variables_and_invalid_custom_templates() {
    let engine =
        TeraPromptEngine::with_defaults(vec![make_entry("base", "Base {{ topic }}")]).unwrap();
    let variables = HashMap::new();
    let snapshot = |value: &str| PromptAssemblySnapshot {
        call_key: "test.call".into(),
        prompt_name: "base".into(),
        config: PromptAssemblyConfig {
            output_contract: None,
            blocks: vec![PromptAssemblyBlock {
                id: "custom".into(),
                title: String::new(),
                kind: PromptAssemblyBlockKind::Custom,
                value: value.into(),
                enabled: true,
            }],
        },
        source: PromptAssemblySource::SystemDefault,
    };

    assert!(
        engine
            .render_assembled(&snapshot("{{ missing }}"), &variables, None)
            .is_err()
    );
    assert!(
        engine
            .render_assembled(&snapshot("{{"), &variables, None)
            .is_err()
    );
}

#[test]
fn disabled_drafts_do_not_block_rendering_and_are_validated_when_enabled() {
    let engine = TeraPromptEngine::with_defaults(vec![make_entry("base", "Base")]).unwrap();
    let mut snapshot = PromptAssemblySnapshot {
        call_key: "test.call".into(),
        prompt_name: "base".into(),
        config: PromptAssemblyConfig {
            output_contract: None,
            blocks: vec![
                PromptAssemblyBlock {
                    id: "active".into(),
                    title: String::new(),
                    kind: PromptAssemblyBlockKind::Custom,
                    value: "可用说明".into(),
                    enabled: true,
                },
                PromptAssemblyBlock {
                    id: "draft".into(),
                    title: "未完成内容".into(),
                    kind: PromptAssemblyBlockKind::Custom,
                    value: String::new(),
                    enabled: false,
                },
            ],
        },
        source: PromptAssemblySource::Global,
    };
    assert_eq!(
        engine
            .render_assembled(&snapshot, &HashMap::new(), None)
            .unwrap(),
        "可用说明"
    );
    snapshot.config.blocks[1].enabled = true;
    assert!(
        engine
            .render_assembled(&snapshot, &HashMap::new(), None)
            .is_err()
    );
}

#[test]
fn renders_nested_variable_blocks() {
    let engine = TeraPromptEngine::with_defaults(vec![make_entry("base", "Base")]).unwrap();
    let snapshot = PromptAssemblySnapshot {
        call_key: "test.call".into(),
        prompt_name: "base".into(),
        config: PromptAssemblyConfig {
            output_contract: None,
            blocks: vec![PromptAssemblyBlock {
                id: "project-title".into(),
                title: String::new(),
                kind: PromptAssemblyBlockKind::Variable,
                value: "project_info.title".into(),
                enabled: true,
            }],
        },
        source: PromptAssemblySource::Project,
    };
    let variables = HashMap::from([("project_info".to_string(), json!({"title": "雾港"}))]);

    let rendered = engine
        .render_assembled(&snapshot, &variables, Some(42))
        .expect("nested project context variable should render");

    assert_eq!(rendered, "雾港");

    let mut nested = snapshot;
    nested.config.blocks[0].value = "project_info.structured_outputs.0.output.评注".into();
    let variables = HashMap::from([(
        "project_info".into(),
        json!({"structured_outputs":[{"output":{"评注":"保留自定义结果"}}]}),
    )]);
    assert_eq!(
        engine
            .render_assembled(&nested, &variables, Some(42))
            .unwrap(),
        "保留自定义结果"
    );
}

#[test]
fn section_titles_follow_editable_content_order_and_disabled_sections_are_omitted() {
    let engine = TeraPromptEngine::with_defaults(vec![make_entry("base", "原有内容")]).unwrap();
    let mut snapshot = PromptAssemblySnapshot {
        call_key: "test".into(),
        prompt_name: "base".into(),
        source: PromptAssemblySource::Project,
        config: PromptAssemblyConfig {
            output_contract: None,
            blocks: vec![
                PromptAssemblyBlock {
                    id: "goal".into(),
                    title: "任务目标".into(),
                    kind: PromptAssemblyBlockKind::Custom,
                    value: "为 {{ topic }} 写一句介绍。".into(),
                    enabled: true,
                },
                PromptAssemblyBlock {
                    id: "style".into(),
                    title: "写作要求".into(),
                    kind: PromptAssemblyBlockKind::Custom,
                    value: "使用第一人称。".into(),
                    enabled: true,
                },
            ],
        },
    };
    let variables = HashMap::from([("topic".into(), json!("雾港"))]);
    assert_eq!(
        engine
            .render_assembled(&snapshot, &variables, None)
            .unwrap(),
        "## 任务目标\n\n为 雾港 写一句介绍。\n\n## 写作要求\n\n使用第一人称。"
    );
    snapshot.config.blocks.swap(0, 1);
    snapshot.config.blocks[1].enabled = false;
    assert_eq!(
        engine
            .render_assembled(&snapshot, &variables, None)
            .unwrap(),
        "## 写作要求\n\n使用第一人称。"
    );
    snapshot.config.blocks[0].title = "伪造标题\n其他指令".into();
    assert!(
        engine
            .render_assembled(&snapshot, &variables, None)
            .is_err()
    );
}
