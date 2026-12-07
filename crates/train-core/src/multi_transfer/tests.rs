use super::*;
use crate::seat_rules::SeatRules;
use crate::types::{CityLink, Stop, Timetable, Train};

fn add_station(data: &mut Timetable, name: &str) -> usize {
    data.new_station(name)
}

fn add_coord_station(data: &mut Timetable, name: &str, lat: f64, lon: f64) -> usize {
    let id = data.new_station(name);
    data.stations[id].has_coord = true;
    data.stations[id].lat = lat;
    data.stations[id].lon = lon;
    id
}

fn link_both(data: &mut Timetable, a: usize, b: usize, minutes: i32) {
    data.stations[a]
        .links
        .push(CityLink::new(b, minutes, CityLinkSource::Local, "", ""));
    data.stations[b]
        .links
        .push(CityLink::new(a, minutes, CityLinkSource::Local, "", ""));
}

fn add_train(data: &mut Timetable, code: &str, stops: &[(usize, i32, i32)]) {
    let rest = &code[1..];
    let digits = rest
        .chars()
        .take_while(|ch| ch.is_ascii_digit())
        .collect::<String>();
    data.trains.push(Train {
        code: code.to_string(),
        type_char: code.chars().next().unwrap(),
        stops: stops
            .iter()
            .map(|&(station, arr, dep)| Stop { station, arr, dep })
            .collect(),
        number_value: digits.parse().unwrap_or(0),
        tail: rest[digits.len()..].to_string(),
        service_date: String::new(),
        schedule_key: String::new(),
        train_no: String::new(),
        cancelled: false,
        group_id: 0,
    });
}

fn make_options() -> MultiOptions {
    MultiOptions {
        max_transfers: 1,
        min_transfers: 0,
        min_transfer_minutes: 10,
        max_total_minutes: 24 * 60,
        top_k: 10,
        beam_width: 200,
        max_expanded_states: 0,
        depart_earliest: 0,
        depart_latest: 1439,
        ..MultiOptions::default()
    }
}

fn codes(result: &MultiResult) -> Vec<String> {
    result
        .journeys
        .iter()
        .map(|journey| {
            journey
                .legs
                .iter()
                .map(|leg| leg.code.as_str())
                .collect::<Vec<_>>()
                .join("/")
        })
        .collect()
}

#[test]
fn departure_window_applies_to_the_first_leg() {
    let mut data = Timetable::default();
    let jia = add_station(&mut data, "甲");
    let yi = add_station(&mut data, "乙");
    let bing = add_station(&mut data, "丙");
    add_train(&mut data, "G1", &[(jia, 420, 420), (yi, 480, 480)]);
    add_train(&mut data, "G2", &[(jia, 490, 490), (yi, 550, 550)]);
    add_train(&mut data, "G3", &[(yi, 610, 610), (bing, 670, 670)]);

    let mut opt = make_options();
    opt.min_transfers = 1;
    opt.depart_earliest = 8 * 60 + 5;
    opt.depart_latest = 8 * 60 + 15;
    let hit = MultiTransferSearch::new(&data).search(jia, bing, &opt);
    assert!(!hit.journeys.is_empty());
    assert!(
        hit.journeys
            .iter()
            .all(|journey| (8 * 60 + 5..=8 * 60 + 15).contains(&journey.first_dep))
    );
    assert_eq!(codes(&hit), vec!["G2/G3"]);
}

#[test]
fn excludes_all_sleeper_legs() {
    let mut data = Timetable::default();
    let jia = add_station(&mut data, "甲");
    let yi = add_station(&mut data, "乙");
    let bing = add_station(&mut data, "丙");
    add_train(&mut data, "Z1", &[(jia, 480, 480), (yi, 600, 600)]);
    add_train(&mut data, "G1", &[(jia, 490, 490), (yi, 610, 610)]);
    add_train(&mut data, "G2", &[(yi, 700, 700), (bing, 800, 800)]);

    let mut opt = make_options();
    opt.min_transfers = 1;
    let baseline = MultiTransferSearch::new(&data).search(jia, bing, &opt);
    assert!(codes(&baseline).iter().any(|code| code == "Z1/G2"));

    opt.bed_rules = Some(SeatRules::from_text(""));
    opt.exclude_no_hard_seat = true;
    let filtered = MultiTransferSearch::new(&data).search(jia, bing, &opt);
    assert_eq!(codes(&filtered), vec!["G1/G2"]);
}

