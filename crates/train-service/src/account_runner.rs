//! 账号执行器：路由只做本机 / 同源校验与响应拼装。

use std::path::Path;

use async_trait::async_trait;
use tokio::sync::Mutex;
use train_core::ParsedUpcomingTrips;
use train_host::account::{
    AccountClient, AccountError, AccountOptions, AccountQrPoll, AccountQrStart, AccountStatus,
};
use train_host::data_source::UpstreamOrigins;
use train_host::online::HttpTransport;

/// 可注入的账号入口；测试用它替换真实 12306 访问。
#[async_trait]
pub trait AccountRunner: Send + Sync {
    async fn status(&self) -> AccountStatus;
    async fn start_qr(&self) -> Result<AccountQrStart, String>;
    async fn poll_qr(&self, id: &str) -> Result<AccountQrPoll, String>;
    async fn logout(&self);
    async fn upcoming_trips(&self) -> Result<ParsedUpcomingTrips, AccountError>;
}

pub struct LocalAccountRunner {
    client: Mutex<AccountClient<HttpTransport>>,
}

impl LocalAccountRunner {
    pub fn new(data_dir: &Path, origins: UpstreamOrigins) -> Self {
        let session_path = data_dir.join("account").join("session.json");
        let options = AccountOptions {
            origins,
            ..AccountOptions::default()
        }
        .with_session_path(session_path);
        Self {
            client: Mutex::new(AccountClient::new(HttpTransport, options)),
        }
    }
}

#[async_trait]
impl AccountRunner for LocalAccountRunner {
    async fn status(&self) -> AccountStatus {
        self.client.lock().await.status().await
    }

    async fn start_qr(&self) -> Result<AccountQrStart, String> {
        self.client.lock().await.start_qr().await
    }

    async fn poll_qr(&self, id: &str) -> Result<AccountQrPoll, String> {
        self.client.lock().await.poll_qr(id).await
    }

    async fn logout(&self) {
        self.client.lock().await.logout().await;
    }

    async fn upcoming_trips(&self) -> Result<ParsedUpcomingTrips, AccountError> {
        self.client.lock().await.upcoming_trips().await
    }
}
