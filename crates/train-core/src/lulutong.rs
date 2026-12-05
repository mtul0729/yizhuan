//! 路路通离线时刻表解析与导出。
//!
//! 核心只接收已经读取好的索引、规则、分桶与停运字节；版本检查、下载、
//! 解包和 SQLite 写入由平台外壳负责。解析、日期规则、停运标记、排序与
//! 文本格式与 TypeScript `LuLuTongUpdater` 保持一致。

use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::civil::Date;

use crate::service_calendar::base_code;
use crate::text::split_lines;

/// 车型展示顺序；未知车型排在最后。
pub const TYPE_ORDER: [char; 12] = ['X', 'G', 'T', 'D', 'C', 'S', 'K', 'L', 'Z', 'N', 'V', 'Y'];

/// 石港城际补站清单；`update_station_files` 按同名顺序取坐标。
pub const SHI_GANG_NAMES: [&str; 11] = [
    "衡水北",
    "武邑",
    "阜城南",
    "交河",
    "泊头西",
    "文庙",
    "沧州西",
    "沧州东",
    "黄骅新",
    "渤海新区西",
    "渤海新区",
];

pub const SHI_GANG_COORDS: [(f64, f64); 11] = [
    (115.675406, 37.745191),
    (115.887600, 37.799000),
    (116.144700, 37.869300),
    (116.300600, 38.019600),
    (116.520000, 38.060000),
    (116.660000, 38.080000),
    (116.845581, 38.310215),
    (116.960000, 38.305000),
    (117.330000, 38.370000),
    (117.550000, 38.290000),
    (117.750000, 38.270000),
];

/// 路路通解析出的单趟车；字段与 TypeScript `TimetableRecord` 对齐。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimetableRecord {
    /// 路路通训练索引；`-1` 表示 12306 在线补录，不参与停运表匹配。
    pub train_index: i64,
    pub display_name: String,
    pub type_char: char,
    pub type_rank: usize,
    pub number_value: i64,
    pub tail: String,
    pub station_lines: Vec<String>,
    pub cancelled: bool,
}

impl TimetableRecord {
    pub fn new(train_index: i64, display_name: &str, station_lines: Vec<String>) -> Self {
        let code = display_name;
        let type_char = code.chars().next().unwrap_or('N');
        let type_rank = TYPE_ORDER
            .iter()
            .position(|item| *item == type_char)
            .unwrap_or(TYPE_ORDER.len());
        let (number_value, tail) = split_train_number(code);
        Self {
            train_index,
            display_name: code.to_string(),
            type_char,
            type_rank,
            number_value,
            tail,
            station_lines,
            cancelled: false,
        }
    }
}

/// 一条停运区间；`kind` 与路路通 `sch.dat` 一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CancellationRule {
    pub kind: u8,
    pub from: i64,
    pub to: i64,
}

/// 站点文件合并结果；文件写入仍由外壳完成。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StationFileUpdate {
    pub list_text: String,
    pub coord_text: String,
    pub added: usize,
    pub missing_coord: usize,
}

/// 读取 2 字节大端计数 + 逐项 2 字节大端长度的 UTF-8 索引文件。
pub fn read_index_file(bytes: &[u8]) -> Vec<String> {
    if bytes.len() < 2 {
        return Vec::new();
    }
    let count = usize::from(u16::from_be_bytes([bytes[0], bytes[1]]));
    let mut items = Vec::new();
    let mut offset = 2;
    for _ in 0..count {
        if offset + 2 > bytes.len() {
            break;
        }
        let len = usize::from(u16::from_be_bytes([bytes[offset], bytes[offset + 1]]));
        offset += 2;
        if offset + len > bytes.len() {
            break;
        }
        items.push(String::from_utf8_lossy(&bytes[offset..offset + len]).into_owned());
        offset += len;
    }
    items
}

/// 规则文件按行去空白；空行不占规则下标。
pub fn read_rule_file(text: &str) -> Vec<String> {
    split_lines(text)
        .into_iter()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .collect()
}

/// 解析按文件名数字排序的所有 `t*.dat` 分桶。
pub fn parse_all_buckets(
    buckets: &BTreeMap<u32, Vec<u8>>,
    date: Date,
    train_names: &[String],
    station_names: &[String],
    rules: &[String],
) -> Vec<TimetableRecord> {
    let mut results = Vec::new();
    for bytes in buckets.values() {
        parse_bucket(bytes, date, train_names, station_names, rules, &mut results);
    }
    results
}

