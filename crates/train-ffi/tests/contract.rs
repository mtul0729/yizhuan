use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use train_ffi::{SearchInput, SearchMode, TrainFfi};
use train_host::snapshots::open_snapshots_db;

struct TempTree(PathBuf);

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn seed_dir(label: &str) -> (String, TempTree) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root =
        std::env::temp_dir().join(format!("train-ffi-{label}-{}-{nonce}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let dir = root.to_string_lossy().into_owned();
    (dir, TempTree(root))
}

fn seed_snapshot(dir: &str, date: &str, text: &str, trains: usize, revision: i64) {
    let conn = open_snapshots_db(&Path::new(dir).join("snapshots.db")).unwrap();
    conn.execute(
        "INSERT INTO dated_snapshot
           (service_date, text, train_count, data_version, fetched_at, source, revision, content_hash)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        (
            date,
            text,
            trains as i64,
            "v1",
            "2026-11-30T12:00:00.000Z",
            "test",
            revision,
            format!("hash-{date}"),
        ),
    )
    .unwrap();
}

fn parse(json: &str) -> Value {
    serde_json::from_str(json).unwrap()
}

fn seed_stations(root: &Path, stations: &[&str]) {
    let data = root.join("data");
    fs::create_dir_all(&data).unwrap();
    fs::write(
        data.join("全国火车站列表.txt"),
        format!("{}\n", stations.join("\n")),
    )
    .unwrap();
    let first = stations.first().unwrap();
    let last = stations.last().unwrap();
    fs::write(
        data.join("列车时刻表.txt"),
        format!(
            "离线数据版本：20260101\n开行日期：2026/01/01\n共计1趟\n\nG1\n{first}\t06:30\t06:30\n{last}\t12:00\t12:00\n"
        ),
    )
    .unwrap();
}

#[test]
fn suggest_stations_requires_imported_data() {
    let (data_dir, _temp) = seed_dir("suggest-empty");
    let ffi = TrainFfi::new(data_dir);
    let error = ffi.suggest_stations("北京".to_string(), 8).unwrap_err();
    assert_eq!(error.to_string(), "数据尚未就绪，请先导入数据包");
}

#[test]
fn suggest_stations_ranks_exact_then_prefix_and_caps_limit() {
    let (root, _temp) = seed_dir("suggest-rank");
    let root = PathBuf::from(root);
    seed_stations(
        &root,
        &[
            "北京南",
            "北京",
            "北京北",
            "上海虹桥",
            "测试01",
            "测试02",
            "测试03",
            "测试04",
            "测试05",
            "测试06",
            "测试07",
            "测试08",
            "测试09",
            "测试10",
        ],
    );
    let ffi = TrainFfi::new(root.join("data").to_string_lossy().into_owned());

    let body = parse(&ffi.suggest_stations("北京".to_string(), 8).unwrap());
    let rows = body.as_array().unwrap();
    assert_eq!(rows[0]["name"], "北京");
    assert_eq!(rows[0]["kind"], "station");
    assert!(
        rows.iter()
            .all(|row| row["name"].as_str().unwrap().contains("北京"))
    );

    let body = parse(&ffi.suggest_stations("测试".to_string(), 99).unwrap());
    assert_eq!(body.as_array().unwrap().len(), 8);

    let body = parse(&ffi.suggest_stations("京".to_string(), 8).unwrap());
    assert!(!body.as_array().unwrap().is_empty());

    assert_eq!(ffi.suggest_stations(String::new(), 8).unwrap(), "[]");
    assert_eq!(ffi.suggest_stations("北京".to_string(), 0).unwrap(), "[]");
}

#[test]
fn suggest_stations_exposes_city_groups() {
    let (root, _temp) = seed_dir("suggest-city");
    let root = PathBuf::from(root);
    seed_stations(&root, &["北京", "北京南", "北京北", "上海虹桥"]);
    let runtime = root.join("cache").join("runtime");
    fs::create_dir_all(&runtime).unwrap();
    let entries = [
        ("北京", "北京"),
        ("北京南", "北京"),
        ("北京北", "北京"),
        ("上海虹桥", "上海"),
    ]
    .iter()
    .map(|(station, city)| format!("@pinyin|{station}|ABC|pinyin|{station}|1|0|{city}"))
    .collect::<String>();
    fs::write(runtime.join("station_name.js"), entries).unwrap();

    let ffi = TrainFfi::new(root.join("data").to_string_lossy().into_owned());
    let body = parse(&ffi.suggest_stations("北京".to_string(), 8).unwrap());
    let rows = body.as_array().unwrap();
    assert_eq!(rows[0]["kind"], "city");
    assert_eq!(rows[0]["name"], "北京");
    assert_eq!(rows[0]["stationCount"], 3);
    let stations = rows[0]["stations"].as_array().unwrap();
    assert_eq!(stations.len(), 3);
    assert!(stations.iter().any(|station| station == "北京南"));
}

#[test]
fn suggest_stations_accepts_legacy_cache_inside_the_data_dir() {
    let (root, _temp) = seed_dir("suggest-city-legacy");
    let root = PathBuf::from(root);
    seed_stations(&root, &["北京", "北京南", "北京北"]);
    let runtime = root.join("data").join("数据缓存").join("runtime");
    fs::create_dir_all(&runtime).unwrap();
    let entries = [("北京", "北京"), ("北京南", "北京"), ("北京北", "北京")]
        .iter()
        .map(|(station, city)| format!("@pinyin|{station}|ABC|pinyin|{station}|1|0|{city}"))
        .collect::<String>();
    fs::write(runtime.join("station_name.js"), entries).unwrap();

    let ffi = TrainFfi::new(root.join("data").to_string_lossy().into_owned());
    let body = parse(&ffi.suggest_stations("北京".to_string(), 8).unwrap());
    let rows = body.as_array().unwrap();
    assert_eq!(rows[0]["kind"], "city");
    assert_eq!(rows[0]["name"], "北京");
    assert_eq!(rows[0]["stationCount"], 3);
}

fn search_input(
    from: &str,
    to: &str,
    options_json: &str,
    travel_date: &str,
    mode: SearchMode,
) -> SearchInput {
    SearchInput {
        from: from.to_string(),
        to: to.to_string(),
        options_json: options_json.to_string(),
        travel_date: travel_date.to_string(),
        mode,
        slack: 0,
        mobile: true,
        origin_candidates: None,
        destination_candidates: None,
    }
}

#[test]
fn search_matches_the_offline_http_contract() {
    let Some(dir) = train_testkit::data_dir() else {
        eprintln!("跳过：未找到测试数据。请用 YIZHUAN_TEST_DATA_DIR 或 data/base 提供。");
        return;
    };
    let data_dir = dir.canonicalize().unwrap().to_string_lossy().into_owned();
    let ffi = TrainFfi::new(data_dir);
    let json = ffi
        .search(SearchInput {
            mobile: false,
            ..search_input(
                "北京南",
                "上海虹桥",
                r#"{"resultLimit":5,"minTransferMinutes":15}"#,
                "",
                SearchMode::Normal,
            )
        })
        .unwrap();
    let body = parse(&json);
    assert_eq!(body["stats"], "候选 97 条");
    assert_eq!(body["modeTitle"], "普通（最快）");
    assert_eq!(body["journeys"].as_array().unwrap().len(), 5);
    assert_eq!(body["views"].as_array().unwrap().len(), 5);
    assert_eq!(
        body["networkNotice"],
        "当前环境未联网核验，结果基于内置数据"
    );
    assert_eq!(body["dataAsOf"], "2026-11-26");
    assert_eq!(body["travelDate"], "");
    assert_eq!(body["truncated"], false);
    assert!(
        body["text"]
            .as_str()
            .unwrap()
            .starts_with("【北京南 → 上海虹桥】")
    );
}

#[test]
fn search_rejects_invalid_arguments() {
    let (data_dir, _temp) = seed_dir("invalid");
    let ffi = TrainFfi::new(data_dir);
    let error = ffi
        .search(search_input("", "上海虹桥", "", "", SearchMode::Normal))
        .unwrap_err();
    assert_eq!(error.to_string(), "出发站与目的站不能为空");

    let error = ffi
        .search(search_input(
            "北京南",
            "上海虹桥",
            "",
            "2026-13-01",
            SearchMode::Normal,
        ))
        .unwrap_err();
    assert_eq!(error.to_string(), "travelDate 需要 YYYY-MM-DD");
}

#[test]
fn search_enables_online_verification_when_source_origins_exist() {
    let (root, _temp) = seed_dir("search-online");
    let root = PathBuf::from(root);
    seed_stations(&root, &["北京南", "上海虹桥"]);
    let data_dir = root.join("data");
    let ffi = TrainFfi::new(data_dir.to_string_lossy().into_owned());
    // 不可达的本地上游：核验会立刻失败并保留离线结果，但联网链路必须已启用。
    ffi.connect_data_source_text(
        r#"{"schema":2,"origins":{"kyfw":"http://127.0.0.1:1","mobile":"http://127.0.0.1:1","search":"http://127.0.0.1:1","web":"http://127.0.0.1:1"}}"#
            .to_string(),
        false,
    )
    .unwrap();

    let json = ffi
        .search(SearchInput {
            mobile: true,
            ..search_input(
                "北京南",
                "上海虹桥",
                r#"{"resultLimit":5,"minTransferMinutes":15}"#,
                "2026-01-01",
                SearchMode::Normal,
            )
        })
        .unwrap();
    let body = parse(&json);
    assert_eq!(body["networkNotice"], "");
    assert!(!body["journeys"].as_array().unwrap().is_empty());
    assert!(data_dir.join("snapshots.db").is_file());
}

#[test]
fn search_accepts_candidate_sets_and_keeps_their_order() {
    let (root, _temp) = seed_dir("candidate-set");
    let root = PathBuf::from(root);
    let data = root.join("data");
    fs::create_dir_all(&data).unwrap();
    fs::write(
        data.join("全国火车站列表.txt"),
        "北京南\n北京北\n上海虹桥\n",
    )
    .unwrap();
    fs::write(
        data.join("列车时刻表.txt"),
        "离线数据版本：20260101\n开行日期：2026/01/01\n共计2趟\n\n\
         G1\n北京南\t06:30\t06:30\n上海虹桥\t12:00\t12:00\n\n\
         G2\n北京北\t07:00\t07:00\n上海虹桥\t13:00\t13:00\n",
    )
    .unwrap();
    let ffi = TrainFfi::new(data.to_string_lossy().into_owned());
    let body = parse(
        &ffi.search(SearchInput {
            origin_candidates: Some(vec!["北京南".into(), "北京北".into()]),
            destination_candidates: Some(vec!["上海虹桥".into()]),
            ..search_input(
                "北京南",
                "上海虹桥",
                r#"{"resultLimit":10,"minTransferMinutes":15}"#,
                "",
                SearchMode::Normal,
            )
        })
        .unwrap(),
    );

    assert_eq!(body["views"].as_array().unwrap().len(), 2);
    assert!(
        body["text"]
            .as_str()
            .unwrap()
            .starts_with("【北京南 / 北京北 → 上海虹桥】")
    );
}

#[test]
fn search_rejects_too_many_candidates() {
    let (data_dir, _temp) = seed_dir("candidate-limit");
    let ffi = TrainFfi::new(data_dir);
    let error = ffi
        .search(SearchInput {
            origin_candidates: Some(vec![
                "北京南".into(),
                "北京北".into(),
                "北京".into(),
                "上海".into(),
                "天津".into(),
            ]),
            ..search_input("北京南", "上海虹桥", "", "", SearchMode::Normal)
        })
        .unwrap_err();
    assert_eq!(error.to_string(), "originCandidates 最多 4 个名称");
}

#[test]
fn search_rejects_invalid_candidate_sets() {
    let (data_dir, _temp) = seed_dir("candidate-invalid");
    let ffi = TrainFfi::new(data_dir);

    let error = ffi
        .search(SearchInput {
            origin_candidates: Some(Vec::new()),
            ..search_input("北京南", "上海虹桥", "", "", SearchMode::Normal)
        })
        .unwrap_err();
    assert_eq!(error.to_string(), "originCandidates 不能为空");

    let error = ffi
        .search(SearchInput {
            destination_candidates: Some(vec!["上海虹桥".into(), "  ".into()]),
            ..search_input("北京南", "上海虹桥", "", "", SearchMode::Normal)
        })
        .unwrap_err();
    assert_eq!(error.to_string(), "destinationCandidates 存在空名称");

    let error = ffi
        .search(SearchInput {
            origin_candidates: Some(vec!["北京南".into(), "北京南".into()]),
            ..search_input("北京南", "上海虹桥", "", "", SearchMode::Normal)
        })
        .unwrap_err();
    assert_eq!(error.to_string(), "originCandidates 中“北京南”重复");
}

#[test]
fn snapshot_window_and_nearest_keep_http_field_names() {
    let (data_dir, _temp) = seed_dir("snapshots");
    seed_snapshot(&data_dir, "2026-12-03", "正文三", 3, 5);
    seed_snapshot(&data_dir, "2026-12-01", "正文一", 1, 1);
    seed_snapshot(&data_dir, "2026-12-02", "正文二", 2, 2);
    seed_snapshot(&data_dir, "2026-12-04", "正文四", 4, 4);
    let ffi = TrainFfi::new(data_dir);

    let body = parse(
        &ffi.snapshot_window("2026-12-01".to_string(), "2026-12-03".to_string())
            .unwrap(),
    );
    assert_eq!(body["start"], "2026-12-01");
    assert_eq!(body["end"], "2026-12-03");
    assert_eq!(
        body["dates"],
        serde_json::json!(["2026-12-01", "2026-12-02", "2026-12-03"])
    );
    assert_eq!(body["records"].as_array().unwrap().len(), 3);
    assert_eq!(body["records"][0]["serviceDate"], "2026-12-01");
    assert_eq!(body["records"][0]["trainCount"], 1);
    assert_eq!(body["records"][0]["dataVersion"], "v1");
    assert_eq!(body["records"][0]["fetchedAt"], "2026-11-30T12:00:00.000Z");
    assert_eq!(body["records"][0]["source"], "test");
    assert_eq!(body["records"][0]["revision"], 1);
    assert_eq!(body["records"][0]["contentHash"], "hash-2026-12-01");
    assert_eq!(body["records"][0]["text"], "正文一");

    let body = parse(&ffi.nearest_snapshot("2026-12-05".to_string()).unwrap());
    assert_eq!(body["date"], "2026-12-05");
    assert_eq!(body["record"]["serviceDate"], "2026-12-04");

    let error = ffi
        .snapshot_window("2026-12-03".to_string(), "2026-12-01".to_string())
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "from / to 需要合法的 YYYY-MM-DD，且 from ≤ to"
    );
    let error = ffi.nearest_snapshot("2026-12-05x".to_string()).unwrap_err();
    assert_eq!(error.to_string(), "date 需要 YYYY-MM-DD");
}

