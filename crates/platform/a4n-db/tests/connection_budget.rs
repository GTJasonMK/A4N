use a4n_db::DbHandle;
use futures::future::try_join_all;
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};

#[tokio::test]
async fn full_process_catalog_keeps_database_connections_bounded_under_load() {
    let (observer, database_url) =
        a4n_migration::test_support::connect_test_database_with_url().await;
    let application_name = format!("a4n_pool_budget_{}", uuid::Uuid::new_v4().simple());
    let database_url = format!("{database_url}&application_name={application_name}");
    let pool_count = a4n_process_catalog::stateful_worker_catalog()
        .unwrap()
        .len()
        + 1;
    let pools = try_join_all((0..pool_count).map(|index| {
        let url = database_url.clone();
        async move {
            match index % 3 {
                0 => DbHandle::connect(url).await.map_err(anyhow::Error::from),
                1 => DbHandle::connect_default(url)
                    .await
                    .map_err(anyhow::Error::from),
                _ => a4n_db::manga::connect_manga_record_worker_database(url)
                    .await
                    .map_err(anyhow::Error::from),
            }
        }
    }))
    .await
    .expect("all process pools should connect");

    let started = std::time::Instant::now();
    let results = try_join_all(pools.iter().flat_map(|pool| {
        (0..8).map(move |_| async move {
            pool.connection()
                .query_one(Statement::from_string(
                    DatabaseBackend::Postgres,
                    "SELECT pg_sleep(0.1)",
                ))
                .await
        })
    }))
    .await;
    let row = observer
        .query_one(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT count(*) AS connections FROM pg_stat_activity WHERE application_name = $1",
            [application_name.into()],
        ))
        .await
        .unwrap()
        .unwrap();
    let connections: i64 = row.try_get("", "connections").unwrap();
    println!(
        "process_pools={pool_count}, concurrent_reads={}, connections={connections}, elapsed={:.2}s",
        pool_count * 8,
        started.elapsed().as_secs_f64()
    );
    results.expect("concurrent reads must complete without exhausting PostgreSQL");
    assert!(
        connections <= (pool_count * 2) as i64,
        "process pools retained {connections} connections; full local stack must leave room under PostgreSQL's default 100-connection limit"
    );
    for pool in &pools {
        pool.ping()
            .await
            .expect("pools must remain usable after the burst");
    }
}
