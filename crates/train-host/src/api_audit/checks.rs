//! 余票、票价、站名表与正晚点巡检。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::Value;
use train_core::{
    ParsedTicketRow, find_station_code, normalize_left_ticket_path, parse_left_ticket_init,
    parse_station_name_script, parse_ticket_price_payload, parse_ticket_row,
    parse_train_status_payload,
};

use crate::online::{
    HttpRequest, HttpResponse, LEFT_TICKET_INIT_PATH, ONLINE_USER_AGENT, OnlineTransport,
    PUNCTUALITY_REFERER_PATH, STATION_NAMES_PATH, TRAIN_STATUS_PATH,
};
use crate::urlencode::{form as form_encode, uri as encode_uri};

use super::checks_extra;
use super::shape::{Shape, shape_of, shape_of_with};
use super::{AuditIssue, AuditOptions, AuditStatus, CheckDraft, IssueKind};

const MIN_STATION_COUNT: usize = 1_000;

fn left_ticket_shape(value: &Value) -> Shape {
    shape_of_with(value, |parent, key| {
        if parent == "$.data.map" {
            "*".to_string()
        } else {
            key.to_string()
        }
    })
}

fn ticket_price_shape(value: &Value) -> Shape {
    shape_of_with(value, |parent, key| {
        if parent == "$.data" && !matches!(key, "train_no" | "OT") {
            "*".to_string()
        } else {
            key.to_string()
        }
    })
}

#[derive(Clone)]
pub(crate) struct TicketSession {
    pub(crate) cookie: String,
    pub(crate) path: String,
}

pub(crate) struct TicketSample {
    pub(crate) train: String,
    pub(crate) train_no: String,
    pub(crate) from_station_no: String,
    pub(crate) to_station_no: String,
    pub(crate) seat_types: String,
}

pub(crate) struct AuditContext<'a> {
    pub(crate) transport: &'a dyn OnlineTransport,
    pub(crate) options: &'a AuditOptions,
    pub(crate) timeout: Duration,
    pub(crate) station_table: Option<HashMap<String, String>>,
    pub(crate) from_code: String,
    pub(crate) to_code: String,
    pub(crate) session: Option<TicketSession>,
    pub(crate) sample: Option<TicketSample>,
}

impl AuditContext<'_> {
    pub(crate) async fn send(&self, request: &HttpRequest) -> Result<HttpResponse, AuditIssue> {
        self.transport
            .request(request)
            .await
            .map_err(|error| AuditIssue::new(IssueKind::Network, error))
    }

    pub(crate) fn station_code(&self, name: &str) -> Option<String> {
        self.station_table
            .as_ref()
            .and_then(|table| find_station_code(table, name))
            .map(str::to_string)
    }

    pub(crate) fn kyfw_url(&self, path: &str) -> Result<String, AuditIssue> {
        self.options
            .origins
            .kyfw_url(path)
            .map_err(|message| AuditIssue::new(IssueKind::Network, message))
    }

    pub(crate) fn mobile_url(&self, path: &str) -> Result<String, AuditIssue> {
        self.options
            .origins
            .mobile_url(path)
            .map_err(|message| AuditIssue::new(IssueKind::Network, message))
    }

    pub(crate) fn search_url(&self, path: &str) -> Result<String, AuditIssue> {
        self.options
            .origins
            .search_url(path)
            .map_err(|message| AuditIssue::new(IssueKind::Network, message))
    }

    pub(crate) fn web_referer(&self) -> Result<String, AuditIssue> {
        self.options
            .origins
            .web_referer()
            .map_err(|message| AuditIssue::new(IssueKind::Network, message))
    }
}

