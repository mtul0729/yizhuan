use std::fs;
use std::path::{Path, PathBuf};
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
        "train-service-static-{label}-{}-{nonce}",
        std::process::id()
    ));
    let www = root.join("www");
    let options = ServerOptions {
        host: "127.0.0.1".to_string(),
        port: 0,
        root: www,
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
        backup_dir: root.join("backup"),
        settings_path: root.join("设置.ini"),
    };
    let state = Arc::new(AppState::new(options).unwrap());
    (state, TempTree(root))
}

fn write_file(root: &Path, relative: &str, contents: &[u8]) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

async fn send(
    state: Arc<AppState>,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = builder.body(Body::empty()).unwrap();
    let response = app(state).oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, bytes.to_vec())
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
}

#[tokio::test]
async fn serves_root_directory_index_spa_fallback_and_api_404() {
    let (state, temp) = test_state("spa");
    let www = temp.0.join("www");
    write_file(&www, "index.html", b"<html>root</html>");
    write_file(&www, "docs/index.html", b"<html>docs</html>");

    let (status, headers, bytes) = send(
        state.clone(),
        "GET",
        "/",
        &[("accept", "text/html,application/xhtml+xml")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, b"<html>root</html>");
    assert_eq!(header(&headers, "content-type"), "text/html; charset=utf-8");
    assert_eq!(header(&headers, "cache-control"), "no-cache");
    assert_eq!(header(&headers, "x-content-type-options"), "nosniff");
    assert_eq!(
        header(&headers, "referrer-policy"),
        "strict-origin-when-cross-origin"
    );

    let (status, headers, bytes) = send(state.clone(), "HEAD", "/", &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(bytes.is_empty());
    assert_eq!(header(&headers, "content-type"), "text/html; charset=utf-8");

    let (status, _, bytes) = send(
        state.clone(),
        "GET",
        "/search/result",
        &[("accept", "text/html")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, b"<html>root</html>");

    let (status, _, _) = send(state.clone(), "GET", "/search/result", &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, _) = send(
        state.clone(),
        "GET",
        "/missing.js",
        &[("accept", "text/html")],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    for uri in ["/docs", "/docs/"] {
        let (status, _, bytes) = send(state.clone(), "GET", uri, &[]).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        assert_eq!(bytes, b"<html>docs</html>", "{uri}");
    }

    let (status, _, bytes) = send(state.clone(), "GET", "/api/unknown", &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(bytes, b"not found\n");

    let (status, _, _) = send(state.clone(), "POST", "/api/unknown", &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, bytes) = send(state, "POST", "/", &[]).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(bytes, b"method not allowed\n");
}

#[tokio::test]
async fn serves_assets_with_mime_cache_and_brotli() {
    let (state, temp) = test_state("assets");
    let www = temp.0.join("www");
    let cases = [
        ("file.html", "text/html; charset=utf-8"),
        ("file.js", "text/javascript; charset=utf-8"),
        ("file.css", "text/css; charset=utf-8"),
        ("file.json", "application/json; charset=utf-8"),
        (
            "file.webmanifest",
            "application/manifest+json; charset=utf-8",
        ),
        ("file.txt", "text/plain; charset=utf-8"),
        ("file.svg", "image/svg+xml"),
        ("file.png", "image/png"),
        ("file.ico", "image/x-icon"),
        ("file.map", "application/json; charset=utf-8"),
        ("file.bin", "application/octet-stream"),
    ];
    for (name, _) in cases {
        write_file(&www, name, b"x");
    }
    for (name, expected) in cases {
        let (status, headers, _) = send(state.clone(), "GET", &format!("/{name}"), &[]).await;
        assert_eq!(status, StatusCode::OK, "{name}");
        assert_eq!(header(&headers, "content-type"), expected, "{name}");
        assert_eq!(header(&headers, "cache-control"), "no-cache", "{name}");
    }

    write_file(&www, "assets/app.js", b"plain-js");
    write_file(&www, "assets/app.js.br", b"brotli-js");
    let (status, headers, bytes) = send(
        state.clone(),
        "GET",
        "/assets/app.js",
        &[("accept-encoding", "gzip, br")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, b"brotli-js");
    assert_eq!(header(&headers, "content-encoding"), "br");
    assert_eq!(header(&headers, "vary"), "accept-encoding");
    assert_eq!(
        header(&headers, "content-type"),
        "text/javascript; charset=utf-8"
    );

    let (_, headers, bytes) = send(
        state,
        "GET",
        "/assets/app.js",
        &[("accept-encoding", "gzip")],
    )
    .await;
    assert_eq!(bytes, b"plain-js");
    assert_eq!(header(&headers, "content-encoding"), "");
    assert_eq!(header(&headers, "vary"), "");
}

#[tokio::test]
async fn serves_data_with_public_cache_and_rejects_traversal() {
    let (state, temp) = test_state("data");
    let www = temp.0.join("www");
    let data = temp.0.join("data");
    write_file(&www, "index.html", b"<html>root</html>");
    write_file(&data, "站点清单.txt", b"station-list");
    write_file(&data, "nested/map.json", b"{\"ok\":true}");
    write_file(&temp.0, "secret.txt", b"secret");

    let (status, headers, bytes) = send(state.clone(), "GET", "/data/站点清单.txt", &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, b"station-list");
    assert_eq!(
        header(&headers, "content-type"),
        "text/plain; charset=utf-8"
    );
    assert_eq!(
        header(&headers, "cache-control"),
        "public, max-age=86400, stale-while-revalidate=604800"
    );

    let (status, headers, bytes) = send(state.clone(), "GET", "/data/nested/map.json", &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, b"{\"ok\":true}");
    assert_eq!(
        header(&headers, "content-type"),
        "application/json; charset=utf-8"
    );

    let (status, _, bytes) = send(state.clone(), "GET", "/data/missing.txt", &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(bytes, b"not found\n");

    for uri in [
        "/%2e%2e/secret.txt",
        "/data/%2e%2e/secret.txt",
        "/data/%2e%2e/%2e%2e/etc/passwd",
        "/data//etc/passwd",
        "/assets/%2e%2e/%2e%2e/secret.txt",
    ] {
        let (status, _, _) = send(state.clone(), "GET", uri, &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
    }

    let (status, _, _) = send(
        state,
        "GET",
        "/data/%2e%2e/secret.txt",
        &[("accept", "text/html")],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
