use super::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use train_core::{OnlineQuery, OnlineSeatStop};

const STATION_FIXTURE: &str = "var station_names ='@bjn|北京南|VNP|beijingnan|bjn|1@aoh|上海虹桥|AOH|shanghaihongqiao|shhq|2@bjp|北京|BJP|beijing|bj|3@shh|上海|SHH|shanghai|sh|4@zzn|郑州|ZZF|zhengzhou|zz|5';";
const INIT_FIXTURE: &str =
    include_str!("../../../train-core/test/fixtures/12306/left_ticket_init.html");
const TICKET_FIXTURE: &str =
    include_str!("../../../train-core/test/fixtures/12306/left_ticket_query.json");
const PRICE_FIXTURE: &str =
    include_str!("../../../train-core/test/fixtures/12306/left_ticket_price.json");
const STATUS_FIXTURE: &str =
    include_str!("../../../train-core/test/fixtures/12306/train_status.json");

type Handler = Arc<dyn Fn(&HttpRequest) -> Result<HttpResponse, String> + Send + Sync>;

#[derive(Clone)]
struct MockTransport {
    calls: Arc<Mutex<Vec<HttpRequest>>>,
    handler: Handler,
}

#[async_trait]
impl OnlineTransport for MockTransport {
    async fn request(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        self.calls.lock().unwrap().push(request.clone());
        (self.handler)(request)
    }
}

type CacheValues = HashMap<(String, String), (String, i64)>;

#[derive(Clone, Default)]
struct MemoryCache {
    values: Arc<Mutex<CacheValues>>,
}

impl OnlineCache for MemoryCache {
    fn get(&self, namespace: &str, key: &str) -> Option<String> {
        let values = self.values.lock().unwrap();
        let (value, expires_at) = values.get(&(namespace.to_string(), key.to_string()))?;
        (now() < *expires_at).then(|| value.clone())
    }

    fn set(&self, namespace: &str, key: &str, value: &str, ttl_ms: i64) {
        self.values.lock().unwrap().insert(
            (namespace.to_string(), key.to_string()),
            (value.to_string(), now().saturating_add(ttl_ms.max(0))),
        );
    }
}

fn now() -> i64 {
    1_700_000_000_000
}

fn options() -> ClientOptions {
    ClientOptions {
        origins: UpstreamOrigins {
            kyfw: Some("https://kyfw.example.com".to_string()),
            mobile: Some("https://mobile.example.com".to_string()),
            search: Some("https://search.example.com".to_string()),
            web: Some("https://www.example.com".to_string()),
        },
        now: Arc::new(now),
        ..ClientOptions::default()
    }
}

fn mock_client(
    handler: impl Fn(&HttpRequest) -> Result<HttpResponse, String> + Send + Sync + 'static,
) -> (OnlineClient<MockTransport>, Arc<Mutex<Vec<HttpRequest>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let transport = MockTransport {
        calls: calls.clone(),
        handler: Arc::new(handler),
    };
    (OnlineClient::new(transport, options()), calls)
}

fn response(status: u16, body: &str) -> HttpResponse {
    HttpResponse {
        status,
        headers: Vec::new(),
        body: body.to_string(),
    }
}

fn init_response() -> HttpResponse {
    let mut response = response(200, INIT_FIXTURE);
    response.headers.push((
        "set-cookie".to_string(),
        "JSESSIONID=test-session; Path=/; HttpOnly".to_string(),
    ));
    response
}

fn fixture_handler(request: &HttpRequest) -> Result<HttpResponse, String> {
    if request.url.contains("station_name.js") {
        return Ok(response(200, STATION_FIXTURE));
    }
    if request.url.contains("leftTicket/init") {
        return Ok(init_response());
    }
    if request.url.contains("queryTicketPrice") {
        return Ok(response(200, PRICE_FIXTURE));
    }
    if request.url.contains("leftTicket/query") {
        return Ok(response(200, TICKET_FIXTURE));
    }
    if request.url.contains("zwdch/query") {
        return Ok(response(200, STATUS_FIXTURE));
    }
    Err(format!("未预期的请求：{}", request.url))
}

fn query(date: &str) -> OnlineQuery {
    OnlineQuery {
        train: "G531".to_string(),
        date: date.to_string(),
        from: "北京南".to_string(),
        to: "上海虹桥".to_string(),
    }
}

fn header<'a>(request: &'a HttpRequest, name: &str) -> Option<&'a str> {
    request
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn count_requests(calls: &[HttpRequest], needle: &str) -> usize {
    calls
        .iter()
        .filter(|call| call.url.contains(needle))
        .count()
}

