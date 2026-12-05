//! 宿主层的阻塞桥：SQLite、文件与解析工作不直接占用 async worker。
//!
//! 服务端注入有界池实现；其他外壳可以退化为 `spawn_blocking`。

use std::future::Future;
use std::pin::Pin;

pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// 把一个 `'static` 闭包交给阻塞执行器；返回的 future 只负责等待完成。
pub trait BlockingBridge: Send + Sync {
    fn run(&self, task: Box<dyn FnOnce() + Send + 'static>) -> BoxFuture<Result<(), String>>;
}

/// 默认实现：直接使用 tokio 的 blocking 池。
pub struct TokioBlockingBridge;

impl BlockingBridge for TokioBlockingBridge {
    fn run(&self, task: Box<dyn FnOnce() + Send + 'static>) -> BoxFuture<Result<(), String>> {
        Box::pin(async move {
            tokio::task::spawn_blocking(task)
                .await
                .map_err(|error| error.to_string())
        })
    }
}

/// 在阻塞桥上执行闭包并取回结果；任务 panic 或取消会转成错误。
pub async fn run<T, F>(bridge: &dyn BlockingBridge, task: F) -> Result<T, String>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    let (sender, receiver) = tokio::sync::oneshot::channel();
    bridge
        .run(Box::new(move || {
            let _ = sender.send(task());
        }))
        .await?;
    receiver.await.map_err(|_| "阻塞任务被取消".to_string())
}