pub(crate) async fn run_all(
    transport: &dyn OnlineTransport,
    options: &AuditOptions,
) -> Vec<CheckDraft> {
    let mut context = AuditContext {
        transport,
        options,
        timeout: Duration::from_millis(options.timeout_ms),
        station_table: None,
        from_code: String::new(),
        to_code: String::new(),
        session: None,
        sample: None,
    };
    let mut drafts = Vec::new();

    drafts.push(check_station_names(&mut context).await);
    drafts.push(check_left_ticket_init(&mut context).await);
    drafts.push(check_left_ticket_query(&mut context).await);
    drafts.push(check_ticket_price(&mut context).await);
    drafts.push(check_punctuality(&mut context).await);
    drafts.extend(checks_extra::run(&mut context).await);
    drafts
}

async fn check_station_names(context: &mut AuditContext<'_>) -> CheckDraft {
    let started = Instant::now();
    let url = match context.kyfw_url(STATION_NAMES_PATH) {
        Ok(url) => url,
        Err(issue) => return error("station_names", "12306 站名表", started, issue),
    };
    let request = HttpRequest::get(url, context.timeout).header("accept", "*/*");
    let response = match context.send(&request).await {
        Ok(response) => response,
        Err(issue) => return error("station_names", "12306 站名表", started, issue),
    };
    if let Err(issue) = ensure_success(&response, "12306 站名表") {
        return error("station_names", "12306 站名表", started, issue);
    }
    let table = parse_station_name_script(&response.body);
    if table.len() < MIN_STATION_COUNT {
        return drift(
            "station_names",
            "12306 站名表",
            started,
            AuditIssue::new(
                IssueKind::Semantic,
                format!(
                    "站名表只解析出 {} 站，少于预期的 {MIN_STATION_COUNT} 站",
                    table.len()
                ),
            ),
        );
    }
    let from_code = find_station_code(&table, &context.options.from).map(str::to_string);
    let to_code = find_station_code(&table, &context.options.to).map(str::to_string);
    let mut issues = Vec::new();
    for (name, code) in [
        (&context.options.from, &from_code),
        (&context.options.to, &to_code),
    ] {
        if code.is_none() {
            issues.push(AuditIssue::new(
                IssueKind::Semantic,
                format!("站名表里没有「{name}」"),
            ));
        }
    }
    context.station_table = Some(table);
    context.from_code = from_code.clone().unwrap_or_default();
    context.to_code = to_code.clone().unwrap_or_default();
    let notes = vec![format!(
        "{} 站；{}={}，{}={}",
        context.station_table.as_ref().map_or(0, HashMap::len),
        context.options.from,
        from_code.as_deref().unwrap_or("-"),
        context.options.to,
        to_code.as_deref().unwrap_or("-")
    )];
    let mut draft = CheckDraft::ok("station_names", "12306 站名表", notes, Default::default());
    draft.shape = None;
    draft.status = if issues.is_empty() {
        AuditStatus::Ok
    } else {
        AuditStatus::Drift
    };
    draft.issues = issues;
    draft.elapsed_ms = elapsed(started);
    draft
}

async fn check_left_ticket_init(context: &mut AuditContext<'_>) -> CheckDraft {
    let started = Instant::now();
    let url = match context.kyfw_url(LEFT_TICKET_INIT_PATH) {
        Ok(url) => url,
        Err(issue) => return error("left_ticket_init", "余票初始化", started, issue),
    };
    let request = HttpRequest::get(url, context.timeout)
        .header("accept", "text/html,application/xhtml+xml")
        .header("user-agent", ONLINE_USER_AGENT);
    let response = match context.send(&request).await {
        Ok(response) => response,
        Err(issue) => return error("left_ticket_init", "余票初始化", started, issue),
    };
    if let Err(issue) = ensure_success(&response, "余票初始化") {
        return error("left_ticket_init", "余票初始化", started, issue);
    }
    let Some(declared) = parse_left_ticket_init(&response.body) else {
        return drift(
            "left_ticket_init",
            "余票初始化",
            started,
            AuditIssue::new(IssueKind::ParseError, "初始化页没有可识别的 CLeftTicketUrl"),
        );
    };
    let path = normalize_left_ticket_path(&declared);
    let cookie = response.set_cookie_header();
    context.session = Some(TicketSession {
        cookie: cookie.clone(),
        path: path.clone(),
    });
    let mut notes = vec![format!("余票路径：{path}")];
    if cookie.is_empty() {
        notes.push("未下发会话 Cookie；余票查询可能被拒绝".to_string());
    }
    let mut draft = CheckDraft::ok("left_ticket_init", "余票初始化", notes, Default::default());
    draft.shape = None;
    draft.elapsed_ms = elapsed(started);
    draft
}

