use super::*;
use crate::text::format_hm;
use crate::types::{CityLink, CityLinkSource, SequenceItem};
use std::collections::HashSet;

fn fixture() -> Timetable {
    let mut data = Timetable::default();
    data.parse_text(
        "离线数据版本：20261127\n\
         开行日期：2026/11/26\n\
         \n\
         G1\n\
         北京南\t06:30\t06:30\n\
         济南西\t08:00\t08:02\n\
         上海虹桥\t11:24\t11:24\n\
         \n\
         G2\n\
         北京南\t07:00\t07:00\n\
         南京南\t10:00\t10:02\n\
         上海虹桥\t12:10\t12:10\n\
         \n\
         G3\n\
         北京南\t22:30\t22:30\n\
         上海虹桥\t23:50\t23:50\n\
         \n\
         @cancelled\n\
         G4\n\
         北京南\t08:00\t08:00\n\
         上海虹桥\t12:00\t12:00\n\
         \n\
         D5\n\
         北京南\t09:00\t09:00\n\
         上海虹桥\t14:00\t14:00\n",
        "",
        0,
    );
    data
}

fn station(data: &Timetable, name: &str) -> usize {
    data.find_station(name).unwrap()
}

fn search(data: &Timetable, opt: &SearchOptions) -> Vec<Journey> {
    direct_search(
        data,
        station(data, "北京南"),
        station(data, "上海虹桥"),
        opt,
    )
}

fn run_search(data: &Timetable, from: &str, to: &str, opt: &SearchOptions) -> Vec<Journey> {
    super::search(data, station(data, from), station(data, to), opt)
}

fn link_both(data: &mut Timetable, from: &str, to: &str, minutes: i32) {
    let from_id = station(data, from);
    let to_id = station(data, to);
    data.stations[from_id]
        .links
        .push(CityLink::new(to_id, minutes, CityLinkSource::Local, "", ""));
    data.stations[to_id].links.push(CityLink::new(
        from_id,
        minutes,
        CityLinkSource::Local,
        "",
        "",
    ));
}

#[test]
fn resolves_station_suffixes() {
    let data = fixture();
    assert_eq!(
        resolve_station(&data, "北京南"),
        data.find_station("北京南")
    );
    assert_eq!(
        resolve_station(&data, "北京南站"),
        data.find_station("北京南")
    );
    assert_eq!(resolve_station(&data, "不存在"), None);
}

#[test]
fn filters_cancelled_trains_and_types() {
    let data = fixture();
    let opt = SearchOptions {
        allowed_types: ['G'].into_iter().collect(),
        ..SearchOptions::default()
    };
    let journeys = search(&data, &opt);
    let codes: Vec<&str> = journeys
        .iter()
        .map(|journey| journey.legs[0].code.as_str())
        .collect();
    assert_eq!(codes, vec!["G3", "G1", "G2"]);
    assert!(journeys.iter().all(|journey| journey.legs[0].code != "G4"));
}

#[test]
fn sorts_by_duration_then_later_departure() {
    let data = fixture();
    let journeys = search(&data, &SearchOptions::default());
    let codes: Vec<&str> = journeys
        .iter()
        .map(|journey| journey.legs[0].code.as_str())
        .collect();
    assert_eq!(codes, vec!["G3", "G1", "D5", "G2"]);
    assert_eq!(journeys[0].duration(), 80);
    assert_eq!(journeys[0].transfer_count(), 0);
}

#[test]
fn applies_departure_and_arrival_windows() {
    let data = fixture();
    let opt = SearchOptions {
        depart_earliest: 6 * 60 + 45,
        ..SearchOptions::default()
    };
    let journeys = search(&data, &opt);
    assert!(journeys.iter().all(|journey| journey.first_dep >= 7 * 60));

    let opt = SearchOptions {
        arrive_latest: 12 * 60,
        ..SearchOptions::default()
    };
    let journeys = search(&data, &opt);
    assert_eq!(journeys.len(), 1);
    assert_eq!(journeys[0].legs[0].code, "G1");
}

