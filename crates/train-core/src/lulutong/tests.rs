use super::*;

fn date(year: i16, month: i8, day: i8) -> Date {
    Date::new(year, month, day).unwrap()
}

fn index_file(names: &[&str]) -> Vec<u8> {
    let mut bytes = (names.len() as u16).to_be_bytes().to_vec();
    for name in names {
        bytes.extend((name.len() as u16).to_be_bytes());
        bytes.extend(name.as_bytes());
    }
    bytes
}

fn put_u16_be255(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset] = (value / 255) as u8;
    bytes[offset + 1] = (value % 255) as u8;
}

fn put_u32_base128(bytes: &mut [u8], offset: usize, value: u32) {
    let mut rest = value;
    for index in 0..4 {
        bytes[offset + index] = (rest % 128) as u8;
        rest /= 128;
    }
}

/// 构造一趟两站车：索引 0，日期 2026-11-01 → 2026-11-30，规则 0。
fn bucket_fixture(stations: &[(u16, u8, u8, u8)]) -> Vec<u8> {
    let payload_length = 15 + stations.len() * 7;
    let mut bytes = vec![0u8; 2 + payload_length];
    put_u16_be255(&mut bytes, 0, 0);
    put_u32_base128(&mut bytes, 5, 20_261_101);
    put_u32_base128(&mut bytes, 9, 20_261_130);
    put_u16_be255(&mut bytes, 13, 0);
    put_u16_be255(&mut bytes, 15, stations.len() as u16);
    for (index, (station, hour, minute, stop)) in stations.iter().enumerate() {
        let offset = 17 + index * 7;
        put_u16_be255(&mut bytes, offset, *station);
        bytes[offset + 2] = *hour;
        bytes[offset + 3] = *minute;
        bytes[offset + 4] = *stop;
    }
    bytes
}

#[test]
fn reads_index_and_rule_files() {
    let bytes = index_file(&["G1/G2", "D3"]);
    assert_eq!(read_index_file(&bytes), vec!["G1/G2", "D3"]);
    assert!(read_index_file(&[0]).is_empty());
    assert_eq!(
        read_rule_file("\u{feff}1 1\r\n\r\n 2 3 \n"),
        vec!["1 1", "2 3"]
    );
}

#[test]
fn expands_merged_train_names_in_order() {
    assert_eq!(
        expand_train_display_names("G1/G1B/G2/"),
        vec!["G1".to_string(), "G2".to_string()]
    );
    assert!(expand_train_display_names("").is_empty());
}

#[test]
fn parses_bucket_into_records_per_display_name() {
    let buckets = BTreeMap::from([(0, bucket_fixture(&[(0, 8, 0, 3), (1, 9, 30, 0)]))]);
    let records = parse_all_buckets(
        &buckets,
        date(2026, 11, 1),
        &["G1/G2".to_string()],
        &["甲站".to_string(), "乙站".to_string()],
        &["1 1".to_string()],
    );
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].display_name, "G1");
    assert_eq!(
        records[0].station_lines,
        vec!["甲站\t08:00\t08:03", "乙站\t09:30\t09:30"]
    );
    assert_eq!(records[1].display_name, "G2");
    assert_eq!(records[1].number_value, 2);
}

#[test]
fn applies_period_mask_and_range() {
    let start = date(2026, 11, 1);
    let end = date(2026, 11, 30);
    let rules = vec!["2 2".to_string()];
    assert!(!rule_runs_on_date(start, end, date(2026, 11, 3), 0, &rules));
    assert!(rule_runs_on_date(start, end, date(2026, 11, 4), 0, &rules));
    assert!(!rule_runs_on_date(start, end, date(2026, 12, 1), 0, &rules));
    assert!(rule_runs_on_date(start, end, date(2026, 11, 3), 9, &rules));
    assert!(rule_runs_on_date(
        start,
        end,
        date(2026, 11, 3),
        0,
        &["bad".to_string()]
    ));
}

#[test]
fn parses_cancellations_and_marks_only_stopped() {
    let mut sch = vec![0u8; 4];
    put_u16_be255(&mut sch, 0, 0);
    put_u16_be255(&mut sch, 2, 16_384);
    sch.push(1);
    sch.push(1);
    let mut from = vec![0u8; 8];
    put_u32_base128(&mut from, 0, 20_261_101);
    put_u32_base128(&mut from, 4, 20_261_130);
    sch.extend(from);
    let cancellations = read_cancellations(&sch);
    assert_eq!(
        cancellations.get(&0),
        Some(&vec![CancellationRule {
            kind: 1,
            from: 20_261_101,
            to: 20_261_130,
        }])
    );
    let mut records = vec![
        TimetableRecord::new(0, "G1/G2", Vec::new()),
        TimetableRecord::new(1, "D3", Vec::new()),
    ];
    let codes = mark_cancelled(&mut records, date(2026, 11, 10), &cancellations);
    assert_eq!(codes, vec!["G1".to_string(), "G2".to_string()]);
    assert!(records[0].cancelled);
    assert!(!records[1].cancelled);
}