#[test]
fn data_status_reports_missing_data_and_import_errors() {
    let (data_dir, _temp) = seed_dir("data-status");
    let ffi = TrainFfi::new(data_dir.clone());

    let status = parse(&ffi.data_status().unwrap());
    assert_eq!(status["ready"], false);
    assert_eq!(status["path"], data_dir);

    let missing = Path::new(&data_dir).join("missing-package");
    let error = ffi
        .import_package(missing.to_string_lossy().into_owned())
        .unwrap_err();
    assert!(!error.to_string().is_empty());
    assert_eq!(parse(&ffi.data_status().unwrap())["ready"], false);
}

#[test]
fn data_status_reads_timetable_header() {
    let (data_dir, _temp) = seed_dir("data-status-ready");
    fs::write(
        Path::new(&data_dir).join(train_host::data::TIMETABLE_FILE),
        "离线数据版本：2026-12-05\n开行日期：2026/12/05\n",
    )
    .unwrap();

    let status = parse(&TrainFfi::new(data_dir).data_status().unwrap());
    assert_eq!(status["ready"], true);
    assert_eq!(status["dataVersion"], "2026-12-05");
    assert_eq!(status["serviceDate"], "2026-12-05");
}

#[test]
fn data_source_status_reads_saved_source_and_clears() {
    let (root, _temp) = seed_dir("data-source");
    let data_dir = Path::new(&root).join("data");
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(
        Path::new(&root).join(train_host::data_source::DATA_SOURCE_FILE),
        r#"{"schema":2,"url":"https://example.com/source.json"}"#,
    )
    .unwrap();
    let ffi = TrainFfi::new(data_dir.to_string_lossy().into_owned());

    let status = parse(&ffi.data_source_status().unwrap());
    assert_eq!(status["configured"], true);
    assert_eq!(status["url"], "https://example.com/…");
    ffi.clear_data_source().unwrap();
    assert_eq!(
        parse(&ffi.data_source_status().unwrap())["configured"],
        false
    );
}

