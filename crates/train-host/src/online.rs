//! 12306 在线增强外壳：网络、Cookie 与缓存留在 CLI，解析与展示复用核心。

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use anyhow::Result;
use tokio::sync::Mutex as AsyncMutex;
use train_core::{
    OnlineAvailability, OnlineEnhancementResult, OnlinePunctuality, OnlineQuery, OnlineSeatStop,
    SeatChangeOption, SeatChangeResult, SeatChangeSegment, SeatDiscount, TicketPrice, TicketSeat,
    add_days_iso, attach_discounts, attach_prices, find_station_code, normalize_left_ticket_path,
    normalize_online_station_name, online_query_key, parse_left_ticket_init,
    parse_station_name_script, parse_ticket_payload_with_aliases, parse_ticket_price_payload,
    parse_train_status_payload, seat_available, split_stop_candidates,
};

mod cache;
mod helpers;
mod http;
mod run;

pub use cache::{OnlineCache, SqliteOnlineCache};
pub use http::{HttpMethod, HttpRequest, HttpResponse, HttpTransport, OnlineTransport};
pub use run::{OnlineRunOptions, run};

use crate::data_source::UpstreamOrigins;
use crate::upstream_signal::UpstreamSignal;
use crate::urlencode::{form as form_encode, uri as encode_uri};
use helpers::*;

pub(crate) const LEFT_TICKET_INIT_PATH: &str = "/otn/leftTicket/init?linktypeid=dc";
pub(crate) const STATION_NAMES_PATH: &str = "/otn/resources/js/framework/station_name.js";
pub(crate) const TRAIN_STATUS_PATH: &str = "/otn/zwdch/query";
pub(crate) const PUNCTUALITY_REFERER_PATH: &str = "/otn/view/onTimeOrLate.html";
pub(crate) const ONLINE_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const SESSION_TTL_MS: i64 = 10 * 60 * 1000;
const STATION_CACHE_TTL_MS: i64 = 12 * 60 * 60 * 1000;
const SEAT_CHANGE_MAX_CANDIDATES: usize = 3;
const SEAT_CHANGE_MAX_OPTIONS: usize = 2;
const SEAT_CHANGE_BUDGET_MS: i64 = 25_000;

#[derive(Clone)]
pub struct ClientOptions {
    pub timeout_ms: u64,
    pub cache_ttl_ms: i64,
    pub persist_ttl_ms: i64,
    pub price_ttl_ms: i64,
    pub origins: UpstreamOrigins,
    pub now: std::sync::Arc<dyn Fn() -> i64 + Send + Sync>,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            timeout_ms: 12_000,
            cache_ttl_ms: 60_000,
            persist_ttl_ms: 5 * 60_000,
            price_ttl_ms: 6 * 60 * 60_000,
            origins: UpstreamOrigins::default(),
            now: std::sync::Arc::new(|| jiff::Timestamp::now().as_millisecond()),
        }
    }
}

impl ClientOptions {
    fn timeout(&self) -> Duration {
        Duration::from_millis(self.timeout_ms)
    }
}

#[derive(Debug, Clone)]
struct TicketSession {
    cookie: String,
    path: String,
    expires_at: i64,
}

#[derive(Debug, Clone)]
struct TicketLookup {
    train_no: String,
    from_station_no: String,
    to_station_no: String,
    seat_types: String,
    exchange: bool,
    discounts: Vec<SeatDiscount>,
    items: Vec<TicketSeat>,
    warnings: Vec<String>,
}

#[derive(Debug, Clone)]
struct TicketLookupResult {
    availability: OnlineAvailability,
    warnings: Vec<String>,
}

#[derive(Debug, Clone)]
struct TicketPriceInput {
    train_no: String,
    date: String,
    from_station_no: String,
    to_station_no: String,
    seat_types: String,
    cookie: String,
}

#[derive(Debug, Clone)]
pub enum SeatStops {
    Loaded(Vec<OnlineSeatStop>),
    Failed(String),
}

struct CacheEntry<T> {
    expires_at: i64,
    value: T,
}

