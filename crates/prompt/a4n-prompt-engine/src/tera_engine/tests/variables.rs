use std::collections::{HashMap, HashSet};

use super::super::TeraPromptEngine;
use super::support::make_entry;

#[tokio::test]
async fn descriptions_keep_default_sources_after_editing_and_reject_invalid_names() {
    let engine = TeraPromptEngine::with_defaults(vec![make_entry("test", "原始模板")]).unwrap();
    let original = engine.describe(&["test".into()], false).unwrap();
    engine
        .update_expected(
            "test",
            super::support::definition_source("修改后的模板"),
            "test",
            Some("1.0"),
        )
        .await
        .unwrap();
    assert_ne!(
        engine.get("test").unwrap().content,
        super::support::definition_source("原始模板")
    );
    let described = engine.describe(&["test".into()], false).unwrap();
    assert_eq!(described.prompts.len(), 1);
    assert_eq!(
        described.prompts["test"].default_definition,
        original.prompts["test"].default_definition
    );
    let resolved = engine.describe(&["test".into()], true).unwrap();
    assert_eq!(
        resolved.prompts["test"].default_definition,
        engine.resolved_default_definition("test").unwrap()
    );
    for names in [
        vec!["test".into(), "test".into()],
        vec![" test".into()],
        vec!["".into()],
        vec!["missing".into()],
    ] {
        assert!(engine.describe(&names, false).is_err());
    }
}

#[test]
fn test_validate_variables() {
    let engine =
        TeraPromptEngine::with_defaults(vec![make_entry("test", "{{ foo }} {{ bar }} {{ baz }}")])
            .unwrap();

    let mut provided = HashSet::new();
    provided.insert("foo".to_string());
    provided.insert("bar".to_string());

    let missing = engine.validate_variables("test", &provided).unwrap();
    assert_eq!(missing, vec!["baz"]);
}

#[test]
fn test_validate_variables_with_filter_expression() {
    let engine =
        TeraPromptEngine::with_defaults(vec![make_entry("test", "{{ name | upper }}")]).unwrap();

    let provided = HashSet::new();

    let missing = engine.validate_variables("test", &provided).unwrap();
    assert_eq!(missing, vec!["name"]);
}

#[test]
fn validate_variables_reports_if_condition_variables() {
    let engine =
        TeraPromptEngine::with_defaults(vec![make_entry("test", "{% if user %}你好{% endif %}")])
            .unwrap();

    let provided = HashSet::new();

    let missing = engine.validate_variables("test", &provided).unwrap();
    assert_eq!(missing, vec!["user"]);
}

#[test]
fn defined_guard_makes_only_its_branch_variable_optional() {
    let engine = TeraPromptEngine::with_defaults(vec![make_entry(
        "test",
        "{% if optimization.direction is defined %}{% if optimization.direction %}{{ optimization.direction }}{% endif %}{% endif %} {{ required.value }}",
    )])
    .unwrap();
    let provided = HashSet::new();

    assert_eq!(
        engine.validate_variables("test", &provided).unwrap(),
        vec!["required"]
    );
    assert_eq!(
        super::super::variables::template_variable_access_paths(
            engine.get("test").unwrap().content.as_str()
        )
        .unwrap(),
        vec![
            vec!["optimization".to_string(), "direction".to_string()],
            vec!["required".to_string(), "value".to_string()]
        ]
    );
}

#[test]
fn validate_variables_uses_for_loop_container_not_loop_local() {
    let engine = TeraPromptEngine::with_defaults(vec![make_entry(
        "test",
        "{% for item in items %}{{ loop.index }} {{ item.name }}{% endfor %}",
    )])
    .unwrap();

    let provided = HashSet::new();

    let missing = engine.validate_variables("test", &provided).unwrap();
    assert_eq!(missing, vec!["items"]);

    let mut provided = HashSet::new();
    provided.insert("items".to_string());
    let missing = engine.validate_variables("test", &provided).unwrap();
    assert!(missing.is_empty());
}