#[test]
fn next_day_arrival_requires_next_day() {
    let mut data = Timetable::default();
    data.parse_text(
        "开行日期：2026/11/26\n\
         G6\n\
         北京南\t20:00\t20:00\n\
         上海虹桥\t01:00\t01:00\n",
        "",
        0,
    );
    data.assign_groups();
    let opt = SearchOptions {
        depart_earliest: 20 * 60,
        arrive_latest: 2 * 60,
        arrive_next_day: true,
        ..SearchOptions::default()
    };
    let journeys = search(&data, &opt);
    assert_eq!(journeys.len(), 1);
    assert_eq!(journeys[0].legs[0].code, "G6");
    assert_eq!(journeys[0].arrival_day_offset(), 1);
}

#[test]
fn dominance_respects_arrival_window() {
    // 当天到达的 G3 不满足“次日到达”，不能淘汰次日到达的 G6。
    let mut data = Timetable::default();
    data.parse_text(
        "开行日期：2026/11/26\n\
         G3\n\
         北京南\t22:30\t22:30\n\
         上海虹桥\t23:50\t23:50\n\
         \n\
         G6\n\
         北京南\t20:00\t20:00\n\
         上海虹桥\t01:00\t01:00\n",
        "",
        0,
    );
    let opt = SearchOptions {
        depart_earliest: 20 * 60,
        arrive_latest: 2 * 60,
        arrive_next_day: true,
        ..SearchOptions::default()
    };
    let journeys = search(&data, &opt);
    assert_eq!(journeys.len(), 1);
    assert_eq!(journeys[0].legs[0].code, "G6");
}

#[test]
fn max_arrival_days_uses_absolute_day_index() {
    let mut data = fixture();
    data.parse_text(
        "开行日期：2026/11/26\n\
         G7\n\
         北京南\t20:00\t20:00\n\
         上海虹桥\t01:00\t01:00\n",
        "",
        0,
    );
    let opt = SearchOptions {
        depart_earliest: 20 * 60,
        arrive_latest: 2 * 60,
        max_arrival_days: 0,
        ..SearchOptions::default()
    };
    let journeys = search(&data, &opt);
    assert!(journeys.is_empty());
}

#[test]
fn deduplicates_repeated_destination_stops() {
    let mut data = Timetable::default();
    data.parse_text(
        "开行日期：2026/11/26\n\
         G8\n\
         北京南\t06:00\t06:00\n\
         天津\t07:00\t07:10\n\
         北京南\t08:00\t08:10\n\
         天津\t09:00\t09:00\n",
        "",
        0,
    );
    let journeys = direct_search(
        &data,
        station(&data, "北京南"),
        station(&data, "天津"),
        &SearchOptions::default(),
    );
    assert_eq!(journeys.len(), 1);
    assert_eq!(journeys[0].arrival, 7 * 60);
}

#[test]
fn dominance_keeps_earlier_arrival_and_later_departure() {
    let mut data = Timetable::default();
    data.parse_text(
        "开行日期：2026/11/26\n\
         G1\n\
         北京南\t06:00\t06:00\n\
         上海虹桥\t10:00\t10:00\n\
         \n\
         G2\n\
         北京南\t06:10\t06:10\n\
         上海虹桥\t09:50\t09:50\n",
        "",
        0,
    );
    let journeys = direct_search(
        &data,
        station(&data, "北京南"),
        station(&data, "上海虹桥"),
        &SearchOptions::default(),
    );
    assert_eq!(journeys.len(), 1);
    assert_eq!(journeys[0].legs[0].code, "G2");
}

#[test]
fn finds_one_transfer_journey() {
    let mut data = Timetable::default();
    data.parse_text(
        "开行日期：2026/11/26\n\
         G1\n\
         北京南\t06:00\t06:00\n\
         济南西\t07:30\t07:30\n\
         \n\
         G2\n\
         济南西\t08:00\t08:00\n\
         上海虹桥\t11:00\t11:00\n\
         \n\
         G3\n\
         北京南\t09:00\t09:00\n\
         上海虹桥\t13:00\t13:00\n",
        "",
        0,
    );
    data.assign_groups();
    let opt = SearchOptions {
        max_transfers: 1,
        min_transfer_minutes: 15,
        ..SearchOptions::default()
    };
    let journeys = super::search(
        &data,
        station(&data, "北京南"),
        station(&data, "上海虹桥"),
        &opt,
    );
    assert_eq!(journeys.len(), 2);
    assert_eq!(journeys[0].legs[0].code, "G3");
    assert_eq!(journeys[1].transfer_count(), 1);
    assert_eq!(
        journeys[1]
            .legs
            .iter()
            .map(|leg| leg.code.as_str())
            .collect::<Vec<_>>(),
        vec!["G1", "G2"]
    );
    assert_eq!(journeys[1].duration(), 300);
}

