//! 车站大屏、开行图、停站、车次身份、路路通与账号接口巡检。

use std::time::{Duration, Instant};

use serde_json::Value;
use train_core::service_calendar::base_code;

use crate::account::{CREATE_QR_PATH, LOGIN_PAGE_PATH};
use crate::lulutong_update::{configured_version_url, parse_remote_info};
use crate::service_status::DIAGRAM_PATH;
use crate::station_board::STATION_PATH;
use crate::train_identity::SEARCH_PATH;
use crate::train_stops::DETAIL_PATH;
use crate::train_stops::parse_train_stops_json;
use crate::urlencode::component as encode_query;

use super::checks::{
    AuditContext, check_with_issues, drift, elapsed, ensure_success, error, parse_json,
    request_get, request_post, skipped,
};
use super::shape::shape_of;
use super::{AuditIssue, AuditStatus, CheckDraft, IssueKind};

const MOBILE_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/122.0 Safari/537.36";

pub(crate) async fn run(context: &mut AuditContext<'_>) -> Vec<CheckDraft> {
    vec![
        check_station_board(context).await,
        check_train_diagram(context).await,
        check_train_stops(context).await,
        check_train_identity(context).await,
        check_lulutong_version(context).await,
        check_login_qr(context).await,
        account_authenticated_check(),
    ]
}