#[test]
fn template_variable_access_paths_include_nested_external_fields() {
    let paths = super::super::variables::template_variable_access_paths(
        "{% if scene.location %}{{ scene.title }}{% endif %} {{ line.text }}",
    )
    .unwrap();

    assert_eq!(
        paths,
        vec![
            vec!["line".to_string(), "text".to_string()],
            vec!["scene".to_string(), "location".to_string()],
            vec!["scene".to_string(), "title".to_string()],
        ]
    );
}

/// 集成测试：从真实仓库 prompts/ 目录加载当前提示词集合，
/// 验证递归扫描、frontmatter 解析、区域定义与 registry 严格注入全链路。
#[test]
fn test_load_real_prompts_dir() {
    // 仓库根目录的 prompts/，相对于 crates/prompt/a4n-prompt
    let prompts_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../prompts");
    assert!(prompts_dir.is_dir(), "prompts 目录不存在：{prompts_dir:?}");

    let engine = TeraPromptEngine::from_directory(&prompts_dir)
        .expect("from_directory 应能加载真实 prompts/");
    let all = engine.list_all();

    // 关键 prompt 必须存在（service 直接调用的）
    let names: std::collections::HashSet<String> = all.iter().map(|e| e.name.clone()).collect();
    for required in [
        "inspiration",
        "blueprint",
        "outline",
        "part_outline_single",
        "writing",
        "chapter_fact_extraction",
        "chapter_summary_synthesis",
        "chapter_scene_generation",
        "inspiration_project_context_guard",
        "chapter_screenplay_layout_unit",
        "chapter_screenplay_unit_adaptation",
        "manga_preprocessing_facts",
        "manga_preprocessing_speech",
        "manga_preprocessing_visuals",
        "manga_preprocessing_synthesis",
        "manga_page_outline",
        "manga_page_content",
        "manga_page_adaptation_plan",
        "manga_page_storyboard",
        "manga_page_drawing_prompt",
        "character_portrait_generation",
        "character_discovery",
        "character_conflict_check",
        "blueprint_optimization",
    ] {
        assert!(
            names.contains(required),
            "缺少必需的 prompt: {required}（实际：{:?}）",
            names
        );
    }

    // 至少一个 prompt 应有 used_by（registry 元数据）
    let with_used_by = all.iter().filter(|e| !e.used_by.is_empty()).count();
    assert!(
        with_used_by >= 6,
        "应有 ≥6 个 prompt 通过 registry 注入 used_by，实际：{with_used_by}"
    );

    // _partials/ 内的文件不应作为顶层 entry 暴露
    assert!(
        !names.contains("json_only_rule") && !names.contains("_json_only_rule"),
        "_partials 内的文件不应作为顶层 prompt 暴露"
    );

    for entry in &all {
        let definition = a4n_prompt::definition::parse_definition(&entry.content).unwrap();
        definition.validate().unwrap();
    }

    let mut context_guard_vars = HashMap::new();
    context_guard_vars.insert(
        "project_context_json".to_string(),
        serde_json::json!("{\"title\":\"测试项目\"}"),
    );
    let context_guard = engine
        .render(
            "inspiration_project_context_guard",
            &context_guard_vars,
            None,
        )
        .unwrap();
    assert!(context_guard.contains("测试项目"));
    assert!(!context_guard.contains("a4n:region"));

    let mut scene_vars = HashMap::new();
    scene_vars.insert("chapter_number".to_string(), serde_json::json!(3));
    scene_vars.insert("chapter_title".to_string(), serde_json::json!("雨夜"));
    scene_vars.insert("scene_number".to_string(), serde_json::json!(2));
    let scene_prompt = engine
        .render("chapter_scene_generation", &scene_vars, None)
        .unwrap();
    assert!(scene_prompt.contains("第 3 章《雨夜》"));
    assert!(scene_prompt.contains("第 2 个场景"));
}