fn parse_bucket(
    bytes: &[u8],
    date: Date,
    train_names: &[String],
    station_names: &[String],
    rules: &[String],
    results: &mut Vec<TimetableRecord>,
) {
    let mut offset = 0;
    while offset + 16 < bytes.len() {
        let train_index = read_u16_be255(bytes, offset);
        let station_count = read_u16_be255(bytes, offset + 15);
        let payload_length = 15 + usize::from(station_count) * 7;
        let total = 2 + payload_length;
        if payload_length <= 15 || offset + total > bytes.len() {
            break;
        }
        let payload = offset + 2;
        let start_int = read_u32_base128(bytes, payload + 3);
        let end_int = read_u32_base128(bytes, payload + 7);
        let rule_index = read_u16_be255(bytes, payload + 11);
        let start_date = try_parse_date(start_int);
        let end_date = try_parse_date(end_int);
        if let (Some(start_date), Some(end_date)) = (start_date, end_date)
            && rule_runs_on_date(start_date, end_date, date, rule_index, rules)
        {
            let train_name = train_names
                .get(usize::from(train_index))
                .map(String::as_str)
                .unwrap_or("");
            let display_names = expand_train_display_names(train_name);
            if !display_names.is_empty() {
                let mut stop_lines = Vec::new();
                for index in 0..station_count {
                    let station_offset = payload + 15 + usize::from(index) * 7;
                    if station_offset + 6 >= bytes.len() {
                        break;
                    }
                    let station_index = read_u16_be255(bytes, station_offset);
                    let arr_hour = bytes[station_offset + 2];
                    let arr_minute = bytes[station_offset + 3];
                    let stop = bytes[station_offset + 4];
                    let Some(station_name) = station_names.get(usize::from(station_index)) else {
                        continue;
                    };
                    if station_name.is_empty() {
                        continue;
                    }
                    let dep_total =
                        i32::from(arr_hour) * 60 + i32::from(arr_minute) + i32::from(stop);
                    let dep_hour = (dep_total / 60) % 24;
                    let dep_minute = dep_total % 60;
                    if arr_hour > 23 || arr_minute > 59 {
                        continue;
                    }
                    stop_lines.push(format!(
                        "{station_name}\t{}\t{}",
                        hm(arr_hour.into(), arr_minute.into()),
                        hm(dep_hour, dep_minute)
                    ));
                }
                for display_name in display_names {
                    results.push(TimetableRecord::new(
                        i64::from(train_index),
                        &display_name,
                        stop_lines.clone(),
                    ));
                }
            }
        }
        offset += total;
    }
}

fn read_u16_be255(bytes: &[u8], offset: usize) -> u16 {
    u16::from(bytes[offset]) * 255 + u16::from(bytes[offset + 1])
}

fn read_u32_base128(bytes: &[u8], offset: usize) -> u32 {
    u32::from(bytes[offset])
        + u32::from(bytes[offset + 1]) * 128
        + u32::from(bytes[offset + 2]) * 16_384
        + u32::from(bytes[offset + 3]) * 2_097_152
}

fn read_date128(bytes: &[u8], offset: usize) -> i64 {
    i64::from(bytes[offset])
        + i64::from(bytes[offset + 1]) * 128
        + i64::from(bytes[offset + 2]) * 16_384
        + i64::from(bytes[offset + 3]) * 2_097_152
}

/// 索引里的日期是 `yyyymmdd` 数字；非法范围或非法日历日返回 `None`。
pub fn try_parse_date(value: u32) -> Option<Date> {
    if value <= 19_000_101 || value >= 30_000_101 {
        return None;
    }
    let text = value.to_string();
    if text.len() != 8 {
        return None;
    }
    let year = text[0..4].parse::<i16>().ok()?;
    let month = text[4..6].parse::<i8>().ok()?;
    let day = text[6..8].parse::<i8>().ok()?;
    Date::new(year, month, day).ok()
}

