//! 在线增强执行器：路由只做校验，12306 访问与缓存留在本执行器。

use std::path::Path;

use async_trait::async_trait;
use train_core::{OnlineEnhancementResult, OnlineQuery, SeatChangeResult};
use train_host::data_source::UpstreamOrigins;
use train_host::online::{
    ClientOptions, HttpTransport, OnlineClient, SeatStops, SqliteOnlineCache,
};
use train_host::snapshots::resolve_snapshot_db;

/// 可注入的在线查询入口；测试用它替换真实 12306 访问。
#[async_trait]
pub trait OnlineRunner: Send + Sync {
    async fn query(&self, query: &OnlineQuery) -> Result<OnlineEnhancementResult, String>;
    async fn seat_change(
        &self,
        query: &OnlineQuery,
        stops: SeatStops,
    ) -> Result<SeatChangeResult, String>;
}

pub struct LocalOnlineRunner {
    client: OnlineClient<HttpTransport>,
}

impl LocalOnlineRunner {
    pub fn new(data_dir: &Path, origins: UpstreamOrigins) -> Self {
        let db_path = resolve_snapshot_db(data_dir, None);
        let mut client = OnlineClient::new(
            HttpTransport,
            ClientOptions {
                origins,
                ..ClientOptions::default()
            },
        );
        if db_path.is_file()
            && let Ok(cache) =
                SqliteOnlineCache::open(&db_path, jiff::Timestamp::now().as_millisecond())
        {
            client = client.with_cache(Box::new(cache));
        }
        Self { client }
    }
}

#[async_trait]
impl OnlineRunner for LocalOnlineRunner {
    async fn query(&self, query: &OnlineQuery) -> Result<OnlineEnhancementResult, String> {
        Ok(self.client.query(query).await)
    }

    async fn seat_change(
        &self,
        query: &OnlineQuery,
        stops: SeatStops,
    ) -> Result<SeatChangeResult, String> {
        Ok(self.client.seat_change(query, stops).await)
    }
}
