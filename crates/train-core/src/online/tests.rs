use super::parsing::parse_delay_text;
use super::*;
use crate::types::Stop;

fn seat(seat: &str, count: &str, price: Option<f64>, discount: Option<f64>) -> TicketSeat {
    TicketSeat {
        seat: seat.to_string(),
        count: count.to_string(),
        price,
        discount,
    }
}

fn availability(status: &str, items: Vec<TicketSeat>, message: Option<&str>) -> OnlineAvailability {
    OnlineAvailability {
        status: status.to_string(),
        from: None,
        to: None,
        reason: None,
        exchange: None,
        items,
        message: message.map(ToOwned::to_owned),
    }
}

#[test]
fn normalizes_train_codes_like_typescript() {
    assert_eq!(normalize_online_train_code(" g1 "), "G1");
    assert_eq!(normalize_online_train_code("K12345"), "K12345");
    assert_eq!(normalize_online_train_code("G123456"), "");
    assert_eq!(normalize_online_train_code("1G"), "");
    assert_eq!(normalize_online_train_code("G1A"), "");
    assert_eq!(normalize_online_train_code(""), "");
}

#[test]
fn validates_online_query_fields() {
    let query = parse_online_query("g531", "2026-12-05", "北京南", "上海虹桥").unwrap();
    assert_eq!(query.train, "G531");
    assert_eq!(
        parse_online_query("G531", "2026-02-31", "北京南", "上海虹桥").unwrap_err(),
        "date 需要 YYYY-MM-DD"
    );
    assert_eq!(
        parse_online_query("G531", "2026-12-05", "", "上海虹桥").unwrap_err(),
        "from 与 to 不能为空"
    );
    assert_eq!(
        parse_online_query("G531", "2026-12-05", "a".repeat(31).as_str(), "上海虹桥").unwrap_err(),
        "from 与 to 过长"
    );
    assert_eq!(
        parse_online_query("G531", "2026-12-05", "北京|南", "上海虹桥").unwrap_err(),
        "from 与 to 含非法字符"
    );
}

#[test]
fn dedupes_batch_queries_in_input_order() {
    let first = parse_online_query("G1", "2026-12-05", "北京南", "上海虹桥").unwrap();
    let second = parse_online_query("G2", "2026-12-05", "北京南", "上海虹桥").unwrap();
    let unique = dedupe_online_queries(&[first.clone(), second.clone(), first]);
    assert_eq!(
        unique,
        vec![
            parse_online_query("G1", "2026-12-05", "北京南", "上海虹桥").unwrap(),
            second
        ]
    );
}

#[test]
fn parses_batch_payload_and_dedupes_in_input_order() {
    let payload = serde_json::json!({
        "segments": [
            {"train": "g1", "date": "2026-12-05", "from": "北京南", "to": "上海虹桥"},
            {"train": "G2", "date": "2026-12-05", "from": "北京南", "to": "上海虹桥"},
            {"train": "G1", "date": "2026-12-05", "from": " 北京南 ", "to": "上海虹桥"},
        ]
    });
    assert_eq!(
        parse_online_batch_payload(&payload).unwrap(),
        vec![
            parse_online_query("G1", "2026-12-05", "北京南", "上海虹桥").unwrap(),
            parse_online_query("G2", "2026-12-05", "北京南", "上海虹桥").unwrap(),
        ]
    );
}

#[test]
fn rejects_invalid_batch_payloads_with_typescript_messages() {
    assert_eq!(
        parse_online_batch_payload(&serde_json::json!([])).unwrap_err(),
        "请求体需要 JSON 对象"
    );
    assert_eq!(
        parse_online_batch_payload(&serde_json::json!({})).unwrap_err(),
        "segments 需要非空数组"
    );
    assert_eq!(
        parse_online_batch_payload(&serde_json::json!({"segments": []})).unwrap_err(),
        "segments 需要非空数组"
    );
    assert_eq!(
        parse_online_batch_payload(&serde_json::json!({"segments": [1]})).unwrap_err(),
        "segments[0]: segment 需要对象"
    );
    assert_eq!(
        parse_online_batch_payload(&serde_json::json!({
            "segments": [{"train": 1, "date": "2026-12-05", "from": "北京南", "to": "上海虹桥"}]
        }))
        .unwrap_err(),
        "segments[0]: train 需要字符串"
    );
    assert_eq!(
        parse_online_batch_payload(&serde_json::json!({
            "segments": [{"train": "G1", "date": "2026-02-31", "from": "北京南", "to": "上海虹桥"}]
        }))
        .unwrap_err(),
        "segments[0]: date 需要 YYYY-MM-DD"
    );
}

