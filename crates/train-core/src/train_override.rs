//! 按车次覆盖：单趟补全或校正以文本块保存，读取整日正文时合并。
//!
//! 覆盖块沿用快照正文格式，合并只替换同车次块或把缺失车次追加到末尾；
//! 整日正文的 revision 与逐车状态不受影响。

use std::collections::{HashMap, HashSet};

use crate::service_calendar::base_code;
use crate::snapshot_identity::{is_train_code_line, station_key_of};

/// 与 TypeScript `TrainOverrideLike` 对齐的最小输入。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainOverride {
    pub train_code: String,
    pub text: String,
}

impl TrainOverride {
    pub fn new(train_code: &str, text: &str) -> Self {
        Self {
            train_code: train_code.to_string(),
            text: text.to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TrainBlock {
    start: usize,
    end: usize,
}

/// 覆盖块与整日正文使用同一套换行：去掉 BOM、统一 LF、去掉首尾空行。
pub fn normalize_train_block(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<&str> = normalized.split('\n').collect();
    while lines.first().is_some_and(|line| line.trim().is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

fn is_metadata_line(line: &str) -> bool {
    let text = line.trim();
    if text == "@cancelled" {
        return true;
    }
    let Some(rest) = text.strip_prefix("@train_no") else {
        return false;
    };
    rest.is_empty()
        || rest.starts_with('=')
        || rest.starts_with(':')
        || rest.starts_with('：')
        || rest.chars().next().is_some_and(char::is_whitespace)
}

/// 扫描车次块。块从车次行前紧邻的元数据行开始，到下一块起点为止。
fn scan_blocks(lines: &[String]) -> Vec<(String, TrainBlock)> {
    let mut blocks: Vec<(String, TrainBlock)> = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if !is_train_code_line(line) {
            continue;
        }
        let mut start = index;
        while start > 0 && is_metadata_line(&lines[start - 1]) {
            start -= 1;
        }
        blocks.push((
            base_code(line),
            TrainBlock {
                start,
                end: lines.len(),
            },
        ));
    }
    for index in 0..blocks.len().saturating_sub(1) {
        blocks[index].1.end = blocks[index + 1].1.start;
    }
    blocks
}

fn trim_block_end(lines: &[String], block: TrainBlock) -> usize {
    let mut end = block.end;
    while end > block.start && lines[end - 1].trim().is_empty() {
        end -= 1;
    }
    end
}

/// 把覆盖块合并进整日正文；同车次替换，缺失车次按输入顺序追加。
///
/// 空白或重复车次的覆盖会被忽略，后者以最后一条为准，与 TypeScript
/// `applyTrainOverrides` 一致。
pub fn apply_train_overrides(text: &str, overrides: &[TrainOverride]) -> String {
    if overrides.is_empty() {
        return text.to_string();
    }
    let lines: Vec<String> = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .map(ToOwned::to_owned)
        .collect();
    let blocks = scan_blocks(&lines);

    let mut patches: HashMap<String, Vec<String>> = HashMap::new();
    for entry in overrides {
        let code = base_code(&entry.train_code);
        let block = normalize_train_block(&entry.text);
        if code.is_empty() || block.is_empty() {
            continue;
        }
        patches.insert(code, block.split('\n').map(ToOwned::to_owned).collect());
    }
    if patches.is_empty() {
        return text.to_string();
    }

    let mut output: Vec<String> = Vec::new();
    let mut consumed: HashSet<String> = HashSet::new();
    let mut cursor = 0usize;
    let mut ordered = blocks.clone();
    ordered.sort_by_key(|(_, block)| block.start);
    for (code, block) in &ordered {
        if block.start < cursor {
            continue;
        }
        let Some(replacement) = patches.get(code) else {
            continue;
        };
        let end = trim_block_end(&lines, *block);
        output.extend(lines[cursor..block.start].iter().cloned());
        output.extend(replacement.iter().cloned());
        cursor = end;
        consumed.insert(code.clone());
    }
    output.extend(lines[cursor..].iter().cloned());

    let mut appended: Vec<String> = Vec::new();
    for entry in overrides {
        let code = base_code(&entry.train_code);
        if code.is_empty() || consumed.contains(&code) {
            continue;
        }
        let Some(replacement) = patches.get(&code) else {
            continue;
        };
        appended.extend(replacement.iter().cloned());
        consumed.insert(code);
    }
    if !appended.is_empty() {
        while output.last().is_some_and(|line| line.trim().is_empty()) {
            output.pop();
        }
        output.extend(appended);
        output.push(String::new());
    }
    output.join("\n")
}

/// 取出某车次的覆盖块（含元数据行）；没有时返回 `None`。
pub fn read_train_block(text: &str, train_code: &str) -> Option<String> {
    let code = base_code(train_code);
    if code.is_empty() {
        return None;
    }
    let lines: Vec<String> = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .map(ToOwned::to_owned)
        .collect();
    for (block_code, block) in scan_blocks(&lines) {
        if block_code != code {
            continue;
        }
        let end = trim_block_end(&lines, block);
        return Some(lines[block.start..end].join("\n"));
    }
    None
}

/// 车次块或 `站名\t到\t发` 行中的一条停站。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainStopLine {
    pub station: String,
    pub arr: String,
    pub dep: String,
}

/// 解析车次块或 `站名\t到\t发` 行；忽略元数据、车次行与不足三列的行。
pub fn parse_train_stop_lines<S: AsRef<str>>(lines: &[S]) -> Vec<TrainStopLine> {
    let mut stops = Vec::new();
    for line in lines {
        let line = line.as_ref();
        if line.is_empty() || !line.contains('\t') {
            continue;
        }
        let line = line.strip_suffix('\r').unwrap_or(line);
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 3 {
            continue;
        }
        let station = parts[0].trim();
        let arr = parts[1].trim();
        let dep = parts[2].trim();
        if station.is_empty() || arr.is_empty() || dep.is_empty() {
            continue;
        }
        stops.push(TrainStopLine {
            station: station.to_string(),
            arr: arr.to_string(),
            dep: dep.to_string(),
        });
    }
    stops
}

pub fn parse_train_block_stops(block: &str) -> Vec<TrainStopLine> {
    let lines: Vec<&str> = block.split('\n').collect();
    parse_train_stop_lines(&lines)
}

fn normalize_clock(raw: &str) -> String {
    let text = raw.trim();
    let Some((hour, minute)) = text.split_once(':') else {
        return text.to_string();
    };
    if hour.is_empty()
        || hour.len() > 2
        || !hour.bytes().all(|byte| byte.is_ascii_digit())
        || minute.len() != 2
        || !minute.bytes().all(|byte| byte.is_ascii_digit())
    {
        return text.to_string();
    }
    format!("{:0>2}:{minute}", hour)
}

/// 两段停站是否一致；站名按索引口径比较，时刻按 `HH:MM` 归一。
pub fn same_train_stops(left: &[TrainStopLine], right: &[TrainStopLine]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter().zip(right).all(|(left, right)| {
        station_key_of(&left.station) == station_key_of(&right.station)
            && normalize_clock(&left.arr) == normalize_clock(&right.arr)
            && normalize_clock(&left.dep) == normalize_clock(&right.dep)
    })
}

/// 长度一致时优先沿用本地站名，避免“甲站/甲”被当成两个站。
pub fn align_train_stop_names(
    local: &[TrainStopLine],
    fetched: &[TrainStopLine],
) -> Vec<TrainStopLine> {
    if local.len() != fetched.len() {
        return fetched.to_vec();
    }
    fetched
        .iter()
        .zip(local)
        .map(|(fetched, local)| TrainStopLine {
            station: if station_key_of(&fetched.station) == station_key_of(&local.station) {
                local.station.clone()
            } else {
                fetched.station.clone()
            },
            arr: normalize_clock(&fetched.arr),
            dep: normalize_clock(&fetched.dep),
        })
        .collect()
}

/// 生成覆盖块：可选 `@train_no`、显示车次行与逐站行。
pub fn build_train_block(display_code: &str, train_no: &str, stops: &[TrainStopLine]) -> String {
    let mut lines = Vec::with_capacity(stops.len() + 2);
    lines.push(format!("@train_no {train_no}"));
    lines.push(display_code.to_string());
    for stop in stops {
        lines.push(format!("{}\t{}\t{}", stop.station, stop.arr, stop.dep));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_blocks_and_appends_missing_trains() {
        let text = "G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n\nG2\n甲站\t09:00\t09:00\n乙站\t11:00\t11:00\n";
        let merged = apply_train_overrides(
            text,
            &[
                TrainOverride::new(
                    "G1",
                    "@train_no 24000000G10L\nG1\n甲站\t08:10\t08:10\n乙站\t10:10\t10:10",
                ),
                TrainOverride::new("G3", "G3\n甲站\t12:00\t12:00\n乙站\t14:00\t14:00"),
            ],
        );
        assert!(merged.contains("@train_no 24000000G10L\nG1\n甲站\t08:10"));
        assert!(!merged.contains("甲站\t08:00\t08:00"));
        assert!(merged.contains("G2\n甲站\t09:00"));
        assert!(merged.ends_with("G3\n甲站\t12:00\t12:00\n乙站\t14:00\t14:00\n"));
    }

    #[test]
    fn reads_a_train_block_without_blank_separator() {
        let text =
            "@cancelled\nG1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n\nG2\n甲站\t09:00\t09:00\n";
        assert_eq!(
            read_train_block(text, "G1").as_deref(),
            Some("@cancelled\nG1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00")
        );
        assert_eq!(read_train_block(text, "G9"), None);
    }
}
