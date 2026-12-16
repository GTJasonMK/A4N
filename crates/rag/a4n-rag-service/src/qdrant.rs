use std::{
    future::Future,
    net::{Ipv4Addr, TcpListener},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

use a4n_rag_index::{QdrantStoreConfig, QdrantVectorStore};
use a4n_rag_sidecar_contract::RAG_QDRANT_BINARY_ENV;
use anyhow::{Context, bail};
use tokio::process::{Child, Command};

pub(crate) struct ManagedQdrant(Child);

pub(crate) async fn connect(
    data_dir: &Path,
) -> anyhow::Result<(Arc<QdrantVectorStore>, Option<ManagedQdrant>)> {
    if std::env::var_os("A4N_QDRANT_URL").is_some() {
        return Ok((QdrantVectorStore::connect_from_env().await?, None));
    }
    let executable = PathBuf::from(
        std::env::var_os(RAG_QDRANT_BINARY_ENV)
            .context("请配置外部 Qdrant，或安装并启用本机 Qdrant 功能包")?,
    );
    if !executable.is_absolute() || !executable.is_file() {
        bail!("{RAG_QDRANT_BINARY_ENV} 必须指向本机 Qdrant 程序的绝对路径");
    }
    let storage = std::path::absolute(data_dir.join("qdrant"))?;
    std::fs::create_dir_all(&storage)?;
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port();
    let url = format!("http://127.0.0.1:{port}");
    let key = uuid::Uuid::new_v4().simple().to_string();
    let mut command = Command::new(executable);
    command
        .current_dir(&storage)
        .env_clear()
        .env("QDRANT__SERVICE__HOST", "127.0.0.1")
        .env("QDRANT__SERVICE__HTTP_PORT", "0")
        .env("QDRANT__SERVICE__GRPC_PORT", port.to_string())
        .env("QDRANT__SERVICE__API_KEY", &key)
        .env("QDRANT__SERVICE__ENABLE_CORS", "false")
        .env("QDRANT__CLUSTER__ENABLED", "false")
        .env("QDRANT__TELEMETRY_DISABLED", "true")
        .env("QDRANT__STORAGE__STORAGE_PATH", storage.join("storage"))
        .env("QDRANT__STORAGE__SNAPSHOTS_PATH", storage.join("snapshots"))
        .stdin(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    if let Some(system_root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", system_root);
    }
    a4n_worker_runtime::configure_parent_death_signal(command.as_std_mut());
    let pid_owner = ManagedQdrant(command.spawn().context("启动本机 Qdrant 失败")?);
    let (store, backend) = pid_owner.wait_for_start(url, key).await?;
    Ok((store, Some(backend)))
}

impl ManagedQdrant {
    async fn wait_for_start(
        mut self,
        url: String,
        key: String,
    ) -> anyhow::Result<(Arc<QdrantVectorStore>, Self)> {
        let config = QdrantStoreConfig::with_connection(url, Some(key))?;
        let connect = async {
            loop {
                match QdrantVectorStore::connect(config.clone()).await {
                    Ok(store) => return store,
                    Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                }
            }
        };
        let store = tokio::select! {
            status = self.0.wait() => bail!("本机 Qdrant 在就绪前退出: {}", status?),
            result = tokio::time::timeout(Duration::from_secs(10), connect) => {
                match result {
                    Ok(store) => store,
                    Err(_) => {
                        self.stop().await.context("停止启动超时的本机 Qdrant 失败")?;
                        bail!("本机 Qdrant 就绪超时");
                    }
                }
            }
        };
        Ok((store, self))
    }

    pub(crate) async fn serve(
        mut self,
        serve: impl Future<Output = anyhow::Result<()>>,
    ) -> anyhow::Result<()> {
        let result = tokio::select! {
            status = self.0.wait() => bail!("本机 Qdrant 意外退出: {}", status?),
            result = serve => result,
        };
        self.stop().await.context("停止本机 Qdrant 失败")?;
        result
    }

    async fn stop(&mut self) -> std::io::Result<()> {
        #[cfg(unix)]
        if let Some(pid) = self.0.id() {
            // SAFETY: the unreaped child owns this process ID.
            if unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) } == 0
                && let Ok(wait) = tokio::time::timeout(Duration::from_secs(3), self.0.wait()).await
            {
                wait?;
                return Ok(());
            }
        }
        self.0.kill().await
    }
}
