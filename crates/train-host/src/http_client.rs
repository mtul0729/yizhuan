//! 进程内共享的阻塞 HTTP 客户端。
//!
//! 复用连接池与 TLS 会话；单次请求的超时由调用方通过
//! `RequestBuilder::timeout` 指定。

use std::sync::OnceLock;

use reqwest::blocking::Client;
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

/// 不跟随重定向的共享客户端，用于需要观察 3xx 的登录流程。
pub(crate) fn shared_no_redirect() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(|| build(Policy::none()))
}
