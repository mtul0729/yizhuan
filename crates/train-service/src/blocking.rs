//! 有界 blocking 池：CPU 与 SQLite 工作不直接占用 tokio 的 blocking 线程。
//!
//! 并发上限取可用核数并限制在 4..=32；搜索、快照读取和更新共用同一上限，
//! 避免大量请求同时把 CPU 与数据库连接压到几百个线程上。

use std::sync::LazyLock;

use tokio::sync::Semaphore;
use train_host::blocking::{BlockingBridge, BoxFuture};

static LIMIT: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(limit()));

fn limit() -> usize {
    std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(4)
        .clamp(4, 32)
}

/// 在全局并发上限内执行一段阻塞工作；取消时任务仍会跑完。
pub async fn run<F, T>(task: F) -> Result<T, tokio::task::JoinError>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    let _permit = LIMIT.acquire().await.expect("blocking semaphore 不会关闭");
    tokio::task::spawn_blocking(task).await
}

/// 把服务的进程级有界池暴露给宿主异步编排。
pub struct ServiceBlockingBridge;

impl BlockingBridge for ServiceBlockingBridge {
    fn run(&self, task: Box<dyn FnOnce() + Send + 'static>) -> BoxFuture<Result<(), String>> {
        Box::pin(async move { run(task).await.map_err(|error| error.to_string()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn runs_closure_and_returns_value() {
        let value = run(|| 6 * 7).await.unwrap();
        assert_eq!(value, 42);
    }

    #[test]
    fn limit_stays_bounded() {
        assert!((4..=32).contains(&limit()));
    }
}
