//! 12306 开行状态核验：网络访问留在 CLI 外壳，核心只接收 `RunStatus`。

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use anyhow::Result;
use serde_json::Value;
use train_core::service_calendar::base_code;
use train_core::{RunStatus, ServiceStatusRecord, StoppedVerifier};

const DIAGRAM_URL: &str = "https://mobile.12306.cn/wxxcx/wechat/bigScreen/queryTrainDiagram";
const REQUEST_TIMEOUT_MS: u64 = 3_000;
const SERVICE_STATUS_TTL_MS: i64 = 10 * 60 * 1000;
const SERVICE_STATUS_UNKNOWN_TTL_MS: i64 = 2 * 60 * 1000;
type StatusCheck = dyn Fn(&str, &str) -> RunStatus + Send + Sync;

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
pub fn check_train_running(code: &str, service_date: &str) -> RunStatus {
    let mut post = |url: &str, body: &str| request_text(url, body);
    check_train_running_with(code, service_date, &mut post)
}

/// 搜索编排使用的 12306 停运核验；优先复用持久化状态，再按固定并发联网。
pub struct NetworkStoppedVerifier {
    store: Option<Box<dyn ServiceStatusStore>>,
    now_ms: i64,
    check: Box<StatusCheck>,
    network_checks: usize,
}

impl NetworkStoppedVerifier {
    pub fn new(store: Option<Box<dyn ServiceStatusStore>>, now_ms: i64) -> Self {
        Self {
            store,
            now_ms,
            check: Box::new(check_train_running),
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

fn check_train_running_with(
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
    let Ok(text) = post(DIAGRAM_URL, &body) else {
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

fn request_text(url: &str, body: &str) -> Result<String, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(REQUEST_TIMEOUT_MS))
        .build()
        .map_err(|error| format!("请求失败：{error}"))?;
    let response = client
        .post(url)
        .header(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/122.0 Safari/537.36",
        )
        .header("Referer", "https://www.12306.cn/")
        .header("Accept", "application/json, text/plain, */*")
        .body(body.to_string())
        .send()
        .map_err(|error| format!("请求失败：{error}"))?;
    response
        .text()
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
            check_train_running_with("g1", "2026-12-01", &mut post),
            RunStatus::Running
        );

        let mut post = |_url: &str, _body: &str| Ok(response(&[("20261201", "0")]));
        assert_eq!(
            check_train_running_with("G1", "2026-12-01", &mut post),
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
            check_train_running_with("G1", "2026-12-01", &mut post),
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
            check_train_running_with("", "2026-12-01", &mut post),
            RunStatus::Unknown
        );
        assert_eq!(
            check_train_running_with("G1", "2026/12/01", &mut post),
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
}