#[test]
fn cancellation_state_machine_handles_restore_and_hold() {
    let cancellations = HashMap::from([(
        0,
        vec![
            CancellationRule {
                kind: 1,
                from: 20_261_101,
                to: 20_261_130,
            },
            CancellationRule {
                kind: 2,
                from: 20_261_105,
                to: 20_261_130,
            },
            CancellationRule {
                kind: 0,
                from: 20_261_106,
                to: 20_261_130,
            },
        ],
    )]);
    let mut records = vec![TimetableRecord::new(0, "G1", Vec::new())];
    assert_eq!(
        mark_cancelled(&mut records, date(2026, 11, 4), &cancellations),
        vec!["G1".to_string()]
    );
    assert!(records[0].cancelled);
    records[0].cancelled = false;
    assert!(mark_cancelled(&mut records, date(2026, 11, 5), &cancellations).is_empty());
    assert!(!records[0].cancelled);
    records[0].cancelled = false;
    assert!(mark_cancelled(&mut records, date(2026, 11, 6), &cancellations).is_empty());
    assert!(!records[0].cancelled);
}

#[test]
fn builds_sorted_timetable_text_with_cancelled_marker() {
    let mut records = vec![
        TimetableRecord::new(1, "K9", vec!["甲站\t08:00\t08:00".to_string()]),
        TimetableRecord::new(0, "G10", vec!["乙站\t09:00\t09:00".to_string()]),
    ];
    records[0].cancelled = true;
    let text = build_timetable_text(date(2026, 11, 7), "20261205", &mut records);
    assert_eq!(records[0].display_name, "G10");
    assert!(text.starts_with(
        "此文件由 列车中转查询v3.2 根据 LuLuTong 离线时刻表生成，并按 12306 当日车次清单补录临客\r\n离线数据版本：20261205\r\n开行日期：2026/11/07\r\n"
    ));
    assert!(text.contains("本日，全国列车G有1趟，K有1趟，共计2趟。\r\n"));
    assert!(text.contains("@cancelled\r\nK9\r\n"));
    assert!(text.ends_with("\r\n"));
}

#[test]
fn compares_versions_numerically_or_lexically() {
    assert!(is_newer_version("20261205", "20261201"));
    assert!(!is_newer_version("20261201", "20261205"));
    assert!(is_newer_version("v2", "v1"));
    assert!(!is_newer_version("", "20261201"));
    assert!(is_newer_version("20261201", ""));
}

#[test]
fn counts_timetable_file_train_lines() {
    let text = "G1\r\n停站\t08:00\t08:00\r\nD2/G2\r\n12345\r\n123456\r\nK3A\r\n";
    assert_eq!(count_timetable_file_trains(text), 4);
}

#[test]
fn merges_station_files_and_fills_shi_gang_coords() {
    let records = vec![TimetableRecord::new(
        0,
        "G1",
        vec![
            "甲站\t08:00\t08:00".to_string(),
            "衡水北\t09:00\t09:00".to_string(),
        ],
    )];
    let known: HashSet<String> = ["甲站", "乙站"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let update = update_station_files(
        &records,
        true,
        "火车站名\t经纬度\n甲站\t1,2\n",
        &known,
    );
    assert_eq!(update.added, 1);
    assert_eq!(update.missing_coord, 0);
    assert!(
        update
            .coord_text
            .contains("衡水北\t115.675406000000,37.745191000000")
    );
    assert!(update.coord_text.contains("甲站\t1,2"));
}

#[test]
fn builds_dual_number_text_with_skips() {
    let text = build_dual_numbers_text(
        "20261205",
        &[
            "G1/G2".to_string(),
            "C15/C18".to_string(),
            "D1/D2/D3".to_string(),
            "K9".to_string(),
        ],
        "2026/12/01 10:00:00",
    );
    assert!(text.starts_with("2026/12/01 10:00:00\r\n"));
    assert!(text.contains("本次共写入 2 组双编号车次。\r\n"));
    assert!(text.contains("C15\tC18\r\nG1\tG2\r\n"));
    assert!(text.contains("以下多编号车次因超过2个编号，未按双编号格式写入：D1/D2/D3\r\n"));
}
