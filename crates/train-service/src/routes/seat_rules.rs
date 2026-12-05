//! `GET/PUT /api/seat-rules`：读取或覆盖卧铺规则，写入后立即重载规则。

use std::io::ErrorKind;
use std::path::Path;

use axum::body::Body;
use axum::response::Response;
use serde::Serialize;

use super::{Ctx, api_error, error_response};
use crate::dto::SavedFlag;
use crate::http::{self, HttpError, JSON_LIMIT};

const SEAT_RULES_FILE: &str = "普速卧铺规则.txt";

const DEFAULT_LINES: [&str; 18] = [
    "# 普速卧铺判定规则（列车中转查询v3.2）",
    "# 本文件决定“排除没有硬座”和“排除全软卧”两个选项的判定结果，可自行修改。",
    "# 以 # 开头的是注释；车次写“字母+数字”，如 Z19、K53、D311；多个用英文逗号分隔。",
    "",
    "# 一、全卧铺（整列车没有硬座）：命中后在勾选“排除没有硬座”时被排除",
    "#    判定顺序：黑名单 > 白名单 > 前缀。前缀 K3 表示 K3xx 全部车次。",
    "全卧铺前缀=Z,Y,K3,K4,K5,K9",
    "#    下面这些车次虽然字头不在上面，但确实是全卧铺（来自“拆分列车时刻表”脚本）",
    "全卧铺白名单=K53,K54,K601,K602,K95,K96,T109,T110,T65,T66,T215,T216,D311,D312,D313,D314,D321,D322",
    "#    下面这些是带硬座、但字头命中的例外",
    "全卧铺黑名单=Z10,Z20,Z28,Z38,Z40,Z50,Z60,Z70,Z80,Z100,Z158,Z164",
    "",
    "# 二、全软卧（只有软卧/高级软卧，连硬卧也没有）：命中后在勾选“排除全软卧”时被排除",
    "#    路路通离线数据不提供逐趟席别，无法自动判断，这里默认留空（留空=该选项不排除任何车）。",
    "#    把你确认过的全软卧车次填在等号后面，例如：全软卧=Z5,Z6",
    "全软卧=",
    "",
    "",
];

#[derive(Serialize)]
struct SeatRulesPayload {
    text: String,
}

pub(crate) async fn load(ctx: &Ctx<'_>) -> Response {
    let path = Path::new(&ctx.state.options.data_dir).join(SEAT_RULES_FILE);
    match tokio::fs::read_to_string(path).await {
        Ok(text) => http::ok(&SeatRulesPayload { text }),
        Err(error) if error.kind() == ErrorKind::NotFound => http::ok(&SeatRulesPayload {
            text: DEFAULT_LINES.join("\r\n"),
        }),
        Err(error) => error_response(anyhow::Error::new(error), "seat-rules"),
    }
}

pub(crate) async fn save(ctx: &Ctx<'_>, body: Body) -> Response {
    if !http::same_origin(ctx.headers) {
        return api_error(HttpError::forbidden("只接受同源请求"));
    }
    let bytes = match axum::body::to_bytes(body, JSON_LIMIT + 1).await {
        Ok(bytes) if bytes.len() <= JSON_LIMIT => bytes,
        _ => return api_error(HttpError::too_large("请求体过大")),
    };
    let value = match http::parse_json(&bytes, JSON_LIMIT) {
        Ok(value) => value,
        Err(error) => return api_error(error),
    };
    let Some(text) = value.get("text").and_then(serde_json::Value::as_str) else {
        return api_error(HttpError::bad_request("text 需要字符串"));
    };
    if text.encode_utf16().count() > JSON_LIMIT {
        return api_error(HttpError::too_large("卧铺规则文件过大"));
    }
    let path = Path::new(&ctx.state.options.data_dir).join(SEAT_RULES_FILE);
    if let Err(error) = tokio::fs::write(path, text.as_bytes()).await {
        return error_response(anyhow::Error::new(error), "seat-rules");
    }
    if let Err(error) = ctx.state.reload().await {
        return error_response(error, "seat-rules");
    }
    http::ok(&SavedFlag { saved: true })
}

#[cfg(test)]
mod tests {
    use super::DEFAULT_LINES;

    #[test]
    fn default_text_matches_typescript() {
        let text = DEFAULT_LINES.join("\r\n");
        assert_eq!(DEFAULT_LINES.len(), 18);
        assert_eq!(text.chars().count(), 585);
        assert_eq!(text.len(), 1227);
        assert!(text.starts_with("# 普速卧铺判定规则（列车中转查询v3.2）\r\n"));
        assert!(text.ends_with("全软卧=\r\n\r\n"));
    }
}
