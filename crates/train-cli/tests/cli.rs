//! CLI 集成测试：直接运行构建出的 `yizhuan` 二进制，覆盖参数与 JSON 契约。

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

use train_testkit::require_data;

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_yizhuan")
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "yizhuan-cli-{name}-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_nanosecond()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_fixture(dir: &Path) {
    fs::write(
        dir.join("列车时刻表.txt"),
        "离线数据版本：20260101\n开行日期：2026/01/01\n共计1趟\n\n\
         G1\n北京南\t06:30\t06:30\n上海虹桥\t12:00\t12:00\n",
    )
    .unwrap();
    fs::write(dir.join("全国火车站列表.txt"), "北京南\n上海虹桥\n南京南\n").unwrap();
    fs::write(
        dir.join("火车站经纬度.txt"),
        "北京南\t116.3\t39.8\n上海虹桥\t121.3\t31.2\n",
    )
    .unwrap();
    fs::write(
        dir.join("同城车站.txt"),
        "车站1\t车站2\t间隔分钟\n北京南\t上海虹桥\t45\n",
    )
    .unwrap();
    fs::write(dir.join("手动停靠站.txt"), "G1\t南京南\t10:00\t10:05\t0\n").unwrap();
    fs::write(dir.join("站台信息.txt"), "G1\t北京南\t13\n").unwrap();
}

#[test]
fn version_and_help_use_the_package_version() {
    let version = Command::new(binary()).arg("--version").output().unwrap();
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8_lossy(&version.stdout).trim(),
        env!("CARGO_PKG_VERSION")
    );

    let help = Command::new(binary())
        .arg("update")
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    let text = String::from_utf8_lossy(&help.stdout);
    assert!(text.contains("--apply"));
    assert!(text.contains("--dry-run"));

    let api_help = Command::new(binary())
        .args(["api", "check", "--help"])
        .output()
        .unwrap();
    assert!(api_help.status.success());
    let text = String::from_utf8_lossy(&api_help.stdout);
    assert!(text.contains("--update-baseline"));
    assert!(text.contains("--include-account"));
}

#[test]
fn parse_errors_report_invalid_args_and_raw_usage() {
    let output = Command::new(binary())
        .env("YIZHUAN_JSON", "1")
        .arg("search")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["ok"], false);
    assert_eq!(payload["code"], "invalid_args");
    let message = payload["message"].as_str().unwrap();
    assert!(message.contains("缺少必需参数"), "{message}");
    let usage = payload["usage"].as_str().unwrap();
    assert!(usage.starts_with("Usage:"), "{usage}");
    assert!(usage.contains("yizhuan search"), "{usage}");
}