#[test]
fn data_source_rejects_invalid_url_and_missing_update_source() {
    let (data_dir, _temp) = seed_dir("data-source-invalid");
    let ffi = TrainFfi::new(data_dir);

    let error = ffi.set_data_source("not a url".to_string()).unwrap_err();
    assert!(error.to_string().contains("合法 URL"));

    let error = ffi.update_from_source().unwrap_err();
    assert!(error.to_string().contains("未配置数据源"));
}

#[test]
fn connect_data_source_saves_before_reporting_missing_update_source() {
    let (data_dir, _temp) = seed_dir("connect-data-source");
    let url = serve_json(
        r#"{"schema":2,"origins":{"kyfw":"https://kyfw.example.com"}}"#,
        2,
    );
    let ffi = TrainFfi::new(data_dir);

    let error = ffi.connect_data_source(url.clone(), true).unwrap_err();
    assert!(error.to_string().contains("导入失败"), "{error}");
    assert!(error.to_string().contains("没有可用的更新来源"), "{error}");

    let status = parse(&ffi.data_source_status().unwrap());
    assert_eq!(status["configured"], true);

    let connected = parse(&ffi.connect_data_source(url, false).unwrap());
    assert_eq!(connected["connected"], true);
    assert_eq!(connected["imported"], false);
    assert_eq!(connected["configured"], true);
}

