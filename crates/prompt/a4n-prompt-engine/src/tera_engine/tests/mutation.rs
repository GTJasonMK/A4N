use std::collections::HashMap;
use std::fs;
use std::sync::Arc;

use super::super::TeraPromptEngine;
use super::support::{
    MemoryPromptVersionStore, definition_source, make_entry, markdown, write_test_registry,
};

#[test]
fn batch_import_preserves_custom_prompts_unless_overwrite_is_requested() {
    let engine = TeraPromptEngine::with_defaults(vec![
        make_entry("custom", "原始内容"),
        make_entry("default", "原始内容"),
    ])
    .unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        engine
            .update("custom", definition_source("新的自定义"), "user")
            .await
            .unwrap();
        let updates = vec![
            ("custom".into(), definition_source("备份的旧内容")),
            ("default".into(), definition_source("备份的默认项")),
        ];
        let imported = engine
            .update_many(updates.clone(), "import", false)
            .await
            .unwrap();
        assert_eq!(
            imported
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            vec!["default"]
        );
        assert_eq!(
            engine.get("custom").unwrap().content,
            definition_source("新的自定义")
        );
        assert_eq!(
            engine.get("default").unwrap().content,
            definition_source("备份的默认项")
        );
        engine.update_many(updates, "import", true).await.unwrap();
        assert_eq!(
            engine.get("custom").unwrap().content,
            definition_source("备份的旧内容")
        );
    });
}

#[test]
fn test_reset_to_original() {
    let tmp = tempfile::tempdir().unwrap();
    let md = markdown("test", "原始内容");
    fs::write(tmp.path().join("test.md"), md).unwrap();
    write_test_registry(
        tmp.path(),
        "  test:\n    path: \"test.md\"\n    title: \"测试\"\n    category: \"writing\"\n    tags: [\"test\", \"writing\"]\n    version: \"1.0\"\n    used_by: []\n    dependencies: []\n    description: \"测试模板\"\n",
    );

    let engine = TeraPromptEngine::from_directory(tmp.path()).unwrap();

    // 修改
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(engine.update("test", definition_source("修改后的内容"), "author"))
        .unwrap();

    let modified = engine.get("test").unwrap();
    assert!(modified.is_modified);
    assert_eq!(modified.content, definition_source("修改后的内容"));

    // 重置
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(engine.reset("test"))
        .unwrap();

    let reset_entry = engine.get("test").unwrap();
    assert!(!reset_entry.is_modified);
    assert_eq!(reset_entry.content, definition_source("原始内容"));
}
#[test]
fn update_with_identical_content_is_noop() {
    let engine = TeraPromptEngine::with_defaults(vec![make_entry("greeting", "旧内容")]).unwrap();

    let updated = tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(engine.update("greeting", definition_source("旧内容"), "author"))
        .unwrap();

    assert_eq!(updated.version, "1.0");
    assert!(!updated.is_modified);
    assert_eq!(updated.content, definition_source("旧内容"));
    let history = engine.version_history("greeting").unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].message, "原始版本");
    assert_eq!(
        engine.render("greeting", &HashMap::new(), None).unwrap(),
        "旧内容"
    );
}

#[tokio::test]
async fn definitions_are_required_and_equivalent_batch_updates_preserve_versions() {
    let store = Arc::new(MemoryPromptVersionStore::default());
    let engine = TeraPromptEngine::with_defaults(vec![make_entry("test", "原文")])
        .unwrap()
        .with_git_store(store.clone())
        .unwrap();
    assert!(
        engine
            .update("test", "旧纯文本".into(), "author")
            .await
            .is_err()
    );
    let source = definition_source("原文");
    let reformatted = source.replacen("\"schema_version\":1", "\"schema_version\": 1", 1);
    assert_ne!(source, reformatted);
    let saved = engine
        .update_many(vec![("test".into(), reformatted)], "author", true)
        .await
        .unwrap();
    assert_eq!(saved[0].version, "1.0");
    assert_eq!(saved[0].content, source);
    assert!(
        crate::version_store::PromptVersionStore::history(store.as_ref(), "test")
            .unwrap()
            .is_empty()
    );
    assert_eq!(engine.version_history("test").unwrap().len(), 1);
}