async fn check_station_board(context: &mut AuditContext<'_>) -> CheckDraft {
    let started = Instant::now();
    let Some(code) = context.station_code(&context.options.from) else {
        return skipped(
            "station_board",
            "车站大屏",
            started,
            "站名表没有出发站电报码",
        );
    };
    let day = context.options.date.replace('-', "");
    let body = format!("train_start_date={day}&train_station_code={code}");
    let url = match context.mobile_url(STATION_PATH) {
        Ok(url) => url,
        Err(issue) => return error("station_board", "车站大屏", started, issue),
    };
    let referer = match context.web_referer() {
        Ok(referer) => referer,
        Err(issue) => return error("station_board", "车站大屏", started, issue),
    };
    let request = request_post(url, body, context.timeout)
        .header(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .header("User-Agent", MOBILE_USER_AGENT)
        .header("Referer", &referer)
        .header("Accept", "application/json, text/plain, */*");
    let response = match context.send(&request).await {
        Ok(response) => response,
        Err(issue) => return error("station_board", "车站大屏", started, issue),
    };
    if let Err(issue) = ensure_success(&response, "车站大屏") {
        return error("station_board", "车站大屏", started, issue);
    }
    let payload = match parse_json(&response.body, "车站大屏") {
        Ok(value) => value,
        Err(issue) => return check_with_issues("station_board", "车站大屏", started, issue),
    };
    let Some(items) = payload.get("data").and_then(Value::as_array) else {
        return drift(
            "station_board",
            "车站大屏",
            started,
            AuditIssue::new(IssueKind::ParseError, "车站大屏响应没有 data 数组"),
        );
    };
    let shape = shape_of(&payload);
    if items.is_empty() {
        return skipped_with_shape(
            "station_board",
            "车站大屏",
            started,
            "该站当天没有返回车次",
            shape,
        );
    }
    let parsed = items
        .iter()
        .filter_map(Value::as_object)
        .filter(|item| {
            item.get("station_train_code").is_some_and(Value::is_string)
                && item.get("train_no").is_some_and(Value::is_string)
        })
        .count();
    if parsed == 0 {
        return drift(
            "station_board",
            "车站大屏",
            started,
            AuditIssue::new(
                IssueKind::Semantic,
                "data 数组里没有同时含 station_train_code 与 train_no 的车次",
            ),
        );
    }
    let mut draft = CheckDraft::ok(
        "station_board",
        "车站大屏",
        vec![format!("{} 站，{} 趟车", code, parsed)],
        shape,
    );
    draft.elapsed_ms = elapsed(started);
    draft
}

async fn check_train_diagram(context: &mut AuditContext<'_>) -> CheckDraft {
    let started = Instant::now();
    let Some(sample) = &context.sample else {
        return skipped(
            "train_diagram",
            "开行状态",
            started,
            "余票查询没有提供样本车次",
        );
    };
    let day = context.options.date.replace('-', "");
    let body = format!("trainCode={}&queryDate={day}", sample.train);
    let url = match context.mobile_url(DIAGRAM_PATH) {
        Ok(url) => url,
        Err(issue) => return error("train_diagram", "开行状态", started, issue),
    };
    let referer = match context.web_referer() {
        Ok(referer) => referer,
        Err(issue) => return error("train_diagram", "开行状态", started, issue),
    };
    let request = request_post(url, body, context.timeout)
        .header(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .header("User-Agent", MOBILE_USER_AGENT)
        .header("Referer", &referer)
        .header("Accept", "application/json, text/plain, */*");
    let response = match context.send(&request).await {
        Ok(response) => response,
        Err(issue) => return error("train_diagram", "开行状态", started, issue),
    };
    if let Err(issue) = ensure_success(&response, "开行状态") {
        return error("train_diagram", "开行状态", started, issue);
    }
    let payload = match parse_json(&response.body, "开行状态") {
        Ok(value) => value,
        Err(issue) => return check_with_issues("train_diagram", "开行状态", started, issue),
    };
    let Some(items) = payload
        .get("data")
        .and_then(|data| data.get("running_list"))
        .and_then(Value::as_array)
    else {
        return drift(
            "train_diagram",
            "开行状态",
            started,
            AuditIssue::new(
                IssueKind::ParseError,
                "开行状态响应没有 data.running_list 数组",
            ),
        );
    };
    let shape = shape_of(&payload);
    if items.is_empty() {
        return skipped_with_shape(
            "train_diagram",
            "开行状态",
            started,
            "running_list 为空",
            shape,
        );
    }
    let mut matched = None;
    for item in items {
        let Some(date) = item.get("date").and_then(Value::as_str) else {
            continue;
        };
        let Some(flag) = item.get("flag").and_then(Value::as_str) else {
            continue;
        };
        if !matches!(flag, "0" | "1") {
            return drift(
                "train_diagram",
                "开行状态",
                started,
                AuditIssue::new(
                    IssueKind::Semantic,
                    format!("running_list 的 flag 不再是 0/1：{flag}"),
                ),
            );
        }
        if date == day {
            matched = Some(flag);
        }
    }
    let Some(flag) = matched else {
        return drift(
            "train_diagram",
            "开行状态",
            started,
            AuditIssue::new(
                IssueKind::Semantic,
                format!("running_list 没有样本日期 {day}"),
            ),
        );
    };
    let mut draft = CheckDraft::ok(
        "train_diagram",
        "开行状态",
        vec![format!(
            "{} 在 {day} 的 flag={flag}（{}）",
            sample.train,
            if flag == "1" { "开行" } else { "停运" }
        )],
        shape,
    );
    draft.elapsed_ms = elapsed(started);
    draft
}

async fn check_train_stops(context: &mut AuditContext<'_>) -> CheckDraft {
    let started = Instant::now();
    let Some(sample) = &context.sample else {
        return skipped(
            "train_stops",
            "停站查询",
            started,
            "余票查询没有提供样本车次",
        );
    };
    let base = match context.kyfw_url(DETAIL_PATH) {
        Ok(url) => url,
        Err(issue) => return error("train_stops", "停站查询", started, issue),
    };
    let url = format!(
        "{base}?train_no={}&from_station_telecode=BBB&to_station_telecode=BBB&depart_date={}",
        encode_query(&sample.train_no),
        encode_query(&context.options.date)
    );
    let request = request_get(url, context.timeout);
    let response = match context.send(&request).await {
        Ok(response) => response,
        Err(issue) => return error("train_stops", "停站查询", started, issue),
    };
    if let Err(issue) = ensure_success(&response, "停站查询") {
        return error("train_stops", "停站查询", started, issue);
    }
    let payload = match parse_json(&response.body, "停站查询") {
        Ok(value) => value,
        Err(issue) => return check_with_issues("train_stops", "停站查询", started, issue),
    };
    let stops = parse_train_stops_json(&response.body);
    if stops.len() < 2 {
        return drift(
            "train_stops",
            "停站查询",
            started,
            AuditIssue::new(
                IssueKind::Semantic,
                format!("停站响应只解析出 {} 站", stops.len()),
            ),
        );
    }
    let first = stops[0].split('\t').next().unwrap_or_default();
    let last = stops
        .last()
        .and_then(|line| line.split('\t').next())
        .unwrap_or_default();
    let mut draft = CheckDraft::ok(
        "train_stops",
        "停站查询",
        vec![format!("{} 站：{first} → {last}", stops.len())],
        shape_of(&payload),
    );
    draft.elapsed_ms = elapsed(started);
    draft
}

async fn check_train_identity(context: &mut AuditContext<'_>) -> CheckDraft {
    let started = Instant::now();
    let Some(sample) = &context.sample else {
        return skipped(
            "train_identity",
            "车次身份",
            started,
            "余票查询没有提供样本车次",
        );
    };
    let keyword = prefix_keyword(&sample.train);
    let day = context.options.date.replace('-', "");
    let base = match context.search_url(SEARCH_PATH) {
        Ok(url) => url,
        Err(issue) => return error("train_identity", "车次身份", started, issue),
    };
    let url = format!("{base}?date={day}&keyword={}", encode_query(&keyword));
    let request = request_get(url, context.timeout);
    let response = match context.send(&request).await {
        Ok(response) => response,
        Err(issue) => return error("train_identity", "车次身份", started, issue),
    };
    if let Err(issue) = ensure_success(&response, "车次身份") {
        return error("train_identity", "车次身份", started, issue);
    }
    let payload = match parse_json(&response.body, "车次身份") {
        Ok(value) => value,
        Err(issue) => return check_with_issues("train_identity", "车次身份", started, issue),
    };
    let Some(items) = payload.get("data").and_then(Value::as_array) else {
        return drift(
            "train_identity",
            "车次身份",
            started,
            AuditIssue::new(IssueKind::ParseError, "车次身份响应没有 data 数组"),
        );
    };
    let shape = shape_of(&payload);
    if items.is_empty() {
        return skipped_with_shape(
            "train_identity",
            "车次身份",
            started,
            format!("关键字 {keyword} 没有返回车次"),
            shape,
        );
    }
    let wanted = base_code(&sample.train);
    let found = items.iter().find_map(|item| {
        let code = base_code(item.get("station_train_code")?.as_str()?);
        if code != wanted {
            return None;
        }
        let train_no = item.get("train_no")?.as_str()?.trim();
        (!train_no.is_empty()).then_some(train_no.to_string())
    });
    let Some(train_no) = found else {
        return skipped_with_shape(
            "train_identity",
            "车次身份",
            started,
            format!("关键字 {keyword} 没有返回精确车次 {}", sample.train),
            shape,
        );
    };
    let mut draft = CheckDraft::ok(
        "train_identity",
        "车次身份",
        vec![format!("{} → {train_no}", sample.train)],
        shape,
    );
    draft.elapsed_ms = elapsed(started);
    draft
}

fn prefix_keyword(train: &str) -> String {
    let chars = train.chars().collect::<Vec<_>>();
    chars.iter().take(2).collect()
}

async fn check_lulutong_version(context: &mut AuditContext<'_>) -> CheckDraft {
    let started = Instant::now();
    let Some(url) = configured_version_url() else {
        return skipped(
            "lulutong_version",
            "路路通版本",
            started,
            "未配置路路通数据源，跳过",
        );
    };
    let request = request_get(&url, Duration::from_secs(30));
    let response = match context.send(&request).await {
        Ok(response) => response,
        Err(issue) => return error("lulutong_version", "路路通版本", started, issue),
    };
    if let Err(issue) = ensure_success(&response, "路路通版本") {
        return error("lulutong_version", "路路通版本", started, issue);
    }
    let info = parse_remote_info(&response.body);
    let data_ok = info.data.len() == 8 && info.data.bytes().all(|byte| byte.is_ascii_digit());
    if !data_ok {
        return drift(
            "lulutong_version",
            "路路通版本",
            started,
            AuditIssue::new(
                IssueKind::Semantic,
                format!("版本文件没有可识别的 8 位数据日期：{}", info.data),
            ),
        );
    }
    if info.data_urls.is_empty() {
        return drift(
            "lulutong_version",
            "路路通版本",
            started,
            AuditIssue::new(IssueKind::Semantic, "版本文件没有 dataUrl 下载地址"),
        );
    }
    let mut draft = CheckDraft::ok(
        "lulutong_version",
        "路路通版本",
        vec![format!(
            "数据版本 {}，{} 个下载地址",
            info.data,
            info.data_urls.len()
        )],
        Default::default(),
    );
    draft.shape = None;
    draft.elapsed_ms = elapsed(started);
    draft
}

async fn check_login_qr(context: &mut AuditContext<'_>) -> CheckDraft {
    let started = Instant::now();
    if !context.options.include_account {
        return skipped(
            "account_login_qr",
            "账号二维码",
            started,
            "默认跳过账号接口；加 --include-account 才检查二维码创建",
        );
    }
    let body = "appid=otn".to_string();
    let url = match context.kyfw_url(CREATE_QR_PATH) {
        Ok(url) => url,
        Err(issue) => return error("account_login_qr", "账号二维码", started, issue),
    };
    let referer = match context.kyfw_url(LOGIN_PAGE_PATH) {
        Ok(url) => url,
        Err(issue) => return error("account_login_qr", "账号二维码", started, issue),
    };
    let request = request_post(url, body, Duration::from_secs(10))
        .header(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .header("Referer", &referer)
        .header("User-Agent", MOBILE_USER_AGENT);
    let response = match context.send(&request).await {
        Ok(response) => response,
        Err(issue) => return error("account_login_qr", "账号二维码", started, issue),
    };
    if let Err(issue) = ensure_success(&response, "账号二维码") {
        return error("account_login_qr", "账号二维码", started, issue);
    }
    let payload = match parse_json(&response.body, "账号二维码") {
        Ok(value) => value,
        Err(issue) => {
            return check_with_issues("account_login_qr", "账号二维码", started, issue);
        }
    };
    let data = payload.get("data");
    let text = |key: &str| {
        payload
            .get(key)
            .and_then(Value::as_str)
            .or_else(|| data.and_then(|data| data.get(key)).and_then(Value::as_str))
            .unwrap_or_default()
    };
    if text("uuid").is_empty() || text("image").is_empty() {
        return drift(
            "account_login_qr",
            "账号二维码",
            started,
            AuditIssue::new(IssueKind::Semantic, "二维码响应缺少 uuid 或 image"),
        );
    }
    let mut draft = CheckDraft::ok(
        "account_login_qr",
        "账号二维码",
        vec!["二维码创建成功；未轮询、未读取账号会话".to_string()],
        shape_of(&payload),
    );
    draft.elapsed_ms = elapsed(started);
    draft
}

fn account_authenticated_check() -> CheckDraft {
    let mut draft = CheckDraft::skipped(
        "account_authenticated",
        "账号订单",
        "巡检不读取账号会话；订单、乘客与票据接口需要登录后另行检查",
        None,
    );
    draft.status = AuditStatus::Skipped;
    draft
}

fn skipped_with_shape(
    id: &'static str,
    title: &'static str,
    started: Instant,
    reason: impl Into<String>,
    shape: super::shape::Shape,
) -> CheckDraft {
    let mut draft = CheckDraft::skipped(id, title, reason, Some(shape));
    draft.elapsed_ms = elapsed(started);
    draft
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_keyword_keeps_train_class_and_first_digit() {
        assert_eq!(prefix_keyword("G531"), "G5");
        assert_eq!(prefix_keyword("C"), "C");
        assert_eq!(prefix_keyword("D12"), "D1");
    }
}