#[test]
fn connect_data_source_rejects_invalid_url_and_keeps_saved_source() {
    let (root, _temp) = seed_dir("connect-invalid");
    let data_dir = Path::new(&root).join("data");
    fs::create_dir_all(&data_dir).unwrap();
    let file = Path::new(&root).join(train_host::data_source::DATA_SOURCE_FILE);
    let saved = r#"{"schema":2,"url":"https://example.com/source.json"}"#;
    fs::write(&file, saved).unwrap();
    let ffi = TrainFfi::new(data_dir.to_string_lossy().into_owned());

    let error = ffi
        .connect_data_source("not a url".to_string(), true)
        .unwrap_err();
    assert!(error.to_string().contains("地址校验失败"), "{error}");
    assert_eq!(fs::read_to_string(&file).unwrap(), saved);
}

#[test]
fn connect_data_source_text_saves_inline_json_without_network() {
    let (data_dir, _temp) = seed_dir("connect-inline-source");
    let text = "\u{feff}\n  {\n        \"schema\": 2,\n        \"origins\": { \"kyfw\": \"https://kyfw.example.com\" }\n    }";
    let ffi = TrainFfi::new(data_dir);

    let connected = parse(
        &ffi.connect_data_source_text(text.to_string(), false)
            .unwrap(),
    );
    assert_eq!(connected["connected"], true);
    assert_eq!(connected["imported"], false);
    assert_eq!(connected["configured"], true);
    assert_eq!(connected["url"], Value::Null);
    assert_eq!(connected["capabilities"]["onlineOrigins"][0], "kyfw");

    let error = ffi
        .connect_data_source_text(r#"{"schema":2}"#.to_string(), false)
        .unwrap_err();
    assert!(error.to_string().contains("至少需要"), "{error}");
    assert_eq!(
        parse(&ffi.data_source_status().unwrap())["configured"],
        true
    );
}

#[test]
fn inspect_package_zip_reports_broken_archive() {
    let (dir, _tree) = seed_dir("zip-broken");
    let zip_path = Path::new(&dir).join("broken.zip");
    fs::write(&zip_path, b"not a zip").unwrap();
    let ffi = TrainFfi::new(dir);

    let error = ffi
        .inspect_package_zip(zip_path.to_string_lossy().into_owned())
        .unwrap_err();

    assert!(error.to_string().contains("读取数据包失败"), "{error}");
}

fn serve_json(body: &'static str, requests: usize) -> String {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for _ in 0..requests {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut buffer = [0_u8; 2048];
            let _ = stream.read(&mut buffer);
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    format!("http://{address}/source.json")
}