pub struct OnlineClient<T: OnlineTransport> {
    transport: T,
    options: ClientOptions,
    cache: Mutex<Option<Box<dyn OnlineCache>>>,
    stations: Mutex<Option<CacheEntry<HashMap<String, String>>>>,
    session: Mutex<Option<TicketSession>>,
    query_cache: Mutex<HashMap<String, CacheEntry<OnlineEnhancementResult>>>,
    seat_cache: Mutex<HashMap<String, CacheEntry<SeatChangeResult>>>,
    price_cache: Mutex<HashMap<String, CacheEntry<Vec<TicketPrice>>>>,
    station_init: AsyncMutex<()>,
    session_init: AsyncMutex<()>,
}

impl<T: OnlineTransport> OnlineClient<T> {
    pub fn new(transport: T, options: ClientOptions) -> Self {
        Self {
            transport,
            options,
            cache: Mutex::new(None),
            stations: Mutex::new(None),
            session: Mutex::new(None),
            query_cache: Mutex::new(HashMap::new()),
            seat_cache: Mutex::new(HashMap::new()),
            price_cache: Mutex::new(HashMap::new()),
            station_init: AsyncMutex::new(()),
            session_init: AsyncMutex::new(()),
        }
    }

    pub fn with_cache(self, cache: Box<dyn OnlineCache>) -> Self {
        *lock(&self.cache) = Some(cache);
        self
    }

    fn now(&self) -> i64 {
        (self.options.now)()
    }

    async fn send(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        self.transport.request(request).await
    }

