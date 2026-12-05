//! 查询期间的按需补全适配：把车站大屏、停站同步与 SQLite 观测接到核心纯函数。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use train_core::{
    DISCOVERY_AUDIT_SOURCE, DiscoverTransferOptions, DiscoverTransferResult, DiscoverWindowOptions,
    DiscoverWindowResult, DiscoveryPlanEffectDelta, discover_transfer_segments,
    discover_window_trains,
};

use crate::snapshots::{SqliteDiscoveryStatsStore, SqliteJsonCache, SqliteSnapshotLedger};
use crate::{station_board, train_stops};

/// 搜索结果触发补全所需的端口；测试用假实现验证执行顺序与降级。
pub trait QueryDiscoveryPort {
    fn direct(
        &mut self,
        service_date: &str,
        from: &str,
        to: &str,
    ) -> Result<DiscoverWindowResult, String>;

    fn transfer(
        &mut self,
        options: &DiscoverTransferOptions<'_>,
    ) -> Result<DiscoverTransferResult, String>;

    fn record_plan_effect(
        &mut self,
        service_date: &str,
        from: &str,
        to: &str,
        plans_before: usize,
        plans_after: usize,
    ) -> Result<(), String>;
}

/// 一次查询内的补全适配器；数据库连接在命令生命周期内复用。
pub struct QueryDiscovery {
    runtime_dir: PathBuf,
    budget: usize,
    ledger: SqliteSnapshotLedger,
    cache: SqliteJsonCache,
    stats: SqliteDiscoveryStatsStore,
}

impl QueryDiscovery {
    pub fn open(db_path: &Path, runtime_dir: &Path, budget: usize, now_ms: i64) -> Result<Self> {
        let ledger = SqliteSnapshotLedger::open(db_path)
            .with_context(|| format!("打开快照账本失败：{}", db_path.display()))?;
        let cache = SqliteJsonCache::open(db_path, now_ms)
            .with_context(|| format!("打开补全缓存失败：{}", db_path.display()))?;
        let stats = SqliteDiscoveryStatsStore::open_writable(db_path)
            .with_context(|| format!("打开发现统计失败：{}", db_path.display()))?;
        Ok(Self {
            runtime_dir: runtime_dir.to_path_buf(),
            budget,
            ledger,
            cache,
            stats,
        })
    }

    fn discover(
        &mut self,
        service_date: &str,
        from: &str,
        to: &str,
        budget: usize,
    ) -> Result<DiscoverWindowResult, String> {
        let now_ms = jiff::Timestamp::now().as_millisecond();
        let log = |line: &str| eprintln!("[补全] {line}");
        let options = DiscoverWindowOptions {
            service_date,
            from,
            to,
            budget: Some(budget),
            ttl_ms: None,
            now_ms,
            source: Some(DISCOVERY_AUDIT_SOURCE),
            source_priority: 100,
            log: Some(&log),
        };
        let runtime_dir = self.runtime_dir.clone();
        let mut board_log = |line: &str| eprintln!("[补全] {line}");
        let mut discover = |date: &str, stations: &[String]| {
            station_board::fetch_station_board(&runtime_dir, date, stations, &mut board_log)
        };
        let mut fetch = |train_no: &str, service_date: &str| {
            train_stops::fetch_train_stops(train_no, service_date)
        };
        discover_window_trains(
            &options,
            &mut self.ledger,
            Some(&mut self.cache),
            &mut discover,
            &mut fetch,
            Some(&mut self.stats),
        )
    }
}

impl QueryDiscoveryPort for QueryDiscovery {
    fn direct(
        &mut self,
        service_date: &str,
        from: &str,
        to: &str,
    ) -> Result<DiscoverWindowResult, String> {
        let budget = self.budget;
        self.discover(service_date, from, to, budget)
    }

    fn transfer(
        &mut self,
        options: &DiscoverTransferOptions<'_>,
    ) -> Result<DiscoverTransferResult, String> {
        let mut discover = |service_date: &str, from: &str, to: &str, budget: usize| {
            self.discover(service_date, from, to, budget)
        };
        discover_transfer_segments(options, &mut discover)
    }

    fn record_plan_effect(
        &mut self,
        service_date: &str,
        from: &str,
        to: &str,
        plans_before: usize,
        plans_after: usize,
    ) -> Result<(), String> {
        let at = format!("{:.3}", jiff::Timestamp::now());
        let delta = DiscoveryPlanEffectDelta {
            service_date: service_date.to_string(),
            from_station: from.to_string(),
            to_station: to.to_string(),
            plans_before,
            plans_after,
            at,
        };
        self.stats
            .record_plan_effect(&delta)
            .map_err(|error| error.to_string())
    }
}
