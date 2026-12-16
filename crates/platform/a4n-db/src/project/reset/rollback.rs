use super::*;

/// 在单一事务内完成状态回退清理、状态写回、历史记录和派生项目标记。
pub async fn rollback_project_status_record(
    db: &impl crate::DbExecutor,
    project_id: i64,
    expected_from: ProjectStatus,
    to: ProjectStatus,
    changed_at: NaiveDateTime,
) -> Result<a4n_domain::project::ProjectRecord, ProjectResetDbError> {
    use a4n_db_models::models::chapter::{chapter_outline, part_outline};

    let tx = db.begin().await?;
    let project = project_db::project_by_id_for_update(&tx, project_id)
        .await?
        .ok_or(ProjectResetDbError::ProjectNotFound { project_id })?;
    if project.lifecycle_gate != crate::generation::PROJECT_GATE_ACTIVE {
        return Err(ProjectResetDbError::InvalidState {
            current: project.lifecycle_gate,
            operation: "回退项目状态".to_string(),
        });
    }
    if project.project_kind != PROJECT_KIND_TEXT {
        return Err(ProjectResetDbError::UnsupportedProjectKind {
            project_kind: project.project_kind,
        });
    }
    let actual_from = ProjectStatus::parse_storage(&project.status).map_err(|_| {
        ProjectResetDbError::InvalidState {
            current: project.status.clone(),
            operation: "回退项目状态".to_string(),
        }
    })?;
    if actual_from != expected_from {
        return Err(ProjectResetDbError::StatusChanged {
            expected: expected_from.as_str().to_string(),
            actual: actual_from.as_str().to_string(),
        });
    }
    if actual_from <= to {
        return Err(ProjectResetDbError::InvalidState {
            current: actual_from.as_str().to_string(),
            operation: format!("回退到状态 {}", to.as_str()),
        });
    }
    let actions = rollback_actions(actual_from, to);
    let removes_index_sources = !actions.is_empty();
    let content_revision = project.content_revision;
    let mut candidate_media_paths = Vec::new();

    for action in actions {
        match action {
            CleanupAction::DeleteChapters => {
                project_db::delete_project_chapter_adaptation_records(
                    &tx,
                    project_id,
                    project_db::ProjectChapterAdaptationDeleteScope::CurrentProjectContent,
                )
                .await?;
                let retained = retained_source_resources(&tx, project_id).await?;
                let cleanup = delete_chapter_generation_outputs(
                    &tx,
                    project_id,
                    GeneratedImageDeleteScope::Chapters,
                    &retained,
                )
                .await?;
                candidate_media_paths.extend(cleanup.candidate_media_paths);
                delete_project_profile_scene_data(&tx, project_id, &retained).await?;
                project_db::delete_project_task_queue_records(&tx, project_id).await?;
                crate::chapter_content::delete_project_chapter_content(&tx, project_id, changed_at)
                    .await?;
            }
            CleanupAction::DeleteChapterOutlines => {
                chapter_outline::Entity::delete_many()
                    .filter(chapter_outline::Column::ProjectId.eq(project_id))
                    .exec(&tx)
                    .await?;
            }
            CleanupAction::DeletePartOutlines => {
                part_outline::Entity::delete_many()
                    .filter(part_outline::Column::ProjectId.eq(project_id))
                    .exec(&tx)
                    .await?;
            }
            CleanupAction::DeleteBlueprintVersions => {
                project_db::delete_project_blueprints(&tx, project_id, true).await?;
            }
        }
    }
    let updated = project_db::update_project_status_record_in(
        &tx,
        project_db::project_record_from_model(project),
        to,
        changed_at,
    )
    .await?;
    project_db::mark_derived_projects_root_updated_in_record(&tx, project_id, None, changed_at)
        .await?;
    crate::media::schedule_unreferenced_media_cleanup(
        &tx,
        project_id,
        &candidate_media_paths,
        format!("project-status-rollback:{project_id}:{}", to.as_str()),
    )
    .await?;
    if removes_index_sources {
        let revision = content_revision
            .checked_add(1)
            .ok_or_else(|| ProjectResetDbError::Internal("项目内容版本超出范围".into()))?;
        novel_project::ActiveModel {
            id: Set(project_id),
            content_revision: Set(revision),
            ..Default::default()
        }
        .update(&tx)
        .await?;
    }
    tx.commit().await?;
    Ok(updated)
}
