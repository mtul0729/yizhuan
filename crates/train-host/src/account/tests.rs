use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::{Value, json};

use super::*;
use crate::data_source::UpstreamOrigins;

fn origins() -> UpstreamOrigins {
    UpstreamOrigins {
        kyfw: Some("https://kyfw.example.com".to_string()),
        ..UpstreamOrigins::default()
    }
}

type Step = (u16, Vec<(String, String)>, String);

#[derive(Default)]
struct MockInner {
    steps: Mutex<VecDeque<Step>>,
    requests: Mutex<Vec<HttpRequest>>,
}

#[derive(Clone, Default)]
struct MockTransport {
    inner: Arc<MockInner>,
}

impl MockTransport {
    fn with_steps(steps: Vec<Step>) -> Self {
        Self {
            inner: Arc::new(MockInner {
                steps: Mutex::new(VecDeque::from(steps)),
                requests: Mutex::new(Vec::new()),
            }),
        }
    }

    fn requests(&self) -> Vec<HttpRequest> {
        self.inner.requests.lock().unwrap().clone()
    }
}

#[async_trait]
impl OnlineTransport for MockTransport {
    async fn request(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        self.inner.requests.lock().unwrap().push(request.clone());
        let (status, headers, body) = self
            .inner
            .steps
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| "没有更多 mock 响应".to_string())?;
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

fn json_step(value: Value) -> Step {
    (200, Vec::new(), value.to_string())
}

fn empty_step() -> Step {
    (200, Vec::new(), String::new())
}

fn fixed_now() -> Arc<dyn Fn() -> i64 + Send + Sync> {
    Arc::new(|| 1_700_000_000_000)
}

fn temp_session_path() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "yizhuan-account-{}-{nanos}/session.json",
        std::process::id()
    ))
}

fn login_steps() -> Vec<Step> {
    vec![
        (
            200,
            vec![(
                "set-cookie".to_string(),
                "JSESSIONID=test-session; Path=/; HttpOnly".to_string(),
            )],
            json!({
                "result_code": "0",
                "uuid": "qr-uuid",
                "image": "iVBORw0KGgo="
            })
            .to_string(),
        ),
        json_step(json!({ "result_code": "0" })),
        json_step(json!({ "result_code": "1" })),
        json_step(json!({ "result_code": "2" })),
        json_step(json!({ "result_code": 0, "newapptk": "app-tk" })),
        json_step(json!({ "result_code": 0, "username": "张三" })),
    ]
}

#[tokio::test]
async fn qr_login_confirms_and_persists_session() {
    let path = temp_session_path();
    let mock = MockTransport::with_steps(login_steps());
    let mut client = AccountClient::new(
        mock.clone(),
        AccountOptions {
            session_path: Some(path.clone()),
            origins: origins(),
            now: fixed_now(),
            ..AccountOptions::default()
        },
    );

    let qr = client.start_qr().await.unwrap();
    assert!(qr.image.starts_with("data:image/png;base64,"));
    assert_eq!(
        client.poll_qr(&qr.id).await.unwrap().status,
        AccountQrStatus::Pending
    );
    assert_eq!(
        client.poll_qr(&qr.id).await.unwrap().status,
        AccountQrStatus::Scanned
    );
    let confirmed = client.poll_qr(&qr.id).await.unwrap();
    assert_eq!(confirmed.status, AccountQrStatus::Confirmed);
    assert_eq!(confirmed.account.unwrap().username, "张三");
    assert!(path.is_file());

    let requests = mock.requests();
    assert!(requests[0].url.ends_with("/passport/web/create-qr64"));
    assert!(
        requests[1]
            .body
            .as_deref()
            .unwrap()
            .contains("uuid=qr-uuid")
    );
    assert!(
        requests[1]
            .headers
            .iter()
            .any(|(name, value)| name == "cookie" && value == "JSESSIONID=test-session")
    );
    assert!(requests[4].url.ends_with("/passport/web/auth/uamtk"));
    assert!(requests[5].body.as_deref().unwrap().contains("tk=app-tk"));

    drop(client);
    let mut restored = AccountClient::new(
        MockTransport::default(),
        AccountOptions {
            session_path: Some(path.clone()),
            origins: origins(),
            now: fixed_now(),
            ..AccountOptions::default()
        },
    );
    let status = restored.status().await;
    assert!(status.logged_in);
    assert_eq!(status.username, "张三");
    restored.logout().await;
    assert!(!restored.status().await.logged_in);
    assert!(!path.exists());
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[tokio::test]
async fn upcoming_trips_checks_login_before_reading_orders() {
    let mock = MockTransport::with_steps(vec![
        json_step(json!({ "data": { "flag": true } })),
        empty_step(),
        json_step(json!({
            "data": {
                "OrderDTOList": [{
                    "tickets": [{
                        "station_train_code": "G1",
                        "train_date": "2026-12-02",
                        "start_time": "09:00",
                        "arrive_time": "13:30",
                        "from_station_name": "北京南",
                        "to_station_name": "上海虹桥",
                        "ticket_status_name": "已支付",
                        "seat_type_name": "二等座",
                        "passengerDTO": { "passenger_name": "张三" },
                        "ticket_no": "E123456"
                    }]
                }]
            }
        })),
    ]);
    let mut client = AccountClient::new(
        mock.clone(),
        AccountOptions {
            origins: origins(),
            now: fixed_now(),
            ..AccountOptions::default()
        },
    );
    client.logged_in = true;
    client.logged_in_at = (client.options.now)();
    client.cookies.insert("JSESSIONID".into(), "test".into());

    let parsed = client.upcoming_trips().await.unwrap();
    assert_eq!(parsed.trips.len(), 1);
    let serialized = serde_json::to_string(&parsed).unwrap();
    assert!(!serialized.contains("张三"));
    assert!(!serialized.contains("E123456"));

    let requests = mock.requests();
    assert!(requests[0].url.ends_with("/otn/login/checkUser"));
    assert!(
        requests[1]
            .url
            .ends_with("/otn/queryOrder/queryMyOrderNoComplete")
    );
    assert!(requests[2].url.ends_with("/otn/queryOrder/queryMyOrder"));
    let body = requests[2].body.as_deref().unwrap();
    assert!(body.contains("query_where=G"));
    assert!(body.contains("queryType=2"));
}

#[tokio::test]
async fn unknown_or_expired_qr_is_reported_expired() {
    let mock = MockTransport::with_steps(vec![json_step(json!({
        "result_code": "0",
        "uuid": "qr-uuid",
        "image": "image"
    }))]);
    let mut client = AccountClient::new(
        mock,
        AccountOptions {
            origins: origins(),
            now: fixed_now(),
            ..AccountOptions::default()
        },
    );
    let qr = client.start_qr().await.unwrap();
    assert_eq!(
        client.poll_qr("missing").await.unwrap().status,
        AccountQrStatus::Expired
    );
    let later = Arc::new(|| 1_700_000_030_000);
    client.options.now = later;
    assert_eq!(
        client.poll_qr(&qr.id).await.unwrap().status,
        AccountQrStatus::Expired
    );
}