async fn check_left_ticket_query(context: &mut AuditContext<'_>) -> CheckDraft {
    let started = Instant::now();
    let Some(session) = context.session.clone() else {
        return skipped(
            "left_ticket_query",
            "余票查询",
            started,
            "前置的余票初始化未通过",
        );
    };
    if context.from_code.is_empty() || context.to_code.is_empty() {
        return skipped(
            "left_ticket_query",
            "余票查询",
            started,
            "站名表没有提供出发站或目的站代码",
        );
    }
    let mut session = session;
    let mut issues = Vec::new();
    let mut payload = None;
    let origin = match context.options.origins.kyfw() {
        Ok(origin) => origin.to_string(),
        Err(message) => {
            return error(
                "left_ticket_query",
                "余票查询",
                started,
                AuditIssue::new(IssueKind::Network, message),
            );
        }
    };
    let referer = match context.kyfw_url(LEFT_TICKET_INIT_PATH) {
        Ok(url) => url,
        Err(issue) => return error("left_ticket_query", "余票查询", started, issue),
    };
    for attempt in 0..2 {
        let url = format!(
            "{origin}/otn/{}?leftTicketDTO.train_date={}&leftTicketDTO.from_station={}\
             &leftTicketDTO.to_station={}&purpose_codes=ADULT",
            session.path,
            form_encode(&context.options.date),
            form_encode(&context.from_code),
            form_encode(&context.to_code)
        );
        let mut request = HttpRequest::get(url, context.timeout)
            .header("accept", "application/json, text/javascript, */*; q=0.01")
            .header("referer", &referer)
            .header("user-agent", ONLINE_USER_AGENT)
            .header("x-requested-with", "XMLHttpRequest");
        request.follow_redirects = false;
        if !session.cookie.is_empty() {
            request = request.header("cookie", &session.cookie);
        }
        let response = match context.send(&request).await {
            Ok(response) => response,
            Err(issue) => return error("left_ticket_query", "余票查询", started, issue),
        };
        if (300..400).contains(&response.status) {
            let Some(location) = response.header("location") else {
                return error(
                    "left_ticket_query",
                    "余票查询",
                    started,
                    AuditIssue::new(
                        IssueKind::Http,
                        format!("余票接口返回 HTTP {} 但没有 Location", response.status),
                    ),
                );
            };
            let next = normalize_left_ticket_path(location);
            if location.to_ascii_lowercase().contains("login") {
                return skipped(
                    "left_ticket_query",
                    "余票查询",
                    started,
                    "余票查询被重定向到登录页",
                );
            }
            if next == session.path || attempt > 0 {
                return error(
                    "left_ticket_query",
                    "余票查询",
                    started,
                    AuditIssue::new(IssueKind::Http, format!("余票接口重定向到 {location}")),
                );
            }
            session.path = next.clone();
            issues.push(AuditIssue::new(
                IssueKind::PathChanged,
                format!("余票接口已切换到 {next}"),
            ));
            continue;
        }
        if let Err(issue) = ensure_success(&response, "余票查询") {
            return error("left_ticket_query", "余票查询", started, issue);
        }
        let value = match parse_json(&response.body, "余票查询") {
            Ok(value) => value,
            Err(issue) => {
                return check_with_issues("left_ticket_query", "余票查询", started, issue);
            }
        };
        if let Some(next) = value.get("c_url").and_then(Value::as_str) {
            let next = normalize_left_ticket_path(next);
            if next != session.path && attempt == 0 {
                issues.push(AuditIssue::new(
                    IssueKind::PathChanged,
                    format!("余票接口声明新路径 {next}"),
                ));
                session.path = next;
                continue;
            }
        }
        payload = Some(value);
        break;
    }
    let Some(payload) = payload else {
        return error(
            "left_ticket_query",
            "余票查询",
            started,
            AuditIssue::new(IssueKind::Http, "余票接口没有返回可解析的 JSON"),
        );
    };

    let rows = payload
        .get("data")
        .and_then(|data| data.get("result"))
        .and_then(Value::as_array);
    let Some(rows) = rows else {
        return drift(
            "left_ticket_query",
            "余票查询",
            started,
            AuditIssue::new(IssueKind::ParseError, "余票响应没有 data.result 数组"),
        );
    };
    let mut parsed_rows = Vec::new();
    for row in rows {
        let Some(text) = row.as_str() else {
            issues.push(AuditIssue::new(
                IssueKind::Semantic,
                "data.result 里出现非字符串行",
            ));
            continue;
        };
        if let Some(parsed) = parse_ticket_row(text) {
            parsed_rows.push(parsed);
        }
    }
    if !rows.is_empty() && parsed_rows.is_empty() {
        let mut draft = drift(
            "left_ticket_query",
            "余票查询",
            started,
            AuditIssue::new(
                IssueKind::ParseError,
                format!(
                    "data.result 有 {} 行，但没有任何一行能解析成余票记录",
                    rows.len()
                ),
            ),
        );
        draft.shape = Some(left_ticket_shape(&payload));
        return draft;
    }
    let sample = select_sample(parsed_rows, context.options.train.as_deref());
    let mut notes = Vec::new();
    let mut status = if issues.is_empty() {
        AuditStatus::Ok
    } else {
        AuditStatus::Changed
    };
    if let Some(sample) = &sample {
        notes.push(format!(
            "样本 {}（{}）；{}→{} 共 {} 个席别",
            sample.train,
            sample.train_no,
            context.options.from,
            context.options.to,
            sample.seat_types.split(',').count()
        ));
        context.sample = Some(TicketSample {
            train: sample.train.clone(),
            train_no: sample.train_no.clone(),
            from_station_no: sample.from_station_no.clone(),
            to_station_no: sample.to_station_no.clone(),
            seat_types: sample.seat_types.clone(),
        });
    } else {
        status = AuditStatus::Skipped;
        notes.push(format!(
            "{} 没有查到目标车次；依赖样本的检查会跳过",
            context.options.date
        ));
    }
    let mut draft = CheckDraft::ok(
        "left_ticket_query",
        "余票查询",
        notes,
        left_ticket_shape(&payload),
    );
    draft.status = status;
    draft.issues = issues;
    draft.elapsed_ms = elapsed(started);
    draft
}