#[test]
fn rejects_more_than_sixteen_unique_queries() {
    let seventeen = serde_json::json!({
        "segments": (1..=17).map(|index| serde_json::json!({
            "train": format!("G{index}"),
            "date": "2026-12-05",
            "from": "北京南",
            "to": "上海虹桥"
        })).collect::<Vec<_>>()
    });
    assert_eq!(
        parse_online_batch_payload(&seventeen).unwrap_err(),
        "segments 最多 16 个唯一区间"
    );
}

#[test]
fn accepts_duplicate_queries_beyond_the_unique_limit() {
    let payload = serde_json::json!({
        "segments": (0..20).map(|index| serde_json::json!({
            "train": format!("G{}", index % 16 + 1),
            "date": "2026-12-05",
            "from": "北京南",
            "to": "上海虹桥"
        })).collect::<Vec<_>>()
    });
    assert_eq!(parse_online_batch_payload(&payload).unwrap().len(), 16);
}

#[test]
fn applies_seat_stock_rules() {
    assert!(seat_available(&seat("二等座", "有", None, None)));
    assert!(seat_available(&seat("二等座", "充足", None, None)));
    assert!(seat_available(&seat("二等座", "12", None, None)));
    assert!(!seat_available(&seat("二等座", "0", None, None)));
    assert!(!seat_available(&seat("二等座", "", None, None)));
    assert!(!seat_available(&seat("二等座", "无", None, None)));
    assert!(!seat_available(&seat("二等座", "--", None, None)));
    assert!(!seat_available(&seat("二等座", "候补", None, None)));
}

#[test]
fn splits_stops_near_midpoint_with_day_offsets() {
    let stops = vec![
        OnlineSeatStop {
            station: "北京南".to_string(),
            day_offset: 0,
        },
        OnlineSeatStop {
            station: "廊坊".to_string(),
            day_offset: 0,
        },
        OnlineSeatStop {
            station: "济南西".to_string(),
            day_offset: 0,
        },
        OnlineSeatStop {
            station: "徐州东".to_string(),
            day_offset: 0,
        },
        OnlineSeatStop {
            station: "南京南".to_string(),
            day_offset: 1,
        },
        OnlineSeatStop {
            station: "上海虹桥".to_string(),
            day_offset: 1,
        },
    ];
    let candidates = split_stop_candidates(&stops, "北京南站", "上海虹桥", 3);
    assert_eq!(
        candidates
            .iter()
            .map(|stop| stop.station.as_str())
            .collect::<Vec<_>>(),
        vec!["济南西", "徐州东", "廊坊"]
    );
    assert_eq!(candidates[0].day_offset, 0);
    assert!(split_stop_candidates(&stops, "北京南", "廊坊", 3).is_empty());
    assert!(split_stop_candidates(&stops, "不存在", "上海虹桥", 3).is_empty());
    assert!(split_stop_candidates(&stops, "北京南", "上海虹桥", 0).is_empty());
}

#[test]
fn parses_stop_day_offsets() {
    assert_eq!(stop_day_offset("次日08:00"), 1);
    assert_eq!(stop_day_offset("第3天09:10"), 2);
    assert_eq!(stop_day_offset("第1天09:10"), 0);
    assert_eq!(stop_day_offset("08:00"), 0);
    assert_eq!(stop_day_offset(""), 0);
}

#[test]
fn formats_online_result_text() {
    let result = OnlineEnhancementResult {
        train: "G531".to_string(),
        date: "2026-12-05".to_string(),
        fetched_at: "2026-12-01T00:00:00.000Z".to_string(),
        availability: OnlineAvailability {
            status: "ok".to_string(),
            from: Some("北京南".to_string()),
            to: Some("上海虹桥".to_string()),
            reason: None,
            exchange: Some(true),
            items: vec![
                seat("二等座", "有", Some(553.0), Some(9.5)),
                seat("一等座", "3", Some(930.5), None),
            ],
            message: None,
        },
        punctuality: OnlinePunctuality {
            status: "ok".to_string(),
            delay_minutes: Some(0),
            expected_time: None,
            expected_kind: None,
            estimated: None,
            message: None,
        },
        warnings: vec![],
    };
    assert_eq!(
        format_online_result(&result),
        "G531 · 2026-12-05\n\
         余票：二等座 有 ¥553 9.5折 · 一等座 3 ¥930.5 · 可积分兑换\n\
         正晚点：正点\n"
    );
}

