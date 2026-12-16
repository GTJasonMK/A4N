use crate::{
    command_registry, commands, environment, logging, media_protocol, server_process, setup, window,
};
use a4n_config::app_config::AppConfig;
use a4n_runtime::host_api::auth_records::{
    BootstrapAdmin, require_existing_user_or_bootstrap_admin,
};
use a4n_storage::paths::AppPaths;
use tauri::Manager;

pub(crate) fn run() {
    let context = tauri::generate_context!();
    setup::configure_bundled_sidecar_resources(context.package_info())
        .expect("配置桌面打包资源失败");
    let native_worker_settings = match environment::api_mode() {
        Ok(environment::ApiMode::Native) => match server_process::NativeWorkerSettings::prepare() {
            Ok(settings) => Some(settings),
            Err(error) => {
                eprintln!("准备 Native worker 配置失败: {error}");
                return;
            }
        },
        _ => None,
    };
    let early_log_dir = environment::early_log_dir().expect("日志目录配置无效");
    logging::init(early_log_dir).expect("日志系统初始化失败");

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(commands::generation_tasks::GenerationSubscriptionRegistry::default())
        .manage(commands::auth::OAuthBrowserState::default())
        .manage(commands::updates::UpdateInstallState::default())
        .register_uri_scheme_protocol("a4n-media", media_protocol::handle_request)
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                window
                    .app_handle()
                    .state::<commands::auth::OAuthBrowserState>()
                    .cancel_window(window.label());
                // 与 process 证据共用唯一清理入口，禁止旁路 cancel_window。
                commands::generation_tasks::handle_window_destroyed(
                    window
                        .app_handle()
                        .state::<commands::generation_tasks::GenerationSubscriptionRegistry>()
                        .inner(),
                    window.label(),
                );
            }
        })
        .setup(move |app| {
            install_signal_exit(app.handle())?;
            match environment::api_mode().map_err(std::io::Error::other)? {
                environment::ApiMode::Native => setup_local_runtime(
                    app,
                    native_worker_settings
                        .ok_or_else(|| std::io::Error::other("Native worker 配置未在启动前准备"))?,
                )?,
                environment::ApiMode::Http { remote_only } => setup_http_mode(app, remote_only)?,
            }
            Ok(())
        })
        .invoke_handler(command_registry::handler())
        .build(context)
        .expect("启动 A4N 应用失败");

    app.run(|app_handle, event| match event {
        tauri::RunEvent::Ready => {
            if let Some(window) = app_handle.get_webview_window("main") {
                if let Err(error) = window.show() {
                    tracing::error!(%error, "显示 A4N 主窗口失败");
                }
                if let Err(error) = window.set_focus() {
                    tracing::error!(%error, "聚焦 A4N 主窗口失败");
                }
            } else {
                tracing::error!("A4N 主窗口未创建");
            }
        }
        tauri::RunEvent::Exit => {
            if let Some(server) = app_handle.try_state::<server_process::LocalServerProcess>() {
                server.stop();
            }
            if let Some(state) = app_handle.try_state::<a4n_runtime::AppState>()
                && let Err(error) =
                    tauri::async_runtime::block_on(state.shutdown_managed_sidecars())
            {
                tracing::error!(%error, "停止 managed sidecars 失败");
            }
            if let Some(workers) = app_handle.try_state::<server_process::NativeWorkerProcesses>() {
                workers.stop();
            }
        }
        _ => {}
    });
}

