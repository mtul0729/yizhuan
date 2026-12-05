//! CLI 共享 runtime：只有最外层命令阻塞，宿主层保持 async。

use std::future::Future;
use std::sync::OnceLock;

use tokio::runtime::{Builder, Runtime};

static RUNTIME: OnceLock<Runtime> = OnceLock::new();

pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    RUNTIME
        .get_or_init(|| {
            Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("创建 CLI runtime 失败")
        })
        .block_on(future)
}