#[test]
fn formats_online_fallback_text() {
    let result = OnlineEnhancementResult {
        train: "G531".to_string(),
        date: "2026-12-05".to_string(),
        fetched_at: "2026-12-01T00:00:00.000Z".to_string(),
        availability: availability("unavailable", vec![], Some("该日期未查到本次列车余票信息")),
        punctuality: OnlinePunctuality {
            status: "ok".to_string(),
            delay_minutes: None,
            expected_time: Some("08:05".to_string()),
            expected_kind: Some("depart".to_string()),
            estimated: Some(true),
            message: None,
        },
        warnings: vec![],
    };
    assert_eq!(
        format_online_result(&result),
        "G531 · 2026-12-05\n\
         余票：该日期未查到本次列车余票信息\n\
         正晚点：预计 08:05 出发\n"
    );
}

#[test]
fn formats_seat_change_text() {
    let result = SeatChangeResult {
        train: "G531".to_string(),
        date: "2026-12-05".to_string(),
        from: "北京南".to_string(),
        to: "上海虹桥".to_string(),
        fetched_at: "2026-12-01T00:00:00.000Z".to_string(),
        status: "ok".to_string(),
        message: None,
        options: vec![SeatChangeOption {
            change_station: "南京南".to_string(),
            segments: vec![
                SeatChangeSegment {
                    train: "G531".to_string(),
                    date: "2026-12-05".to_string(),
                    from: "北京南".to_string(),
                    to: "南京南".to_string(),
                    availability: OnlineAvailability {
                        status: "ok".to_string(),
                        from: None,
                        to: None,
                        reason: None,
                        exchange: None,
                        items: vec![
                            seat("二等座", "有", Some(400.0), None),
                            seat("一等座", "0", Some(600.0), None),
                        ],
                        message: None,
                    },
                },
                SeatChangeSegment {
                    train: "G531".to_string(),
                    date: "2026-12-06".to_string(),
                    from: "南京南".to_string(),
                    to: "上海虹桥".to_string(),
                    availability: OnlineAvailability {
                        status: "ok".to_string(),
                        from: None,
                        to: None,
                        reason: None,
                        exchange: None,
                        items: vec![seat("二等座", "5", Some(150.0), None)],
                        message: None,
                    },
                },
            ],
            total_price: Some(550.0),
            warnings: vec![],
        }],
        warnings: vec![],
    };
    assert_eq!(
        format_seat_change_result(&result),
        "G531 · 2026-12-05\n\
         车内换座：南京南 · 合计 ¥550\n  \
         2026-12-05 北京南→南京南 G531 二等座 有 ¥400\n  \
         2026-12-06 南京南→上海虹桥 G531 二等座 5 ¥150\n\
         说明：同一列车分段购票，中途不下车；重联列车前后组可能不连通。\n"
    );
}

#[test]
fn parses_station_name_fixture_and_suffixes() {
    let table = parse_station_name_script(
        "var station_names ='@bjn|北京南|VNP|beijingnan|bjn|1@aoh|上海虹桥|AOH|shanghaihongqiao|shhq|2@bjp|北京|BJP|beijing|bj|3@shh|上海|SHH|shanghai|sh|4@zzn|郑州|ZZF|zhengzhou|zz|5';",
    );
    assert_eq!(table.len(), 5);
    assert_eq!(table.get("北京南").map(String::as_str), Some("VNP"));
    assert_eq!(table.get("郑州").map(String::as_str), Some("ZZF"));
    assert_eq!(find_station_code(&table, "北京南"), Some("VNP"));
    assert_eq!(find_station_code(&table, "北京南站"), Some("VNP"));
    assert_eq!(find_station_code(&table, "不存在"), None);
}