fn setup_http_mode(
    app: &mut tauri::App,
    remote_only: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let config = if remote_only {
        AppConfig::default()
    } else {
        setup::load_config(app.handle())
            .map_err(|error| std::io::Error::other(error.to_string()))?
    };
    if !remote_only {
        configure_local_server_runtime();
    }
    app_paths(&config).ensure_dirs()?;
    let api_base_url = if !remote_only {
        let (server, api_base_url) = tauri::async_runtime::block_on(
            server_process::LocalServerProcess::start(app.handle(), &config),
        )?;
        app.manage(server);
        Some(api_base_url)
    } else {
        None
    };
    app.manage(commands::frontend_state::FrontendStatePath(
        app_paths(&config).frontend_state_file(),
    ));
    let device_embedding = remote_only && cfg!(feature = "local-embedding");
    if device_embedding {
        app.manage(commands::config::local_embedding::LocalEmbeddingRuntimeState::new(&config));
    }
    window::create_main_window(app, &config, api_base_url.as_deref(), device_embedding)?;
    tracing::info!(
        remote_only,
        api_base_url = ?api_base_url.or_else(|| std::env::var("VITE_A4N_API_BASE_URL").ok()),
        device_embedding,
        "A4N Tauri HTTP 模式启动完成"
    );
    Ok(())
}

fn configure_local_server_runtime() {
    if std::env::var_os("A4N_RUNTIME_PROFILE").is_none() {
        // SAFETY: Tauri setup runs before the local Server child is spawned.
        unsafe { std::env::set_var("A4N_RUNTIME_PROFILE", "sidecar") };
    }
    if std::env::var_os("A4N_MANAGED_SIDECARS").is_none() {
        // SAFETY: Tauri setup runs before the local Server child is spawned.
        unsafe { std::env::set_var("A4N_MANAGED_SIDECARS", "1") };
    }
}

fn setup_local_runtime(
    app: &mut tauri::App,
    (worker_settings, control_listener): (
        server_process::NativeWorkerSettings,
        std::net::TcpListener,
    ),
) -> Result<(), Box<dyn std::error::Error>> {
    let config = setup::load_native_config(app.handle())?;
    let bootstrap_admin = BootstrapAdmin::from_env()?;
    app_paths(&config).ensure_dirs()?;
    server_process::run_native_migration(app.handle(), &config)?;
    let mut workers = tauri::async_runtime::block_on(worker_settings.start(app.handle(), &config))?;
    let app_state = tauri::async_runtime::block_on(crate::setup::initialize(config))?;
    if let Some(admin) = &bootstrap_admin {
        tauri::async_runtime::block_on(require_existing_user_or_bootstrap_admin(
            &app_state,
            Some(admin.credentials()),
        ))?;
    }
    let app_state = std::sync::Arc::new(app_state);
    a4n_control::install_agent_host_dispatcher(&app_state)?;
    workers.serve_agent_host(control_listener, &app_state)?;
    app.manage(workers);
    app.manage(commands::frontend_state::FrontendStatePath(
        app_paths(app_state.host_app_config()).frontend_state_file(),
    ));
    window::create_main_window(app, app_state.host_app_config(), None, false)?;
    // Keep an Arc alive so the dispatcher can upgrade its weak reference, and
    // retain the existing AppState-managed command contract for all commands.
    app.manage(app_state.clone());
    app.manage((*app_state).clone());
    let app_handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = app_state.complete_host_startup().await {
            tracing::error!(%error, "Native Host 后台恢复失败");
            app_handle.exit(1);
        }
    });
    tracing::info!("A4N 原生 Tauri API 兼容模式启动完成");
    Ok(())
}

fn app_paths(config: &AppConfig) -> AppPaths {
    AppPaths::new(
        config.data_dir.clone(),
        config.cache_dir.clone(),
        config.temp_dir.clone(),
        config.log_dir.clone(),
    )
}

#[cfg(unix)]
fn install_signal_exit(app: &tauri::AppHandle) -> Result<(), std::io::Error> {
    let mut terminate = tauri::async_runtime::block_on(async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    })?;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        terminate.recv().await;
        app.exit(0);
    });
    Ok(())
}

#[cfg(not(unix))]
fn install_signal_exit(_: &tauri::AppHandle) -> Result<(), std::io::Error> {
    Ok(())
}