#[test]
fn saving_default_content_clears_customization_for_single_and_batch_updates() {
    for batch in [false, true] {
        let store = Arc::new(MemoryPromptVersionStore::default());
        let engine = TeraPromptEngine::with_defaults(vec![make_entry("greeting", "默认内容")])
            .unwrap()
            .with_git_store(store.clone())
            .unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            engine
                .update("greeting", definition_source("自定义内容"), "author")
                .await
                .unwrap();
            let restored = if batch {
                engine
                    .update_many(
                        vec![("greeting".into(), definition_source("默认内容"))],
                        "author",
                        true,
                    )
                    .await
                    .unwrap()
                    .remove(0)
            } else {
                engine
                    .update("greeting", definition_source("默认内容"), "author")
                    .await
                    .unwrap()
            };
            assert!(
                !restored.is_modified,
                "default text must not be customized (batch={batch})"
            );
            assert_eq!(restored.content, definition_source("默认内容"));
            let restarted =
                TeraPromptEngine::with_defaults(vec![make_entry("greeting", "默认内容")])
                    .unwrap()
                    .with_git_store(store.clone())
                    .unwrap();
            assert!(!restarted.get("greeting").unwrap().is_modified);
            let imported = engine
                .update_many(
                    vec![("greeting".into(), definition_source("更新后的默认内容"))],
                    "import",
                    false,
                )
                .await
                .unwrap();
            assert_eq!(
                imported.len(),
                1,
                "default content must remain eligible for default imports"
            );
        });
    }
}
#[test]
fn update_rejects_blank_content_and_blank_author_without_mutating_runtime_prompt() {
    let engine = TeraPromptEngine::with_defaults(vec![make_entry("greeting", "旧内容")]).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();

    let blank_content = runtime
        .block_on(engine.update("greeting", " \n ".into(), "author"))
        .expect_err("blank content should fail");
    let blank_author = runtime
        .block_on(engine.update("greeting", definition_source("新内容"), " \t "))
        .expect_err("blank author should fail for real updates");

    assert!(blank_content.to_string().contains("提示词内容不能为空"));
    assert!(blank_author.to_string().contains("提示词更新作者不能为空"));
    let entry = engine.get("greeting").unwrap();
    assert_eq!(entry.version, "1.0");
    assert!(!entry.is_modified);
    assert_eq!(entry.content, definition_source("旧内容"));
    let history = engine.version_history("greeting").unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].message, "原始版本");
    assert_eq!(
        engine.render("greeting", &HashMap::new(), None).unwrap(),
        "旧内容"
    );
}

#[test]
fn update_with_git_failure_does_not_mutate_runtime_prompt() {
    let store = Arc::new(MemoryPromptVersionStore::default());
    store.fail_commits();
    let engine = TeraPromptEngine::with_defaults(vec![make_entry("greeting", "旧内容")])
        .unwrap()
        .with_git_store(store)
        .unwrap();

    let err = tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(engine.update("greeting", definition_source("新内容"), "author"))
        .expect_err("git commit failure should be reported");

    assert!(err.to_string().contains("IO 错误"));
    let entry = engine.get("greeting").unwrap();
    assert!(!entry.is_modified);
    assert_eq!(entry.content, definition_source("旧内容"));

    let rendered = engine.render("greeting", &HashMap::new(), None).unwrap();
    assert_eq!(rendered, "旧内容");

    let history = engine.version_history("greeting").unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].message, "原始版本");
    assert_eq!(history[0].content_snapshot, definition_source("旧内容"));
}

#[test]
fn batch_with_git_failure_does_not_mutate_runtime_prompts_or_history() {
    let store = Arc::new(MemoryPromptVersionStore::default());
    store.fail_commits();
    let originals = [("first", "第一份原文"), ("second", "第二份原文")];
    let engine = TeraPromptEngine::with_defaults(
        originals
            .iter()
            .map(|(name, content)| make_entry(name, content))
            .collect(),
    )
    .unwrap()
    .with_git_store(store)
    .unwrap();
    let error = tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(
            engine.update_many(
                originals
                    .iter()
                    .map(|(name, _)| (name.to_string(), definition_source("新的内容")))
                    .collect(),
                "author",
                true,
            ),
        )
        .expect_err("failed persistence must not publish staged prompts");
    assert!(error.to_string().contains("IO 错误"));
    for (name, original) in originals {
        let entry = engine.get(name).unwrap();
        assert_eq!(entry.content, definition_source(original));
        assert_eq!(entry.version, "1.0");
        assert!(!entry.is_modified);
        assert_eq!(
            engine.render(name, &HashMap::new(), None).unwrap(),
            original
        );
        assert_eq!(engine.version_history(name).unwrap().len(), 1);
    }
}

