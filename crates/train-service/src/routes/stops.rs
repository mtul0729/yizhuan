//! `GET /api/train/stops`：按车次读取本地时刻表停站。

use axum::response::Response;
use train_core::text::format_hm_with_day;

use super::{Ctx, api_error, error_response};
use crate::dto::{TrainStopItem, TrainStopsPayload};
use crate::http::{self, HttpError};

pub(crate) async fn handle(ctx: &Ctx<'_>) -> Response {
    let code = ctx.query.trimmed("code");
    if !valid_code(&code) {
        return api_error(HttpError::bad_request("code 不合法"));
    }
    match build(ctx, &code).await {
        Ok(body) => http::ok(&body),
        Err(error) => error_response(error, "train-stops"),
    }
}

fn valid_code(code: &str) -> bool {
    (1..=16).contains(&code.len()) && code.chars().all(|ch| ch.is_ascii_alphanumeric())
}

async fn build(ctx: &Ctx<'_>, code: &str) -> anyhow::Result<TrainStopsPayload> {
    let data = ctx.state.ensure_data().await?;
    let normalized = code.to_ascii_uppercase();
    let timetable = &data.timetable;
    let train = timetable
        .trains
        .iter()
        .find(|train| train.code.eq_ignore_ascii_case(&normalized));
    let manual_stops = train_host::data::read_manual_stops_async(&ctx.state.options.data_dir).await;
    let mut stops = Vec::new();
    if let Some(train) = train {
        let base_day = train
            .stops
            .first()
            .map(|stop| stop.dep.div_euclid(1440))
            .unwrap_or(0);
        for stop in &train.stops {
            let station = timetable
                .stations
                .get(stop.station)
                .map(|station| station.name.as_str())
                .unwrap_or("");
            let manual = manual_stops.iter().any(|item| {
                item.code.eq_ignore_ascii_case(&normalized)
                    && item.station == station
                    && (item.arr == stop.arr.rem_euclid(1440)
                        || item.dep == stop.dep.rem_euclid(1440))
            });
            stops.push(TrainStopItem {
                station: station.to_string(),
                arr: format_time(stop.arr, base_day),
                dep: format_time(stop.dep, base_day),
                manual,
            });
        }
    }
    Ok(TrainStopsPayload {
        code: normalized,
        stops,
    })
}

fn format_time(minutes: i32, base_day: i32) -> String {
    if minutes < 0 {
        "—".to_string()
    } else {
        format_hm_with_day(minutes, base_day)
    }
}