/// 规则文件每行为 `<周期> <位图>`；周期 `<= 0` 按 1 天处理。
pub fn rule_runs_on_date(
    start: Date,
    end: Date,
    target: Date,
    rule_index: u16,
    rules: &[String],
) -> bool {
    if target < start || target > end {
        return false;
    }
    let Some(rule) = rules.get(usize::from(rule_index)) else {
        return true;
    };
    let parts: Vec<&str> = rule
        .split([' ', '\t'])
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() < 2 {
        return true;
    }
    let (Ok(period_number), Ok(mask)) = (parts[0].parse::<f64>(), parts[1].parse::<f64>()) else {
        return true;
    };
    if !period_number.is_finite() || !mask.is_finite() {
        return true;
    }
    let period = if period_number <= 0.0 {
        1.0
    } else {
        period_number
    };
    let Ok(days) = start.until(target) else {
        return false;
    };
    let mut bit = (days.get_days() as f64) % period;
    if bit < 0.0 {
        bit += period;
    }
    let divisor = 2f64.powi(bit as i32);
    (mask / divisor).floor() % 2.0 != 0.0
}

fn hm(hour: i32, minute: i32) -> String {
    format!("{hour:02}:{minute:02}")
}

/// 展开 `G1/G2` 这类合并车次名，按出现顺序去重。
pub fn expand_train_display_names(train_name: &str) -> Vec<String> {
    let mut names = Vec::new();
    if train_name.is_empty() {
        return names;
    }
    for part in train_name.split('/') {
        let item = base_code(part);
        if item.is_empty() || names.contains(&item) {
            continue;
        }
        names.push(item);
    }
    names
}

/// 解析 `sch.dat` 停运表；车身站号 `16384` 表示整趟车。
///
/// 与 TypeScript 一致：读到截断记录时返回已经解析的部分。
pub fn read_cancellations(bytes: &[u8]) -> HashMap<u16, Vec<CancellationRule>> {
    let mut result: HashMap<u16, Vec<CancellationRule>> = HashMap::new();
    let mut offset = 0;
    while offset + 4 <= bytes.len() {
        let train = u16::from(bytes[offset]) * 255 + u16::from(bytes[offset + 1]);
        let station = u16::from(bytes[offset + 2]) * 255 + u16::from(bytes[offset + 3]);
        offset += 4;
        if offset >= bytes.len() {
            break;
        }
        let count = bytes[offset];
        offset += 1;
        for _ in 0..count {
            if offset + 9 > bytes.len() {
                return result;
            }
            let kind = bytes[offset];
            offset += 1;
            let from = read_date128(bytes, offset);
            let to = read_date128(bytes, offset + 4);
            offset += 8;
            if kind == 0 {
                offset += 3;
            }
            if station == 16384 {
                result
                    .entry(train)
                    .or_default()
                    .push(CancellationRule { kind, from, to });
            }
        }
    }
    result
}

/// 按 12306 日期切换规则决定停运：`0=恢复, 1=停运, 2=不改变`。
///
/// 同日多条记录的最终状态由状态机决定；只有最终状态为 `1` 才标记停运。
pub fn mark_cancelled(
    records: &mut [TimetableRecord],
    date: Date,
    cancellations: &HashMap<u16, Vec<CancellationRule>>,
) -> Vec<String> {
    let day =
        i64::from(date.year()) * 10_000 + i64::from(date.month()) * 100 + i64::from(date.day());
    let mut codes = Vec::new();
    let mut seen = HashSet::new();
    for record in records.iter_mut() {
        let Ok(train_index) = u16::try_from(record.train_index) else {
            continue;
        };
        let Some(rules) = cancellations.get(&train_index) else {
            continue;
        };
        let mut state: i8 = -1;
        for rule in rules {
            if day < rule.from || day > rule.to {
                continue;
            }
            match (state, rule.kind) {
                (-1, 0 | 1) => state = rule.kind as i8,
                (0, 1) => state = 1,
                (1, 2) => state = 2,
                (2, 0) => state = 0,
                _ => {}
            }
        }
        if state != 1 {
            continue;
        }
        record.cancelled = true;
        for part in record.display_name.split('/') {
            let code = base_code(part);
            if code.is_empty() || !seen.insert(code.clone()) {
                continue;
            }
            codes.push(code);
        }
    }
    codes
}

fn split_train_number(code: &str) -> (i64, String) {
    let bytes = code.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_uppercase() {
        let mut end = 1;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        if end > 1 {
            let number = code[1..end]
                .parse::<i64>()
                .unwrap_or(i64::MAX)
                .min(2_147_483_647);
            return (number, code[end..].to_string());
        }
    }
    (i64::MAX, code.to_string())
}

