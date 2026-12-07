use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use train_service::http::SEARCH_LIMIT;
use train_service::{AppState, ServerOptions, app};

const MAX_EXPANDED_STATES: usize = 20_000_000;

macro_rules! skip_without_data {
    () => {
        if train_testkit::data_dir().is_none() {
            eprintln!("跳过：未找到测试数据。请用 YIZHUAN_TEST_DATA_DIR 或 data/base 提供。");
            return;
        }
    };
}

struct TempTree(PathBuf);

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn test_state(label: &str) -> (Arc<AppState>, TempTree) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "train-service-{label}-{}-{nonce}",
        std::process::id()
    ));
    let data_dir = train_testkit::data_dir()
        .expect("测试需要本机数据包")
        .canonicalize()
        .unwrap();
    let options = ServerOptions {
        host: "127.0.0.1".to_string(),
        port: 0,
        root: root.clone(),
        data_dir,
        cache_dir: root.join("cache"),
        backup_dir: root.join("backup"),
        settings_path: root.join("设置.ini"),
    };
    let state = Arc::new(
        AppState::builder(options)
            .online_enabled(false)
            .build()
            .unwrap(),
    );
    (state, TempTree(root))
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let source = entry.path();
        let target = to.join(entry.file_name());
        if source.is_dir() {
            copy_tree(&source, &target);
        } else {
            fs::copy(&source, &target).unwrap();
        }
    }
}

fn test_state_with_data_copy(label: &str) -> (Arc<AppState>, TempTree) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "train-service-{label}-{}-{nonce}",
        std::process::id()
    ));
    let data_dir = root.join("data");
    let fixture = train_testkit::data_dir().expect("测试需要本机数据包");
    copy_tree(&fixture, &data_dir);
    let options = ServerOptions {
        host: "127.0.0.1".to_string(),
        port: 0,
        root: root.clone(),
        data_dir,
        cache_dir: root.join("cache"),
        backup_dir: root.join("backup"),
        settings_path: root.join("设置.ini"),
    };
    let state = Arc::new(AppState::new(options).unwrap());
    (state, TempTree(root))
}

async fn request(state: Arc<AppState>, method: &str, uri: &str) -> (StatusCode, serde_json::Value) {
    let (status, _headers, bytes) = send(state, method, uri, None, &[]).await;
    (status, parse_body(&bytes))
}

async fn send(
    state: Arc<AppState>,
    method: &str,
    uri: &str,
    body: Option<&str>,
    headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = builder
        .body(body.map_or_else(Body::empty, |text| Body::from(text.to_string())))
        .unwrap();
    let response = app(state).oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, bytes.to_vec())
}

fn parse_body(bytes: &[u8]) -> serde_json::Value {
    if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(bytes)
            .unwrap_or_else(|_| serde_json::Value::String(String::from_utf8_lossy(bytes).into()))
    }
}

fn leg_codes(journey: &serde_json::Value) -> String {
    journey["legs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|leg| leg["code"].as_str().unwrap())
        .collect::<Vec<_>>()
        .join("+")
}

#[tokio::test]
async fn meta_reports_data_paths_and_capabilities() {
    skip_without_data!();
    let (state, _temp) = test_state("meta");
    let (status, body) = request(state, "GET", "/api/meta").await;

    assert_eq!(status, StatusCode::OK);
    assert!(body["data"]["version"].is_string());
    assert!(body["data"]["serviceDate"].is_string());
    assert!(body["data"]["stationCount"].as_u64().unwrap() > 0);
    assert!(body["data"]["trainCount"].as_u64().unwrap() > 0);
    assert!(
        body["data"]["stationNames"]
            .as_array()
            .unwrap()
            .iter()
            .any(|name| name == "北京南")
    );
    assert!(body["data"]["cities"].is_array());
    assert_eq!(
        body["data"]["paths"]["dataDir"],
        train_testkit::data_dir()
            .expect("测试需要本机数据包")
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .as_ref()
    );
    assert_eq!(body["capabilities"]["platform"], "server");
    assert_eq!(body["capabilities"]["canNetwork"], true);
    assert_eq!(body["capabilities"]["canUpdate"], true);
    assert_eq!(body["capabilities"]["canImportFile"], true);
    assert_eq!(body["capabilities"]["canOnline"], false);
    assert_eq!(body["capabilities"]["canAccount"], true);
    assert_eq!(body["settings"], "");
}

#[tokio::test]
async fn meta_without_data_reports_setup_hint() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "train-service-meta-empty-{}-{nonce}",
        std::process::id()
    ));
    let data_dir = root.join("data");
    fs::create_dir_all(&data_dir).unwrap();
    let options = ServerOptions {
        host: "127.0.0.1".to_string(),
        port: 0,
        root: root.clone(),
        data_dir,
        cache_dir: root.join("cache"),
        backup_dir: root.join("backup"),
        settings_path: root.join("设置.ini"),
    };
    let state = Arc::new(AppState::new(options).unwrap());
    let _guard = TempTree(root);

    let (status, body) = request(state, "GET", "/api/meta").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"]["trainCount"], 0);
    assert_eq!(body["data"]["stationCount"], 0);
    assert!(
        body["dataError"]
            .as_str()
            .unwrap()
            .contains("数据更新/设置")
    );
}

