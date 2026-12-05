//! 本机服务外壳：Axum HTTP 接口与构建后的 Web UI，支持 Linux 与 Windows。

pub mod account_runner;
pub mod blocking;
pub mod dto;
pub mod http;
pub mod online_runner;
pub mod routes;
pub mod search_ports;
pub mod snapshot_runner;
pub mod state;
pub mod update_runner;

pub use account_runner::AccountRunner;
pub use online_runner::OnlineRunner;
pub use search_ports::{SearchPorts, SearchSettings, SyncStatus};
pub use snapshot_runner::{AsyncSnapshotSyncRunner, SnapshotSyncRequest, SnapshotSyncRunner};
pub use state::{AppState, AppStateBuilder, ServerOptions};
pub use update_runner::{UpdateReport, UpdateRequest, UpdateRunner};

use std::sync::Arc;

use axum::Router;

/// 创建本切片的路由：本地离线只读接口。
pub fn app(state: Arc<AppState>) -> Router {
    routes::router(state)
}

/// 读取环境变量并启动服务。
pub async fn run_from_env() -> anyhow::Result<()> {
    let options = ServerOptions::from_env()?;
    let state = Arc::new(AppState::new(options)?);
    let listener =
        tokio::net::TcpListener::bind((state.options.host.as_str(), state.options.port)).await?;
    println!(
        "yizhuan server: http://{}:{}",
        state.options.host, state.options.port
    );
    println!("  root: {}", state.options.root.display());
    println!("  data: {}", state.options.data_dir.display());
    axum::serve(
        listener,
        app(state).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;
    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