fn select_sample(rows: Vec<ParsedTicketRow>, wanted: Option<&str>) -> Option<ParsedTicketRow> {
    if rows.is_empty() {
        return None;
    }
    let Some(wanted) = wanted else {
        return rows.into_iter().next();
    };
    let wanted = wanted.trim().to_ascii_uppercase();
    rows.into_iter()
        .find(|row| row.train.eq_ignore_ascii_case(&wanted))
}

async fn check_ticket_price(context: &mut AuditContext<'_>) -> CheckDraft {
    let started = Instant::now();
    let (Some(sample), Some(session)) = (&context.sample, &context.session) else {
        return skipped(
            "ticket_price",
            "票价查询",
            started,
            "余票样本缺少车次内部编号、站序或席别编码",
        );
    };
    let origin = match context.options.origins.kyfw() {
        Ok(origin) => origin.to_string(),
        Err(message) => {
            return error(
                "ticket_price",
                "票价查询",
                started,
                AuditIssue::new(IssueKind::Network, message),
            );
        }
    };
    let referer = match context.kyfw_url(LEFT_TICKET_INIT_PATH) {
        Ok(url) => url,
        Err(issue) => return error("ticket_price", "票价查询", started, issue),
    };
    let url = format!(
        "{origin}/otn/leftTicket/queryTicketPrice?train_no={}&from_station_no={}\
         &to_station_no={}&seat_types={}&train_date={}",
        form_encode(&sample.train_no),
        form_encode(&sample.from_station_no),
        form_encode(&sample.to_station_no),
        form_encode(&sample.seat_types),
        form_encode(&context.options.date)
    );
    let mut request = HttpRequest::get(url, context.timeout)
        .header("accept", "application/json, text/javascript, */*; q=0.01")
        .header("referer", &referer)
        .header("user-agent", ONLINE_USER_AGENT)
        .header("x-requested-with", "XMLHttpRequest");
    if !session.cookie.is_empty() {
        request = request.header("cookie", &session.cookie);
    }
    let response = match context.send(&request).await {
        Ok(response) => response,
        Err(issue) => return error("ticket_price", "票价查询", started, issue),
    };
    if let Err(issue) = ensure_success(&response, "票价查询") {
        return error("ticket_price", "票价查询", started, issue);
    }
    let payload = match parse_json(&response.body, "票价查询") {
        Ok(value) => value,
        Err(issue) => return check_with_issues("ticket_price", "票价查询", started, issue),
    };
    let prices = match parse_ticket_price_payload(&payload) {
        Ok(prices) => prices,
        Err(message) => {
            return drift(
                "ticket_price",
                "票价查询",
                started,
                AuditIssue::new(IssueKind::ParseError, message),
            );
        }
    };
    if prices.is_empty() {
        return drift(
            "ticket_price",
            "票价查询",
            started,
            AuditIssue::new(IssueKind::Semantic, "没有解析出任何席别价格"),
        );
    }
    let notes = vec![format!(
        "{} 个席别有报价：{}",
        prices.len(),
        prices
            .iter()
            .map(|item| format!("{} ¥{}", item.seat, item.price))
            .collect::<Vec<_>>()
            .join("、")
    )];
    let mut draft = CheckDraft::ok(
        "ticket_price",
        "票价查询",
        notes,
        ticket_price_shape(&payload),
    );
    draft.elapsed_ms = elapsed(started);
    draft
}