    async fn get_with_retry(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        timeout: Duration,
    ) -> Result<HttpResponse, String> {
        let mut last_error = String::from("12306 请求失败");
        for attempt in 0..2 {
            let mut request = HttpRequest::get(url, timeout);
            for (name, value) in headers {
                request = request.header(name, value);
            }
            match self.send(&request).await {
                Ok(response)
                    if matches!(response.signal(), UpstreamSignal::Transient { .. })
                        && attempt == 0 =>
                {
                    last_error = format!("12306 接口返回 HTTP {}", response.status);
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                Ok(response) => return Ok(response),
                Err(error) if attempt == 0 => {
                    last_error = error;
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                Err(error) => return Err(error),
            }
        }
        Err(last_error)
    }

    async fn station_table(&self) -> Result<HashMap<String, String>, String> {
        let cached = {
            let stations = lock(&self.stations);
            stations
                .as_ref()
                .filter(|entry| entry.expires_at > self.now())
                .map(|entry| entry.value.clone())
        };
        if let Some(table) = cached {
            return Ok(table);
        }
        let _init = self.station_init.lock().await;
        let cached = {
            let stations = lock(&self.stations);
            stations
                .as_ref()
                .filter(|entry| entry.expires_at > self.now())
                .map(|entry| entry.value.clone())
        };
        if let Some(table) = cached {
            return Ok(table);
        }
        let url = self.options.origins.kyfw_url(STATION_NAMES_PATH)?;
        let response = self
            .get_with_retry(&url, &[("accept", "*/*")], self.options.timeout())
            .await?;
        if !(200..300).contains(&response.status) {
            return Err(format!("12306 站名表返回 HTTP {}", response.status));
        }
        let table = parse_station_name_script(&response.body);
        if table.is_empty() {
            return Err("12306 站名表格式无法识别".to_string());
        }
        *lock(&self.stations) = Some(CacheEntry {
            expires_at: self.now() + STATION_CACHE_TTL_MS,
            value: table.clone(),
        });
        Ok(table)
    }

    async fn station_code(&self, name: &str) -> Result<String, String> {
        let table = self.station_table().await?;
        let trimmed = name.trim();
        find_station_code(&table, trimmed)
            .map(str::to_string)
            .ok_or_else(|| format!("12306 站名表里没有「{trimmed}」"))
    }

    async fn session(&self) -> Result<TicketSession, String> {
        let cached = {
            let session = lock(&self.session);
            session
                .as_ref()
                .filter(|session| session.expires_at > self.now())
                .cloned()
        };
        if let Some(session) = cached {
            return Ok(session);
        }
        let _init = self.session_init.lock().await;
        let cached = {
            let session = lock(&self.session);
            session
                .as_ref()
                .filter(|session| session.expires_at > self.now())
                .cloned()
        };
        if let Some(session) = cached {
            return Ok(session);
        }
        let url = self.options.origins.kyfw_url(LEFT_TICKET_INIT_PATH)?;
        let response = self
            .get_with_retry(
                &url,
                &[
                    ("accept", "text/html,application/xhtml+xml"),
                    ("user-agent", ONLINE_USER_AGENT),
                ],
                self.options.timeout(),
            )
            .await?;
        if !(200..300).contains(&response.status) {
            return Err(format!("12306 余票会话初始化返回 HTTP {}", response.status));
        }
        let declared_path = parse_left_ticket_init(&response.body);
        let session = TicketSession {
            cookie: response.set_cookie_header(),
            path: normalize_left_ticket_path(declared_path.as_deref().unwrap_or("")),
            expires_at: self.now() + SESSION_TTL_MS,
        };
        *lock(&self.session) = Some(session.clone());
        Ok(session)
    }

    async fn lookup(
        &self,
        query: &OnlineQuery,
        aliases: &[String],
    ) -> Result<Option<TicketLookup>, String> {
        let from_code = self.station_code(&query.from).await?;
        let to_code = self.station_code(&query.to).await?;
        let mut session = self.session().await?;
        let (payload, warnings) = self
            .fetch_left_ticket_payload(&mut session, &query.date, &from_code, &to_code, true)
            .await?;
        *lock(&self.session) = Some(session);
        let Some(parsed) = parse_ticket_payload_with_aliases(&payload, &query.train, aliases)?
        else {
            return Ok(None);
        };
        Ok(Some(TicketLookup {
            train_no: parsed.train_no,
            from_station_no: parsed.from_station_no,
            to_station_no: parsed.to_station_no,
            seat_types: parsed.seat_types,
            exchange: parsed.exchange,
            discounts: parsed.discounts,
            items: parsed.seats,
            warnings,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    async fn fetch_left_ticket_payload(
        &self,
        session: &mut TicketSession,
        date: &str,
        from_code: &str,
        to_code: &str,
        allow_redirect: bool,
    ) -> Result<(serde_json::Value, Vec<String>), String> {
        let origin = self.options.origins.kyfw()?;
        let referer = self.options.origins.kyfw_url(LEFT_TICKET_INIT_PATH)?;
        let url = format!(
            "{origin}/otn/{}?leftTicketDTO.train_date={}&leftTicketDTO.from_station={}\
             &leftTicketDTO.to_station={}&purpose_codes=ADULT",
            session.path,
            form_encode(date),
            form_encode(from_code),
            form_encode(to_code)
        );
        let mut request = HttpRequest::get(url, self.options.timeout())
            .header("accept", "application/json, text/javascript, */*; q=0.01")
            .header("referer", &referer)
            .header("user-agent", ONLINE_USER_AGENT)
            .header("x-requested-with", "XMLHttpRequest");
        request.follow_redirects = false;
        if !session.cookie.is_empty() {
            request = request.header("cookie", &session.cookie);
        }
        let response = self.send(&request).await?;
        if (300..400).contains(&response.status) {
            if response
                .header("location")
                .is_some_and(is_12306_error_redirect)
            {
                return Err(OUT_OF_WINDOW_TICKET_MESSAGE.to_string());
            }
            let next = normalize_left_ticket_path(
                response
                    .header("location")
                    .and_then(redirect_path)
                    .as_deref()
                    .unwrap_or_default(),
            );
            if allow_redirect && next != session.path {
                session.path = next.clone();
                let (payload, warnings) = Box::pin(
                    self.fetch_left_ticket_payload(session, date, from_code, to_code, false),
                )
                .await?;
                return Ok((
                    payload,
                    prepend_warning(format!("12306 余票接口已切换到 {next}"), warnings),
                ));
            }
            return Err(format!(
                "12306 余票接口发生重定向（HTTP {}）",
                response.status
            ));
        }
        if !(200..300).contains(&response.status) {
            return Err(format!("12306 余票接口返回 HTTP {}", response.status));
        }
        let payload: serde_json::Value = serde_json::from_str(&response.body)
            .map_err(|_| "12306 余票接口返回了非 JSON 数据".to_string())?;
        if allow_redirect
            && let Some(next_url) = payload.get("c_url").and_then(|value| value.as_str())
        {
            let next = normalize_left_ticket_path(next_url);
            if next != session.path {
                session.path = next.clone();
                let (payload, warnings) = Box::pin(
                    self.fetch_left_ticket_payload(session, date, from_code, to_code, false),
                )
                .await?;
                return Ok((
                    payload,
                    prepend_warning(format!("12306 余票接口已切换到 {next}"), warnings),
                ));
            }
        }
        Ok((payload, Vec::new()))
    }

    async fn price(&self, input: &TicketPriceInput) -> Result<Vec<TicketPrice>, String> {
        if input.train_no.is_empty()
            || input.from_station_no.is_empty()
            || input.to_station_no.is_empty()
            || input.seat_types.is_empty()
        {
            return Err("余票行缺少车次内部编号、站序或席别编码".to_string());
        }
        let key = price_cache_key(input);
        let cached = {
            let price_cache = lock(&self.price_cache);
            price_cache
                .get(&key)
                .filter(|entry| entry.expires_at > self.now())
                .map(|entry| entry.value.clone())
        };
        if let Some(prices) = cached {
            return Ok(prices);
        }
        if let Some(value) = self.cache_get("online-price", &key)
            && let Ok(prices) = serde_json::from_str::<Vec<TicketPrice>>(&value)
        {
            lock(&self.price_cache).insert(
                key.clone(),
                CacheEntry {
                    expires_at: self.now() + self.options.price_ttl_ms,
                    value: prices.clone(),
                },
            );
            return Ok(prices);
        }
        let origin = self.options.origins.kyfw()?;
        let referer = self.options.origins.kyfw_url(LEFT_TICKET_INIT_PATH)?;
        let url = format!(
            "{origin}/otn/leftTicket/queryTicketPrice?train_no={}&from_station_no={}\
             &to_station_no={}&seat_types={}&train_date={}",
            form_encode(&input.train_no),
            form_encode(&input.from_station_no),
            form_encode(&input.to_station_no),
            form_encode(&input.seat_types),
            form_encode(&input.date)
        );
        let mut request = HttpRequest::get(url, self.options.timeout())
            .header("accept", "application/json, text/javascript, */*; q=0.01")
            .header("referer", &referer)
            .header("user-agent", ONLINE_USER_AGENT)
            .header("x-requested-with", "XMLHttpRequest");
        if !input.cookie.is_empty() {
            request = request.header("cookie", &input.cookie);
        }
        let response = self.send(&request).await?;
        if !(200..300).contains(&response.status) {
            return Err(format!("12306 票价接口返回 HTTP {}", response.status));
        }
        let payload: serde_json::Value = serde_json::from_str(&response.body)
            .map_err(|_| "12306 票价接口返回了非 JSON 数据".to_string())?;
        let prices = parse_ticket_price_payload(&payload)?;
        lock(&self.price_cache).insert(
            key.clone(),
            CacheEntry {
                expires_at: self.now() + self.options.price_ttl_ms,
                value: prices.clone(),
            },
        );
        if let Ok(value) = serde_json::to_string(&prices) {
            self.cache_set("online-price", &key, &value, self.options.price_ttl_ms);
        }
        Ok(prices)
    }

    async fn punctuality(&self, query: &OnlineQuery, aliases: &[String]) -> OnlinePunctuality {
        let mut last = unavailable_punctuality("12306 未返回可识别的正晚点信息");
        let mut tried = std::collections::HashSet::new();
        for train in std::iter::once(query.train.as_str()).chain(aliases.iter().map(String::as_str))
        {
            if !tried.insert(train.trim().to_ascii_uppercase()) {
                continue;
            }
            match self.query_punctuality(query, train).await {
                Ok(punctuality) if punctuality.status == "ok" => return punctuality,
                Ok(punctuality) => last = punctuality,
                Err(message) => last = unavailable_punctuality(&safe_message(&message)),
            }
        }
        last
    }

    async fn query_punctuality(
        &self,
        query: &OnlineQuery,
        train: &str,
    ) -> Result<OnlinePunctuality, String> {
        let station = query.from.trim();
        let body = format!(
            "cxlx=1&cz={}&cc={}&czEn={}&randCode=",
            form_encode(station),
            form_encode(train),
            encode_uri(station).replace('%', "-")
        );
        let timeout = Duration::from_millis(self.options.timeout_ms.min(8_000));
        let url = self.options.origins.kyfw_url(TRAIN_STATUS_PATH)?;
        let referer = self.options.origins.kyfw_url(PUNCTUALITY_REFERER_PATH)?;
        let request = HttpRequest::post(url, body, timeout)
            .header("accept", "application/json, text/javascript, */*; q=0.01")
            .header(
                "content-type",
                "application/x-www-form-urlencoded; charset=UTF-8",
            )
            .header("referer", &referer)
            .header("user-agent", ONLINE_USER_AGENT)
            .header("x-requested-with", "XMLHttpRequest");
        let response = self.send(&request).await?;
        if !(200..300).contains(&response.status) {
            return Err(format!("12306 正晚点接口返回 HTTP {}", response.status));
        }
        let payload: serde_json::Value = serde_json::from_str(&response.body)
            .map_err(|_| "12306 正晚点接口返回了非 JSON 数据".to_string())?;
        Ok(parse_train_status_payload(&payload))
    }

    async fn lookup_availability(
        &self,
        query: &OnlineQuery,
        aliases: &[String],
    ) -> TicketLookupResult {
        let mut warnings = Vec::new();
        let lookup = match self.lookup(query, aliases).await {
            Ok(Some(lookup)) => lookup,
            Ok(None) => {
                return TicketLookupResult {
                    availability: unavailable_availability(
                        query,
                        "notFound",
                        "该日期未查到本次列车余票信息",
                    ),
                    warnings,
                };
            }
            Err(error) => {
                return TicketLookupResult {
                    availability: unavailable_availability(query, "error", &safe_message(&error)),
                    warnings,
                };
            }
        };
        warnings.extend(lookup.warnings);
        let mut items = lookup.items;
        let cookie = lock(&self.session)
            .as_ref()
            .map_or_else(String::new, |session| session.cookie.clone());
        match self
            .price(&TicketPriceInput {
                train_no: lookup.train_no,
                date: query.date.clone(),
                from_station_no: lookup.from_station_no,
                to_station_no: lookup.to_station_no,
                seat_types: lookup.seat_types,
                cookie,
            })
            .await
        {
            Ok(prices) => attach_prices(&mut items, &prices),
            Err(error) => warnings.push(format!("票价未查询：{}", safe_message(&error))),
        }
        attach_discounts(&mut items, &lookup.discounts);
        TicketLookupResult {
            availability: OnlineAvailability {
                status: "ok".to_string(),
                from: Some(query.from.clone()),
                to: Some(query.to.clone()),
                reason: None,
                exchange: Some(lookup.exchange),
                message: items.is_empty().then(|| "暂无可售席别".to_string()),
                items,
            },
            warnings,
        }
    }

    pub async fn query(&self, query: &OnlineQuery) -> OnlineEnhancementResult {
        self.query_with_aliases(query, &[]).await
    }

    /// 带双编号别名的在线查询；返回仍以用户查询的车次呈现。
    pub async fn query_with_aliases(
        &self,
        query: &OnlineQuery,
        aliases: &[String],
    ) -> OnlineEnhancementResult {
        let key = online_cache_key(query, aliases);
        let cached = {
            let query_cache = lock(&self.query_cache);
            query_cache
                .get(&key)
                .filter(|entry| entry.expires_at > self.now())
                .map(|entry| entry.value.clone())
        };
        if let Some(result) = cached {
            return result;
        }
        if let Some(value) = self.cache_get("online-result", &key)
            && let Ok(result) = serde_json::from_str::<OnlineEnhancementResult>(&value)
        {
            lock(&self.query_cache).insert(
                key.clone(),
                CacheEntry {
                    expires_at: self.now() + self.options.cache_ttl_ms,
                    value: result.clone(),
                },
            );
            return result;
        }
        let result = self.run_query(query, aliases).await;
        lock(&self.query_cache).insert(
            key.clone(),
            CacheEntry {
                expires_at: self.now() + self.options.cache_ttl_ms,
                value: result.clone(),
            },
        );
        if result.availability.status == "ok"
            && let Ok(value) = serde_json::to_string(&result)
        {
            self.cache_set("online-result", &key, &value, self.options.persist_ttl_ms);
        }
        result
    }

    async fn run_query(&self, query: &OnlineQuery, aliases: &[String]) -> OnlineEnhancementResult {
        let (lookup, punctuality) = tokio::join!(
            self.lookup_availability(query, aliases),
            self.punctuality(query, aliases)
        );
        OnlineEnhancementResult {
            train: query.train.clone(),
            date: query.date.clone(),
            fetched_at: iso_now(self.now()),
            availability: lookup.availability,
            punctuality,
            warnings: lookup.warnings,
        }
    }

    pub async fn seat_change(&self, query: &OnlineQuery, stops: SeatStops) -> SeatChangeResult {
        self.seat_change_with_aliases(query, &[], stops).await
    }

    /// 带双编号别名的车内换座查询。
    pub async fn seat_change_with_aliases(
        &self,
        query: &OnlineQuery,
        aliases: &[String],
        stops: SeatStops,
    ) -> SeatChangeResult {
        let key = online_cache_key(query, aliases);
        let cached = {
            let seat_cache = lock(&self.seat_cache);
            seat_cache
                .get(&key)
                .filter(|entry| entry.expires_at > self.now())
                .map(|entry| entry.value.clone())
        };
        if let Some(result) = cached {
            return result;
        }
        if let Some(value) = self.cache_get("online-seat-change", &key)
            && let Ok(result) = serde_json::from_str::<SeatChangeResult>(&value)
        {
            lock(&self.seat_cache).insert(
                key.clone(),
                CacheEntry {
                    expires_at: self.now() + self.options.cache_ttl_ms,
                    value: result.clone(),
                },
            );
            return result;
        }
        let result = self.run_seat_change(query, aliases, stops).await;
        lock(&self.seat_cache).insert(
            key.clone(),
            CacheEntry {
                expires_at: self.now() + self.options.cache_ttl_ms,
                value: result.clone(),
            },
        );
        if result.status == "ok"
            && let Ok(value) = serde_json::to_string(&result)
        {
            self.cache_set(
                "online-seat-change",
                &key,
                &value,
                self.options.persist_ttl_ms,
            );
        }
        result
    }

    async fn run_seat_change(
        &self,
        query: &OnlineQuery,
        aliases: &[String],
        stops: SeatStops,
    ) -> SeatChangeResult {
        let base = SeatChangeResult {
            train: query.train.clone(),
            date: query.date.clone(),
            from: query.from.clone(),
            to: query.to.clone(),
            fetched_at: iso_now(self.now()),
            status: "unavailable".to_string(),
            message: None,
            options: Vec::new(),
            warnings: Vec::new(),
        };
        let stops = match stops {
            SeatStops::Loaded(stops) => stops,
            SeatStops::Failed(error) => {
                return SeatChangeResult {
                    message: Some(format!("读取停站失败：{}", safe_message(&error))),
                    ..base
                };
            }
        };
        if stops.len() < 2 {
            return SeatChangeResult {
                message: Some("时刻表里没有这趟车的停站数据".to_string()),
                ..base
            };
        }
        let candidates =
            split_stop_candidates(&stops, &query.from, &query.to, SEAT_CHANGE_MAX_CANDIDATES);
        if candidates.is_empty() {
            return SeatChangeResult {
                message: Some("这趟车在出发与到达之间没有可切分的中途停站".to_string()),
                ..base
            };
        }
        let from_day_offset = stops
            .iter()
            .find(|stop| {
                normalize_online_station_name(&stop.station)
                    == normalize_online_station_name(&query.from)
            })
            .map_or(0, |stop| stop.day_offset);
        let mut warnings = Vec::new();
        let started = self.now();
        let mut found = Vec::new();
        let mut queries = 0usize;
        let mut unavailable = 0usize;
        for change in candidates {
            let second_date = add_days_iso(&query.date, change.day_offset - from_day_offset);
            if self.now() - started > SEAT_CHANGE_BUDGET_MS {
                warnings.push("查询达到时间上限，已提前结束".to_string());
                break;
            }
            let first = self
                .lookup_availability(
                    &OnlineQuery {
                        train: query.train.clone(),
                        date: query.date.clone(),
                        from: query.from.clone(),
                        to: change.station.clone(),
                    },
                    aliases,
                )
                .await;
            queries += 1;
            if first.availability.status != "ok" {
                unavailable += 1;
            }
            if first.availability.status != "ok"
                || !first.availability.items.iter().any(seat_available)
            {
                continue;
            }
            let second = self
                .lookup_availability(
                    &OnlineQuery {
                        train: query.train.clone(),
                        date: second_date.clone(),
                        from: change.station.clone(),
                        to: query.to.clone(),
                    },
                    aliases,
                )
                .await;
            queries += 1;
            if second.availability.status != "ok" {
                unavailable += 1;
            }
            if second.availability.status != "ok"
                || !second.availability.items.iter().any(seat_available)
            {
                continue;
            }
            let segments = vec![
                SeatChangeSegment {
                    train: query.train.clone(),
                    date: query.date.clone(),
                    from: query.from.clone(),
                    to: change.station.clone(),
                    availability: first.availability,
                },
                SeatChangeSegment {
                    train: query.train.clone(),
                    date: second_date,
                    from: change.station.clone(),
                    to: query.to.clone(),
                    availability: second.availability,
                },
            ];
            let option_warnings = first
                .warnings
                .iter()
                .chain(second.warnings.iter())
                .cloned()
                .collect();
            let prices = segments
                .iter()
                .map(|segment| lowest_seat_price(&segment.availability.items))
                .collect::<Vec<_>>();
            let total_price = if prices.iter().all(Option::is_some) {
                Some(
                    (prices.iter().map(|price| price.unwrap_or(0.0)).sum::<f64>() * 10.0).round()
                        / 10.0,
                )
            } else {
                None
            };
            found.push(SeatChangeOption {
                change_station: change.station,
                segments,
                total_price,
                warnings: option_warnings,
            });
            if found.len() >= SEAT_CHANGE_MAX_OPTIONS {
                break;
            }
        }
        if found.is_empty() {
            if queries > 0 && unavailable == queries {
                return SeatChangeResult {
                    message: Some("12306 查询失败，未能核验分段余票".to_string()),
                    warnings,
                    ..base
                };
            }
            return SeatChangeResult {
                status: "ok".to_string(),
                message: Some("没有找到两段同时有票的切分方案".to_string()),
                warnings,
                ..base
            };
        }
        SeatChangeResult {
            status: "ok".to_string(),
            options: found,
            warnings,
            ..base
        }
    }

    fn cache_get(&self, namespace: &str, key: &str) -> Option<String> {
        lock(&self.cache).as_ref()?.get(namespace, key)
    }

    fn cache_set(&self, namespace: &str, key: &str, value: &str, ttl_ms: i64) {
        if let Some(cache) = lock(&self.cache).as_ref() {
            cache.set(namespace, key, value, ttl_ms);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn online_cache_key(query: &OnlineQuery, aliases: &[String]) -> String {
    let mut key = online_query_key(query);
    if !aliases.is_empty() {
        key.push('|');
        key.push_str(&aliases.join(","));
    }
    key
}

#[cfg(test)]
mod tests;
