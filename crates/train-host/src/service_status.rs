//! 12306 开行状态核验：网络访问留在 CLI 外壳，核心只接收 `RunStatus`。

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use futures_util::{StreamExt, stream};
use serde_json::Value;
use train_core::service_calendar::base_code;
use train_core::{MAX_STOPPED_SCHEDULES, RunStatus, ServiceStatusRecord, StoppedVerifier};

use crate::blocking::{BlockingBridge, run as blocking_run};
use crate::data_source::UpstreamOrigins;
use crate::http_client;
use crate::search_run::{AsyncPendingVerifier, AsyncVerifierPort, VerificationProgress};

pub(crate) const DIAGRAM_PATH: &str = "/wxxcx/wechat/bigScreen/queryTrainDiagram";
const REQUEST_TIMEOUT_MS: u64 = 3_000;
const SERVICE_STATUS_TTL_MS: i64 = 10 * 60 * 1000;
const SERVICE_STATUS_UNKNOWN_TTL_MS: i64 = 2 * 60 * 1000;
type StatusCheck = dyn Fn(&str, &str) -> RunStatus + Send + Sync;
type AsyncStatusCheck =
    dyn Fn(String, String) -> Pin<Box<dyn Future<Output = RunStatus> + Send>> + Send + Sync;

const STATUS_WORKERS: usize = 12;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum PendingKind {
    Stopped,
    NotRunning,
}

struct PendingCheck {
    kind: PendingKind,
    service_date: String,
    codes: Vec<String>,
}

#[derive(Default)]
struct DeferredState {
    known: HashMap<(String, String), RunStatus>,
    pending: Vec<PendingCheck>,
    pending_keys: HashSet<(String, String, PendingKind)>,
    stopped_keys: HashSet<(String, String)>,
    network_checks: usize,
}

/// 同步搜索使用的轻量核验器：只读内存状态，缺失车次登记给异步控制器。
pub struct DeferredStoppedVerifier {
    state: Arc<Mutex<DeferredState>>,
}

impl DeferredStoppedVerifier {
    fn statuses(
        &self,
        codes: &[String],
        service_date: &str,
        kind: PendingKind,
    ) -> HashMap<String, RunStatus> {
        let unique = unique_codes(codes);
        let mut state = self.state.lock().expect("开行核验状态锁已中毒");
        let mut found = HashMap::new();
        let mut missing = Vec::new();
        for code in unique {
            let key = (service_date.to_string(), code.clone());
            if let Some(status) = state.known.get(&key).copied() {
                found.insert(code, status);
                continue;
            }
            let pending_key = (service_date.to_string(), code.clone(), kind);
            if state.pending_keys.insert(pending_key) {
                missing.push(code);
            }
        }
        if !missing.is_empty() {
            state.pending.push(PendingCheck {
                kind,
                service_date: service_date.to_string(),
                codes: missing,
            });
        }
        found
    }

    fn find(&self, codes: &[String], service_date: &str, kind: PendingKind) -> HashSet<String> {
        self.statuses(codes, service_date, kind)
            .into_iter()
            .filter(|(_, status)| status_affects(kind, *status))
            .map(|(code, _)| code)
            .collect()
    }
}

/// 把轮次之间发现的待核验车次发往 12306；SQLite 读写整体走阻塞桥。
pub struct DeferredStatusController {
    state: Arc<Mutex<DeferredState>>,
    store: Option<Box<dyn ServiceStatusStore>>,
    bridge: Arc<dyn BlockingBridge>,
    now_ms: i64,
    check: Box<AsyncStatusCheck>,
}

/// 构造配套的同步核验器与异步控制器；两者共享同一份已知状态。
pub fn deferred_verifier(
    origins: &UpstreamOrigins,
    store: Option<Box<dyn ServiceStatusStore>>,
    bridge: Arc<dyn BlockingBridge>,
    now_ms: i64,
) -> AsyncVerifierPort {
    let origins = origins.clone();
    deferred_verifier_with(
        store,
        bridge,
        now_ms,
        Box::new(move |code, service_date| {
            let origins = origins.clone();
            Box::pin(async move { check_train_running_async(&origins, &code, &service_date).await })
        }),
    )
}

fn deferred_verifier_with(
    store: Option<Box<dyn ServiceStatusStore>>,
    bridge: Arc<dyn BlockingBridge>,
    now_ms: i64,
    check: Box<AsyncStatusCheck>,
) -> AsyncVerifierPort {
    let state = Arc::new(Mutex::new(DeferredState::default()));
    AsyncVerifierPort {
        verifier: Box::new(DeferredStoppedVerifier {
            state: Arc::clone(&state),
        }),
        pending: Box::new(DeferredStatusController {
            state,
            store,
            bridge,
            now_ms,
            check,
        }),
    }
}

