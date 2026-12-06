//! `GET/PUT/DELETE /api/data-source` 的 HTTP 契约测试。

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use train_service::{AppState, ServerOptions, app};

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
    (Arc::new(AppState::new(options).unwrap()), TempTree(root))
}

async fn send(
    state: Arc<AppState>,
    method: &str,
    uri: &str,
    body: Option<&str>,
    headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, serde_json::Value) {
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
    let value = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| serde_json::Value::String(String::from_utf8_lossy(&bytes).into()))
    };
    (status, headers, value)
}

/// 起一个只响应一次的 HTTP 服务，返回 `source.json` 地址。
fn serve_source_json(body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                break;
            }
            if line == "\r\n" {
                break;
            }
        }
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes());
    });
    format!("http://{address}/source.json")
}

#[tokio::test]
async fn data_source_config_roundtrip_and_origin_guard() {
    let (state, _tree) = test_state("data-source");

    let (status, _, body) = send(state.clone(), "GET", "/api/data-source", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["configured"], false);
    assert_eq!(body["origin"], "none");

    let (status, _, body) = send(
        state.clone(),
        "PUT",
        "/api/data-source",
        Some(r#"{"url":"ftp://example.test/source.json"}"#),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("http/https"));

    let url = serve_source_json(
        r#"{"schema":2,"package":{"url":"https://example.test/data.zip","sha256":"0000000000000000000000000000000000000000000000000000000000000000"}}"#,
    );
    let payload = serde_json::json!({ "url": url }).to_string();
    let (status, _, body) = send(
        state.clone(),
        "PUT",
        "/api/data-source",
        Some(&payload),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["configured"], true);
    assert_eq!(body["capabilities"]["packageImport"], true);
    assert_eq!(body["capabilities"]["incrementalUpdate"], false);
    assert_eq!(body["url"], url);

    let (status, _, body) = send(state.clone(), "GET", "/api/data-source", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["configured"], true);
    assert_eq!(body["origin"], "file");

    let (status, _, _) = send(
        state.clone(),
        "DELETE",
        "/api/data-source",
        None,
        &[("origin", "http://evil.test")],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _, body) = send(state.clone(), "DELETE", "/api/data-source", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["saved"], true);

    let (status, _, body) = send(state, "GET", "/api/data-source", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["configured"], false);
}
