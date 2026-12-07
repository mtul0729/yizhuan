//! 在线增强执行器：路由只做校验，12306 访问与缓存留在本执行器。

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use train_core::{OnlineEnhancementResult, OnlineQuery, SeatChangeResult, dual_number_aliases};
use train_host::data::load_dual_number_aliases;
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
    data_dir: PathBuf,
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
        Self {
            client,
            data_dir: data_dir.to_path_buf(),
        }
    }

    fn aliases_for(&self, train: &str) -> Vec<String> {
        let aliases = load_dual_number_aliases(&self.data_dir);
        dual_number_aliases(&aliases, train).to_vec()
    }
}

#[async_trait]
impl OnlineRunner for LocalOnlineRunner {
    async fn query(&self, query: &OnlineQuery) -> Result<OnlineEnhancementResult, String> {
        let aliases = self.aliases_for(&query.train);
        Ok(self.client.query_with_aliases(query, &aliases).await)
    }

    async fn seat_change(
        &self,
        query: &OnlineQuery,
        stops: SeatStops,
    ) -> Result<SeatChangeResult, String> {
        let aliases = self.aliases_for(&query.train);
        Ok(self
            .client
            .seat_change_with_aliases(query, &aliases, stops)
            .await)
    }
}