#[test]
fn terminal_labels_are_not_capped() {
    // 终点候选只受 top_k 限制；“到达更晚但全程更快”的车不能被丢弃。
    let mut text = String::from("开行日期：2026/11/26\n");
    for index in 0..12 {
        let depart = format_hm(6 * 60 + index);
        let arrive = format_hm(10 * 60 + index);
        text.push_str(&format!(
            "G{}\n北京南\t{depart}\t{depart}\n上海虹桥\t{arrive}\t{arrive}\n\n",
            index + 1
        ));
    }
    text.push_str("G13\n北京南\t06:30\t06:30\n上海虹桥\t10:20\t10:20\n");

    let mut data = Timetable::default();
    data.parse_text(&text, "", 0);
    let journeys = direct_search(
        &data,
        station(&data, "北京南"),
        station(&data, "上海虹桥"),
        &SearchOptions::default(),
    );
    assert_eq!(journeys.len(), 13);
    assert!(journeys.iter().any(|journey| journey.legs[0].code == "G13"));
    assert_eq!(journeys[0].duration(), 230);
}

#[test]
fn max_labels_caps_intermediate_station() {
    let mut text = String::from("开行日期：2026/11/26\n");
    for index in 0..14 {
        let depart = format_hm(6 * 60 + index * 10);
        let arrive = format_hm(7 * 60 + index * 10);
        text.push_str(&format!(
            "G{}\n甲\t{depart}\t{depart}\n乙\t{arrive}\t{arrive}\n\n",
            index + 100
        ));
        let transfer_depart = format_hm(7 * 60 + 5 + index * 10);
        let transfer_arrive = format_hm(12 * 60 + index * 5);
        text.push_str(&format!(
            "G{}\n乙\t{transfer_depart}\t{transfer_depart}\n丙\t{transfer_arrive}\t{transfer_arrive}\n\n",
            index + 200
        ));
    }

    let mut data = Timetable::default();
    data.parse_text(&text, "", 0);
    data.assign_groups();
    let base = SearchOptions {
        max_transfers: 1,
        min_transfer_minutes: 5,
        ..SearchOptions::default()
    };

    let limited = SearchOptions {
        max_labels: 3,
        ..base.clone()
    };
    let journeys = super::search(&data, station(&data, "甲"), station(&data, "丙"), &limited);
    assert_eq!(journeys.len(), 3);

    let unlimited = SearchOptions {
        max_labels: 50,
        ..base
    };
    let journeys = super::search(
        &data,
        station(&data, "甲"),
        station(&data, "丙"),
        &unlimited,
    );
    assert_eq!(journeys.len(), 14);
}

#[test]
fn same_city_start_boards_at_linked_station() {
    let mut data = Timetable::default();
    data.parse_text(
        "开行日期：2026/11/26\n\
         G1\n\
         甲东\t10:00\t10:00\n\
         丙\t12:00\t12:00\n",
        "",
        0,
    );
    data.assign_groups();
    data.new_station("甲");
    link_both(&mut data, "甲", "甲东", 20);

    let on = SearchOptions {
        include_same_city_at_start: true,
        ..SearchOptions::default()
    };
    let journeys = run_search(&data, "甲", "丙", &on);
    assert_eq!(journeys.len(), 1);
    let journey = &journeys[0];
    assert_eq!(journey.legs[0].code, "G1");
    assert_eq!(journey.city_legs.len(), 1);
    assert_eq!(
        (
            journey.city_legs[0].from_station,
            journey.city_legs[0].to_station,
            journey.city_legs[0].minutes,
        ),
        (station(&data, "甲"), station(&data, "甲东"), 20)
    );
    assert_eq!(journey.sequence.len(), 2);
    assert!(matches!(journey.sequence[0], SequenceItem::City(_)));
    assert_eq!(journey.first_dep, 580);
    assert_eq!(journey.arrival, 720);
    assert_eq!(
        (journey.city_legs[0].start_abs, journey.city_legs[0].end_abs,),
        (580, 600)
    );

    let journeys = run_search(&data, "甲", "丙", &SearchOptions::default());
    assert!(journeys.is_empty());
}

