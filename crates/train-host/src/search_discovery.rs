//! 查询期间的按需补全适配：把车站大屏、停站同步与 SQLite 观测接到核心纯函数。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use async_trait::async_trait;
use train_core::{
    DEFAULT_DISCOVERY_TTL_MS, DISCOVERY_AUDIT_SOURCE, DISCOVERY_CACHE_NAMESPACE,
    DiscoverTransferOptions, DiscoverTransferResult, DiscoverWindowOptions, DiscoverWindowResult,
    DiscoveryCache, DiscoveryCoverage, DiscoveryPlanEffectDelta, DiscoveryStatsSink,
    DiscoverySyncTally, TrainStopStore, TrainStopSyncOptions, TransferTarget,
    discover_transfer_segments, discover_window_trains, discovery_audit_delta,
    discovery_selection_reason, empty_discovery_result, filter_cached_candidates, is_iso_date,
    plan_board_candidates, plan_discovery_budget, sync_train_stops,
};

use crate::blocking::{BlockingBridge, run as blocking_run};
use crate::snapshots::{SqliteDiscoveryStatsStore, SqliteJsonCache, SqliteSnapshotLedger};
use crate::{station_board, train_stops};

fn discovery_log(line: &str) {
    eprintln!("[补全] {line}");
}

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
        let options = DiscoverWindowOptions {
            service_date,
            from,
            to,
            budget: Some(budget),
            ttl_ms: None,
            now_ms,
            source: Some(DISCOVERY_AUDIT_SOURCE),
            source_priority: 100,
            log: None,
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

/// 服务端查询补全的异步端口；网络直接 `await`，SQLite 走阻塞桥。
#[async_trait]
pub trait AsyncQueryDiscoveryPort: Send {
    async fn direct(
        &mut self,
        service_date: &str,
        from: &str,
        to: &str,
    ) -> Result<DiscoverWindowResult, String>;

    async fn transfer(
        &mut self,
        targets: &[TransferTarget],
        to: &str,
        per_hub_budget: usize,
        exclude: &[String],
    ) -> Result<DiscoverTransferResult, String>;

    async fn record_plan_effect(
        &mut self,
        service_date: &str,
        from: &str,
        to: &str,
        plans_before: usize,
        plans_after: usize,
    ) -> Result<(), String>;
}

/// 异步查询补全适配器；数据库连接通过 `Arc<Mutex<_>>` 在阻塞任务内独占。
pub struct AsyncQueryDiscovery {
    runtime_dir: PathBuf,
    budget: usize,
    ledger: Arc<Mutex<SqliteSnapshotLedger>>,
    cache: Arc<Mutex<SqliteJsonCache>>,
    stats: Arc<Mutex<SqliteDiscoveryStatsStore>>,
    bridge: Arc<dyn BlockingBridge>,
}

impl AsyncQueryDiscovery {
    pub fn open(
        db_path: &Path,
        runtime_dir: &Path,
        budget: usize,
        now_ms: i64,
        bridge: Arc<dyn BlockingBridge>,
    ) -> Result<Self> {
        let ledger = SqliteSnapshotLedger::open(db_path)
            .with_context(|| format!("打开快照账本失败：{}", db_path.display()))?;
        let cache = SqliteJsonCache::open(db_path, now_ms)
            .with_context(|| format!("打开补全缓存失败：{}", db_path.display()))?;
        let stats = SqliteDiscoveryStatsStore::open_writable(db_path)
            .with_context(|| format!("打开发现统计失败：{}", db_path.display()))?;
        Ok(Self {
            runtime_dir: runtime_dir.to_path_buf(),
            budget,
            ledger: Arc::new(Mutex::new(ledger)),
            cache: Arc::new(Mutex::new(cache)),
            stats: Arc::new(Mutex::new(stats)),
            bridge,
        })
    }

    async fn record_result(&self, now_ms: i64, source: &str, result: &DiscoverWindowResult) {
        let delta = {
            let options = DiscoverWindowOptions {
                service_date: &result.service_date,
                from: &result.from,
                to: &result.to,
                budget: None,
                ttl_ms: None,
                now_ms,
                source: Some(source),
                source_priority: 100,
                log: None,
            };
            discovery_audit_delta(&options, result)
        };
        let delta = match delta {
            Ok(delta) => delta,
            Err(error) => {
                eprintln!("发现统计写入失败（不影响补全）：{error}");
                return;
            }
        };
        let stats = Arc::clone(&self.stats);
        let outcome = blocking_run(self.bridge.as_ref(), move || -> Result<(), String> {
            let mut stats = stats.lock().map_err(|_| "发现统计锁已中毒".to_string())?;
            stats.record(&delta).map_err(|error| error.to_string())
        })
        .await;
        if let Err(error) = outcome {
            eprintln!("发现统计写入失败（不影响补全）：{error}");
        }
    }

    async fn discover(
        &mut self,
        service_date: &str,
        from: &str,
        to: &str,
        budget: usize,
    ) -> Result<DiscoverWindowResult, String> {
        if !is_iso_date(service_date) {
            return Err(format!("服务日不合法：{service_date}"));
        }
        if from.is_empty() || to.is_empty() || from == to {
            return Ok(empty_discovery_result(
                service_date,
                from,
                to,
                "查询站对不合法",
            ));
        }
        let now_ms = jiff::Timestamp::now().as_millisecond();
        let source = DISCOVERY_AUDIT_SOURCE;

        let coverage = {
            let ledger = Arc::clone(&self.ledger);
            let date = service_date.to_string();
            let from = from.to_string();
            let to = to.to_string();
            blocking_run(
                self.bridge.as_ref(),
                move || -> Result<Option<DiscoveryCoverage>, String> {
                    let ledger = ledger.lock().map_err(|_| "快照账本锁已中毒".to_string())?;
                    if !ledger.has_snapshot(&date) {
                        return Ok(None);
                    }
                    let Some(snapshot) = ledger.snapshot_text(&date)? else {
                        return Ok(None);
                    };
                    Ok(Some(DiscoveryCoverage::from_snapshot(
                        &date, &snapshot, &from, &to,
                    )))
                },
            )
            .await??
        };
        let Some(coverage) = coverage else {
            return Ok(empty_discovery_result(
                service_date,
                from,
                to,
                "该服务日没有快照",
            ));
        };

        let cache_key = format!("{service_date}|{from}|{to}|v5");
        let cached_candidates = {
            let cache = Arc::clone(&self.cache);
            let key = cache_key.clone();
            blocking_run(
                self.bridge.as_ref(),
                move || -> Result<Option<Vec<train_core::DiscoverCandidate>>, String> {
                    let mut cache = cache.lock().map_err(|_| "补全缓存锁已中毒".to_string())?;
                    Ok(cache.get(DISCOVERY_CACHE_NAMESPACE, &key))
                },
            )
            .await??
        };

        let (candidates, cached, queried, fallback_tried) = if let Some(hit) = cached_candidates {
            (filter_cached_candidates(hit, from, to), true, 0, false)
        } else {
            let stations = [from.to_string(), to.to_string()];
            let found = match station_board::fetch_station_board_async(
                &self.runtime_dir,
                service_date,
                &stations,
                &discovery_log,
            )
            .await
            {
                Ok(found) => found,
                Err(error) => {
                    let mut result = empty_discovery_result(
                        service_date,
                        from,
                        to,
                        &format!("车站大屏请求失败：{error}"),
                    );
                    result.request_failed = true;
                    self.record_result(now_ms, source, &result).await;
                    return Ok(result);
                }
            };
            let queried = found.queried;
            let plan = plan_board_candidates(&found, from, to, &coverage);
            let cache = Arc::clone(&self.cache);
            let key = cache_key.clone();
            let entries = plan.candidates.clone();
            let outcome = blocking_run(self.bridge.as_ref(), move || -> Result<(), String> {
                let mut cache = cache.lock().map_err(|_| "补全缓存锁已中毒".to_string())?;
                cache.set(
                    DISCOVERY_CACHE_NAMESPACE,
                    &key,
                    entries,
                    DEFAULT_DISCOVERY_TTL_MS,
                );
                Ok(())
            })
            .await?;
            outcome?;
            (plan.candidates, false, queried, plan.fallback_tried)
        };

        let plan = plan_discovery_budget(&candidates, &coverage, budget);
        let mut result = DiscoverWindowResult {
            service_date: service_date.to_string(),
            from: from.to_string(),
            to: to.to_string(),
            reason: String::new(),
            cached,
            queried,
            candidates: plan.candidates,
            missing: plan.missing,
            remaining: plan.remaining,
            attempted: plan.selected.len(),
            created: 0,
            updated: 0,
            unchanged: 0,
            failed: 0,
            budget_skipped: plan.budget_skipped,
            request_failed: false,
            skipped: Vec::new(),
        };
        if plan.selected.is_empty() {
            result.reason = discovery_selection_reason(queried, &plan, fallback_tried);
            self.record_result(now_ms, source, &result).await;
            return Ok(result);
        }

        let mut tally = DiscoverySyncTally::default();
        let source_priority = 100;
        for entry in &plan.selected {
            if entry.train_no.is_empty() {
                tally.skipped.push(train_core::DiscoverySkip {
                    train_code: entry.code.clone(),
                    reason: "车站大屏没有返回 train_no".to_string(),
                });
                continue;
            }
            let lines = train_stops::fetch_train_stops_async(&entry.train_no, service_date).await?;
            let ledger = Arc::clone(&self.ledger);
            let date = service_date.to_string();
            let code = entry.code.clone();
            let train_no = entry.train_no.clone();
            let from_owned = from.to_string();
            let to_owned = to.to_string();
            let source = source.to_string();
            let synced = blocking_run(self.bridge.as_ref(), move || {
                let mut ledger = ledger.lock().map_err(|_| "快照账本锁已中毒".to_string())?;
                let sync_options = TrainStopSyncOptions {
                    service_date: &date,
                    train_code: &code,
                    train_no: Some(&train_no),
                    source: &source,
                    source_priority,
                    now_ms,
                    require_sequence: Some((from_owned.as_str(), to_owned.as_str())),
                    defer_index: true,
                };
                sync_train_stops(&sync_options, &mut *ledger, |_, _| Ok(lines.clone()))
            })
            .await??;
            tally.record(&entry.code, &synced);
        }
        result.created = tally.created;
        result.updated = tally.updated;
        result.unchanged = tally.unchanged;
        result.failed = tally.failed;
        result.skipped = tally.skipped;
        if result.created + result.updated > 0 {
            let ledger = Arc::clone(&self.ledger);
            let date = service_date.to_string();
            blocking_run(self.bridge.as_ref(), move || {
                let mut ledger = ledger.lock().map_err(|_| "快照账本锁已中毒".to_string())?;
                ledger.rebuild_station_index(&date)
            })
            .await??;
        }
        self.record_result(now_ms, source, &result).await;
        Ok(result)
    }
}

#[async_trait]
impl AsyncQueryDiscoveryPort for AsyncQueryDiscovery {
    async fn direct(
        &mut self,
        service_date: &str,
        from: &str,
        to: &str,
    ) -> Result<DiscoverWindowResult, String> {
        let budget = self.budget;
        self.discover(service_date, from, to, budget).await
    }

    async fn transfer(
        &mut self,
        targets: &[TransferTarget],
        to: &str,
        per_hub_budget: usize,
        exclude: &[String],
    ) -> Result<DiscoverTransferResult, String> {
        let budget = per_hub_budget;
        let mut result = DiscoverTransferResult::default();
        if budget == 0 {
            return Ok(result);
        }
        for target in targets {
            if target.hub.is_empty()
                || target.hub == to
                || exclude.iter().any(|name| name == &target.hub)
            {
                continue;
            }
            let outcome = self
                .discover(&target.service_date, &target.hub, to, budget)
                .await?;
            result.changed |= outcome.created + outcome.updated > 0;
            result.remaining += outcome.remaining;
            result.results.push(outcome);
        }
        Ok(result)
    }

    async fn record_plan_effect(
        &mut self,
        service_date: &str,
        from: &str,
        to: &str,
        plans_before: usize,
        plans_after: usize,
    ) -> Result<(), String> {
        let delta = DiscoveryPlanEffectDelta {
            service_date: service_date.to_string(),
            from_station: from.to_string(),
            to_station: to.to_string(),
            plans_before,
            plans_after,
            at: format!("{:.3}", jiff::Timestamp::now()),
        };
        let stats = Arc::clone(&self.stats);
        blocking_run(self.bridge.as_ref(), move || {
            let stats = stats.lock().map_err(|_| "发现统计锁已中毒".to_string())?;
            stats
                .record_plan_effect(&delta)
                .map_err(|error| error.to_string())
        })
        .await??;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    use rusqlite::params;
    use train_core::{DEFAULT_DISCOVERY_TTL_MS, DiscoverCandidate};

    use crate::blocking::TokioBlockingBridge;
    use crate::snapshots::open_snapshots_db;

    const NOW: i64 = 1_796_119_200_000;
    const DATE: &str = "2026-12-07";

    struct TempTree(PathBuf);

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp_tree(label: &str) -> TempTree {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "train-host-discovery-{label}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        TempTree(root)
    }

    fn snapshot(blocks: &[&str]) -> String {
        format!(
            "离线数据版本：test\n开行日期：{}\n共计{}趟\n\n{}",
            DATE.replace('-', "/"),
            blocks.len(),
            blocks.join("\n\n")
        )
    }

    fn seed_db(path: &Path, blocks: &[&str], candidates: Vec<DiscoverCandidate>) {
        let text = snapshot(blocks);
        let conn = open_snapshots_db(path).unwrap();
        conn.execute(
            "INSERT INTO dated_snapshot
               (service_date, text, train_count, data_version, fetched_at, source, revision, content_hash)
             VALUES (?1, ?2, 0, 'v1', '2026-11-30T12:00:00.000Z', 'test', 0, 'hash')",
            params![DATE, text],
        )
        .unwrap();
        drop(conn);
        if !candidates.is_empty() {
            let mut cache = SqliteJsonCache::open(path, NOW).unwrap();
            cache.set(
                DISCOVERY_CACHE_NAMESPACE,
                &format!("{DATE}|甲站|乙站|v5"),
                candidates,
                DEFAULT_DISCOVERY_TTL_MS,
            );
        }
    }

    async fn compare(
        budget: usize,
        from: &str,
        to: &str,
        blocks: &[&str],
        candidates: Vec<DiscoverCandidate>,
    ) -> DiscoverWindowResult {
        let tree = temp_tree("parity");
        let sync_db = tree.0.join("sync.db");
        let async_db = tree.0.join("async.db");
        seed_db(&sync_db, blocks, candidates.clone());
        seed_db(&async_db, blocks, candidates);

        let mut sync = QueryDiscovery::open(&sync_db, &tree.0, budget, NOW).unwrap();
        let sync_result = sync.direct(DATE, from, to).unwrap();
        let mut async_discovery = AsyncQueryDiscovery::open(
            &async_db,
            &tree.0,
            budget,
            NOW,
            Arc::new(TokioBlockingBridge),
        )
        .unwrap();
        let async_result = async_discovery.direct(DATE, from, to).await.unwrap();
        assert_eq!(sync_result, async_result);
        sync_result
    }

    fn candidate(code: &str, train_no: &str) -> DiscoverCandidate {
        DiscoverCandidate {
            code: code.to_string(),
            train_no: train_no.to_string(),
            from: "甲站".to_string(),
            to: "乙站".to_string(),
        }
    }

    #[tokio::test]
    async fn async_cache_hit_matches_sync_and_keeps_skip_reason() {
        let result = compare(
            1,
            "甲站",
            "乙站",
            &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
            vec![candidate("G9", "")],
        )
        .await;
        assert!(result.cached);
        assert_eq!(result.queried, 0);
        assert_eq!(result.candidates, 1);
        assert_eq!(result.missing, 1);
        assert_eq!(result.attempted, 1);
        assert_eq!(result.created, 0);
        assert_eq!(result.skipped.len(), 1);
        assert_eq!(result.skipped[0].reason, "车站大屏没有返回 train_no");
    }

    #[tokio::test]
    async fn async_zero_budget_matches_sync() {
        let result = compare(
            0,
            "甲站",
            "乙站",
            &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
            vec![candidate("G9", "")],
        )
        .await;
        assert!(result.cached);
        assert_eq!(result.attempted, 0);
        assert_eq!(result.missing, 1);
        assert_eq!(result.budget_skipped, 1);
    }

    #[tokio::test]
    async fn async_missing_station_index_matches_sync() {
        let result = compare(
            4,
            "甲站",
            "乙站",
            &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
            Vec::new(),
        )
        .await;
        assert!(!result.cached);
        assert!(!result.request_failed);
        assert_eq!(result.queried, 0);
        assert_eq!(result.candidates, 0);
        assert_eq!(result.missing, 0);
    }

    #[tokio::test]
    async fn async_invalid_station_pair_matches_sync() {
        let result = compare(4, "甲站", "甲站", &[], Vec::new()).await;
        assert_eq!(result.reason, "查询站对不合法");
        assert_eq!(result.candidates, 0);
    }
}
