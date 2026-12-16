use std::path::Path;

use a4n_db_models::models::project::{novel_project, project_member};
use a4n_migration::{migrations::canvas_project_split, test_support::connect_test_database};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter};

#[tokio::test]
async fn member_copy_failure_rolls_back_the_canvas_and_its_mapping() {
    let db = connect_test_database().await;
    db.execute_unprepared(
        r#"
INSERT INTO "user"(id, username, email, password_hash, role, is_active, created_at, updated_at)
VALUES (101, 'owner', 'owner@example.invalid', 'fixture', 'user', true, now(), now()),
       (102, 'editor', 'editor@example.invalid', 'fixture', 'user', true, now(), now());
INSERT INTO novel_project(id, user_id, title, description, project_type, project_kind,
    source_sync_status, status, current_chapter, created_at, updated_at)
VALUES (101, 101, '原作', '', 'novel_long', 'text', 'current', 'draft', 0, now(), now());
INSERT INTO project_source_snapshot(id, root_project_id, source_version_hash, chapter_scope_json,
    chapter_hashes_json, profile_hashes_json, created_at)
VALUES (101, 101, 'fixture', '{"start":1,"end":1}', '{}', '{}', now());
INSERT INTO novel_project(id, user_id, title, description, project_type, project_kind,
    root_project_id, source_snapshot_id, source_sync_status, status, current_chapter, created_at, updated_at)
VALUES (102, 101, '旧派生视频', '', 'script', 'video', 101, 101, 'current', 'draft', 0, now(), now());
INSERT INTO generated_video(project_id, video_type, workflow_mode, prompt, model, width, height,
    duration_secs, fps, status, is_favorite, created_at, updated_at)
VALUES (102, 'canvas_video', 'canvas_video', 'fixture', 'fixture', 320, 180, 1, 24, 'failed', false, now(), now());
INSERT INTO project_member(project_id, user_id, role, invited_by_user_id, created_at, updated_at)
VALUES (101, 102, 'editor', 101, now(), now());
CREATE FUNCTION reject_canvas_member() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.project_id <> 101 THEN
        RAISE EXCEPTION 'fixture_member_copy_failed';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER reject_canvas_member BEFORE INSERT ON project_member
FOR EACH ROW EXECUTE FUNCTION reject_canvas_member();
"#,
    )
    .await
    .unwrap();

    let data_dir = Path::new("unused-migration-fixture-data");
    let error = canvas_project_split::apply(&db, data_dir)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("fixture_member_copy_failed"));
    assert_eq!(
        novel_project::Entity::find()
            .filter(novel_project::Column::ProjectKind.eq("canvas"))
            .count(&db)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        canvas_project_split::preflight(&db)
            .await
            .unwrap()
            .derived_projects_with_canvas_ids,
        [102]
    );

    db.execute_unprepared("DROP TRIGGER reject_canvas_member ON project_member")
        .await
        .unwrap();
    let result = canvas_project_split::apply(&db, data_dir).await.unwrap();
    let [target] = result.created_canvas_projects.as_slice() else {
        panic!("expected one Canvas project: {result:?}");
    };
    let copied = project_member::Entity::find()
        .filter(project_member::Column::ProjectId.eq(*target))
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            copied.user_id,
            copied.role.as_str(),
            copied.invited_by_user_id
        ),
        (102, "editor", 101)
    );
    assert!(
        canvas_project_split::preflight(&db)
            .await
            .unwrap()
            .is_complete()
    );
}
