use super::project_family_export_rows;
use super::snapshots::collect_project_family_export_snapshot_ids;
use crate::project::{CreateProjectRecordInput, create_project_record};
use a4n_db_models::models::chapter::chapter;
use sea_orm::{ActiveModelTrait, Set, TransactionTrait};

#[test]
fn export_snapshot_ids_are_sorted_and_deduplicated() {
    assert_eq!(
        collect_project_family_export_snapshot_ids(&[5, 2, 5, 3], &[]),
        vec![2, 3, 5]
    );
}

#[tokio::test]
async fn export_reads_uncommitted_chapters_only_through_its_transaction() {
    let db = a4n_migration::test_support::connect_test_database().await;
    let project = create_project_record(
        &db,
        CreateProjectRecordInput {
            user_id: 1,
            title: "同一事务导出".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let txn = db.begin().await.unwrap();
    let now = chrono::Utc::now().naive_utc();
    let chapter = chapter::ActiveModel {
        project_id: Set(project.id),
        chapter_number: Set(1),
        title: Set(Some("未提交章节".into())),
        content: Set("有一扇窗。".into()),
        word_count: Set(5),
        status: Set("draft".into()),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&txn)
    .await
    .unwrap();

    let inside = project_family_export_rows(&txn, project.id, &[], &[])
        .await
        .unwrap();
    assert_eq!(inside.text_core.chapters.len(), 1);
    assert_eq!(inside.text_core.chapters[0].id, chapter.id);
    let outside = project_family_export_rows(&db, project.id, &[], &[])
        .await
        .unwrap();
    assert!(outside.text_core.chapters.is_empty());
    txn.rollback().await.unwrap();
}
