//! 在线增强执行器：路由只做校验，12306 访问与缓存留在本执行器。

use std::path::Path;
use std::sync::Mutex;

use train_core::{OnlineEnhancementResult, OnlineQuery, SeatChangeResult};
use train_host::online::{
    ClientOptions, HttpTransport, OnlineClient, SeatStops, SqliteOnlineCache,
};
use train_host::snapshots::resolve_snapshot_db;

/// 可注入的在线查询入口；测试用它替换真实 12306 访问。
pub trait OnlineRunner: Send + Sync {
    fn query(&self, query: &OnlineQuery) -> Result<OnlineEnhancementResult, String>;
    fn seat_change(
        &self,
        query: &OnlineQuery,
        stops: SeatStops,
    ) -> Result<SeatChangeResult, String>;
}

pub struct LocalOnlineRunner {
    client: Mutex<OnlineClient<HttpTransport>>,
}

impl LocalOnlineRunner {
    pub fn new(data_dir: &Path) -> Self {
        let db_path = resolve_snapshot_db(data_dir, None);
        let mut client = OnlineClient::new(HttpTransport, ClientOptions::default());
        if db_path.is_file()
            && let Ok(cache) =
                SqliteOnlineCache::open(&db_path, jiff::Timestamp::now().as_millisecond())
        {
            client = client.with_cache(Box::new(cache));
        }
        Self {
            client: Mutex::new(client),
        }
    }
}

impl OnlineRunner for LocalOnlineRunner {
    fn query(&self, query: &OnlineQuery) -> Result<OnlineEnhancementResult, String> {
        let client = self
            .client
            .lock()
            .map_err(|_| "在线查询锁已损坏".to_string())?;
        Ok(client.query(query))
    }

    fn seat_change(
        &self,
        query: &OnlineQuery,
        stops: SeatStops,
    ) -> Result<SeatChangeResult, String> {
        let client = self
            .client
            .lock()
            .map_err(|_| "在线查询锁已损坏".to_string())?;
        Ok(client.seat_change(query, stops))
    }
}