#[tokio::test]
async fn stops_return_local_timetable_and_validate_input() {
    skip_without_data!();
    let (state, _temp) = test_state("stops");
    let (status, body) = request(state.clone(), "GET", "/api/train/stops?code=g1").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["code"], "G1");
    let stops = body["stops"].as_array().unwrap();
    assert_eq!(stops.len(), 7);
    assert_eq!(stops[0]["station"], "北京南");
    assert_eq!(stops[0]["arr"], "06:30");
    assert_eq!(stops[0]["dep"], "06:30");
    assert!(stops[0]["manual"].is_boolean());
    assert_eq!(stops[6]["station"], "上海虹桥");
    assert_eq!(stops[6]["arr"], "11:24");

    let (status, body) = request(state.clone(), "GET", "/api/train/stops?code=").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "code 不合法");

    let (status, _) = request(state.clone(), "POST", "/api/train/stops?code=G1").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);

    let (status, _) = request(state, "GET", "/api/search").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn search_matches_typescript_offline_outcomes() {
    skip_without_data!();
    let (state, _temp) = test_state("search");
    let modes = [
        (
            "normal",
            Some("候选 97 条"),
            "普通（最快）",
            ["G25", "G35", "G13"],
        ),
        (
            "multi",
            None,
            "多换乘（换乘次数优先，可绕远）",
            [
                "G2551+G7809+G2553+G83",
                "G2551+G7809+G2553+G86",
                "G2551+G7809+G1083+G37",
            ],
        ),
        (
            "split",
            Some("基础方案 3 条，候选 97 条；拆段替换 12 条"),
            "拆段替换（先算最快，再把高铁段拆成多段）",
            ["G25", "G35", "G13"],
        ),
    ];
    for (mode, stats, title, codes) in modes {
        let payload = serde_json::json!({
            "from": "北京南",
            "to": "上海虹桥",
            "options": { "resultLimit": 5, "minTransferMinutes": 15 },
            "mode": mode,
            "slack": 0,
            "travelDate": "",
            "profile": "desktop",
        })
        .to_string();
        let (status, _headers, bytes) = send(
            state.clone(),
            "POST",
            "/api/search",
            Some(&payload),
            &[
                ("origin", "http://127.0.0.1:8766"),
                ("host", "127.0.0.1:8766"),
                ("sec-fetch-site", "same-origin"),
            ],
        )
        .await;
        assert_eq!(status, StatusCode::OK, "mode {mode}");
        let body = parse_body(&bytes);
        assert_eq!(body["modeTitle"], title);
        assert_stats(&body["stats"], stats, mode);
        assert_eq!(body["journeys"].as_array().unwrap().len(), 5);
        assert_eq!(body["views"].as_array().unwrap().len(), 5);
        assert_eq!(body["truncated"], false);
        assert_eq!(
            body["networkNotice"],
            "当前环境未联网核验，结果基于内置数据"
        );
        assert_eq!(body["dataAsOf"], "2026-11-26");
        assert_eq!(body["travelDate"], "");
        assert_eq!(body["staleNotice"], "");
        assert_eq!(body["discoveryNotice"], "");
        assert!(body.get("hubs").is_none());
        let actual = body["journeys"]
            .as_array()
            .unwrap()
            .iter()
            .take(3)
            .map(leg_codes)
            .collect::<Vec<_>>();
        assert_eq!(actual, codes, "mode {mode}");
        assert!(
            body["text"]
                .as_str()
                .unwrap()
                .starts_with("【北京南 → 上海虹桥】"),
            "mode {mode}"
        );
    }
}

