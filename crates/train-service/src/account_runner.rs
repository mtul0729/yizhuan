//! 账号执行器：路由只做本机 / 同源校验与响应拼装。

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use train_core::ParsedUpcomingTrips;
use train_host::account::{
    AccountClient, AccountError, AccountOptions, AccountQrPoll, AccountQrStart, AccountStatus,
};
use train_host::online::UreqTransport;

/// 可注入的账号入口；测试用它替换真实 12306 访问。
pub trait AccountRunner: Send + Sync {
    fn status(&self) -> AccountStatus;
    fn start_qr(&self) -> Result<AccountQrStart, String>;
    fn poll_qr(&self, id: &str) -> Result<AccountQrPoll, String>;
    fn logout(&self);
    fn upcoming_trips(&self) -> Result<ParsedUpcomingTrips, AccountError>;
}

pub struct LocalAccountRunner {
    client: Mutex<AccountClient<UreqTransport>>,
}

impl LocalAccountRunner {
    pub fn new(data_dir: &Path) -> Self {
        let session_path = data_dir.join("account").join("session.json");
        let options = AccountOptions::default().with_session_path(session_path);
        Self {
            client: Mutex::new(AccountClient::new(UreqTransport, options)),
        }
    }

    fn lock(&self) -> MutexGuard<'_, AccountClient<UreqTransport>> {
        self.client
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl AccountRunner for LocalAccountRunner {
    fn status(&self) -> AccountStatus {
        self.lock().status()
    }

    fn start_qr(&self) -> Result<AccountQrStart, String> {
        self.lock().start_qr()
    }

    fn poll_qr(&self, id: &str) -> Result<AccountQrPoll, String> {
        self.lock().poll_qr(id)
    }

    fn logout(&self) {
        self.lock().logout();
    }

    fn upcoming_trips(&self) -> Result<ParsedUpcomingTrips, AccountError> {
        self.lock().upcoming_trips()
    }
}