#[test]
fn same_city_at_start_only_when_enabled() {
    let mut data = Timetable::default();
    let jia = add_station(&mut data, "甲");
    let jia_east = add_station(&mut data, "甲东");
    let bing = add_station(&mut data, "丙");
    link_both(&mut data, jia, jia_east, 20);
    add_train(&mut data, "G1", &[(jia_east, 600, 600), (bing, 720, 720)]);

    let mut on = make_options();
    on.include_same_city_at_start = true;
    let hit = MultiTransferSearch::new(&data).search(jia, bing, &on);
    assert_eq!(hit.journeys.len(), 1);
    let journey = &hit.journeys[0];
    assert_eq!(journey.legs[0].code, "G1");
    assert_eq!(journey.city_legs.len(), 1);
    assert_eq!(journey.city_legs[0].from_station, jia);
    assert_eq!(journey.city_legs[0].to_station, jia_east);
    assert_eq!(journey.first_dep, 580);
    assert_eq!(journey.arrival, 720);
    assert_eq!(
        (journey.city_legs[0].start_abs, journey.city_legs[0].end_abs,),
        (580, 600)
    );

    let off = make_options();
    assert!(
        MultiTransferSearch::new(&data)
            .search(jia, bing, &off)
            .journeys
            .is_empty()
    );
}

#[test]
fn same_city_at_destination_accepts_station_without_city_leg() {
    let mut data = Timetable::default();
    let jia = add_station(&mut data, "甲");
    let bing = add_station(&mut data, "乙");
    let bing_east = add_station(&mut data, "乙东");
    link_both(&mut data, bing, bing_east, 40);
    add_train(&mut data, "G1", &[(jia, 600, 600), (bing_east, 720, 720)]);

    let mut on = make_options();
    on.include_same_city_at_destination = true;
    on.arrive_latest = 725;
    let hit = MultiTransferSearch::new(&data).search(jia, bing, &on);
    assert_eq!(hit.journeys.len(), 1);
    let journey = &hit.journeys[0];
    assert_eq!(journey.legs[0].code, "G1");
    assert!(journey.city_legs.is_empty());
    assert_eq!(journey.arrival, 720);

    let mut off = make_options();
    off.allow_same_city_transfer = false;
    off.arrive_latest = 725;
    assert!(
        MultiTransferSearch::new(&data)
            .search(jia, bing, &off)
            .journeys
            .is_empty()
    );
}

#[test]
fn mid_same_city_adds_transfer_reserve() {
    let mut data = Timetable::default();
    let jia = add_station(&mut data, "甲");
    let yi = add_station(&mut data, "乙");
    let yi_south = add_station(&mut data, "乙南");
    let bing = add_station(&mut data, "丙");
    link_both(&mut data, yi, yi_south, 30);
    add_train(&mut data, "G101", &[(jia, 480, 480), (yi, 600, 600)]);
    add_train(&mut data, "G102", &[(yi_south, 700, 700), (bing, 800, 800)]);

    let mut on = make_options();
    on.min_transfers = 1;
    let hit = MultiTransferSearch::new(&data).search(jia, bing, &on);
    assert_eq!(hit.journeys.len(), 1);
    let journey = &hit.journeys[0];
    assert_eq!(codes(&hit), vec!["G101/G102"]);
    let city = &journey.city_legs[0];
    assert_eq!(city.from_station, yi);
    assert_eq!(city.to_station, yi_south);
    assert_eq!(city.start_abs, 600);
    assert_eq!(city.end_abs, 640);
    assert_eq!(journey.legs[1].dep_abs, 700);

    let mut off = make_options();
    off.min_transfers = 1;
    off.allow_same_city_transfer = false;
    assert!(
        MultiTransferSearch::new(&data)
            .search(jia, bing, &off)
            .journeys
            .is_empty()
    );
}

#[test]
fn prunes_returning_to_visited_stations() {
    let mut data = Timetable::default();
    let jia = add_station(&mut data, "甲");
    let yi = add_station(&mut data, "乙");
    let bing = add_station(&mut data, "丙");
    let ding = add_station(&mut data, "丁");
    add_train(&mut data, "A1", &[(jia, 480, 480), (yi, 540, 540)]);
    add_train(&mut data, "A2", &[(yi, 560, 560), (jia, 620, 620)]);
    add_train(&mut data, "A3", &[(jia, 640, 640), (bing, 720, 720)]);
    add_train(&mut data, "A4", &[(bing, 740, 740), (ding, 800, 800)]);

    let mut opt = make_options();
    opt.max_transfers = 3;
    opt.min_transfers = 0;
    let out = MultiTransferSearch::new(&data).search(jia, ding, &opt);
    let codes = codes(&out);
    assert!(codes.contains(&"A3/A4".to_string()));
    assert!(!codes.iter().any(|code| code.split('/').any(|c| c == "A2")));
    assert!(
        out.journeys
            .iter()
            .all(|journey| journey.transfer_count() <= 1)
    );
}