#[test]
fn same_city_destination_accepts_linked_station_without_city_leg() {
    let mut data = Timetable::default();
    data.parse_text(
        "开行日期：2026/11/26\n\
         G1\n\
         甲\t10:00\t10:00\n\
         乙东\t12:00\t12:00\n",
        "",
        0,
    );
    data.assign_groups();
    data.new_station("乙");
    link_both(&mut data, "乙", "乙东", 40);

    let on = SearchOptions {
        include_same_city_at_destination: true,
        arrive_latest: 725,
        ..SearchOptions::default()
    };
    let journeys = run_search(&data, "甲", "乙", &on);
    assert_eq!(journeys.len(), 1);
    let journey = &journeys[0];
    assert_eq!(journey.legs[0].code, "G1");
    assert!(journey.city_legs.is_empty());
    assert_eq!(journey.sequence.len(), 1);
    assert_eq!(journey.arrival, 720);

    let off = SearchOptions {
        allow_same_city_transfer: false,
        arrive_latest: 725,
        ..SearchOptions::default()
    };
    assert!(run_search(&data, "甲", "乙", &off).is_empty());
}

#[test]
fn same_city_transfer_adds_link_and_reserve_minutes() {
    let mut data = Timetable::default();
    data.parse_text(
        "开行日期：2026/11/26\n\
         G101\n\
         甲\t08:00\t08:00\n\
         乙\t10:00\t10:00\n\
         \n\
         G102\n\
         乙南\t11:40\t11:40\n\
         丙\t13:20\t13:20\n",
        "",
        0,
    );
    data.assign_groups();
    link_both(&mut data, "乙", "乙南", 30);

    let on = SearchOptions {
        max_transfers: 1,
        min_transfer_minutes: 10,
        ..SearchOptions::default()
    };
    let journeys = run_search(&data, "甲", "丙", &on);
    assert_eq!(journeys.len(), 1);
    let journey = &journeys[0];
    assert_eq!(
        journey
            .legs
            .iter()
            .map(|leg| leg.code.as_str())
            .collect::<Vec<_>>(),
        vec!["G101", "G102"]
    );
    assert_eq!(journey.city_legs.len(), 1);
    let city = &journey.city_legs[0];
    assert_eq!((city.start_abs, city.end_abs, city.minutes), (600, 640, 30));
    assert_eq!(journey.legs[1].dep_abs, 700);
    assert_eq!(journey.sequence.len(), 3);
    assert!(matches!(journey.sequence[1], SequenceItem::City(_)));

    let off = SearchOptions {
        max_transfers: 1,
        min_transfer_minutes: 10,
        allow_same_city_transfer: false,
        ..SearchOptions::default()
    };
    assert!(run_search(&data, "甲", "丙", &off).is_empty());
}

#[test]
fn prunes_journeys_that_return_to_a_visited_station() {
    let mut data = Timetable::default();
    data.parse_text(
        "开行日期：2026/11/26\n\
         A1\n\
         甲\t08:00\t08:00\n\
         乙\t09:00\t09:00\n\
         \n\
         A2\n\
         乙\t09:20\t09:20\n\
         甲\t10:20\t10:20\n\
         \n\
         A3\n\
         甲\t10:40\t10:40\n\
         丙\t12:00\t12:00\n\
         \n\
         A4\n\
         丙\t12:20\t12:20\n\
         丁\t13:20\t13:20\n",
        "",
        0,
    );
    data.assign_groups();
    let opt = SearchOptions {
        max_transfers: 3,
        min_transfer_minutes: 0,
        allowed_types: HashSet::new(),
        ..SearchOptions::default()
    };
    let journeys = run_search(&data, "甲", "丁", &opt);
    let codes: Vec<String> = journeys
        .iter()
        .map(|journey| {
            journey
                .legs
                .iter()
                .map(|leg| leg.code.as_str())
                .collect::<Vec<_>>()
                .join("/")
        })
        .collect();
    assert!(codes.iter().any(|code| code == "A3/A4"));
    assert!(
        codes
            .iter()
            .all(|code| !code.split('/').any(|part| part == "A2"))
    );
}