async fn check_punctuality(context: &mut AuditContext<'_>) -> CheckDraft {
    let started = Instant::now();
    let Some(sample) = &context.sample else {
        return skipped(
            "punctuality",
            "正晚点查询",
            started,
            "余票查询没有提供样本车次",
        );
    };
    let station = context.options.from.trim();
    let body = format!(
        "cxlx=1&cz={}&cc={}&czEn={}&randCode=",
        form_encode(station),
        form_encode(&sample.train),
        encode_uri(station).replace('%', "-")
    );
    let url = match context.kyfw_url(TRAIN_STATUS_PATH) {
        Ok(url) => url,
        Err(issue) => return error("punctuality", "正晚点查询", started, issue),
    };
    let referer = match context.kyfw_url(PUNCTUALITY_REFERER_PATH) {
        Ok(url) => url,
        Err(issue) => return error("punctuality", "正晚点查询", started, issue),
    };
    let request = HttpRequest::post(url, body, context.timeout.min(Duration::from_secs(8)))
        .header("accept", "application/json, text/javascript, */*; q=0.01")
        .header(
            "content-type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .header("referer", &referer)
        .header("user-agent", ONLINE_USER_AGENT)
        .header("x-requested-with", "XMLHttpRequest");
    let response = match context.send(&request).await {
        Ok(response) => response,
        Err(issue) => return error("punctuality", "正晚点查询", started, issue),
    };
    if let Err(issue) = ensure_success(&response, "正晚点查询") {
        return error("punctuality", "正晚点查询", started, issue);
    }
    let payload = match parse_json(&response.body, "正晚点查询") {
        Ok(value) => value,
        Err(issue) => return check_with_issues("punctuality", "正晚点查询", started, issue),
    };
    let Some(data) = payload.get("data").and_then(Value::as_object) else {
        return drift(
            "punctuality",
            "正晚点查询",
            started,
            AuditIssue::new(IssueKind::ParseError, "正晚点响应没有 data 对象"),
        );
    };
    let known = ["message", "data", "status", "state", "result"]
        .iter()
        .any(|key| data.contains_key(*key));
    if !known {
        return drift(
            "punctuality",
            "正晚点查询",
            started,
            AuditIssue::new(IssueKind::Semantic, "data 对象没有已知的正晚点字段"),
        );
    }
    let punctuality = parse_train_status_payload(&payload);
    let notes = vec![if punctuality.status == "ok" {
        format!(
            "{}；延误 {} 分钟",
            sample.train,
            punctuality.delay_minutes.unwrap_or(0)
        )
    } else {
        punctuality
            .message
            .clone()
            .unwrap_or_else(|| format!("{} 当前无可用正晚点信息", sample.train))
    }];
    let mut draft = CheckDraft::ok("punctuality", "正晚点查询", notes, shape_of(&payload));
    draft.elapsed_ms = elapsed(started);
    draft
}

pub(crate) fn parse_json(text: &str, what: &str) -> Result<Value, AuditIssue> {
    serde_json::from_str(text).map_err(|error| {
        AuditIssue::new(
            IssueKind::ParseError,
            format!("{what}返回的不是完整 JSON：{error}"),
        )
    })
}

pub(crate) fn ensure_success(response: &HttpResponse, what: &str) -> Result<(), AuditIssue> {
    if (200..300).contains(&response.status) {
        Ok(())
    } else {
        Err(AuditIssue::new(
            IssueKind::Http,
            format!("{what}返回 HTTP {}", response.status),
        ))
    }
}

pub(crate) fn request_get(url: impl Into<String>, timeout: Duration) -> HttpRequest {
    HttpRequest::get(url, timeout)
}

pub(crate) fn request_post(url: impl Into<String>, body: String, timeout: Duration) -> HttpRequest {
    HttpRequest::post(url, body, timeout)
}

pub(crate) fn elapsed(started: Instant) -> u64 {
    started.elapsed().as_millis() as u64
}

pub(crate) fn error(
    id: &'static str,
    title: &'static str,
    started: Instant,
    issue: AuditIssue,
) -> CheckDraft {
    let mut draft = CheckDraft::skipped(id, title, issue.message.clone(), None);
    draft.status = AuditStatus::Error;
    draft.reason = None;
    draft.issues = vec![issue];
    draft.elapsed_ms = elapsed(started);
    draft
}

pub(crate) fn drift(
    id: &'static str,
    title: &'static str,
    started: Instant,
    issue: AuditIssue,
) -> CheckDraft {
    let mut draft = CheckDraft::skipped(id, title, issue.message.clone(), None);
    draft.status = AuditStatus::Drift;
    draft.reason = None;
    draft.issues = vec![issue];
    draft.elapsed_ms = elapsed(started);
    draft
}

pub(crate) fn check_with_issues(
    id: &'static str,
    title: &'static str,
    started: Instant,
    issue: AuditIssue,
) -> CheckDraft {
    let kind = issue.kind;
    let mut draft = drift(id, title, started, issue);
    if matches!(kind, IssueKind::Http | IssueKind::Network) {
        draft.status = AuditStatus::Error;
    }
    draft
}

pub(crate) fn skipped(
    id: &'static str,
    title: &'static str,
    started: Instant,
    reason: impl Into<String>,
) -> CheckDraft {
    let mut draft = CheckDraft::skipped(id, title, reason, None);
    draft.elapsed_ms = elapsed(started);
    draft
}