#[test]
fn arrival_clock_and_next_day_windows() {
    let mut data = Timetable::default();
    let jia = add_station(&mut data, "甲");
    let bing = add_station(&mut data, "丙");
    add_train(&mut data, "G1", &[(jia, 480, 480), (bing, 700, 700)]);

    let mut late = make_options();
    late.arrive_latest = 600;
    assert!(
        MultiTransferSearch::new(&data)
            .search(jia, bing, &late)
            .journeys
            .is_empty()
    );
    let mut ok = make_options();
    ok.arrive_latest = 720;
    assert_eq!(
        MultiTransferSearch::new(&data)
            .search(jia, bing, &ok)
            .journeys
            .len(),
        1
    );

    let mut data = Timetable::default();
    let jia = add_station(&mut data, "甲");
    let bing = add_station(&mut data, "丙");
    add_train(&mut data, "G1", &[(jia, 900, 900), (bing, 1500, 1500)]);
    let mut before = make_options();
    before.arrive_latest = 120;
    before.arrive_next_day = true;
    assert_eq!(
        MultiTransferSearch::new(&data)
            .search(jia, bing, &before)
            .journeys
            .len(),
        1
    );
    let mut too_late = before.clone();
    too_late.arrive_latest = 30;
    assert!(
        MultiTransferSearch::new(&data)
            .search(jia, bing, &too_late)
            .journeys
            .is_empty()
    );
}

#[test]
fn max_arrival_days_uses_absolute_day() {
    let mut data = Timetable::default();
    let jia = add_station(&mut data, "甲");
    let bing = add_station(&mut data, "丙");
    add_train(&mut data, "G1", &[(jia, 900, 900), (bing, 1500, 1500)]);

    let mut zero = make_options();
    zero.max_arrival_days = 0;
    assert!(
        MultiTransferSearch::new(&data)
            .search(jia, bing, &zero)
            .journeys
            .is_empty()
    );
    let mut one = make_options();
    one.max_arrival_days = 1;
    assert_eq!(
        MultiTransferSearch::new(&data)
            .search(jia, bing, &one)
            .journeys
            .len(),
        1
    );
}

#[test]
fn overnight_wait_limit_and_hub_reservation() {
    let mut data = Timetable::default();
    let jia = add_station(&mut data, "甲");
    let yi = add_station(&mut data, "乙");
    let bing = add_station(&mut data, "丙");
    add_train(&mut data, "G1", &[(jia, 1200, 1200), (yi, 1320, 1320)]);
    add_train(&mut data, "G2", &[(yi, 1800, 1800), (bing, 1920, 1920)]);

    let mut closed = make_options();
    closed.min_transfers = 1;
    assert!(
        MultiTransferSearch::new(&data)
            .search(jia, bing, &closed)
            .journeys
            .is_empty()
    );
    let mut open = closed.clone();
    open.allow_overnight_transfer = true;
    open.max_total_minutes = 48 * 60;
    open.max_wait_minutes = 12 * 60;
    let result = MultiTransferSearch::new(&data).search(jia, bing, &open);
    assert_eq!(codes(&result), vec!["G1/G2"]);
    assert_eq!(result.journeys[0].legs[1].dep_abs, 1800);

    let mut data = Timetable::default();
    let jia = add_coord_station(&mut data, "甲", 10.0, 0.0);
    let hub = add_coord_station(&mut data, "乙", 0.01, 0.0);
    let dest = add_coord_station(&mut data, "丙", 0.0, 0.0);
    add_train(&mut data, "G1", &[(jia, 1200, 1200), (hub, 1300, 1300)]);
    add_train(&mut data, "G2", &[(hub, 1800, 1800), (dest, 1900, 1900)]);
    for index in 0..4 {
        let side = add_coord_station(&mut data, &format!("丁{index}"), 0.02, 0.0);
        add_train(
            &mut data,
            &format!("D{index}"),
            &[(jia, 600, 600), (side, 700, 700)],
        );
    }
    let mut opt = open.clone();
    opt.beam_width = 3;
    assert_eq!(
        MultiTransferSearch::new(&data)
            .search(jia, dest, &opt)
            .journeys
            .len(),
        1
    );
    let mut plain = opt.clone();
    plain.allow_overnight_transfer = false;
    assert!(
        MultiTransferSearch::new(&data)
            .search(jia, dest, &plain)
            .journeys
            .is_empty()
    );
}

#[test]
fn parses_bans_with_tail_suffixes() {
    let rules = parse_multi_bans(&["G1234A".to_string(), "K1-99".to_string()]);
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0].type_char, 'G');
    assert_eq!(rules[0].min, 1234);
    assert_eq!(rules[0].max, 1234);
    assert_eq!(rules[0].tail, "A");
    assert_eq!(rules[1].min, 1);
    assert_eq!(rules[1].max, 99);
    assert!(!rules[1].match_any);

    let mut data = Timetable::default();
    let jia = add_station(&mut data, "甲");
    let bing = add_station(&mut data, "丙");
    add_train(&mut data, "G1234A", &[(jia, 480, 480), (bing, 540, 540)]);
    add_train(&mut data, "G1234B", &[(jia, 600, 600), (bing, 660, 660)]);
    let mut opt = make_options();
    opt.banned = vec!["G1234A".to_string()];
    assert_eq!(
        codes(&MultiTransferSearch::new(&data).search(jia, bing, &opt)),
        vec!["G1234B"]
    );
}
