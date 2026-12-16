mod logging;
mod routes;
mod state;

use a4n_error::AppError;
use a4n_runtime::AppState;
use axum::{Router, routing::get};
use std::sync::Arc;

pub use logging::init_tracing;
pub use routes::{
    api_router, dispatch_agent_host_command, dispatch_agent_host_command_value,
    dispatch_generation_start, dispatch_runtime_command_value,
};
pub use state::{ServerConfig, ServerState};

/// Serve the existing authenticated Agent callbacks against the native Host's runtime.
pub fn native_agent_router(runtime: AppState) -> Router {
    let state = ServerState::from_runtime(runtime);
    Router::new().nest("/internal", routes::internal_router(state))
}

/// Installs the Control-owned dispatcher for dynamically discovered Agent tools.
///
/// The same Runtime can be hosted by the Web Control process or by Tauri. Keep
/// this wiring here so both hosts execute the one Control command registry.
pub fn install_agent_host_dispatcher(runtime: &Arc<AppState>) -> Result<(), AppError> {
    let weak_runtime = Arc::downgrade(runtime);
    runtime.set_agent_host_dispatcher(Arc::new(move |user_id, _command, _payload, request| {
        let Some(runtime) = weak_runtime.upgrade() else {
            return Box::pin(async { Err("A4N Host 已退出".to_string()) });
        };
        Box::pin(async move {
            let authorized_user_id = runtime
                .authorize_agent_host_command(&request)
                .await
                .map_err(|error| error.to_string())?;
            if authorized_user_id != user_id {
                return Err("Agent Host command 用户身份与当前 Run 不一致".to_string());
            }
            dispatch_agent_host_command(&runtime, authorized_user_id, request).await
        })
    }))
}

const CONTROL_THREAD_STACK_SIZE: usize = 8 * 1024 * 1024;

pub fn run() -> anyhow::Result<()> {
    tokio::runtime::Builder::new_multi_thread()
        .thread_stack_size(CONTROL_THREAD_STACK_SIZE)
        .enable_all()
        .build()?
        .block_on(async_main())
}

async fn async_main() -> anyhow::Result<()> {
    init_tracing()?;

    let config = ServerConfig::from_env()?;
    let bind_addr = config.bind_addr;
    let state = ServerState::new(config).await?;
    let shutdown_state = state.clone();
    let app = Router::new()
        .route("/healthz", get(healthz))
        .nest("/api", api_router(state.clone()))
        .nest("/internal", routes::internal_router(state));
    let listener = tokio::net::TcpListener::bind(bind_addr).await?;

    tracing::info!("A4N Control listening on http://{bind_addr}");
    let serve_result = serve_with_startup(
        listener,
        app,
        shutdown_state.runtime().complete_host_startup(),
        shutdown_signal(),
    )
    .await;
    let shutdown_result = shutdown_state
        .runtime()
        .shutdown_managed_sidecars()
        .await
        .map_err(anyhow::Error::msg);
    match (serve_result, shutdown_result) {
        (Err(error), Err(cleanup)) => Err(anyhow::anyhow!(
            "{error:#}; 清理 Host 进程失败: {cleanup:#}"
        )),
        (Err(error), _) | (_, Err(error)) => Err(error),
        _ => Ok(()),
    }
}

async fn serve_with_startup(
    listener: tokio::net::TcpListener,
    app: Router,
    startup: impl std::future::Future<Output = Result<(), AppError>>,
    shutdown: impl std::future::Future<Output = ()>,
) -> anyhow::Result<()> {
    use std::future::IntoFuture;
    let stop = tokio_util::sync::CancellationToken::new();
    let serving = axum::serve(listener, app)
        .with_graceful_shutdown(stop.clone().cancelled_owned())
        .into_future();
    let lifecycle = async move {
        tokio::pin!(shutdown);
        tokio::select! {
            result = startup => result?,
            () = &mut shutdown => return Ok::<_, AppError>(()),
        }
        shutdown.await;
        Ok(())
    };
    tokio::pin!(serving, lifecycle);
    tokio::select! {
        result = &mut serving => result.map_err(anyhow::Error::from),
        result = &mut lifecycle => {
            stop.cancel();
            let serving = serving.await;
            match (result, serving) {
                (Err(error), Err(serving)) => Err(anyhow::anyhow!("{error}; 关闭 Control HTTP 失败: {serving}")),
                (Err(error), _) => Err(anyhow::Error::from(error)),
                (_, Err(error)) => Err(anyhow::Error::from(error)),
                _ => Ok(()),
            }
        }
    }
}

async fn healthz() -> &'static str {
    "ok"
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("install SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            _ = terminate.recv() => {},
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
    tracing::info!("A4N Control shutting down");
}

#[cfg(test)]
mod startup_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::sync::oneshot;
    use tokio_util::sync::CancellationToken;

    async fn read_core(url: &str) -> String {
        let address = url
            .strip_prefix("http://")
            .unwrap()
            .split('/')
            .next()
            .unwrap();
        let mut socket = tokio::net::TcpStream::connect(address).await.unwrap();
        socket
            .write_all(b"GET /core HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).await.unwrap();
        assert!(response.starts_with("HTTP/1.1 200 OK"));
        response.split_once("\r\n\r\n").unwrap().1.to_string()
    }

    async fn launch(
        startup: impl std::future::Future<Output = Result<(), AppError>> + Send + 'static,
    ) -> (
        String,
        CancellationToken,
        tokio::task::JoinHandle<anyhow::Result<()>>,
    ) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/core", listener.local_addr().unwrap());
        let shutdown = CancellationToken::new();
        let task = tokio::spawn(serve_with_startup(
            listener,
            Router::new().route("/core", get(|| async { "core ready" })),
            startup,
            shutdown.clone().cancelled_owned(),
        ));
        (url, shutdown, task)
    }

    #[tokio::test]
    async fn core_serves_during_optional_startup_and_shutdown_releases_it() {
        struct DropProbe(Arc<AtomicBool>);
        impl Drop for DropProbe {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let dropped = Arc::new(AtomicBool::new(false));
        let probe = DropProbe(dropped.clone());
        let (started, entered) = oneshot::channel();
        let (url, shutdown, task) = launch(async move {
            let _probe = probe;
            started.send(()).unwrap();
            std::future::pending::<()>().await;
            Ok(())
        })
        .await;
        tokio::time::timeout(Duration::from_secs(2), entered)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(read_core(&url).await, "core ready");
        shutdown.cancel();
        tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(dropped.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn fatal_startup_error_is_reported_and_closes_the_listener() {
        let (fail, wait) = oneshot::channel();
        let (url, _shutdown, task) = launch(async move {
            wait.await.unwrap();
            Err(AppError::ConfigError("startup cleanup failed".into()))
        })
        .await;
        assert_eq!(read_core(&url).await, "core ready");
        fail.send(()).unwrap();
        let failure = tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert!(failure.to_string().contains("startup cleanup failed"));
        let address = url
            .strip_prefix("http://")
            .unwrap()
            .split('/')
            .next()
            .unwrap();
        assert!(tokio::net::TcpStream::connect(address).await.is_err());
    }

    #[tokio::test]
    async fn completed_optional_startup_keeps_core_serving_until_shutdown() {
        let (url, shutdown, task) = launch(async { Ok(()) }).await;
        assert_eq!(read_core(&url).await, "core ready");
        shutdown.cancel();
        tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }
}
