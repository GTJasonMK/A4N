use std::process::Command;

use a4n_migration::{migrator::run_migrations, test_support::connect_unmigrated_test_database};
use a4n_migration_contract::{
    CANVAS_PROJECT_SPLIT, PREFLIGHT_UPDATE_COMMAND, UpdateMigrationPreflight,
};
use sea_orm::{ConnectionTrait, DbBackend, Statement};

#[tokio::test]
async fn update_preflight_reads_schema_and_data_status_without_applying_migrations() {
    let db = connect_unmigrated_test_database().await;
    let schema: String = db
        .query_one(Statement::from_string(
            DbBackend::Postgres,
            "SELECT current_schema()",
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get_by_index(0)
        .unwrap();
    let url = std::env::var("A4N_TEST_DATABASE_URL").unwrap();
    let separator = if url.contains('?') { '&' } else { '?' };
    let read_only_url = format!(
        "{url}{separator}options[search_path]={schema}&options[default_transaction_read_only]=on"
    );
    let preflight = |name| {
        Command::new(env!("CARGO_BIN_EXE_a4n-migration"))
            .args([PREFLIGHT_UPDATE_COMMAND, name])
            .env("A4N_DATABASE_URL", &read_only_url)
            .env("A4N_DATA_DIR", env!("CARGO_MANIFEST_DIR"))
            .output()
            .unwrap()
    };

    let output = preflight(CANVAS_PROJECT_SPLIT);
    assert!(output.status.success(), "fresh database preflight failed");
    let report: UpdateMigrationPreflight = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report.pending_schema_migrations.last().map(String::as_str),
        Some(a4n_db_models::REQUIRED_SCHEMA_MIGRATION)
    );
    assert!(report.pending_data_migrations.is_empty());

    run_migrations(&db).await.unwrap();
    let output = preflight(CANVAS_PROJECT_SPLIT);
    assert!(
        output.status.success(),
        "migrated database preflight failed"
    );
    let report: UpdateMigrationPreflight = serde_json::from_slice(&output.stdout).unwrap();
    assert!(report.pending_schema_migrations.is_empty());
    assert_eq!(report.pending_data_migrations, [CANVAS_PROJECT_SPLIT]);
    assert_eq!(report.migrations.len(), 1);
    assert_eq!(report.migrations[0].name, CANVAS_PROJECT_SPLIT);
    assert_eq!(report.migrations[0].affected_projects, 0);
    assert_eq!(report.migrations[0].media_files_to_copy, 0);

    let output = preflight("unknown_data_migration");
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("未注册的数据迁移名称：unknown_data_migration")
    );
}