/// 逐车状态的持久化能力；SQLite 实现由 `SqliteIdentityStore` 提供。
pub trait ServiceStatusStore: Send {
    fn read_many(
        &mut self,
        codes: &[String],
        service_date: &str,
    ) -> Result<HashMap<String, ServiceStatusRecord>>;

    fn write_many(&mut self, records: &[ServiceStatusRecord]) -> Result<()>;
}

/// 查询某趟车在服务日是否开行；网络失败或未收录返回 `Unknown`。
pub fn check_train_running(origins: &UpstreamOrigins, code: &str, service_date: &str) -> RunStatus {
    check_train_running_with_timeout(origins, code, service_date, REQUEST_TIMEOUT_MS)
}

/// 与 [`check_train_running`] 相同，但由调用方限定单次网络请求的等待时间。
pub fn check_train_running_with_timeout(
    origins: &UpstreamOrigins,
    code: &str,
    service_date: &str,
    timeout_ms: u64,
) -> RunStatus {
    let Ok(url) = origins.mobile_url(DIAGRAM_PATH) else {
        return RunStatus::Unknown;
    };
    let Ok(referer) = origins.web_referer() else {
        return RunStatus::Unknown;
    };
    let mut post =
        |url: &str, body: &str| request_text_with_timeout(url, body, &referer, timeout_ms);
    check_train_running_with(&url, code, service_date, &mut post)
}

/// 搜索编排使用的 12306 停运核验；优先复用持久化状态，再按固定并发联网。
pub struct NetworkStoppedVerifier {
    store: Option<Box<dyn ServiceStatusStore>>,
    now_ms: i64,
    check: Box<StatusCheck>,
    network_checks: usize,
}

impl NetworkStoppedVerifier {
    pub fn new(
        origins: &UpstreamOrigins,
        store: Option<Box<dyn ServiceStatusStore>>,
        now_ms: i64,
    ) -> Self {
        let origins = origins.clone();
        Self {
            store,
            now_ms,
            check: Box::new(move |code, service_date| {
                check_train_running(&origins, code, service_date)
            }),
            network_checks: 0,
        }
    }

    #[cfg(test)]
    fn with_checker(
        store: Option<Box<dyn ServiceStatusStore>>,
        now_ms: i64,
        check: Box<StatusCheck>,
    ) -> Self {
        Self {
            store,
            now_ms,
            check,
            network_checks: 0,
        }
    }

    /// 返回需要联网核验的车次；`force` 时忽略已存状态，其余按 `checked_at` 从旧到新。
    pub fn pending_codes(
        &mut self,
        codes: &[String],
        service_date: &str,
        force: bool,
    ) -> Vec<String> {
        let unique = unique_codes(codes);
        if force {
            return unique;
        }
        let stored = match self.store.as_mut() {
            Some(store) => store.read_many(&unique, service_date).unwrap_or_default(),
            None => HashMap::new(),
        };
        let mut pending: Vec<String> = unique
            .into_iter()
            .filter(|code| {
                !stored
                    .get(code)
                    .is_some_and(|record| record.source == "12306" && is_fresh(record, self.now_ms))
            })
            .collect();
        pending.sort_by_key(|code| {
            stored
                .get(code)
                .map(|record| record.checked_at)
                .unwrap_or(0)
        });
        pending
    }

    /// 核验并返回与输入对应的状态；结果写入持久化状态表。
    pub fn statuses_with(
        &mut self,
        codes: &[String],
        service_date: &str,
        force: bool,
    ) -> Vec<RunStatus> {
        let unique = unique_codes(codes);
        let stored = match self.store.as_mut() {
            Some(store) => store.read_many(&unique, service_date).unwrap_or_default(),
            None => HashMap::new(),
        };
        let mut statuses = HashMap::new();
        let mut pending = Vec::new();
        for code in &unique {
            if !force
                && let Some(record) = stored
                    .get(code)
                    .filter(|record| record.source == "12306" && is_fresh(record, self.now_ms))
            {
                statuses.insert(code.clone(), record.status);
                continue;
            }
            pending.push(code.clone());
        }
        if !pending.is_empty() {
            self.network_checks += pending.len();
            let checked = check_many(&pending, service_date, self.check.as_ref());
            let mut writes = Vec::with_capacity(pending.len());
            for (code, status) in pending.iter().zip(checked) {
                statuses.insert(code.clone(), status);
                let previous = stored.get(code);
                let attempts = if status == RunStatus::Unknown {
                    Some(previous.and_then(|record| record.attempts).unwrap_or(0) + 1)
                } else {
                    Some(0)
                };
                writes.push(ServiceStatusRecord {
                    train_code: code.clone(),
                    service_date: service_date.to_string(),
                    status,
                    checked_at: self.now_ms,
                    source: "12306".to_string(),
                    source_priority: None,
                    snapshot_revision: None,
                    train_no: previous.and_then(|record| record.train_no.clone()),
                    attempts,
                    last_attempt_at: Some(self.now_ms),
                });
            }
            if let Some(store) = self.store.as_mut() {
                let _ = store.write_many(&writes);
            }
        }
        codes
            .iter()
            .map(|code| {
                statuses
                    .get(&base_code(code))
                    .copied()
                    .unwrap_or(RunStatus::Unknown)
            })
            .collect()
    }
}