#[test]
fn must_pass_station_filters_completed_journeys() {
    let mut data = Timetable::default();
    data.parse_text(
        "开行日期：2026/11/26\n\
         G1\n\
         甲\t08:00\t08:00\n\
         乙\t09:00\t09:00\n\
         \n\
         G2\n\
         乙\t09:30\t09:30\n\
         丙\t10:30\t10:30\n\
         \n\
         G3\n\
         甲\t11:00\t11:00\n\
         丙\t12:30\t12:30\n",
        "",
        0,
    );
    data.assign_groups();
    let opt = SearchOptions {
        max_transfers: 1,
        min_transfer_minutes: 10,
        must_pass_stations: vec![station(&data, "乙")],
        ..SearchOptions::default()
    };
    let journeys = run_search(&data, "甲", "丙", &opt);
    assert_eq!(journeys.len(), 1);
    assert_eq!(journeys[0].legs.len(), 2);
    assert_eq!(
        journeys[0]
            .legs
            .iter()
            .map(|leg| leg.code.as_str())
            .collect::<Vec<_>>(),
        vec!["G1", "G2"]
    );
}

#[test]
fn restricts_transfers_to_listed_stations() {
    let mut data = Timetable::default();
    data.parse_text(
        "开行日期：2026/11/26\n\
         G1\n\
         甲\t06:00\t06:00\n\
         乙\t07:00\t07:00\n\
         \n\
         G2\n\
         乙\t07:30\t07:30\n\
         丙\t09:00\t09:00\n\
         \n\
         H1\n\
         甲\t06:00\t06:00\n\
         丁\t07:00\t07:00\n\
         \n\
         H2\n\
         丁\t07:30\t07:30\n\
         丙\t09:00\t09:00\n",
        "",
        0,
    );
    data.assign_groups();
    let opt = SearchOptions {
        max_transfers: 1,
        min_transfer_minutes: 10,
        restrict_transfers: true,
        transfer_stations: [station(&data, "乙")].into_iter().collect(),
        ..SearchOptions::default()
    };
    let journeys = run_search(&data, "甲", "丙", &opt);
    assert_eq!(journeys.len(), 1);
    assert_eq!(
        journeys[0]
            .legs
            .iter()
            .map(|leg| leg.code.as_str())
            .collect::<Vec<_>>(),
        vec!["G1", "G2"]
    );
}

#[test]
fn bans_train_number_ranges() {
    let data = fixture();
    let opt = SearchOptions {
        banned: vec!["G1-G3".to_string()],
        ..SearchOptions::default()
    };
    let journeys = search(&data, &opt);
    let codes: Vec<&str> = journeys
        .iter()
        .map(|journey| journey.legs[0].code.as_str())
        .collect();
    assert_eq!(codes, vec!["D5"]);
}

#[test]
fn bans_schedule_key_for_one_service_date() {
    let data = fixture();
    let key = crate::service_calendar::schedule_key("G2", "2026-11-26");
    let opt = SearchOptions {
        banned_schedules: [key].into_iter().collect(),
        ..SearchOptions::default()
    };
    let journeys = search(&data, &opt);
    assert!(journeys.iter().all(|journey| journey.legs[0].code != "G2"));
}

fn set_fixture() -> Timetable {
    let mut data = Timetable::default();
    data.parse_text(
        "离线数据版本：20261201\n\
         开行日期：2026/12/01\n\
         \n\
         G11\n\
         北京南\t06:00\t06:00\n\
         上海虹桥\t10:00\t10:00\n\
         \n\
         G12\n\
         天津南\t06:10\t06:10\n\
         上海虹桥\t10:10\t10:10\n\
         \n\
         G13\n\
         北京南\t06:20\t06:20\n\
         杭州东\t10:20\t10:20\n\
         \n\
         G14\n\
         天津南\t06:30\t06:30\n\
         杭州东\t10:30\t10:30\n",
        "",
        0,
    );
    data
}

