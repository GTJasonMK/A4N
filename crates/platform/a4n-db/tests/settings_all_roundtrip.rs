use a4n_db::config::{
    SettingsAllConfigRows, SettingsAllSystemSettingRow, import_settings_all_configs_in,
    settings_all_config_rows,
};
use sea_orm::TransactionTrait;
use serde_json::json;

#[tokio::test]
async fn settings_import_is_transactional_and_preserves_skip_semantics() {
    let db = a4n_migration::test_support::connect_test_database().await;
    let rows = SettingsAllConfigRows {
        themes: vec![],
        system_settings: vec![SettingsAllSystemSettingRow {
            key: "settings_roundtrip".into(),
            value: json!({"enabled": true}),
            category: "test".into(),
            description: None,
        }],
    };
    let transaction = db.begin().await.unwrap();
    let counts = import_settings_all_configs_in(&transaction, rows.clone(), false)
        .await
        .unwrap();
    assert_eq!(counts.system_settings.imported, 1);
    transaction.rollback().await.unwrap();
    assert!(
        !settings_all_config_rows(&db)
            .await
            .unwrap()
            .system_settings
            .iter()
            .any(|row| row.key == "settings_roundtrip")
    );
    let transaction = db.begin().await.unwrap();
    import_settings_all_configs_in(&transaction, rows.clone(), false)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let transaction = db.begin().await.unwrap();
    assert_eq!(
        import_settings_all_configs_in(&transaction, rows, false)
            .await
            .unwrap()
            .system_settings
            .skipped,
        1
    );
    transaction.commit().await.unwrap();
    assert_eq!(
        settings_all_config_rows(&db)
            .await
            .unwrap()
            .system_settings
            .iter()
            .find(|row| row.key == "settings_roundtrip")
            .unwrap()
            .value,
        json!({"enabled": true})
    );
}