impl StoppedVerifier for NetworkStoppedVerifier {
    fn find_stopped(&mut self, codes: &[String], service_date: &str) -> HashSet<String> {
        self.statuses_with(codes, service_date, false)
            .into_iter()
            .zip(codes)
            .filter(|(status, _)| *status == RunStatus::Stopped)
            .map(|(_, code)| base_code(code))
            .filter(|code| !code.is_empty())
            .collect()
    }

    fn find_not_running(&mut self, codes: &[String], service_date: &str) -> HashSet<String> {
        self.statuses_with(codes, service_date, false)
            .into_iter()
            .zip(codes)
            .filter(|(status, _)| *status != RunStatus::Running)
            .map(|(_, code)| base_code(code))
            .filter(|code| !code.is_empty())
            .collect()
    }

    fn take_network_checks(&mut self) -> usize {
        std::mem::take(&mut self.network_checks)
    }
}

impl StoppedVerifier for DeferredStoppedVerifier {
    fn find_stopped(&mut self, codes: &[String], service_date: &str) -> HashSet<String> {
        self.find(codes, service_date, PendingKind::Stopped)
    }

    fn find_not_running(&mut self, codes: &[String], service_date: &str) -> HashSet<String> {
        self.find(codes, service_date, PendingKind::NotRunning)
    }

    fn take_network_checks(&mut self) -> usize {
        let mut state = self.state.lock().expect("开行核验状态锁已中毒");
        std::mem::take(&mut state.network_checks)
    }
}

fn unique_codes(codes: &[String]) -> Vec<String> {
    let mut unique = Vec::new();
    let mut seen = HashSet::new();
    for code in codes {
        let code = base_code(code);
        if !code.is_empty() && seen.insert(code.clone()) {
            unique.push(code);
        }
    }
    unique
}

fn status_affects(kind: PendingKind, status: RunStatus) -> bool {
    match kind {
        PendingKind::Stopped => status == RunStatus::Stopped,
        PendingKind::NotRunning => status != RunStatus::Running,
    }
}