#[test]
fn set_search_covers_all_origin_and_destination_candidates() {
    let data = set_fixture();
    let origins = [station(&data, "北京南"), station(&data, "天津南")];
    let destinations = [station(&data, "上海虹桥"), station(&data, "杭州东")];
    let result =
        super::search_set_with_stats(&data, &origins, &destinations, &SearchOptions::default());
    assert_eq!(result.stats, "候选 4 条");
    assert_eq!(result.journeys.len(), 4);
    for origin in origins {
        for destination in destinations {
            assert!(
                result
                    .journeys
                    .iter()
                    .any(|journey| journey.legs[0].from_station == origin
                        && journey.legs.last().unwrap().to_station == destination),
                "缺少 {origin} -> {destination} 方案"
            );
        }
    }
}

#[test]
fn set_search_single_station_matches_existing_search() {
    let data = fixture();
    let from = station(&data, "北京南");
    let to = station(&data, "上海虹桥");
    let opt = SearchOptions::default();
    let single = super::search_with_stats(&data, from, to, &opt);
    let set = super::search_set_with_stats(&data, &[from], &[to], &opt);
    let signatures = |result: &SearchResult| {
        result
            .journeys
            .iter()
            .map(|journey| journey.signature())
            .collect::<Vec<_>>()
    };
    assert_eq!(signatures(&single), signatures(&set));
    assert_eq!(single.stats, set.stats);
}

#[test]
fn set_search_allows_another_origin_as_destination() {
    let data = set_fixture();
    let beijing = station(&data, "北京南");
    let shanghai = station(&data, "上海虹桥");
    let result = super::search_set_with_stats(
        &data,
        &[beijing, shanghai],
        &[shanghai],
        &SearchOptions::default(),
    );
    assert_eq!(result.stats, "候选 1 条");
    assert_eq!(result.journeys.len(), 1);
    let journey = &result.journeys[0];
    assert_eq!(journey.legs[0].from_station, beijing);
    assert_eq!(journey.legs.last().unwrap().to_station, shanghai);
}

#[test]
fn set_search_report_matches_serial_and_parallel() {
    let data = set_fixture();
    let origins = [station(&data, "北京南"), station(&data, "天津南")];
    let destinations = [station(&data, "上海虹桥"), station(&data, "杭州东")];
    let opt = SearchOptions::default();
    let parallel = super::search_set_with_report(
        &data,
        &origins,
        &destinations,
        &opt,
        SearchSetExecution::Parallel,
    );
    let serial = super::search_set_with_report(
        &data,
        &origins,
        &destinations,
        &opt,
        SearchSetExecution::Serial,
    );
    let signatures = |result: &SearchResult| {
        result
            .journeys
            .iter()
            .map(|journey| journey.signature())
            .collect::<Vec<_>>()
    };
    assert_eq!(signatures(&parallel.result), signatures(&serial.result));
    assert_eq!(parallel.result.stats, serial.result.stats);
    assert_eq!(parallel.origins.len(), origins.len());
    assert_eq!(serial.origins.len(), origins.len());
    for run in &parallel.origins {
        assert!(origins.contains(&run.origin));
        assert_eq!(run.journeys, 2);
        assert!(run.expand + run.assemble <= run.elapsed);
        assert!(run.expand + run.assemble > std::time::Duration::ZERO);
    }
    assert_eq!(
        serial
            .origins
            .iter()
            .map(|run| run.candidates)
            .sum::<usize>(),
        4
    );
}

#[test]
fn set_search_report_keeps_one_timing_for_single_origin() {
    let data = fixture();
    let from = station(&data, "北京南");
    let to = station(&data, "上海虹桥");
    let report = super::search_set_with_report(
        &data,
        &[from],
        &[to],
        &SearchOptions::default(),
        SearchSetExecution::Parallel,
    );
    assert_eq!(report.origins.len(), 1);
    assert_eq!(report.origins[0].origin, from);
    assert_eq!(report.result.journeys.len(), report.origins[0].journeys);
}