/// 生成主表与日期快照共用的时刻表文本；会按导出顺序就地排序。
pub fn build_timetable_text(date: Date, version: &str, records: &mut [TimetableRecord]) -> String {
    records.sort_by(|left, right| {
        left.type_rank
            .cmp(&right.type_rank)
            .then(left.number_value.cmp(&right.number_value))
            .then_with(|| left.tail.cmp(&right.tail))
            .then_with(|| left.display_name.cmp(&right.display_name))
            .then(left.train_index.cmp(&right.train_index))
    });

    let mut counts: HashMap<char, usize> = HashMap::new();
    for record in records.iter() {
        *counts.entry(record.type_char).or_default() += 1;
    }
    let mut parts = Vec::new();
    for type_char in TYPE_ORDER {
        if let Some(count) = counts.get(&type_char) {
            parts.push(format!("{type_char}有{count}趟"));
        }
    }
    let other: usize = counts
        .iter()
        .filter(|(type_char, _)| !TYPE_ORDER.contains(type_char))
        .map(|(_, count)| *count)
        .sum();
    if other > 0 {
        parts.push(format!("其他有{other}趟"));
    }

    let mut lines = vec![
        "此文件由 列车中转查询v3.2 根据 LuLuTong 离线时刻表生成，并按 12306 当日车次清单补录临客"
            .to_string(),
        format!("离线数据版本：{version}"),
        format!("开行日期：{}", slash_date(date)),
        format!(
            "本日，全国列车{}，共计{}趟。",
            parts.join("，"),
            records.len()
        ),
        "没有车型字母的车次，导出时统一加字母 N 开头。".to_string(),
        "时刻仅显示 HH:mm，不额外标注跨日信息。".to_string(),
        "车次与车次之间使用空行分隔。".to_string(),
        String::new(),
    ];
    for record in records.iter() {
        if record.cancelled {
            lines.push("@cancelled".to_string());
        }
        lines.push(record.display_name.clone());
        lines.extend(record.station_lines.iter().cloned());
        lines.push(String::new());
    }
    join_lines(&lines)
}

fn slash_date(date: Date) -> String {
    format!("{}/{:02}/{:02}", date.year(), date.month(), date.day())
}

fn join_lines(lines: &[String]) -> String {
    let mut out = String::new();
    for line in lines {
        out.push_str(line);
        out.push_str("\r\n");
    }
    out
}

/// 主表车次计数：独立车次行或 1–5 位数字行，含 tab 的停站行不计。
pub fn count_timetable_file_trains(text: &str) -> usize {
    split_lines(text)
        .iter()
        .filter(|line| {
            let line = line.trim();
            !line.is_empty()
                && !line.contains('\t')
                && (is_train_code_line(line) || is_short_number(line))
        })
        .count()
}

fn is_train_code_line(line: &str) -> bool {
    let mut segments = line.split('/');
    let Some(first) = segments.next() else {
        return false;
    };
    if !is_ascii_train_segment(first) {
        return false;
    }
    segments.all(is_ascii_train_segment)
}

fn is_ascii_train_segment(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|ch| ch.is_ascii_alphabetic())
        && chars.all(|ch| ch.is_ascii_alphanumeric())
}

fn is_short_number(text: &str) -> bool {
    (1..=5).contains(&text.len()) && text.chars().all(|ch| ch.is_ascii_digit())
}

/// 远端版本号比较；非数字版本按字符串比较。
pub fn is_newer_version(remote: &str, local: &str) -> bool {
    if local.is_empty() {
        return !remote.is_empty();
    }
    if remote.is_empty() {
        return false;
    }
    match (remote.parse::<f64>(), local.parse::<f64>()) {
        (Ok(remote), Ok(local)) if remote.is_finite() && local.is_finite() => remote > local,
        _ => remote > local,
    }
}