#[async_trait]
impl AsyncPendingVerifier for DeferredStatusController {
    async fn resolve_pending(&mut self) -> VerificationProgress {
        let pending = {
            let mut state = self.state.lock().expect("开行核验状态锁已中毒");
            let pending = std::mem::take(&mut state.pending);
            state.pending_keys.clear();
            pending
        };
        let mut progress = VerificationProgress::default();
        for check in pending {
            let mut group_checked = 0usize;
            let codes = unique_codes(&check.codes);
            if codes.is_empty() {
                continue;
            }
            let mut store = self.store.take();
            let query_codes = codes.clone();
            let query_date = check.service_date.clone();
            let bridge = Arc::clone(&self.bridge);
            let read = blocking_run(bridge.as_ref(), move || {
                let stored = store
                    .as_mut()
                    .map(|store| {
                        store
                            .read_many(&query_codes, &query_date)
                            .unwrap_or_default()
                    })
                    .unwrap_or_default();
                (store, stored)
            })
            .await;
            let (returned, stored) = match read {
                Ok(result) => result,
                Err(error) => {
                    eprintln!("读取开行状态缓存失败（继续搜索）：{error}");
                    return progress;
                }
            };
            self.store = returned;

            let mut resolved = HashMap::new();
            let mut to_check = Vec::new();
            for code in codes {
                if let Some(record) = stored
                    .get(&code)
                    .filter(|record| record.source == "12306" && is_fresh(record, self.now_ms))
                {
                    resolved.insert(code, record.status);
                } else {
                    to_check.push(code);
                }
            }
            if !to_check.is_empty() {
                let checked =
                    check_many_async(&to_check, &check.service_date, self.check.as_ref()).await;
                group_checked = checked.len();
                progress.checked += group_checked;
                let mut writes = Vec::with_capacity(to_check.len());
                for (code, status) in to_check.into_iter().zip(checked) {
                    let previous = stored.get(&code);
                    let attempts = if status == RunStatus::Unknown {
                        Some(previous.and_then(|record| record.attempts).unwrap_or(0) + 1)
                    } else {
                        Some(0)
                    };
                    writes.push(ServiceStatusRecord {
                        train_code: code.clone(),
                        service_date: check.service_date.clone(),
                        status,
                        checked_at: self.now_ms,
                        source: "12306".to_string(),
                        source_priority: None,
                        snapshot_revision: None,
                        train_no: previous.and_then(|record| record.train_no.clone()),
                        attempts,
                        last_attempt_at: Some(self.now_ms),
                    });
                    resolved.insert(code, status);
                }
                let mut store = self.store.take();
                let bridge = Arc::clone(&self.bridge);
                let written = blocking_run(bridge.as_ref(), move || {
                    if let Some(store) = store.as_mut() {
                        let _ = store.write_many(&writes);
                    }
                    store
                })
                .await;
                match written {
                    Ok(returned) => self.store = returned,
                    Err(error) => {
                        eprintln!("写入开行状态缓存失败（继续搜索）：{error}");
                        return progress;
                    }
                }
            }

            progress.resolved += resolved.len();
            let mut state = self.state.lock().expect("开行核验状态锁已中毒");
            state.network_checks += group_checked;
            for (code, status) in resolved {
                if status_affects(check.kind, status) {
                    progress.changed = true;
                    state
                        .stopped_keys
                        .insert((check.service_date.clone(), code.clone()));
                }
                state
                    .known
                    .insert((check.service_date.clone(), code), status);
            }
            progress.stopped_limit_reached = state.stopped_keys.len() > MAX_STOPPED_SCHEDULES;
        }
        progress
    }
}

fn is_fresh(record: &ServiceStatusRecord, now_ms: i64) -> bool {
    let unknown = record.status == RunStatus::Unknown;
    let since = if unknown {
        record.last_attempt_at.unwrap_or(record.checked_at)
    } else {
        record.checked_at
    };
    let ttl = if unknown {
        SERVICE_STATUS_UNKNOWN_TTL_MS
    } else {
        SERVICE_STATUS_TTL_MS
    };
    let age = now_ms - since;
    age >= 0 && age <= ttl
}

fn check_many(
    codes: &[String],
    service_date: &str,
    check: &(dyn Fn(&str, &str) -> RunStatus + Sync),
) -> Vec<RunStatus> {
    const WORKERS: usize = 12;
    if codes.is_empty() {
        return Vec::new();
    }
    let chunk_size = codes.len().div_ceil(WORKERS).max(1);
    let chunks: Vec<&[String]> = codes.chunks(chunk_size).collect();
    let batches: Vec<Vec<RunStatus>> = std::thread::scope(|scope| {
        let handles: Vec<_> = chunks
            .into_iter()
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|code| check(code, service_date))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("开行状态查询线程失败"))
            .collect()
    });
    batches.into_iter().flatten().collect()
}

async fn check_many_async(
    codes: &[String],
    service_date: &str,
    check: &AsyncStatusCheck,
) -> Vec<RunStatus> {
    if codes.is_empty() {
        return Vec::new();
    }
    let service_date = service_date.to_string();
    let mut results = vec![RunStatus::Unknown; codes.len()];
    let mut checks = stream::iter(codes.iter().cloned().enumerate())
        .map(|(index, code)| {
            let future = check(code, service_date.clone());
            async move { (index, future.await) }
        })
        .buffer_unordered(STATUS_WORKERS);
    while let Some((index, status)) = checks.next().await {
        results[index] = status;
    }
    results
}

fn check_train_running_with(
    url: &str,
    code: &str,
    service_date: &str,
    post: &mut dyn FnMut(&str, &str) -> Result<String, String>,
) -> RunStatus {
    let code = base_code(code);
    let day = service_date.trim().replace('-', "");
    if code.is_empty() || day.len() != 8 || !day.chars().all(|ch| ch.is_ascii_digit()) {
        return RunStatus::Unknown;
    }
    let body = format!("trainCode={code}&queryDate={day}");
    let Ok(text) = post(url, &body) else {
        return RunStatus::Unknown;
    };
    parse_running_status(&text, &day)
}