fn ticket_payload_without_available_seats() -> String {
    let payload: serde_json::Value = serde_json::from_str(TICKET_FIXTURE).unwrap();
    let row = payload["data"]["result"][0].as_str().unwrap();
    let mut fields = row.split('|').map(str::to_string).collect::<Vec<_>>();
    for index in [26usize, 30, 31, 32, 33] {
        fields[index] = "无".to_string();
    }
    serde_json::json!({ "data": { "result": [fields.join("|")] } }).to_string()
}

fn ticket_payload_for(train: &str, train_no: &str, hard_seat: &str) -> String {
    let payload: serde_json::Value = serde_json::from_str(TICKET_FIXTURE).unwrap();
    let row = payload["data"]["result"][0].as_str().unwrap();
    let mut fields = row.split('|').map(str::to_string).collect::<Vec<_>>();
    fields[2] = train_no.to_string();
    fields[3] = train.to_string();
    fields[29] = hard_seat.to_string();
    serde_json::json!({ "data": { "result": [fields.join("|")] } }).to_string()
}

fn stops(list: &[(&str, i32)]) -> Vec<OnlineSeatStop> {
    list.iter()
        .map(|(station, day_offset)| OnlineSeatStop {
            station: (*station).to_string(),
            day_offset: *day_offset,
        })
        .collect()
}

#[tokio::test]
async fn dual_number_query_matches_alias_in_both_directions() {
    let v232 = ticket_payload_for("V232", "800000V23200", "17");
    let hard_seat_price = serde_json::json!({ "data": { "1": "1230" } }).to_string();
    let (client, _) = mock_client(move |request| {
        if request.url.contains("queryTicketPrice") {
            return Ok(response(200, &hard_seat_price));
        }
        if request.url.contains("leftTicket/query") {
            return Ok(response(200, &v232));
        }
        fixture_handler(request)
    });
    let mut v229 = query("2026-12-10");
    v229.train = "V229".to_string();
    let result = client
        .query_with_aliases(&v229, &["V232".to_string()])
        .await;

    assert_eq!(result.train, "V229");
    assert_eq!(result.availability.status, "ok");
    let hard_seat = result
        .availability
        .items
        .iter()
        .find(|item| item.seat == "硬座")
        .unwrap();
    assert_eq!(hard_seat.count, "17");
    assert_eq!(hard_seat.price, Some(123.0));

    let v229_payload = ticket_payload_for("V229", "800000V22900", "21");
    let (client, _) = mock_client(move |request| {
        if request.url.contains("leftTicket/query") {
            return Ok(response(200, &v229_payload));
        }
        fixture_handler(request)
    });
    let mut v232 = query("2026-12-10");
    v232.train = "V232".to_string();
    let result = client
        .query_with_aliases(&v232, &["V229".to_string()])
        .await;

    assert_eq!(result.train, "V232");
    assert_eq!(result.availability.status, "ok");
    assert!(
        result
            .availability
            .items
            .iter()
            .any(|item| item.seat == "硬座" && item.count == "21")
    );
}

#[tokio::test]
async fn queries_availability_with_session_prices_and_punctuality() {
    let (client, calls) = mock_client(fixture_handler);
    let result = client.query(&query("2026-12-05")).await;

    assert_eq!(result.fetched_at, "2023-11-14T22:13:20.000Z");
    assert_eq!(result.availability.status, "ok");
    assert_eq!(result.availability.exchange, Some(false));
    assert!(result.availability.message.is_none());
    let second = result
        .availability
        .items
        .iter()
        .find(|item| item.seat == "二等座")
        .unwrap();
    assert_eq!(second.count, "有");
    assert_eq!(second.price, Some(498.0));
    assert_eq!(second.discount, Some(6.3));
    let business = result
        .availability
        .items
        .iter()
        .find(|item| item.seat == "商务座")
        .unwrap();
    assert_eq!(business.price, Some(1744.0));
    assert_eq!(result.punctuality.status, "ok");
    assert_eq!(result.punctuality.expected_time.as_deref(), Some("06:08"));
    assert_eq!(result.punctuality.expected_kind.as_deref(), Some("depart"));
    assert_eq!(result.punctuality.estimated, Some(true));
    assert!(result.warnings.is_empty());

    let calls = calls.lock().unwrap();
    assert_eq!(count_requests(&calls, "station_name.js"), 1);
    let lookup = calls
        .iter()
        .find(|call| call.url.contains("leftTicket/queryG"))
        .unwrap();
    assert!(
        lookup
            .url
            .starts_with("https://kyfw.example.com/otn/leftTicket/queryG")
    );
    assert_eq!(header(lookup, "cookie"), Some("JSESSIONID=test-session"));
    assert_eq!(
        header(lookup, "referer"),
        Some("https://kyfw.example.com/otn/leftTicket/init?linktypeid=dc")
    );
    let price = calls
        .iter()
        .find(|call| call.url.contains("queryTicketPrice"))
        .unwrap();
    assert!(
        price
            .url
            .starts_with("https://kyfw.example.com/otn/leftTicket/queryTicketPrice")
    );
    assert_eq!(header(price, "cookie"), Some("JSESSIONID=test-session"));
    let status = calls
        .iter()
        .find(|call| call.url.contains("zwdch/query"))
        .unwrap();
    assert_eq!(status.url, "https://kyfw.example.com/otn/zwdch/query");
    assert_eq!(
        header(status, "referer"),
        Some("https://kyfw.example.com/otn/view/onTimeOrLate.html")
    );
    assert!(header(status, "cookie").is_none());
    assert!(
        status
            .body
            .as_deref()
            .unwrap()
            .contains("cz=%E5%8C%97%E4%BA%AC%E5%8D%97")
    );
}