#[test]
fn argument_conflicts_report_invalid_args() {
    let output = Command::new(binary())
        .env("YIZHUAN_JSON", "1")
        .args([
            "search",
            "北京南",
            "上海虹桥",
            "--date",
            "2026-01-01",
            "--dates",
            "2026-01-02",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["code"], "invalid_args");
    let message = payload["message"].as_str().unwrap();
    assert!(message.contains("只能指定一个"), "{message}");
    assert!(payload["usage"].as_str().unwrap().starts_with("Usage:"));
}

#[test]
fn api_baseline_update_requires_an_explicit_path() {
    let output = Command::new(binary())
        .env("YIZHUAN_JSON", "1")
        .args(["api", "check", "--update-baseline"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["code"], "invalid_args");
    let usage = payload["usage"].as_str().unwrap();
    assert!(usage.contains("--baseline"), "{usage}");
}

#[test]
fn runtime_errors_report_command_failed() {
    let dir = TempDir::new("missing-data");
    let output = Command::new(binary())
        .args(["data-check", "--json", "--data-dir"])
        .arg(dir.0.join("missing"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["ok"], false);
    assert_eq!(payload["code"], "command_failed");
    assert!(payload["message"].as_str().unwrap().contains("数据目录"));
    assert!(payload.get("usage").is_none());
}

#[test]
fn json_env_switch_works_without_the_flag() {
    let data_dir = require_data!();
    let output = Command::new(binary())
        .env("YIZHUAN_JSON", "1")
        .args(["data-check", "--data-dir"])
        .arg(data_dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["ok"], true);

    let parse_error = Command::new(binary())
        .env("YIZHUAN_JSON", "1")
        .arg("search")
        .output()
        .unwrap();
    assert_eq!(parse_error.status.code(), Some(2));
    let payload: serde_json::Value = serde_json::from_slice(&parse_error.stdout).unwrap();
    assert_eq!(payload["code"], "invalid_args");
}

#[test]
fn data_source_show_uses_state_root_and_redacts_url() {
    let temp = TempDir::new("data-source");
    let data_dir = temp.0.join("data");
    let output = Command::new(binary())
        .env_remove("YIZHUAN_DATA_SOURCE_URL")
        .env_remove("YIZHUAN_LULUTONG_VERSION_URL")
        .args(["data", "source", "show", "--json", "--data-dir"])
        .arg(&data_dir)
        .output()
        .unwrap();
    assert!(output.status.success());
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["configured"], false);
    assert_eq!(
        payload["path"],
        temp.0.join("数据源.json").to_string_lossy().as_ref()
    );

    fs::write(
        temp.0.join("数据源.json"),
        r#"{"schema":2,"url":"https://example.test/path/source.json","config":{"schema":2,"lulutong":{"versionUrl":"https://example.test/android.ver","dataUrls":[]}}}"#,
    )
    .unwrap();
    let output = Command::new(binary())
        .env_remove("YIZHUAN_DATA_SOURCE_URL")
        .env_remove("YIZHUAN_LULUTONG_VERSION_URL")
        .args(["data", "source", "show", "--json", "--data-dir"])
        .arg(&data_dir)
        .output()
        .unwrap();
    assert!(output.status.success());
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["configured"], true);
    assert_eq!(payload["capabilities"]["incrementalUpdate"], true);
    assert_eq!(payload["capabilities"]["packageImport"], false);
    assert_eq!(payload["url"], "https://example.test/…");
}

#[test]
fn data_source_set_rejects_non_http_urls() {
    let temp = TempDir::new("data-source-invalid");
    let output = Command::new(binary())
        .env_remove("YIZHUAN_DATA_SOURCE_URL")
        .env_remove("YIZHUAN_LULUTONG_VERSION_URL")
        .args([
            "data",
            "source",
            "set",
            "ftp://example.test/source.json",
            "--json",
            "--data-dir",
        ])
        .arg(temp.0.join("data"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["code"], "command_failed");
    assert!(
        payload["message"].as_str().unwrap().contains("http/https"),
        "{payload}"
    );
}

#[test]
fn data_source_set_accepts_local_source_file() {
    let temp = TempDir::new("data-source-file");
    let source = temp.0.join("source.json");
    fs::write(
        &source,
        r#"{"schema":2,"lulutong":{"versionUrl":"https://example.test/android.ver","dataUrls":["https://example.test/an.db"]}}"#,
    )
    .unwrap();
    let output = Command::new(binary())
        .env_remove("YIZHUAN_DATA_SOURCE_URL")
        .env_remove("YIZHUAN_LULUTONG_VERSION_URL")
        .args(["data", "source", "set", "--file"])
        .arg(&source)
        .args(["--json", "--data-dir"])
        .arg(temp.0.join("data"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["configured"], true);
    assert_eq!(payload["origin"], "file");
    assert_eq!(payload["url"], serde_json::Value::Null);
    assert_eq!(payload["capabilities"]["incrementalUpdate"], true);
}

#[test]
fn json_as_a_value_does_not_switch_output_mode() {
    let output = Command::new(binary())
        .env_remove("YIZHUAN_JSON")
        .args(["stations", "--", "--json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(serde_json::from_slice::<serde_json::Value>(&output.stdout).is_err());
}

#[test]
fn data_check_reports_supplied_seed_data() {
    let data_dir = require_data!();
    let output = Command::new(binary())
        .args(["data-check", "--json", "--data-dir"])
        .arg(data_dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["ok"], true);
    assert!(payload["trainCount"].as_u64().unwrap() > 0);
    assert!(payload["stationCount"].as_u64().unwrap() > 0);
}

#[test]
fn provenance_records_all_source_kinds() {
    let dir = TempDir::new("provenance");
    write_fixture(&dir.0);
    let db = dir.0.join("snapshots.db");

    let first = Command::new(binary())
        .args(["provenance", "--json", "--all", "--data-dir"])
        .arg(&dir.0)
        .arg("--db")
        .arg(&db)
        .output()
        .unwrap();
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let payload: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap();
    assert!(payload["total"].as_u64().unwrap() > 5);
    let kinds: Vec<&str> = payload["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["kind"].as_str())
        .collect();
    for kind in ["city-link", "manual-stop", "station", "platform"] {
        assert!(kinds.contains(&kind), "缺少来源类型 {kind}：{kinds:?}");
    }

    let second = Command::new(binary())
        .args(["provenance", "--json", "--all", "--data-dir"])
        .arg(&dir.0)
        .arg("--db")
        .arg(&db)
        .output()
        .unwrap();
    assert!(second.status.success());
    let again: serde_json::Value = serde_json::from_slice(&second.stdout).unwrap();
    assert_eq!(again["total"], payload["total"]);
}

fn encode_u16_255(value: u16) -> [u8; 2] {
    [(value / 255) as u8, (value % 255) as u8]
}

fn encode_u32_base128(mut value: u32) -> [u8; 4] {
    let mut bytes = [0u8; 4];
    for byte in &mut bytes {
        *byte = (value % 128) as u8;
        value /= 128;
    }
    bytes
}

fn index_bytes(items: &[String]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&(items.len() as u16).to_be_bytes());
    for item in items {
        bytes.extend_from_slice(&(item.len() as u16).to_be_bytes());
        bytes.extend_from_slice(item.as_bytes());
    }
    bytes
}

fn cold_start_zip(train_count: usize) -> Vec<u8> {
    let train_names: Vec<String> = (1..=train_count).map(|index| format!("G{index}")).collect();
    let mut bucket = Vec::new();
    for index in 0..train_count {
        bucket.extend_from_slice(&encode_u16_255(index as u16));
        let mut payload = vec![0u8; 15];
        payload[13..15].copy_from_slice(&encode_u16_255(2));
        payload[3..7].copy_from_slice(&encode_u32_base128(20261201));
        payload[7..11].copy_from_slice(&encode_u32_base128(20261231));
        payload[11..13].copy_from_slice(&encode_u16_255(9));
        bucket.extend_from_slice(&payload);
        for station_index in [0u16, 1u16] {
            bucket.extend_from_slice(&encode_u16_255(station_index));
            bucket.extend_from_slice(&[8, 0, 5, 0, 0]);
        }
    }

    let mut platform = 1i32.to_be_bytes().to_vec();
    platform.extend_from_slice(&0i32.to_be_bytes());
    platform.extend_from_slice(&0i32.to_be_bytes());
    platform.push(1);
    platform.push(b'3');

    let mut bytes = Vec::new();
    {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, content) in [
            ("T.I", index_bytes(&train_names)),
            (
                "S.I",
                index_bytes(&["甲站".to_string(), "乙站".to_string()]),
            ),
            ("T.RULE", Vec::new()),
            ("T0.DAT", bucket),
            ("plat.dat", platform),
        ] {
            writer.start_file(name, options).unwrap();
            writer.write_all(&content).unwrap();
        }
        writer.finish().unwrap();
    }
    bytes
}

fn serve_routes(listener: TcpListener, routes: std::collections::BTreeMap<String, Vec<u8>>) {
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                break;
            };
            let mut request = [0u8; 4096];
            let read = stream.read(&mut request).unwrap_or(0);
            let text = String::from_utf8_lossy(&request[..read]);
            let path = text
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            let (status, body) = match routes.get(path) {
                Some(body) => ("200 OK", body.as_slice()),
                None => ("404 Not Found", &[][..]),
            };
            let header = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\
                 Content-Type: application/octet-stream\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(body);
        }
    });
}