pub(crate) async fn check_train_running_async(
    origins: &UpstreamOrigins,
    code: &str,
    service_date: &str,
) -> RunStatus {
    let code = base_code(code);
    let day = service_date.trim().replace('-', "");
    if code.is_empty() || day.len() != 8 || !day.chars().all(|ch| ch.is_ascii_digit()) {
        return RunStatus::Unknown;
    }
    let Ok(url) = origins.mobile_url(DIAGRAM_PATH) else {
        return RunStatus::Unknown;
    };
    let Ok(referer) = origins.web_referer() else {
        return RunStatus::Unknown;
    };
    let body = format!("trainCode={code}&queryDate={day}");
    let Ok(text) = request_text_async(&url, &body, &referer).await else {
        return RunStatus::Unknown;
    };
    parse_running_status(&text, &day)
}

fn parse_running_status(text: &str, day: &str) -> RunStatus {
    let mut result = RunStatus::Unknown;
    for object in running_list_objects(text) {
        let Ok(value) = serde_json::from_str::<Value>(&object) else {
            continue;
        };
        let date = json_string(value.get("date"));
        let flag = json_string(value.get("flag"));
        if date != day {
            continue;
        }
        match flag.as_str() {
            "0" => return RunStatus::Stopped,
            "1" => result = RunStatus::Running,
            _ => {}
        }
    }
    result
}

fn running_list_objects(text: &str) -> Vec<String> {
    let Some(marker) = text.find("\"running_list\"") else {
        return Vec::new();
    };
    let Some(colon) = text[marker..].find(':').map(|index| marker + index) else {
        return Vec::new();
    };
    let Some(start) = text[colon..].find('[').map(|index| colon + index) else {
        return Vec::new();
    };
    let Some(end) = text[start..].find(']').map(|index| start + index) else {
        return Vec::new();
    };
    json_objects(&text[start + 1..end])
}

fn json_objects(text: &str) -> Vec<String> {
    let mut objects = Vec::new();
    let mut start = None;
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    for (index, ch) in text.char_indices() {
        if quoted {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quoted = false;
            }
            continue;
        }
        match ch {
            '"' => quoted = true,
            '{' => {
                if depth == 0 {
                    start = Some(index);
                }
                depth += 1;
            }
            '}' if depth > 0 => {
                depth -= 1;
                if depth == 0
                    && let Some(start) = start.take()
                {
                    objects.push(text[start..=index].to_string());
                }
            }
            _ => {}
        }
    }
    objects
}

