use super::CanvasDbError;
use a4n_db_models::models::generation::generation_spec;
use a4n_domain::workflow::{
    WORKFLOW_STATUS_CANCELLED, WORKFLOW_STATUS_FAILED, WORKFLOW_STATUS_RUNNING,
};
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, Set, sea_query::Expr,
};

pub async fn mark_canvas_generation_spec_status_record<C>(
    db: &C,
    generation_spec_id: i64,
    status: &str,
) -> Result<(), CanvasDbError>
where
    C: ConnectionTrait,
{
    if matches!(status, WORKFLOW_STATUS_FAILED | WORKFLOW_STATUS_CANCELLED) {
        // A transport or progress error can arrive after the artifact transaction commits.
        let updated = generation_spec::Entity::update_many()
            .filter(generation_spec::Column::Id.eq(generation_spec_id))
            .filter(generation_spec::Column::Status.eq(WORKFLOW_STATUS_RUNNING))
            .col_expr(generation_spec::Column::Status, Expr::value(status))
            .col_expr(
                generation_spec::Column::UpdatedAt,
                Expr::value(Utc::now().naive_utc()),
            )
            .exec(db)
            .await?;
        if updated.rows_affected == 0
            && generation_spec::Entity::find_by_id(generation_spec_id)
                .one(db)
                .await?
                .is_none()
        {
            return Err(CanvasDbError::NotFound(format!(
                "画布生成规格不存在: {generation_spec_id}"
            )));
        }
        return Ok(());
    }
    generation_spec::ActiveModel {
        id: Set(generation_spec_id),
        status: Set(status.to_string()),
        updated_at: Set(Utc::now().naive_utc()),
        ..Default::default()
    }
    .update(db)
    .await?;
    Ok(())
}