#[test]
fn empty_data_dir_initializes_from_lulutong_source() {
    let temp = TempDir::new("cold-start");
    let data_dir = temp.0.join("data");
    let cache_dir = temp.0.join("cache");
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let source = format!(
        r#"{{"schema":2,"lulutong":{{"versionUrl":"{base}/android.ver","dataUrls":["{base}/an.db.zip"]}}}}"#
    );
    let version = format!(r#"{{"version":{{"data":"20261205"}},"dataUrl":["{base}/an.db.zip"]}}"#);
    let mut routes = std::collections::BTreeMap::new();
    routes.insert("/source.json".to_string(), source.into_bytes());
    routes.insert("/android.ver".to_string(), version.into_bytes());
    routes.insert("/an.db.zip".to_string(), cold_start_zip(1001));
    serve_routes(listener, routes);

    let output = Command::new(binary())
        .args([
            "data",
            "source",
            "set",
            &format!("{base}/source.json"),
            "--json",
            "--data-dir",
        ])
        .arg(&data_dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let output = Command::new(binary())
        .args([
            "update",
            "--apply",
            "--no-temp",
            "--date",
            "2026-12-02",
            "--json",
            "--data-dir",
        ])
        .arg(&data_dir)
        .arg("--cache-dir")
        .arg(&cache_dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout={}\nstderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["applied"], true);
    assert_eq!(payload["before"], serde_json::Value::Null);
    assert_eq!(payload["after"]["trainCount"], 1001);

    for name in [
        "列车时刻表.txt",
        "车次双编号.txt",
        "站台信息.txt",
        "全国火车站列表.txt",
        "火车站经纬度.txt",
        "数据清单.json",
    ] {
        assert!(data_dir.join(name).is_file(), "首次更新应生成 {name}");
    }

    let output = Command::new(binary())
        .args(["info", "--json", "--data-dir"])
        .arg(&data_dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