/// 生成 `车次双编号.txt`；时间戳由外壳传入，便于确定性对照。
pub fn build_dual_numbers_text(version: &str, train_names: &[String], timestamp: &str) -> String {
    let mut pairs: Vec<[String; 2]> = Vec::new();
    let mut seen = HashSet::new();
    let mut skipped = Vec::new();
    for name in train_names {
        if name.is_empty() || !name.contains('/') {
            continue;
        }
        let names = expand_train_display_names(name);
        if names.len() != 2 {
            skipped.push(name.clone());
            continue;
        }
        let left = to_dual_code(&names[0]);
        let right = to_dual_code(&names[1]);
        if left == right || !seen.insert(format!("{left}|{right}")) {
            continue;
        }
        pairs.push([left, right]);
    }
    pairs.sort_by(|left, right| left[1].cmp(&right[1]).then_with(|| left[0].cmp(&right[0])));

    let mut lines = vec![
        timestamp.to_string(),
        "列车朝向北京行驶时（从支线到干线）称为上行，编号通常为偶数车次，".to_string(),
        "列车背向北京行驶时（从干线到支线）称为下行，编号通常为奇数车次。".to_string(),
        "因此，有些列车会双编号。".to_string(),
        "本文件由 列车中转查询v3.2 根据 LuLuTong 离线时刻表自动生成，记录了全国有哪些车次是双编号的。".to_string(),
        format!("离线数据版本：{version}"),
        format!("本次共写入 {} 组双编号车次。", pairs.len()),
        "每行2个车次之间以tab键分隔，允许有任意个空行。".to_string(),
        "像 C15/C18 这样的合并车次名，也会拆分后写入本文件。".to_string(),
    ];
    if !skipped.is_empty() {
        skipped.sort();
        lines.push(format!(
            "以下多编号车次因超过2个编号，未按双编号格式写入：{}",
            skipped.join("，")
        ));
    }
    lines.push(String::new());
    for pair in pairs {
        lines.push(format!("{}\t{}", pair[0], pair[1]));
    }
    join_lines(&lines)
}

fn to_dual_code(name: &str) -> String {
    let bytes = name.as_bytes();
    if bytes.first().is_some_and(u8::is_ascii_uppercase) {
        let end = bytes[1..]
            .iter()
            .position(|byte| !byte.is_ascii_digit())
            .map_or(bytes.len(), |position| position + 1);
        if end > 1 {
            return name[..end].to_string();
        }
    }
    name.to_string()
}

/// 合并站点清单与经纬度；只返回新文本和计数，写文件由外壳负责。
pub fn update_station_files(
    records: &[TimetableRecord],
    add_shi_gang: bool,
    list_text: &str,
    coord_text: &str,
) -> StationFileUpdate {
    let mut added = 0;
    let mut missing_coord = 0;
    let mut names: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    for line in split_lines(list_text) {
        let name = line.trim();
        if name.is_empty() || !seen.insert(name.to_string()) {
            continue;
        }
        names.push(name.to_string());
    }

    let mut coords: HashMap<String, String> = HashMap::new();
    let mut coord_order: Vec<String> = Vec::new();
    for line in split_lines(coord_text) {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 2 {
            continue;
        }
        let name = parts[0].trim();
        let value = parts[1].trim();
        if name.is_empty() || name == "火车站名" || coords.contains_key(name) {
            continue;
        }
        coords.insert(name.to_string(), value.to_string());
        coord_order.push(name.to_string());
    }

    if add_shi_gang {
        for (index, name) in SHI_GANG_NAMES.iter().enumerate() {
            if seen.insert((*name).to_string()) {
                names.push((*name).to_string());
                added += 1;
            }
            if !coords.contains_key(*name) {
                let (lon, lat) = SHI_GANG_COORDS[index];
                coords.insert((*name).to_string(), format!("{lon:.12},{lat:.12}"));
                coord_order.push((*name).to_string());
            }
        }
    }

    for record in records {
        for line in &record.station_lines {
            let Some((name, _)) = line.split_once('\t') else {
                continue;
            };
            let name = name.trim();
            if name.is_empty() || !seen.insert(name.to_string()) {
                continue;
            }
            names.push(name.to_string());
            added += 1;
        }
    }

    for name in &names {
        if coords.contains_key(name) {
            continue;
        }
        if let Some(index) = SHI_GANG_NAMES.iter().position(|item| *item == name) {
            let (lon, lat) = SHI_GANG_COORDS[index];
            coords.insert(name.clone(), format!("{lon:.12},{lat:.12}"));
            coord_order.push(name.clone());
        } else {
            missing_coord += 1;
        }
    }

    let mut out_lines = vec!["火车站名\t经纬度".to_string()];
    for name in &coord_order {
        if let Some(value) = coords.get(name) {
            out_lines.push(format!("{name}\t{value}"));
        }
    }
    StationFileUpdate {
        list_text: join_lines(&names),
        coord_text: join_lines(&out_lines),
        added,
        missing_coord,
    }
}

#[cfg(test)]
mod tests;