#[tokio::test]
async fn missing_origins_degrades_without_touching_upstream() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let transport = MockTransport {
        calls: calls.clone(),
        handler: Arc::new(|_| Err("缺少入口时不应请求上游".to_string())),
    };
    let client = OnlineClient::new(
        transport,
        ClientOptions {
            now: Arc::new(now),
            ..ClientOptions::default()
        },
    );
    let result = client.query(&query("2026-12-05")).await;

    assert_eq!(result.availability.status, "unavailable");
    assert_eq!(result.availability.reason.as_deref(), Some("error"));
    assert_eq!(
        result.availability.message.as_deref(),
        Some("缺少 12306 在线入口 `kyfw`。请检查部署环境变量。")
    );
    assert!(calls.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_cold_queries_share_station_table_and_session_init() {
    let (client, calls) = mock_client(|request| {
        if request.url.contains("station_name.js") {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        fixture_handler(request)
    });
    let client = Arc::new(client);
    let first = client.clone();
    let second = client.clone();
    let (first, second) = tokio::join!(
        tokio::spawn(async move { first.query(&query("2026-12-05")).await }),
        tokio::spawn(async move { second.query(&query("2026-12-05")).await }),
    );
    let first = first.unwrap();
    let second = second.unwrap();

    assert_eq!(first.availability.status, "ok");
    assert_eq!(second.availability.status, "ok");
    let calls = calls.lock().unwrap();
    assert_eq!(count_requests(&calls, "station_name.js"), 1);
    assert_eq!(count_requests(&calls, "leftTicket/init"), 1);
}

#[tokio::test]
async fn price_failure_only_adds_warning() {
    let (client, _) = mock_client(|request| {
        if request.url.contains("queryTicketPrice") {
            return Ok(response(500, "upstream error"));
        }
        fixture_handler(request)
    });
    let result = client.query(&query("2026-12-05")).await;

    assert_eq!(result.availability.status, "ok");
    assert_eq!(result.punctuality.status, "ok");
    assert_eq!(
        result.warnings,
        vec!["票价未查询：12306 票价接口返回 HTTP 500"]
    );
    let second = result
        .availability
        .items
        .iter()
        .find(|item| item.seat == "二等座")
        .unwrap();
    assert!(second.price.is_none());
    assert_eq!(second.discount, Some(6.3));
}

#[tokio::test]
async fn missing_train_is_not_found_but_punctuality_still_runs() {
    let (client, calls) = mock_client(|request| {
        if request.url.contains("leftTicket/query") {
            return Ok(response(200, r#"{"data":{"result":[]}}"#));
        }
        fixture_handler(request)
    });
    let result = client.query(&query("2026-12-05")).await;

    assert_eq!(result.availability.status, "unavailable");
    assert_eq!(result.availability.reason.as_deref(), Some("notFound"));
    assert_eq!(
        result.availability.message.as_deref(),
        Some("该日期未查到本次列车余票信息")
    );
    assert_eq!(result.punctuality.status, "ok");
    assert_eq!(
        count_requests(&calls.lock().unwrap(), "queryTicketPrice"),
        0
    );
}

#[tokio::test]
async fn upstream_failure_degrades_availability_only() {
    let (client, _) = mock_client(|request| {
        if request.url.contains("station_name.js") {
            return Ok(response(404, "not found"));
        }
        fixture_handler(request)
    });
    let result = client.query(&query("2026-12-05")).await;

    assert_eq!(result.availability.status, "unavailable");
    assert_eq!(result.availability.reason.as_deref(), Some("error"));
    assert_eq!(
        result.availability.message.as_deref(),
        Some("12306 站名表返回 HTTP 404")
    );
    assert_eq!(result.punctuality.status, "ok");
}

#[tokio::test]
async fn follows_http_redirect_and_retries_once() {
    let redirects = Arc::new(AtomicUsize::new(0));
    let redirects_for_handler = redirects.clone();
    let (client, calls) = mock_client(move |request| {
        if request.url.contains("leftTicket/queryG") {
            redirects_for_handler.fetch_add(1, Ordering::SeqCst);
            let mut response = response(302, "");
            response
                .headers
                .push(("location".to_string(), "/otn/leftTicket/queryZ".to_string()));
            return Ok(response);
        }
        if request.url.contains("leftTicket/queryZ") {
            return Ok(response(200, TICKET_FIXTURE));
        }
        fixture_handler(request)
    });
    let result = client.query(&query("2026-12-05")).await;

    assert_eq!(redirects.load(Ordering::SeqCst), 1);
    assert_eq!(result.availability.status, "ok");
    assert_eq!(
        result.warnings,
        vec!["12306 余票接口已切换到 leftTicket/queryZ"]
    );
    assert_eq!(
        count_requests(&calls.lock().unwrap(), "leftTicket/queryZ"),
        1
    );
}

#[tokio::test]
async fn reports_out_of_window_redirect_without_retry() {
    let (client, calls) = mock_client(|request| {
        if request.url.contains("leftTicket/queryG") {
            let mut response = response(302, "");
            response.headers.push((
                "location".to_string(),
                "https://www.12306.cn/mormhweb/logFiles/error.html".to_string(),
            ));
            return Ok(response);
        }
        fixture_handler(request)
    });
    let result = client.query(&query("2026-12-06")).await;

    assert_eq!(result.availability.status, "unavailable");
    assert_eq!(
        result.availability.message.as_deref(),
        Some("12306 暂不提供该日期的余票查询（可能已过或尚未开售）")
    );
    assert_eq!(
        count_requests(&calls.lock().unwrap(), "leftTicket/queryG"),
        1
    );
}

#[tokio::test]
async fn follows_c_url_and_retries_once() {
    let redirects = Arc::new(AtomicUsize::new(0));
    let redirects_for_handler = redirects.clone();
    let (client, _) = mock_client(move |request| {
        if request.url.contains("leftTicket/queryG") {
            redirects_for_handler.fetch_add(1, Ordering::SeqCst);
            return Ok(response(
                200,
                r#"{"c_url":"leftTicket/queryA","data":{"result":[]}}"#,
            ));
        }
        if request.url.contains("leftTicket/queryA") {
            return Ok(response(200, TICKET_FIXTURE));
        }
        fixture_handler(request)
    });
    let result = client.query(&query("2026-12-05")).await;

    assert_eq!(redirects.load(Ordering::SeqCst), 1);
    assert_eq!(result.availability.status, "ok");
    assert_eq!(
        result.warnings,
        vec!["12306 余票接口已切换到 leftTicket/queryA"]
    );
}

#[tokio::test]
async fn persisted_cache_avoids_upstream_requests() {
    let cache = MemoryCache::default();
    let (client, calls) = mock_client(fixture_handler);
    let first = client
        .with_cache(Box::new(cache.clone()))
        .query(&query("2026-12-05"))
        .await;
    assert!(!calls.lock().unwrap().is_empty());

    let (offline, offline_calls) = mock_client(|_| Err("命中持久缓存时不应请求上游".to_string()));
    let second = offline
        .with_cache(Box::new(cache))
        .query(&query("2026-12-05"))
        .await;
    assert_eq!(first, second);
    assert!(offline_calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn seat_change_uses_dual_number_alias() {
    let v232 = ticket_payload_for("V232", "800000V23200", "17");
    let (client, _) = mock_client(move |request| {
        if request.url.contains("leftTicket/query") {
            return Ok(response(200, &v232));
        }
        fixture_handler(request)
    });
    let mut v229 = query("2026-12-10");
    v229.train = "V229".to_string();
    let result = client
        .seat_change_with_aliases(
            &v229,
            &["V232".to_string()],
            SeatStops::Loaded(stops(&[("北京南", 0), ("郑州", 0), ("上海虹桥", 0)])),
        )
        .await;

    assert_eq!(result.train, "V229");
    assert_eq!(result.status, "ok");
    assert_eq!(result.options.len(), 1);
    assert_eq!(result.options[0].change_station, "郑州");
}

#[tokio::test]
async fn seat_change_returns_at_most_two_options() {
    let (client, calls) = mock_client(fixture_handler);
    let result = client
        .seat_change(
            &query("2026-12-05"),
            SeatStops::Loaded(stops(&[
                ("北京南", 0),
                ("郑州", 0),
                ("上海", 0),
                ("上海虹桥", 0),
            ])),
        )
        .await;

    assert_eq!(result.status, "ok");
    assert_eq!(result.options.len(), 2);
    assert_eq!(result.options[0].change_station, "郑州");
    assert_eq!(result.options[1].change_station, "上海");
    assert_eq!(result.options[0].total_price, Some(996.0));
    assert_eq!(result.options[0].segments.len(), 2);
    let calls = calls.lock().unwrap();
    assert_eq!(count_requests(&calls, "leftTicket/queryG"), 4);
    assert_eq!(count_requests(&calls, "zwdch/query"), 0);
}

#[tokio::test]
async fn seat_change_uses_next_day_for_cross_midnight_stops() {
    let (client, calls) = mock_client(fixture_handler);
    let result = client
        .seat_change(
            &query("2026-12-05"),
            SeatStops::Loaded(stops(&[("北京南", 0), ("郑州", 1), ("上海虹桥", 2)])),
        )
        .await;

    assert_eq!(result.status, "ok");
    assert_eq!(result.options.len(), 1);
    assert_eq!(result.options[0].segments[1].date, "2026-12-06");
    let calls = calls.lock().unwrap();
    assert!(
        calls
            .iter()
            .any(|call| call.url.contains("train_date=2026-12-06"))
    );
}

#[tokio::test]
async fn seat_change_reports_no_seats_without_upstream_failure() {
    let no_seats = ticket_payload_without_available_seats();
    let (client, _) = mock_client(move |request| {
        if request.url.contains("leftTicket/query") {
            return Ok(response(200, &no_seats));
        }
        fixture_handler(request)
    });
    let result = client
        .seat_change(
            &query("2026-12-05"),
            SeatStops::Loaded(stops(&[("北京南", 0), ("郑州", 0), ("上海虹桥", 0)])),
        )
        .await;

    assert_eq!(result.status, "ok");
    assert_eq!(
        result.message.as_deref(),
        Some("没有找到两段同时有票的切分方案")
    );
    assert!(result.options.is_empty());
}

#[tokio::test]
async fn seat_change_marks_all_failed_queries_unavailable() {
    let (client, calls) = mock_client(|request| {
        if request.url.contains("leftTicket/query") {
            return Ok(response(404, "not found"));
        }
        fixture_handler(request)
    });
    let result = client
        .seat_change(
            &query("2026-12-05"),
            SeatStops::Loaded(stops(&[("北京南", 0), ("郑州", 0), ("上海虹桥", 0)])),
        )
        .await;

    assert_eq!(result.status, "unavailable");
    assert_eq!(
        result.message.as_deref(),
        Some("12306 查询失败，未能核验分段余票")
    );
    assert_eq!(
        count_requests(&calls.lock().unwrap(), "queryTicketPrice"),
        0
    );
}

#[tokio::test]
async fn seat_change_reports_missing_or_unusable_stops() {
    let (direct_client, direct_calls) = mock_client(fixture_handler);
    let direct = direct_client
        .seat_change(
            &query("2026-12-05"),
            SeatStops::Loaded(stops(&[("北京南", 0), ("上海虹桥", 0)])),
        )
        .await;
    assert_eq!(direct.status, "unavailable");
    assert_eq!(
        direct.message.as_deref(),
        Some("这趟车在出发与到达之间没有可切分的中途停站")
    );

    let (missing_client, missing_calls) = mock_client(fixture_handler);
    let missing = missing_client
        .seat_change(
            &query("2026-12-06"),
            SeatStops::Loaded(stops(&[("北京南", 0)])),
        )
        .await;
    assert_eq!(
        missing.message.as_deref(),
        Some("时刻表里没有这趟车的停站数据")
    );

    let (failed_client, failed_calls) = mock_client(fixture_handler);
    let failed = failed_client
        .seat_change(
            &query("2026-12-07"),
            SeatStops::Failed("读取失败".to_string()),
        )
        .await;
    assert_eq!(failed.message.as_deref(), Some("读取停站失败：读取失败"));
    assert!(direct_calls.lock().unwrap().is_empty());
    assert!(missing_calls.lock().unwrap().is_empty());
    assert!(failed_calls.lock().unwrap().is_empty());
}
