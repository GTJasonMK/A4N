use sea_orm::ConnectionTrait;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[sea_orm_migration::async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // The old task terminal writer cleared can_resume after draft finalization failed.
        manager
            .get_connection()
            .execute_unprepared(
                r#"
UPDATE workflow_run AS run
SET can_resume = TRUE
WHERE run.workflow_kind = 'video_inserted_segment'
  AND run.scope_table = 'chapter_video_timeline'
  AND run.status = 'failed'
  AND run.active_task_id IS NULL
  AND run.can_resume = FALSE
  AND run.resume_block_reason IS NULL
  AND EXISTS (
      SELECT 1
      FROM workflow_checkpoint AS checkpoint
      WHERE checkpoint.workflow_run_id = run.id
        AND checkpoint.step_key = 'inserted_segment_draft'
        AND checkpoint.status = 'completed'
        AND checkpoint.checkpoint_json IS NOT NULL
        AND checkpoint.input_fingerprint_json::jsonb = run.input_fingerprint_json::jsonb
  );
"#,
            )
            .await?;
        Ok(())
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        Err(DbErr::Custom(
            "无法区分已修复与原本可恢复的插入片段工作流".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::{DbBackend, Statement, TransactionTrait};

    #[tokio::test]
    async fn restores_only_failed_drafts_with_a_matching_checkpoint() {
        let db = crate::test_support::connect_test_database().await;
        let tx = db.begin().await.unwrap();
        tx.execute_unprepared(
            r#"
CREATE TEMP TABLE workflow_run (
    id BIGINT, workflow_kind TEXT, scope_table TEXT, status TEXT, active_task_id TEXT,
    can_resume BOOLEAN, resume_block_reason TEXT, input_fingerprint_json JSON
) ON COMMIT DROP;
INSERT INTO workflow_run
SELECT id, 'video_inserted_segment', 'chapter_video_timeline', 'failed', NULL, FALSE,
       CASE WHEN id = 2 THEN 'source changed' END, '{"version":1}'::json
FROM generate_series(1, 4) AS id;
UPDATE workflow_run SET workflow_kind = 'other' WHERE id = 4;
CREATE TEMP TABLE workflow_checkpoint (
    workflow_run_id BIGINT, step_key TEXT, status TEXT, input_fingerprint_json JSON,
    checkpoint_json JSON
) ON COMMIT DROP;
INSERT INTO workflow_checkpoint
SELECT id, 'inserted_segment_draft', 'completed',
       CASE WHEN id = 3 THEN '{"version":2}'::json ELSE '{"version":1}'::json END,
       '{"parsed_output":{}}'::json
FROM generate_series(1, 4) AS id;
"#,
        )
        .await
        .unwrap();
        let manager = SchemaManager::new(&tx);
        Migration.up(&manager).await.unwrap();
        Migration.up(&manager).await.unwrap();
        let rows = tx
            .query_all(Statement::from_string(
                DbBackend::Postgres,
                "SELECT id FROM workflow_run WHERE can_resume",
            ))
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].try_get::<i64>("", "id").unwrap(), 1);
        tx.rollback().await.unwrap();
    }
}