fn json_string(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn request_text_with_timeout(
    url: &str,
    body: &str,
    referer: &str,
    timeout_ms: u64,
) -> Result<String, String> {
    let response = http_client::shared()
        .post(url)
        .timeout(Duration::from_millis(timeout_ms.max(1)))
        .header(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/122.0 Safari/537.36",
        )
        .header("Referer", referer)
        .header("Accept", "application/json, text/plain, */*")
        .body(body.to_string())
        .send()
        .map_err(|error| format!("请求失败：{error}"))?;
    response
        .text()
        .map(|text| text.trim_start_matches('\u{feff}').to_string())
        .map_err(|error| format!("读取响应失败：{error}"))
}

async fn request_text_async(url: &str, body: &str, referer: &str) -> Result<String, String> {
    let response = http_client::shared_async()
        .post(url)
        .timeout(Duration::from_millis(REQUEST_TIMEOUT_MS))
        .header(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/122.0 Safari/537.36",
        )
        .header("Referer", referer)
        .header("Accept", "application/json, text/plain, */*")
        .body(body.to_string())
        .send()
        .await
        .map_err(|error| format!("请求失败：{error}"))?;
    response
        .text()
        .await
        .map(|text| text.trim_start_matches('\u{feff}').to_string())
        .map_err(|error| format!("读取响应失败：{error}"))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Default)]
    struct FakeStore {
        records: HashMap<String, ServiceStatusRecord>,
        writes: Arc<Mutex<Vec<ServiceStatusRecord>>>,
    }

    impl ServiceStatusStore for FakeStore {
        fn read_many(
            &mut self,
            codes: &[String],
            _service_date: &str,
        ) -> Result<HashMap<String, ServiceStatusRecord>> {
            Ok(codes
                .iter()
                .filter_map(|code| {
                    let code = base_code(code);
                    self.records
                        .get(&code)
                        .cloned()
                        .map(|record| (code, record))
                })
                .collect())
        }

        fn write_many(&mut self, records: &[ServiceStatusRecord]) -> Result<()> {
            for record in records {
                self.records
                    .insert(record.train_code.clone(), record.clone());
                self.writes.lock().unwrap().push(record.clone());
            }
            Ok(())
        }
    }

    fn status_record(
        code: &str,
        status: RunStatus,
        checked_at: i64,
        last_attempt_at: i64,
    ) -> ServiceStatusRecord {
        ServiceStatusRecord {
            train_code: code.to_string(),
            service_date: "2026-12-01".to_string(),
            status,
            checked_at,
            source: "12306".to_string(),
            source_priority: None,
            snapshot_revision: None,
            train_no: None,
            attempts: Some(2),
            last_attempt_at: Some(last_attempt_at),
        }
    }

    fn response(rows: &[(&str, &str)]) -> String {
        let data: Vec<Value> = rows
            .iter()
            .map(|(date, flag)| serde_json::json!({ "date": date, "flag": flag }))
            .collect();
        serde_json::json!({ "running_list": data }).to_string()
    }

    #[test]
    fn returns_running_or_stopped_for_the_service_day() {
        let mut post = |_url: &str, body: &str| {
            assert_eq!(body, "trainCode=G1&queryDate=20261201");
            Ok(response(&[("20261201", "1")]))
        };
        assert_eq!(
            check_train_running_with(
                "https://mobile.example.com/diagram",
                "g1",
                "2026-12-01",
                &mut post
            ),
            RunStatus::Running
        );

        let mut post = |_url: &str, _body: &str| Ok(response(&[("20261201", "0")]));
        assert_eq!(
            check_train_running_with(
                "https://mobile.example.com/diagram",
                "G1",
                "2026-12-01",
                &mut post
            ),
            RunStatus::Stopped
        );
    }

    #[test]
    fn stopped_flag_wins_and_other_dates_are_ignored() {
        let text = response(&[("20261201", "1"), ("20261202", "0"), ("20261201", "0")]);
        assert_eq!(parse_running_status(&text, "20261201"), RunStatus::Stopped);
        assert_eq!(parse_running_status(&text, "20261203"), RunStatus::Unknown);
    }

    #[test]
    fn malformed_or_failed_requests_are_unknown() {
        let mut post = |_url: &str, _body: &str| Err("超时".to_string());
        assert_eq!(
            check_train_running_with(
                "https://mobile.example.com/diagram",
                "G1",
                "2026-12-01",
                &mut post
            ),
            RunStatus::Unknown
        );
        assert_eq!(
            parse_running_status(
                r#"{"running_list":[{"date":"20261201","flag":"x"}]}"#,
                "20261201"
            ),
            RunStatus::Unknown
        );
        assert_eq!(
            parse_running_status("not json", "20261201"),
            RunStatus::Unknown
        );
    }

    #[test]
    fn empty_or_invalid_inputs_do_not_request() {
        let mut post =
            |_url: &str, _body: &str| -> Result<String, String> { panic!("不应请求") };
        assert_eq!(
            check_train_running_with(
                "https://mobile.example.com/diagram",
                "",
                "2026-12-01",
                &mut post
            ),
            RunStatus::Unknown
        );
        assert_eq!(
            check_train_running_with(
                "https://mobile.example.com/diagram",
                "G1",
                "2026/12/01",
                &mut post
            ),
            RunStatus::Unknown
        );
    }

    fn scripted_status(code: &str, _service_date: &str) -> RunStatus {
        match base_code(code).as_str() {
            "G1" => RunStatus::Stopped,
            "G2" => RunStatus::Running,
            _ => RunStatus::Unknown,
        }
    }

    #[test]
    fn stopped_and_not_running_filter_by_status() {
        let codes = vec!["G1".to_string(), "G2".to_string(), "G3".to_string()];
        let mut verifier = NetworkStoppedVerifier::with_checker(None, 0, Box::new(scripted_status));
        let stopped = verifier.find_stopped(&codes, "2026-12-01");
        assert_eq!(stopped, HashSet::from(["G1".to_string()]));
        let unresolved = verifier.find_not_running(&codes, "2026-12-01");
        assert_eq!(
            unresolved,
            HashSet::from(["G1".to_string(), "G3".to_string()])
        );
    }

    #[test]
    fn reuses_fresh_persisted_statuses() {
        let now = 1_000_000_000_000;
        let mut store = FakeStore::default();
        store.records.insert(
            "G1".to_string(),
            status_record("G1", RunStatus::Stopped, now - 60_000, now - 60_000),
        );
        store.records.insert(
            "G2".to_string(),
            status_record("G2", RunStatus::Running, now - 60_000, now - 60_000),
        );
        let mut verifier = NetworkStoppedVerifier::with_checker(
            Some(Box::new(store)),
            now,
            Box::new(|_, _| -> RunStatus { panic!("fresh status must not hit 12306") }),
        );
        let stopped = verifier.find_stopped(&["g1".to_string(), "G2".to_string()], "2026-12-01");
        assert_eq!(stopped, HashSet::from(["G1".to_string()]));
        assert_eq!(verifier.take_network_checks(), 0);
    }

    #[test]
    fn pending_codes_skip_fresh_and_sort_by_checked_at() {
        let now = 1_000_000_000_000;
        let mut store = FakeStore::default();
        store.records.insert(
            "G1".to_string(),
            status_record("G1", RunStatus::Running, now - 60_000, now - 60_000),
        );
        store.records.insert(
            "G2".to_string(),
            status_record("G2", RunStatus::Stopped, now - 11 * 60_000, now),
        );
        store.records.insert(
            "G3".to_string(),
            status_record("G3", RunStatus::Stopped, now - 20 * 60_000, now),
        );
        let mut verifier = NetworkStoppedVerifier::with_checker(
            Some(Box::new(store)),
            now,
            Box::new(|_, _| -> RunStatus { panic!("pending must not hit 12306") }),
        );
        let codes = vec!["G1".to_string(), "G3".to_string(), "G2".to_string()];
        assert_eq!(
            verifier.pending_codes(&codes, "2026-12-01", false),
            vec!["G3".to_string(), "G2".to_string()]
        );
        assert_eq!(verifier.pending_codes(&codes, "2026-12-01", true), codes);
    }

    #[test]
    fn force_rechecks_fresh_status_and_keeps_train_no() {
        let now = 1_000_000_000_000;
        let writes = Arc::new(Mutex::new(Vec::new()));
        let mut store = FakeStore {
            writes: writes.clone(),
            ..FakeStore::default()
        };
        let mut record = status_record("G1", RunStatus::Stopped, now - 60_000, now - 60_000);
        record.train_no = Some("240000G1010".to_string());
        store.records.insert("G1".to_string(), record);
        let calls = Arc::new(AtomicUsize::new(0));
        let checked = calls.clone();
        let mut verifier = NetworkStoppedVerifier::with_checker(
            Some(Box::new(store)),
            now,
            Box::new(move |_, _| {
                checked.fetch_add(1, Ordering::SeqCst);
                RunStatus::Running
            }),
        );

        let statuses = verifier.statuses_with(&["G1".to_string()], "2026-12-01", true);
        assert_eq!(statuses, vec![RunStatus::Running]);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let writes = writes.lock().unwrap();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].train_no.as_deref(), Some("240000G1010"));
    }

    #[test]
    fn rechecks_stale_status_and_writes_back() {
        let now = 1_000_000_000_000;
        let writes = Arc::new(Mutex::new(Vec::new()));
        let mut store = FakeStore {
            writes: writes.clone(),
            ..FakeStore::default()
        };
        store.records.insert(
            "G1".to_string(),
            status_record("G1", RunStatus::Stopped, now - 11 * 60_000, now),
        );
        let calls = Arc::new(AtomicUsize::new(0));
        let checked = calls.clone();
        let mut verifier = NetworkStoppedVerifier::with_checker(
            Some(Box::new(store)),
            now,
            Box::new(move |_, _| {
                checked.fetch_add(1, Ordering::SeqCst);
                RunStatus::Running
            }),
        );

        let stopped = verifier.find_stopped(&["G1".to_string()], "2026-12-01");
        assert!(stopped.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(verifier.take_network_checks(), 1);
        let writes = writes.lock().unwrap();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].status, RunStatus::Running);
        assert_eq!(writes[0].attempts, Some(0));
        assert_eq!(writes[0].last_attempt_at, Some(now));
    }

    #[test]
    fn unknown_uses_short_negative_cache_and_counts_attempts() {
        let now = 1_000_000_000_000;
        let mut fresh = FakeStore::default();
        fresh.records.insert(
            "G2".to_string(),
            status_record("G2", RunStatus::Unknown, now - 60_000, now - 60_000),
        );
        let mut verifier = NetworkStoppedVerifier::with_checker(
            Some(Box::new(fresh)),
            now,
            Box::new(|_, _| -> RunStatus { panic!("fresh unknown must not hit 12306") }),
        );
        assert_eq!(
            verifier.find_not_running(&["G2".to_string()], "2026-12-01"),
            HashSet::from(["G2".to_string()])
        );
        assert_eq!(verifier.take_network_checks(), 0);

        let writes = Arc::new(Mutex::new(Vec::new()));
        let mut stale = FakeStore {
            writes: writes.clone(),
            ..FakeStore::default()
        };
        stale.records.insert(
            "G3".to_string(),
            status_record("G3", RunStatus::Unknown, now - 3 * 60_000, now - 3 * 60_000),
        );
        let calls = Arc::new(AtomicUsize::new(0));
        let checked = calls.clone();
        let mut verifier = NetworkStoppedVerifier::with_checker(
            Some(Box::new(stale)),
            now,
            Box::new(move |_, _| {
                checked.fetch_add(1, Ordering::SeqCst);
                RunStatus::Unknown
            }),
        );
        assert_eq!(
            verifier.find_not_running(&["G3".to_string()], "2026-12-01"),
            HashSet::from(["G3".to_string()])
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(verifier.take_network_checks(), 1);
        let writes = writes.lock().unwrap();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].attempts, Some(3));
        assert_eq!(writes[0].last_attempt_at, Some(now));
    }

    #[tokio::test]
    async fn deferred_verifier_reuses_fresh_cache_without_network() {
        let now = 1_000_000_000_000;
        let mut store = FakeStore::default();
        store.records.insert(
            "G1".to_string(),
            status_record("G1", RunStatus::Stopped, now - 60_000, now - 60_000),
        );
        let mut port = deferred_verifier_with(
            Some(Box::new(store)),
            Arc::new(crate::blocking::TokioBlockingBridge),
            now,
            Box::new(|_, _| -> Pin<Box<dyn Future<Output = RunStatus> + Send>> {
                Box::pin(async { panic!("fresh status must not hit 12306") })
            }),
        );
        assert!(
            port.verifier
                .find_stopped(&["G1".to_string()], "2026-12-01")
                .is_empty()
        );
        let progress = port.pending.resolve_pending().await;
        assert_eq!(progress.resolved, 1);
        assert_eq!(progress.checked, 0);
        assert!(progress.changed);
        assert_eq!(
            port.verifier
                .find_stopped(&["G1".to_string()], "2026-12-01"),
            HashSet::from(["G1".to_string()])
        );
        assert_eq!(port.verifier.take_network_checks(), 0);
    }

    #[tokio::test]
    async fn deferred_verifier_awaits_network_and_writes_status() {
        let now = 1_000_000_000_000;
        let writes = Arc::new(Mutex::new(Vec::new()));
        let store = FakeStore {
            writes: writes.clone(),
            ..FakeStore::default()
        };
        let calls = Arc::new(AtomicUsize::new(0));
        let checked = calls.clone();
        let mut port = deferred_verifier_with(
            Some(Box::new(store)),
            Arc::new(crate::blocking::TokioBlockingBridge),
            now,
            Box::new(move |code, service_date| {
                let checked = checked.clone();
                Box::pin(async move {
                    checked.fetch_add(1, Ordering::SeqCst);
                    scripted_status(&code, &service_date)
                })
            }),
        );
        port.verifier
            .find_stopped(&["G1".to_string()], "2026-12-01");
        let progress = port.pending.resolve_pending().await;
        assert_eq!(progress.checked, 1);
        assert!(progress.changed);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            port.verifier
                .find_stopped(&["G1".to_string()], "2026-12-01"),
            HashSet::from(["G1".to_string()])
        );
        assert_eq!(port.verifier.take_network_checks(), 1);
        let writes = writes.lock().unwrap();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].train_code, "G1");
        assert_eq!(writes[0].status, RunStatus::Stopped);
    }

    #[tokio::test]
    async fn deferred_verifier_treats_unknown_as_not_running() {
        let now = 1_000_000_000_000;
        let mut port = deferred_verifier_with(
            None,
            Arc::new(crate::blocking::TokioBlockingBridge),
            now,
            Box::new(|_, _| -> Pin<Box<dyn Future<Output = RunStatus> + Send>> {
                Box::pin(async { RunStatus::Unknown })
            }),
        );
        assert!(
            port.verifier
                .find_not_running(&["G1".to_string()], "2026-12-01")
                .is_empty()
        );
        let progress = port.pending.resolve_pending().await;
        assert_eq!(progress.checked, 1);
        assert!(progress.changed);
        assert_eq!(
            port.verifier
                .find_not_running(&["G1".to_string()], "2026-12-01"),
            HashSet::from(["G1".to_string()])
        );
    }

    #[tokio::test]
    async fn async_status_checks_keep_results_in_input_order() {
        let codes: Vec<String> = (0..20).map(|index| format!("G{index}")).collect();
        let results = check_many_async(&codes, "2026-12-01", &|code: String, _| {
            Box::pin(async move {
                if code == "G3" {
                    RunStatus::Stopped
                } else {
                    RunStatus::Running
                }
            })
        })
        .await;
        assert_eq!(results[3], RunStatus::Stopped);
        assert_eq!(results[19], RunStatus::Running);
    }
}
