//! 行程展示 DTO：文本、DOM 与 CLI JSON 共用的唯一推导结果。
//!
//! 移植自 TypeScript `packages/core/src/journeyView.ts`。核心只根据
//! `Journey` 与 `Timetable` 生成纯数据，不接触 DOM 或序列化格式。

use crate::text::{format_duration, format_hm_with_day};
use crate::types::{CityLinkSource, Journey, SequenceItem, Timetable};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// 紧凑换乘事实，供结果视图标记“需要抓紧换乘”。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TightTransfer {
    pub gap_minutes: i32,
    pub min_transfer_minutes: i32,
    pub saved_minutes: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JourneyViewHeader {
    pub text: String,
    pub duration_minutes: i32,
    pub duration_text: String,
    pub span_days: i32,
    pub transfer_count: usize,
    pub high_speed_legs: usize,
    pub city_leg_count: usize,
    pub ride_minutes: i32,
    pub ride_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JourneyLegLine {
    pub train_code: String,
    pub service_date: String,
    pub from_station: String,
    pub to_station: String,
    pub depart_minutes: i32,
    pub arrive_minutes: i32,
    pub depart_text: String,
    pub arrive_text: String,
    pub duration_minutes: i32,
    pub duration_text: String,
    pub from_platform: String,
    pub to_platform: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JourneyCityLine {
    pub from_station: String,
    pub to_station: String,
    pub start_minutes: i32,
    pub end_minutes: i32,
    pub start_text: String,
    pub end_text: String,
    pub minutes: i32,
    pub source: CityLinkSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum JourneyViewLine {
    Wait {
        minutes: i32,
    },
    Leg(JourneyLegLine),
    City(JourneyCityLine),
    Arrive {
        station: String,
        #[serde(rename = "arriveMinutes")]
        arrive_minutes: i32,
        #[serde(rename = "arriveText")]
        arrive_text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JourneyView {
    pub index: usize,
    pub signature: String,
    pub header: JourneyViewHeader,
    pub lines: Vec<JourneyViewLine>,
    pub first_dep: i32,
    pub arrival: i32,
    pub depart_text: String,
    pub arrive_text: String,
    pub duration_minutes: i32,
    pub transfer_count: usize,
    pub high_speed_legs: usize,
    pub tight: Option<TightTransfer>,
}

/// 展示参数；`base_day` 缺省时取出发当天。
#[derive(Debug, Clone, Copy, Default)]
pub struct JourneyViewOptions {
    pub index: Option<usize>,
    pub base_day: Option<i32>,
    pub tight: Option<TightTransfer>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JourneyTextSpec {
    header: JourneyHeaderText,
    line: JourneyLineText,
    tight: String,
    view: JourneyViewText,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JourneyHeaderText {
    base: String,
    span_days: String,
    high_speed: String,
    city_legs: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JourneyLineText {
    wait: String,
    city: String,
    city_official_note: String,
    arrive: String,
    leg: String,
    platform_note: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JourneyViewText {
    index_prefix: String,
    header_line: String,
    tight_line: String,
    line: String,
}

static JOURNEY_TEXT: LazyLock<JourneyTextSpec> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../packages/core/src/journeyText.json"))
        .expect("journey text spec")
});

fn render_text(template: &str, fields: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let key = &after[..end];
        if let Some((_, value)) = fields.iter().find(|(name, _)| *name == key) {
            out.push_str(value);
        } else {
            out.push('{');
            out.push_str(key);
            out.push('}');
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn journey_header_text(
    duration_text: &str,
    span_days: i32,
    transfer_count: usize,
    high_speed_legs: usize,
    city_leg_count: usize,
    ride_text: &str,
) -> String {
    let span_days_text = if span_days > 0 {
        render_text(
            &JOURNEY_TEXT.header.span_days,
            &[("spanDays", &span_days.to_string())],
        )
    } else {
        String::new()
    };
    let high_speed_text = if high_speed_legs > 0 {
        render_text(
            &JOURNEY_TEXT.header.high_speed,
            &[("highSpeedLegs", &high_speed_legs.to_string())],
        )
    } else {
        String::new()
    };
    let city_legs_text = if city_leg_count > 0 {
        render_text(
            &JOURNEY_TEXT.header.city_legs,
            &[("cityLegCount", &city_leg_count.to_string())],
        )
    } else {
        String::new()
    };
    render_text(
        &JOURNEY_TEXT.header.base,
        &[
            ("durationText", duration_text),
            ("spanDays", span_days_text.as_str()),
            ("transferCount", &transfer_count.to_string()),
            ("highSpeed", high_speed_text.as_str()),
            ("cityLegs", city_legs_text.as_str()),
            ("rideText", ride_text),
        ],
    )
}

/// 从核心 `Journey` 生成纯数据展示 DTO。
pub fn build_journey_view(
    journey: &Journey,
    data: &Timetable,
    options: JourneyViewOptions,
) -> JourneyView {
    let base_day = options
        .base_day
        .unwrap_or_else(|| journey.first_dep.div_euclid(1440));
    let duration_minutes = journey.arrival - journey.first_dep;
    let duration_text = format_duration(duration_minutes);
    let transfer_count = journey.transfer_count();
    let span_days = journey.arrival.div_euclid(1440) - base_day;
    let mut ride_minutes = 0;
    for leg in &journey.legs {
        ride_minutes += leg.arr_abs - leg.dep_abs;
    }
    let ride_text = format_duration(ride_minutes);
    let header_text = journey_header_text(
        &duration_text,
        span_days,
        transfer_count,
        journey.high_speed_legs,
        journey.city_legs.len(),
        &ride_text,
    );

    let mut lines = Vec::new();
    let mut previous_leg: Option<&crate::types::Leg> = None;
    for item in &journey.sequence {
        match item {
            SequenceItem::Leg(leg) => {
                if let Some(previous) = previous_leg {
                    let wait = leg.dep_abs - previous.arr_abs;
                    if wait > 0 {
                        lines.push(JourneyViewLine::Wait { minutes: wait });
                    }
                }
                let duration = leg.arr_abs - leg.dep_abs;
                lines.push(JourneyViewLine::Leg(JourneyLegLine {
                    train_code: leg.code.clone(),
                    service_date: leg.service_date.clone(),
                    from_station: data.station_name(leg.from_station).to_string(),
                    to_station: data.station_name(leg.to_station).to_string(),
                    depart_minutes: leg.dep_abs,
                    arrive_minutes: leg.arr_abs,
                    depart_text: format_hm_with_day(leg.dep_abs, base_day),
                    arrive_text: format_hm_with_day(leg.arr_abs, base_day),
                    duration_minutes: duration,
                    duration_text: format_duration(duration),
                    from_platform: data.platform(leg.code.as_str(), leg.from_station),
                    to_platform: data.platform(leg.code.as_str(), leg.to_station),
                }));
                previous_leg = Some(leg);
            }
            SequenceItem::City(city) => {
                lines.push(JourneyViewLine::City(JourneyCityLine {
                    from_station: data.station_name(city.from_station).to_string(),
                    to_station: data.station_name(city.to_station).to_string(),
                    start_minutes: city.start_abs,
                    end_minutes: city.end_abs,
                    start_text: format_hm_with_day(city.start_abs, base_day),
                    end_text: format_hm_with_day(city.end_abs, base_day),
                    minutes: city.minutes,
                    source: city.source,
                }));
            }
        }
    }

    let mut last_station = journey
        .legs
        .last()
        .map(|leg| leg.to_station)
        .unwrap_or(usize::MAX);
    if let Some(SequenceItem::City(city)) = journey.sequence.last() {
        last_station = city.to_station;
    }
    lines.push(JourneyViewLine::Arrive {
        station: data.station_name(last_station).to_string(),
        arrive_minutes: journey.arrival,
        arrive_text: format_hm_with_day(journey.arrival, base_day),
    });

    JourneyView {
        index: options.index.unwrap_or(1),
        signature: journey.signature(),
        header: JourneyViewHeader {
            text: header_text,
            duration_minutes,
            duration_text,
            span_days,
            transfer_count,
            high_speed_legs: journey.high_speed_legs,
            city_leg_count: journey.city_legs.len(),
            ride_minutes,
            ride_text,
        },
        lines,
        first_dep: journey.first_dep,
        arrival: journey.arrival,
        depart_text: format_hm_with_day(journey.first_dep, base_day),
        arrive_text: format_hm_with_day(journey.arrival, base_day),
        duration_minutes,
        transfer_count,
        high_speed_legs: journey.high_speed_legs,
        tight: options.tight,
    }
}

/// 单行文本适配器。
pub fn journey_view_line_text(line: &JourneyViewLine) -> String {
    match line {
        JourneyViewLine::Wait { minutes } => render_text(
            &JOURNEY_TEXT.line.wait,
            &[("minutes", &minutes.to_string())],
        ),
        JourneyViewLine::City(line) => {
            let source_note = if line.source == CityLinkSource::Official {
                JOURNEY_TEXT.line.city_official_note.as_str()
            } else {
                ""
            };
            render_text(
                &JOURNEY_TEXT.line.city,
                &[
                    ("fromStation", line.from_station.as_str()),
                    ("toStation", line.to_station.as_str()),
                    ("minutes", &line.minutes.to_string()),
                    ("sourceNote", source_note),
                ],
            )
        }
        JourneyViewLine::Arrive {
            station,
            arrive_text,
            ..
        } => render_text(
            &JOURNEY_TEXT.line.arrive,
            &[
                ("station", station.as_str()),
                ("arriveText", arrive_text.as_str()),
            ],
        ),
        JourneyViewLine::Leg(line) => {
            let from_platform_note = platform_text(&line.from_platform);
            let to_platform_note = platform_text(&line.to_platform);
            render_text(
                &JOURNEY_TEXT.line.leg,
                &[
                    ("fromStation", line.from_station.as_str()),
                    ("departText", line.depart_text.as_str()),
                    ("fromPlatformNote", from_platform_note.as_str()),
                    ("toStation", line.to_station.as_str()),
                    ("arriveText", line.arrive_text.as_str()),
                    ("toPlatformNote", to_platform_note.as_str()),
                    ("trainCode", line.train_code.as_str()),
                    ("durationText", line.duration_text.as_str()),
                ],
            )
        }
    }
}

fn platform_text(platform: &str) -> String {
    if platform.is_empty() {
        String::new()
    } else {
        render_text(&JOURNEY_TEXT.line.platform_note, &[("platform", platform)])
    }
}

pub fn journey_tight_transfer_text(tight: TightTransfer) -> String {
    render_text(
        &JOURNEY_TEXT.tight,
        &[
            ("gapMinutes", &tight.gap_minutes.to_string()),
            ("savedMinutes", &tight.saved_minutes.to_string()),
        ],
    )
}

/// 多行文本；`index` 为 true 时加“1）”前缀。
pub fn journey_view_text(view: &JourneyView, index: bool) -> String {
    let mut text = String::new();
    if index {
        text.push_str(&render_text(
            &JOURNEY_TEXT.view.index_prefix,
            &[("index", &view.index.to_string())],
        ));
    }
    text.push_str(&render_text(
        &JOURNEY_TEXT.view.header_line,
        &[("header", view.header.text.as_str())],
    ));
    if let Some(tight) = view.tight {
        let tight_text = journey_tight_transfer_text(tight);
        text.push_str(&render_text(
            &JOURNEY_TEXT.view.tight_line,
            &[("tight", tight_text.as_str())],
        ));
    }
    for line in &view.lines {
        let line_text = journey_view_line_text(line);
        text.push_str(&render_text(
            &JOURNEY_TEXT.view.line,
            &[("line", line_text.as_str())],
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{CityLeg, Leg};

    fn sample() -> (Journey, Timetable) {
        let mut data = Timetable::default();
        let jia = data.new_station("甲");
        let yi = data.new_station("乙");
        let bing = data.new_station("丙");
        let ding = data.new_station("丁");
        data.platforms.insert("G1\t甲".to_string(), "3".to_string());
        data.platforms.insert("G1\t乙".to_string(), "4".to_string());
        data.platforms.insert("D2\t丙".to_string(), "5".to_string());
        data.platforms.insert("D2\t丁".to_string(), "6".to_string());
        let first = Leg {
            train_id: 0,
            code: "G1".to_string(),
            from_station: jia,
            to_station: yi,
            dep_abs: 8 * 60,
            arr_abs: 10 * 60,
            service_date: "2026-12-05".to_string(),
        };
        let city = CityLeg {
            from_station: yi,
            to_station: bing,
            start_abs: 10 * 60,
            end_abs: 10 * 60 + 20,
            minutes: 20,
            source: CityLinkSource::Local,
        };
        let second = Leg {
            train_id: 1,
            code: "D2".to_string(),
            from_station: bing,
            to_station: ding,
            dep_abs: 10 * 60 + 30,
            arr_abs: 12 * 60,
            service_date: "2026-12-05".to_string(),
        };
        let journey = Journey {
            legs: vec![first.clone(), second.clone()],
            city_legs: vec![city.clone()],
            sequence: vec![
                SequenceItem::Leg(first),
                SequenceItem::City(city),
                SequenceItem::Leg(second),
            ],
            first_dep: 8 * 60,
            arrival: 12 * 60,
            high_speed_legs: 1,
        };
        (journey, data)
    }

    #[test]
    fn derives_header_wait_city_and_arrival_lines() {
        let (journey, data) = sample();
        let view = build_journey_view(
            &journey,
            &data,
            JourneyViewOptions {
                index: Some(3),
                tight: Some(TightTransfer {
                    gap_minutes: 10,
                    min_transfer_minutes: 15,
                    saved_minutes: 5,
                }),
                ..JourneyViewOptions::default()
            },
        );
        assert_eq!(view.index, 3);
        assert_eq!(
            view.header.text,
            "全程 4小时0分钟，换乘 1 次（其中高铁 1 段），同城接驳 1 段，车上约 3小时30分钟"
        );
        assert_eq!(view.header.ride_minutes, 210);
        assert_eq!(view.depart_text, "08:00");
        assert_eq!(view.arrive_text, "12:00");
        assert_eq!(
            view.lines
                .iter()
                .map(|line| match line {
                    JourneyViewLine::Leg(_) => "leg",
                    JourneyViewLine::City(_) => "city",
                    JourneyViewLine::Wait { .. } => "wait",
                    JourneyViewLine::Arrive { .. } => "arrive",
                })
                .collect::<Vec<_>>(),
            vec!["leg", "city", "wait", "leg", "arrive"]
        );
        assert_eq!(
            journey_view_line_text(&view.lines[0]),
            "甲 08:00 〔3站台〕 → 乙 10:00 〔4站台〕  G1（2小时0分钟）"
        );
        assert_eq!(
            journey_view_line_text(&view.lines[1]),
            "同城接驳 乙 → 丙  约 20 分钟"
        );
        assert_eq!(journey_view_line_text(&view.lines[2]), "等待 30 分钟");
        assert_eq!(
            journey_view_line_text(&view.lines[3]),
            "丙 10:30 〔5站台〕 → 丁 12:00 〔6站台〕  D2（1小时30分钟）"
        );
        assert_eq!(journey_view_line_text(&view.lines[4]), "到达 丁 12:00");
    }

    #[test]
    fn serializes_arrive_line_with_camel_case_fields() {
        let line = JourneyViewLine::Arrive {
            station: "丁".to_string(),
            arrive_minutes: 720,
            arrive_text: "12:00".to_string(),
        };
        let value = serde_json::to_value(line).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "kind": "arrive",
                "station": "丁",
                "arriveMinutes": 720,
                "arriveText": "12:00",
            })
        );
    }

    #[test]
    fn text_adapters_match_old_formatter_and_include_tight_line() {
        let (journey, data) = sample();
        let view = build_journey_view(&journey, &data, JourneyViewOptions::default());
        let text = journey_view_text(&view, false);
        assert!(text.contains(
            "全程 4小时0分钟，换乘 1 次（其中高铁 1 段），同城接驳 1 段，车上约 3小时30分钟\r\n"
        ));
        assert!(text.contains("    等待 30 分钟\r\n"));
        assert!(text.contains("    到达 丁 12:00\r\n"));
        assert!(journey_view_text(&view, true).starts_with("1）全程 "));

        let tight = build_journey_view(
            &journey,
            &data,
            JourneyViewOptions {
                tight: Some(TightTransfer {
                    gap_minutes: 10,
                    min_transfer_minutes: 15,
                    saved_minutes: 5,
                }),
                ..JourneyViewOptions::default()
            },
        );
        assert!(
            journey_view_text(&tight, false)
                .contains("    ⚡ 最短一次换乘 10 分钟（比最小换乘少 5 分钟，需抓紧）\r\n")
        );
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct GoldenCases {
        headers: Vec<GoldenHeaderCase>,
        views: Vec<GoldenViewCase>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct GoldenHeaderCase {
        name: String,
        input: GoldenHeaderInput,
        expected: String,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct GoldenHeaderInput {
        duration_text: String,
        span_days: i32,
        transfer_count: usize,
        high_speed_legs: usize,
        city_leg_count: usize,
        ride_text: String,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct GoldenViewCase {
        name: String,
        view: JourneyView,
        expected_lines: Vec<String>,
        expected_tight: Option<String>,
        expected_text: String,
        expected_indexed_text: String,
    }

    #[test]
    fn shared_text_fixture_matches_rust_renderers() {
        let cases: GoldenCases = serde_json::from_str(include_str!(
            "../../../packages/core/test/fixtures/journeyTextCases.json"
        ))
        .expect("golden text cases");

        for case in &cases.headers {
            let actual = journey_header_text(
                &case.input.duration_text,
                case.input.span_days,
                case.input.transfer_count,
                case.input.high_speed_legs,
                case.input.city_leg_count,
                &case.input.ride_text,
            );
            assert_eq!(actual, case.expected, "header case: {}", case.name);
        }

        for case in &cases.views {
            let actual_lines: Vec<String> =
                case.view.lines.iter().map(journey_view_line_text).collect();
            assert_eq!(
                actual_lines, case.expected_lines,
                "line case: {}",
                case.name
            );
            assert_eq!(
                case.view.tight.map(journey_tight_transfer_text),
                case.expected_tight,
                "tight case: {}",
                case.name
            );
            assert_eq!(
                journey_view_text(&case.view, false),
                case.expected_text,
                "text case: {}",
                case.name
            );
            assert_eq!(
                journey_view_text(&case.view, true),
                case.expected_indexed_text,
                "indexed text case: {}",
                case.name
            );
        }
    }
}