#[test]
fn with_git_store_rehydrates_latest_committed_prompt_content() {
    let store = Arc::new(MemoryPromptVersionStore::default());
    let engine = TeraPromptEngine::with_defaults(vec![make_entry("greeting", "旧内容")])
        .unwrap()
        .with_git_store(store.clone())
        .unwrap();

    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(engine.update("greeting", definition_source("新内容 {{ name }}"), "author"))
        .unwrap();

    let before_restart = engine.version_history("greeting").unwrap();
    assert_eq!(before_restart[0].version, "1.0.1");
    assert_eq!(
        before_restart[0].content_snapshot,
        definition_source("新内容 {{ name }}")
    );

    let restarted = TeraPromptEngine::with_defaults(vec![make_entry("greeting", "旧内容")])
        .unwrap()
        .with_git_store(store)
        .unwrap();
    let entry = restarted.get("greeting").unwrap();

    assert_eq!(entry.content, definition_source("新内容 {{ name }}"));
    assert!(entry.is_modified);
    assert_eq!(entry.version, "1.0.1");

    let mut vars = HashMap::new();
    vars.insert("name".to_string(), serde_json::json!("A4N"));
    assert_eq!(
        restarted.render("greeting", &vars, None).unwrap(),
        "新内容 A4N"
    );

    let history = restarted.version_history("greeting").unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].version, "1.0.1");
    assert_eq!(
        history[0].content_snapshot,
        definition_source("新内容 {{ name }}")
    );
    assert_eq!(history[1].version, "1.0");
    assert_eq!(history[1].content_snapshot, definition_source("旧内容"));
}

#[test]
fn reset_with_git_store_survives_restart() {
    let store = Arc::new(MemoryPromptVersionStore::default());
    let engine = TeraPromptEngine::with_defaults(vec![make_entry("greeting", "旧内容")])
        .unwrap()
        .with_git_store(store.clone())
        .unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();

    runtime
        .block_on(engine.update("greeting", definition_source("新内容 {{ name }}"), "author"))
        .unwrap();
    runtime.block_on(engine.reset("greeting")).unwrap();

    let reset_entry = engine.get("greeting").unwrap();
    assert_eq!(reset_entry.content, definition_source("旧内容"));
    assert!(!reset_entry.is_modified);
    assert_eq!(reset_entry.version, "1.0.2");

    let restarted = TeraPromptEngine::with_defaults(vec![make_entry("greeting", "旧内容")])
        .unwrap()
        .with_git_store(store)
        .unwrap();
    let restarted_entry = restarted.get("greeting").unwrap();

    assert_eq!(restarted_entry.content, definition_source("旧内容"));
    assert!(!restarted_entry.is_modified);
    assert_eq!(restarted_entry.version, "1.0.2");
    assert_eq!(
        restarted.render("greeting", &HashMap::new(), None).unwrap(),
        "旧内容"
    );

    let history = restarted.version_history("greeting").unwrap();
    assert_eq!(history.len(), 3);
    assert_eq!(
        history
            .iter()
            .map(|item| item.version.as_str())
            .collect::<Vec<_>>(),
        vec!["1.0.2", "1.0.1", "1.0"]
    );
    assert_eq!(history[0].content_snapshot, definition_source("旧内容"));
    assert_eq!(
        history[1].content_snapshot,
        definition_source("新内容 {{ name }}")
    );
    assert_eq!(history[2].content_snapshot, definition_source("旧内容"));
}

#[test]
fn reset_with_git_failure_does_not_mutate_runtime_prompt() {
    let store = Arc::new(MemoryPromptVersionStore::default());
    let engine = TeraPromptEngine::with_defaults(vec![make_entry("greeting", "旧内容")])
        .unwrap()
        .with_git_store(store.clone())
        .unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();

    runtime
        .block_on(engine.update("greeting", definition_source("新内容"), "author"))
        .unwrap();
    store.fail_commits();

    let err = runtime
        .block_on(engine.reset("greeting"))
        .expect_err("git reset commit failure should be reported");

    assert!(err.to_string().contains("IO 错误"));
    let entry = engine.get("greeting").unwrap();
    assert_eq!(entry.content, definition_source("新内容"));
    assert!(entry.is_modified);
    assert_eq!(entry.version, "1.0.1");
    assert_eq!(
        engine.render("greeting", &HashMap::new(), None).unwrap(),
        "新内容"
    );
}