fn assert_stats(actual: &serde_json::Value, expected: Option<&str>, mode: &str) {
    let actual = actual.as_str().unwrap();
    let Some(expected) = expected else {
        let rest = actual
            .strip_prefix("展开 ")
            .unwrap_or_else(|| panic!("mode {mode}: stats 不以展开数开头: {actual}"));
        let (count, tail) = rest
            .split_once(" 个状态（单线程确定性展开），本次最多换乘 3 次，候选 5 条")
            .unwrap_or_else(|| panic!("mode {mode}: 无法解析 stats: {actual}"));
        assert_eq!(tail, "", "mode {mode}: stats 后缀变化: {actual}");
        let count: usize = count
            .parse()
            .unwrap_or_else(|_| panic!("mode {mode}: 无法解析展开数: {actual}"));
        assert!(count > 0, "mode {mode}: 展开数为 0: {actual}");
        assert!(
            count <= MAX_EXPANDED_STATES,
            "mode {mode}: 展开 {count} 个状态，超过上限 {MAX_EXPANDED_STATES}；搜索可能组合爆炸"
        );
        return;
    };
    assert_eq!(actual, expected, "mode {mode}");
}

#[tokio::test]
async fn search_accepts_candidate_station_sets_and_rejects_bad_arrays() {
    skip_without_data!();
    let (state, _temp) = test_state("search-candidates");
    let headers = [
        ("origin", "http://127.0.0.1:8766"),
        ("host", "127.0.0.1:8766"),
        ("sec-fetch-site", "same-origin"),
    ];
    let payload = serde_json::json!({
        "from": "北京南",
        "to": "上海虹桥",
        "originCandidates": ["北京南", "天津南"],
        "destinationCandidates": ["上海虹桥", "杭州东"],
        "options": { "resultLimit": 5 },
        "mode": "normal",
        "travelDate": "",
        "profile": "desktop",
    })
    .to_string();
    let (status, _headers, bytes) = send(
        state.clone(),
        "POST",
        "/api/search",
        Some(&payload),
        &headers,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let body = parse_body(&bytes);
    assert_eq!(body["modeTitle"], "普通（最快）");
    assert!(
        body["text"]
            .as_str()
            .unwrap()
            .starts_with("【北京南 / 天津南 → 上海虹桥 / 杭州东】")
    );
    let journeys = body["journeys"].as_array().unwrap();
    assert!(!journeys.is_empty());
    let views = body["views"].as_array().unwrap();
    let leg_lines = |view: &serde_json::Value| {
        view["lines"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|line| line["kind"] == "leg")
            .cloned()
            .collect::<Vec<_>>()
    };
    let first_stations: Vec<String> = views
        .iter()
        .map(|view| {
            leg_lines(view)[0]["fromStation"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    let last_stations: Vec<String> = views
        .iter()
        .map(|view| {
            let legs = leg_lines(view);
            legs.last().unwrap()["toStation"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert!(first_stations.iter().any(|station| station == "天津南"));
    assert!(last_stations.iter().any(|station| station == "杭州东"));

    let bad_payloads = [
        serde_json::json!({
            "from": "北京南",
            "to": "上海虹桥",
            "originCandidates": ["北京南", "北京南"],
        }),
        serde_json::json!({
            "from": "北京南",
            "to": "上海虹桥",
            "originCandidates": ["北京南", "天津南", "上海虹桥", "杭州东", "南京南"],
        }),
        serde_json::json!({
            "from": "北京南",
            "to": "上海虹桥",
            "originCandidates": "北京南",
        }),
        serde_json::json!({
            "from": "北京南",
            "to": "上海虹桥",
            "destinationCandidates": ["火星站"],
        }),
    ];
    for payload in bad_payloads {
        let payload = payload.to_string();
        let (status, _headers, _bytes) = send(
            state.clone(),
            "POST",
            "/api/search",
            Some(&payload),
            &headers,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "payload: {payload}");
    }
}

#[tokio::test]
async fn search_city_name_origin_boards_at_any_station_without_city_leg() {
    skip_without_data!();
    let (state, _temp) = test_state("search-city-origin");
    let runtime = state.options.cache_dir.join("runtime");
    fs::create_dir_all(&runtime).unwrap();
    fs::write(
        runtime.join("station_name.js"),
        "var station_names ='@bjn|北京南|VNP|beijingnan|bjn|1|0357|北京|||@shhq|上海虹桥|AOH|shanghaihongqiao|shhq|2|0210|上海|||';",
    )
    .unwrap();
    let headers = [
        ("origin", "http://127.0.0.1:8766"),
        ("host", "127.0.0.1:8766"),
        ("sec-fetch-site", "same-origin"),
    ];
    let payload = serde_json::json!({
        "from": "北京",
        "to": "上海",
        "options": {
            "resultLimit": 5,
            "maxTransfers": 1,
            "includeSameCityAtOrigin": true,
            "includeSameCityAtDestination": true,
        },
        "mode": "normal",
        "travelDate": "",
        "profile": "desktop",
    })
    .to_string();
    let (status, _headers, bytes) = send(
        state.clone(),
        "POST",
        "/api/search",
        Some(&payload),
        &headers,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let body = parse_body(&bytes);
    assert!(
        body["text"]
            .as_str()
            .unwrap()
            .starts_with("【北京 → 上海】"),
        "{}",
        body["text"]
    );
    assert!(!body["journeys"].as_array().unwrap().is_empty());
    assert!(!body["text"].as_str().unwrap().contains("同城接驳"));
    let has_city_line = body["views"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|view| view["lines"].as_array().unwrap())
        .any(|line| line["kind"] == "city");
    assert!(!has_city_line);
    assert_eq!(
        body["views"][0]["lines"]
            .as_array()
            .unwrap()
            .iter()
            .find(|line| line["kind"] == "leg")
            .unwrap()["fromStation"],
        "北京南"
    );
}

#[tokio::test]
async fn search_validates_envelope_and_origin() {
    skip_without_data!();
    let (state, _temp) = test_state("search-errors");
    let valid = serde_json::json!({ "from": "北京南", "to": "上海虹桥" }).to_string();

    let (status, _headers, bytes) = send(state.clone(), "GET", "/api/search", None, &[]).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(String::from_utf8(bytes).unwrap(), "method not allowed\n");

    let (status, _, bytes) =
        send(state.clone(), "POST", "/api/search", Some("not json"), &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(parse_body(&bytes)["error"], "请求体需要 JSON");

    let (status, _, bytes) = send(state.clone(), "POST", "/api/search", Some("{}"), &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(parse_body(&bytes)["error"], "出发站与目的站不能为空");

    let payload =
        serde_json::json!({ "from": "北京南", "to": "上海虹桥", "mode": "fast" }).to_string();
    let (status, _, bytes) = send(state.clone(), "POST", "/api/search", Some(&payload), &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(parse_body(&bytes)["error"], "mode 不合法");

    let payload = serde_json::json!({
        "from": "北京南",
        "to": "上海虹桥",
        "travelDate": "2026-02-30",
    })
    .to_string();
    let (status, _, bytes) = send(state.clone(), "POST", "/api/search", Some(&payload), &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(parse_body(&bytes)["error"], "travelDate 需要 YYYY-MM-DD");

    let payload = serde_json::json!({
        "from": "北京南",
        "to": "上海虹桥",
        "options": { "maxTransfers": 9 },
    })
    .to_string();
    let (status, _, bytes) = send(state.clone(), "POST", "/api/search", Some(&payload), &[]).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(parse_body(&bytes)["error"], "maxTransfers 需要在 0–3 之间");

    let oversized = format!("{{\"from\":\"{}\"}}", "x".repeat(SEARCH_LIMIT));
    let (status, _, bytes) =
        send(state.clone(), "POST", "/api/search", Some(&oversized), &[]).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(parse_body(&bytes)["error"], "请求体过大");

    let (status, _, bytes) = send(
        state.clone(),
        "POST",
        "/api/search",
        Some(&valid),
        &[
            ("origin", "http://evil.example"),
            ("host", "127.0.0.1:8766"),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(parse_body(&bytes)["error"], "只接受同源请求");

    let (status, _, bytes) = send(
        state.clone(),
        "POST",
        "/api/search",
        Some(&valid),
        &[("sec-fetch-site", "cross-site")],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(parse_body(&bytes)["error"], "只接受同源请求");

    let (status, _) = request(state, "GET", "/api/unknown").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn settings_manual_stops_and_seat_rules_reject_unknown_methods() {
    skip_without_data!();
    let (state, _temp) = test_state("read-only");

    let (status, headers, bytes) = send(state.clone(), "GET", "/api/settings", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "text/plain; charset=utf-8");
    assert_eq!(headers["cache-control"], "no-store");
    assert!(bytes.is_empty());

    fs::write(&state.options.settings_path, "FromStation=北京\n").unwrap();
    let (status, _, bytes) = send(state.clone(), "GET", "/api/settings", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(String::from_utf8(bytes).unwrap(), "FromStation=北京\n");

    let (status, _) = request(state.clone(), "POST", "/api/settings").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);

    let (status, body) = request(state.clone(), "GET", "/api/manual-stops").await;
    assert_eq!(status, StatusCode::OK);
    let stops = body["stops"].as_array().unwrap();
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0]["code"], "V623");
    assert_eq!(stops[0]["station"], "博克图");
    assert_eq!(stops[0]["arr"], 200);
    assert_eq!(stops[0]["dep"], 202);
    assert_eq!(stops[0]["day"], 1);
    assert!(stops[0]["sourceLine"].as_u64().unwrap() >= 1);
    assert_eq!(stops[0]["source"], "手动停靠站.txt");
    assert!(stops[0]["checkedAt"].is_string());
    let (status, _) = request(state.clone(), "POST", "/api/manual-stops").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);

    let expected = fs::read_to_string(
        train_testkit::data_dir()
            .expect("测试需要本机数据包")
            .join("普速卧铺规则.txt"),
    )
    .unwrap();
    let (status, body) = request(state.clone(), "GET", "/api/seat-rules").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["text"], expected);
    let (status, _) = request(state, "POST", "/api/seat-rules").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn settings_and_seat_rules_accept_writes() {
    skip_without_data!();
    let (state, _temp) = test_state_with_data_copy("writes");

    let (status, _, bytes) = send(
        state.clone(),
        "PUT",
        "/api/settings",
        Some("FromStation=北京\n"),
        &[("sec-fetch-site", "cross-site")],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(parse_body(&bytes)["error"], "只接受同源请求");

    let (status, _, bytes) = send(
        state.clone(),
        "PUT",
        "/api/settings",
        Some("FromStation=北京\n"),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(parse_body(&bytes)["saved"], true);
    let (status, _, bytes) = send(state.clone(), "GET", "/api/settings", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(String::from_utf8(bytes).unwrap(), "FromStation=北京\n");

    let oversized = "a".repeat(256 * 1024 + 1);
    let (status, _, bytes) =
        send(state.clone(), "PUT", "/api/settings", Some(&oversized), &[]).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(parse_body(&bytes)["error"], "设置文件过大");

    let (status, _, bytes) = send(
        state.clone(),
        "PUT",
        "/api/seat-rules",
        Some("not json"),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(parse_body(&bytes)["error"], "请求体需要 JSON");

    let (status, _, bytes) = send(
        state.clone(),
        "PUT",
        "/api/seat-rules",
        Some(r#"{"text":1}"#),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(parse_body(&bytes)["error"], "text 需要字符串");

    let oversized = serde_json::json!({ "text": "a".repeat(256 * 1024 + 1) }).to_string();
    let (status, _, bytes) = send(
        state.clone(),
        "PUT",
        "/api/seat-rules",
        Some(&oversized),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(parse_body(&bytes)["error"], "请求体过大");

    let payload = serde_json::json!({
        "from": "北京南",
        "to": "上海虹桥",
        "options": { "resultLimit": 5, "minTransferMinutes": 15, "excludeNoHardSeat": true },
    })
    .to_string();
    let (status, _, bytes) = send(state.clone(), "POST", "/api/search", Some(&payload), &[]).await;
    assert_eq!(status, StatusCode::OK);
    let before = parse_body(&bytes);
    assert!(
        before["journeys"]
            .as_array()
            .unwrap()
            .iter()
            .any(|journey| leg_codes(journey).contains("G1"))
    );

    let (status, _, bytes) = send(
        state.clone(),
        "PUT",
        "/api/seat-rules",
        Some(r#"{"text":"全卧铺前缀=G\n"}"#),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(parse_body(&bytes)["saved"], true);
    let (status, body) = request(state.clone(), "GET", "/api/seat-rules").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["text"], "全卧铺前缀=G\n");

    let (status, _, bytes) = send(state.clone(), "POST", "/api/search", Some(&payload), &[]).await;
    assert_eq!(status, StatusCode::OK);
    let after = parse_body(&bytes);
    assert!(
        !after["journeys"]
            .as_array()
            .unwrap()
            .iter()
            .any(|journey| leg_codes(journey).contains("G1")),
        "写入卧铺规则后应排除标记为全卧铺的 G1"
    );
}

#[tokio::test]
async fn manual_stops_put_saves_and_reloads() {
    skip_without_data!();
    let (state, _temp) = test_state_with_data_copy("manual-stops");

    let (status, _, bytes) = send(
        state.clone(),
        "PUT",
        "/api/manual-stops",
        Some(r#"{"stops":[]}"#),
        &[("sec-fetch-site", "cross-site")],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(parse_body(&bytes)["error"], "只接受同源请求");

    let (status, _, bytes) = send(
        state.clone(),
        "PUT",
        "/api/manual-stops",
        Some(r#"{"stops":"x"}"#),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(parse_body(&bytes)["error"], "stops 需要数组");

    let too_many = serde_json::json!({ "stops": vec![serde_json::Value::Null; 5001] }).to_string();
    let (status, _, bytes) = send(
        state.clone(),
        "PUT",
        "/api/manual-stops",
        Some(&too_many),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(parse_body(&bytes)["error"], "stops 需要数组");

    let (status, _, bytes) = send(
        state.clone(),
        "PUT",
        "/api/manual-stops",
        Some(r#"{"stops":[]}"#),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(parse_body(&bytes)["saved"], 0);
    let (status, body) = request(state.clone(), "GET", "/api/manual-stops").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["stops"].as_array().unwrap().is_empty());

    let payload = serde_json::json!({
        "stops": [{ "code": "G1", "station": "泰安", "arr": 560, "dep": 562, "day": 0 }],
    })
    .to_string();
    let (status, _, bytes) = send(
        state.clone(),
        "PUT",
        "/api/manual-stops",
        Some(&payload),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(parse_body(&bytes)["saved"], 1);

    let text = fs::read_to_string(state.options.data_dir.join("手动停靠站.txt")).unwrap();
    assert!(text.contains("G1\t泰安\t09:20\t09:22\t0"));

    let (status, body) = request(state.clone(), "GET", "/api/manual-stops").await;
    assert_eq!(status, StatusCode::OK);
    let stops = body["stops"].as_array().unwrap();
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0]["code"], "G1");
    assert_eq!(stops[0]["station"], "泰安");

    let (status, body) = request(state.clone(), "GET", "/api/train/stops?code=G1").await;
    assert_eq!(status, StatusCode::OK);
    let stops = body["stops"].as_array().unwrap();
    assert_eq!(stops.len(), 8);
    assert!(
        stops
            .iter()
            .any(|stop| stop["station"] == "泰安" && stop["manual"] == true)
    );

    let (status, _, bytes) = send(
        state.clone(),
        "PUT",
        "/api/manual-stops",
        Some(&payload),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(parse_body(&bytes)["saved"], 1);
}

#[tokio::test]
async fn data_import_validates_name_and_size() {
    skip_without_data!();
    let (state, _temp) = test_state_with_data_copy("import");

    let (status, _, bytes) = send(
        state.clone(),
        "POST",
        "/api/data/import?name=import-test.txt",
        Some("hello"),
        &[("sec-fetch-site", "cross-site")],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(parse_body(&bytes)["error"], "只接受同源请求");

    for (name, label) in [("", "empty"), ("a/b", "slash"), ("a%5Cb", "backslash")] {
        let (status, _, bytes) = send(
            state.clone(),
            "POST",
            &format!("/api/data/import?name={name}"),
            Some("x"),
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "name {label}");
        assert_eq!(parse_body(&bytes)["error"], "文件名不合法");
    }
    let long_name = "a".repeat(121);
    let (status, _, bytes) = send(
        state.clone(),
        "POST",
        &format!("/api/data/import?name={long_name}"),
        Some("x"),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(parse_body(&bytes)["error"], "文件名不合法");

    let (status, _, bytes) = send(
        state.clone(),
        "POST",
        "/api/data/import?name=import-test.txt",
        Some("hello"),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(parse_body(&bytes)["saved"], true);
    assert_eq!(
        fs::read_to_string(state.options.data_dir.join("import-test.txt")).unwrap(),
        "hello"
    );

    let oversized = "x".repeat(32 * 1024 * 1024 + 1);
    let (status, _, bytes) = send(
        state.clone(),
        "POST",
        "/api/data/import?name=too-big.bin",
        Some(&oversized),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(parse_body(&bytes)["error"], "文件超过 32 MB");
    assert!(!state.options.data_dir.join("too-big.bin").exists());
}

#[tokio::test]
async fn reload_refreshes_local_data_and_honors_methods() {
    skip_without_data!();
    let (state, _temp) = test_state_with_data_copy("reload");

    let (status, _) = request(state.clone(), "GET", "/api/reload").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);

    let (status, _, bytes) = send(
        state.clone(),
        "POST",
        "/api/reload",
        None,
        &[("sec-fetch-site", "cross-site")],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(parse_body(&bytes)["error"], "只接受同源请求");

    let (status, body) = request(state.clone(), "GET", "/api/train/stops?code=G1").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["stops"].as_array().unwrap().len(), 7);

    let manual_stops_path = state.options.data_dir.join("手动停靠站.txt");
    let mut text = fs::read_to_string(&manual_stops_path).unwrap();
    text.push_str("G1\t泰安\t09:20\t09:22\t0\n");
    fs::write(&manual_stops_path, text).unwrap();

    let (status, _, bytes) = send(state.clone(), "POST", "/api/reload", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    let info = parse_body(&bytes);
    assert_eq!(
        info["paths"]["dataDir"],
        state.options.data_dir.to_string_lossy().as_ref()
    );
    assert!(info["stationCount"].as_u64().unwrap() > 0);
    assert!(info["serviceDate"].is_string());

    let (status, body) = request(state.clone(), "GET", "/api/train/stops?code=G1").await;
    assert_eq!(status, StatusCode::OK);
    let stops = body["stops"].as_array().unwrap();
    assert_eq!(stops.len(), 8);
    let added = stops
        .iter()
        .find(|stop| stop["station"] == "泰安")
        .expect("重载后应包含新增手动停站");
    assert_eq!(added["manual"], true);

    let (first, second) = tokio::join!(
        send(state.clone(), "POST", "/api/reload", None, &[]),
        send(state.clone(), "POST", "/api/reload", None, &[]),
    );
    assert_eq!(first.0, StatusCode::OK);
    assert_eq!(second.0, StatusCode::OK);
}