#[test]
fn parses_left_ticket_init_and_paths() {
    let html = include_str!("../../test/fixtures/12306/left_ticket_init.html");
    assert_eq!(
        parse_left_ticket_init(html).as_deref(),
        Some("leftTicket/queryG")
    );
    assert_eq!(parse_left_ticket_init("<html></html>"), None);
    assert_eq!(
        normalize_left_ticket_path(" /leftTicket/queryZ "),
        "leftTicket/queryZ"
    );
    assert_eq!(
        normalize_left_ticket_path("https://example.com/leftTicket/queryZ"),
        "leftTicket/queryG"
    );
    assert_eq!(
        normalize_left_ticket_path("leftTicket/queryG/extra"),
        "leftTicket/queryG"
    );
    assert_eq!(normalize_left_ticket_path(""), "leftTicket/queryG");
}

#[test]
fn parses_left_ticket_fixture_like_typescript() {
    let payload: serde_json::Value = serde_json::from_str(include_str!(
        "../../test/fixtures/12306/left_ticket_query.json"
    ))
    .unwrap();
    let parsed = parse_ticket_payload(&payload, "g531").unwrap().unwrap();
    assert_eq!(parsed.train, "G531");
    assert_eq!(parsed.train_no, "240000G53106");
    assert_eq!(parsed.from_code, "VNP");
    assert_eq!(parsed.to_code, "AOH");
    assert_eq!(parsed.from_station_no, "01");
    assert_eq!(parsed.to_station_no, "13");
    assert_eq!(parsed.seat_types, "9MOO");
    assert!(!parsed.exchange);
    assert_eq!(parsed.depart_time, "06:08");
    assert_eq!(parsed.arrive_time, "12:04");
    assert_eq!(
        parsed
            .seats
            .iter()
            .map(|item| (item.seat.as_str(), item.count.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("无座", "无"),
            ("二等座", "有"),
            ("一等座", "无"),
            ("商务座", "3"),
        ]
    );
    assert_eq!(
        parsed.discounts,
        vec![
            SeatDiscount {
                seat: "商务座".to_string(),
                discount: 6.3,
            },
            SeatDiscount {
                seat: "一等座".to_string(),
                discount: 6.6,
            },
            SeatDiscount {
                seat: "二等座".to_string(),
                discount: 6.3,
            },
            SeatDiscount {
                seat: "无座".to_string(),
                discount: 6.3,
            },
        ]
    );
    assert_eq!(parse_ticket_payload(&payload, "G999").unwrap(), None);
    assert_eq!(
        parse_ticket_payload(&serde_json::json!({}), "G531").unwrap_err(),
        "12306 余票接口没有返回 data.result"
    );
}

fn ticket_payload_for(train: &str, train_no: &str) -> serde_json::Value {
    let payload: serde_json::Value = serde_json::from_str(include_str!(
        "../../test/fixtures/12306/left_ticket_query.json"
    ))
    .unwrap();
    let row = payload["data"]["result"][0].as_str().unwrap();
    let mut fields = row.split('|').map(str::to_string).collect::<Vec<_>>();
    fields[2] = train_no.to_string();
    fields[3] = train.to_string();
    fields[29] = "17".to_string();
    serde_json::json!({ "data": { "result": [fields.join("|")] } })
}

#[test]
fn matches_dual_number_alias_in_both_directions() {
    let v232 = ticket_payload_for("V232", "800000V23200");
    let parsed = parse_ticket_payload_with_aliases(&v232, "V229", &["V232".to_string()])
        .unwrap()
        .unwrap();
    assert_eq!(parsed.train, "V232");
    assert_eq!(parsed.train_no, "800000V23200");
    assert!(
        parsed
            .seats
            .iter()
            .any(|seat| seat.seat == "硬座" && seat.count == "17")
    );

    let v229 = ticket_payload_for("V229", "800000V22900");
    let parsed = parse_ticket_payload_with_aliases(&v229, "V232", &["V229".to_string()])
        .unwrap()
        .unwrap();
    assert_eq!(parsed.train, "V229");
}

#[test]
fn picks_dual_number_alias_for_stops() {
    let mut timetable = Timetable::default();
    let from = timetable.new_station("茂名");
    let to = timetable.new_station("肇庆");
    timetable.trains.push(Train {
        code: "V232".to_string(),
        type_char: 'V',
        stops: vec![
            Stop {
                station: from,
                arr: 821,
                dep: 821,
            },
            Stop {
                station: to,
                arr: 1016,
                dep: 1016,
            },
        ],
        number_value: 232,
        tail: String::new(),
        service_date: "2026-12-10".to_string(),
        schedule_key: String::new(),
        train_no: String::new(),
        cancelled: false,
        group_id: 0,
    });

    let picked = pick_online_train_with_aliases(
        &timetable,
        "V229",
        &["V232".to_string()],
        "2026-12-10",
        "茂名",
        "肇庆",
    )
    .unwrap();
    assert_eq!(picked.code, "V232");
}

#[test]
fn rejects_short_left_ticket_rows_without_panicking() {
    let row = "a|b|c|G1|d|e|VNP|AOH|06:08|12:04|k|l|m|n|o|p|01|13|q|r|s|t|u|v|w|x|y|z|aa|bb|cc|dd|ee|ff|gg";
    let fields = row.split('|').take(34).collect::<Vec<_>>().join("|");
    assert!(parse_ticket_row(&fields).is_some());
    let short = "a|b|c|G1";
    assert!(parse_ticket_row(short).is_none());
}

#[test]
fn parses_ticket_prices_and_attaches_them() {
    let payload: serde_json::Value = serde_json::from_str(include_str!(
        "../../test/fixtures/12306/left_ticket_price.json"
    ))
    .unwrap();
    assert_eq!(
        parse_price_value(&serde_json::json!("¥1744.0")),
        Some(1744.0)
    );
    assert_eq!(parse_price_value(&serde_json::json!("17440")), Some(1744.0));
    assert_eq!(
        parse_price_value(&serde_json::json!("￥498.0")),
        Some(498.0)
    );
    assert_eq!(parse_price_value(&serde_json::json!("0")), None);
    assert_eq!(parse_price_value(&serde_json::json!("abc")), None);
    assert_eq!(parse_price_value(&serde_json::json!(-1)), None);

    let prices = parse_ticket_price_payload(&payload).unwrap();
    assert_eq!(
        prices,
        vec![
            TicketPrice {
                seat: "商务座".to_string(),
                price: 1744.0,
            },
            TicketPrice {
                seat: "一等座".to_string(),
                price: 836.0,
            },
            TicketPrice {
                seat: "二等座".to_string(),
                price: 498.0,
            },
            TicketPrice {
                seat: "无座".to_string(),
                price: 498.0,
            },
        ]
    );
    let mut items = vec![
        seat("二等座", "有", None, None),
        seat("商务座", "3", None, None),
        seat("硬座", "1", None, None),
    ];
    attach_prices(&mut items, &prices);
    assert_eq!(items[0].price, Some(498.0));
    assert_eq!(items[1].price, Some(1744.0));
    assert_eq!(items[2].price, None);
}

#[test]
fn parses_punctuality_fixture_and_text_forms() {
    let payload: serde_json::Value =
        serde_json::from_str(include_str!("../../test/fixtures/12306/train_status.json")).unwrap();
    let parsed = parse_train_status_payload(&payload);
    assert_eq!(parsed.status, "ok");
    assert_eq!(parsed.expected_time.as_deref(), Some("06:08"));
    assert_eq!(parsed.expected_kind.as_deref(), Some("depart"));
    assert_eq!(parsed.estimated, Some(true));
    assert_eq!(
        parse_delay_text("晚点 12 分").unwrap().delay_minutes,
        Some(12)
    );
    assert_eq!(
        parse_delay_text("晚点12分").unwrap().delay_minutes,
        Some(12)
    );
    assert_eq!(parse_delay_text("列车正点").unwrap().delay_minutes, Some(0));
    assert_eq!(
        parse_punctuality_value(&serde_json::json!(["查询失败", "晚点 3 分"])).delay_minutes,
        Some(3)
    );
    assert_eq!(
        parse_punctuality_value(&serde_json::json!({"lateMinutes": "5"})).delay_minutes,
        Some(5)
    );
    assert_eq!(
        parse_punctuality_value(&serde_json::json!("未查询到该车次"))
            .message
            .as_deref(),
        Some("未查询到该车次")
    );
    assert_eq!(
        parse_train_status_payload(&serde_json::json!({"status": false}))
            .message
            .as_deref(),
        Some("12306 正晚点接口拒绝了本次查询")
    );
}
