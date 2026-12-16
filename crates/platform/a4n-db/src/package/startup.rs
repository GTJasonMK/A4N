use super::*;
use sea_orm::PaginatorTrait;

/// Reuse durable enable operations to close optional admission before Core starts serving.
pub async fn prepare_package_startup(
    db: &impl crate::DbExecutor,
    package_ids: &[String],
) -> Result<(), AppError> {
    let tx = db.begin().await.map_err(AppError::from)?;
    for package_id in package_ids {
        let Some(current) = host_package_state::Entity::find()
            .filter(host_package_state::Column::HostScope.eq(HOST_SCOPE))
            .filter(host_package_state::Column::PackageId.eq(package_id))
            .filter(host_package_state::Column::InstallationState.eq(INSTALLATION_INSTALLED))
            .filter(host_package_state::Column::HostState.eq(HOST_STATE_ENABLED))
            .lock(LockType::Update)
            .one(&tx)
            .await
            .map_err(AppError::from)?
        else {
            continue;
        };
        if host_package_operation::Entity::find()
            .filter(host_package_operation::Column::HostScope.eq(HOST_SCOPE))
            .filter(host_package_operation::Column::PackageId.eq(package_id))
            .filter(host_package_operation::Column::State.is_in([
                OPERATION_PENDING,
                OPERATION_DRAINING,
                OPERATION_WAITING_EXTERNAL,
            ]))
            .count(&tx)
            .await
            .map_err(AppError::from)?
            != 0
        {
            continue;
        }
        let now = Utc::now().naive_utc();
        let next_version = current.status_version.checked_add(1).ok_or_else(|| {
            AppError::InvalidArgument(format!("功能包 {package_id} 状态版本已达到上限"))
        })?;
        let mut state: host_package_state::ActiveModel = current.into();
        state.host_state = Set(HOST_STATE_ENABLING.into());
        state.status_version = Set(next_version);
        state.updated_at = Set(now);
        state.update(&tx).await.map_err(AppError::from)?;
        host_package_operation::ActiveModel {
            operation_id: Set(format!("startup:{}", uuid::Uuid::new_v4())),
            host_scope: Set(HOST_SCOPE.into()),
            package_id: Set(package_id.clone()),
            action: Set(ACTION_ENABLE.into()),
            state: Set(OPERATION_PENDING.into()),
            requested_version: Set(None),
            requested_manifest_sha256: Set(None),
            requested_by_user_id: Set(None),
            status_version: Set(1),
            reason_code: Set(None),
            error: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&tx)
        .await
        .map_err(AppError::from)?;
    }
    tx.commit().await.map_err(AppError::from)
}
