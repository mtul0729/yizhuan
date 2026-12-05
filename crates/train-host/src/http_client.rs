//! 进程内共享的 HTTP 客户端。
//!
//! 复用连接池与 TLS 会话；单次请求的超时由调用方通过
//! `RequestBuilder::timeout` 指定。

use std::sync::OnceLock;

use reqwest::blocking::Client;
use reqwest::Client as AsyncClient;
use reqwest::redirect::Policy;

fn build(policy: Policy) -> Client {
    Client::builder()
        .redirect(policy)
        .build()
        .expect("初始化 HTTP 客户端失败")
}

/// 跟随重定向的共享客户端（最长 10 跳，与 reqwest 默认一致）。
pub(crate) fn shared() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(|| build(Policy::limited(10)))
}

fn build_async(policy: Policy) -> AsyncClient {
    AsyncClient::builder()
        .redirect(policy)
        .build()
        .expect("初始化异步 HTTP 客户端失败")
}

/// 跟随重定向的共享异步客户端。
pub(crate) fn shared_async() -> &'static AsyncClient {
    static CLIENT: OnceLock<AsyncClient> = OnceLock::new();
    CLIENT.get_or_init(|| build_async(Policy::limited(10)))
}

/// 不跟随重定向的共享异步客户端。
pub(crate) fn shared_async_no_redirect() -> &'static AsyncClient {
    static CLIENT: OnceLock<AsyncClient> = OnceLock::new();
    CLIENT.get_or_init(|| build_async(Policy::none()))
}
