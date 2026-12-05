//! 快照正文中的稳定身份元数据：车次 `train_no` 与站电报码。
//!
//! 身份表是采集入口，正文是长期副本；补齐与内容哈希必须使用同一套规则，
//! 否则仅补身份也会让逐车状态失效。

use std::collections::HashMap;

use sha2::{Digest, Sha256};

use crate::service_calendar::base_code;
use crate::timetable::snapshot_train_no;

const TELE_CODE_LENGTH: usize = 3;
const TRAIN_NO_MIN_LENGTH: usize = 6;
const TRAIN_NO_MAX_LENGTH: usize = 24;
const STATION_SUFFIXES: [&str; 3] = ["火车站", "车站", "站"];

/// 与 TypeScript `text.split(/\r?\n/)` 一致，保留 BOM 与孤立 `\r`。
pub(crate) fn split_crlf_lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

/// 站名归一键：去掉空白、方括号与展示后缀，与按站索引共用。
pub fn station_key_of(raw: &str) -> String {
    let name: String = raw
        .chars()
        .filter(|ch| !ch.is_whitespace() && *ch != '[' && *ch != ']')
        .collect();
    let name = name.trim();
    for suffix in STATION_SUFFIXES {
        if name.chars().count() > suffix.chars().count()
            && let Some(prefix) = name.strip_suffix(suffix)
        {
            return prefix.trim().to_string();
        }
    }
    name.to_string()
}

/// 车次行判定，与 `stationDepartureStore.isTrainCode` 一致。
pub fn is_train_code_line(line: &str) -> bool {
    let text = line.trim();
    if text.is_empty() || text.chars().count() > 24 {
        return false;
    }
    if text.contains('：') || text.contains('，') || text.contains('。') {
        return false;
    }
    if (1..=5).contains(&text.chars().count()) && text.chars().all(|ch| ch.is_ascii_digit()) {
        return true;
    }
    let bytes = text.as_bytes();
    if !bytes[0].is_ascii_alphabetic() {
        return false;
    }
    let mut index = 1;
    while index < bytes.len() {
        if bytes[index].is_ascii_alphanumeric() {
            index += 1;
            continue;
        }
        if bytes[index] == b'/' {
            index += 1;
            let start = index;
            while index < bytes.len() && bytes[index].is_ascii_alphanumeric() {
                index += 1;
            }
            if index == start {
                return false;
            }
            continue;
        }
        return false;
    }
    true
}

fn is_train_no_metadata(line: &str) -> bool {
    let Some(rest) = line.trim().strip_prefix("@train_no") else {
        return false;
    };
    rest.is_empty()
        || rest.starts_with('=')
        || rest.starts_with(':')
        || rest.starts_with('：')
        || rest.chars().next().is_some_and(char::is_whitespace)
}

fn is_telecode(value: &str) -> bool {
    let value = value.trim();
    value.chars().count() == TELE_CODE_LENGTH
        && value
            .chars()
            .all(|ch| ch.is_ascii_uppercase() && ch.is_ascii_alphabetic())
}

fn is_valid_train_no(value: &str) -> bool {
    (TRAIN_NO_MIN_LENGTH..=TRAIN_NO_MAX_LENGTH).contains(&value.chars().count())
        && value.chars().all(|ch| ch.is_ascii_alphanumeric())
}

/// 只保留影响排班的正文，供 revision / content_hash 使用。
///
/// `@train_no` 与停靠站第四列电报码不参与内容哈希；补齐或更正它们不应让
/// 逐车开行状态失效。
pub fn strip_snapshot_identity_metadata(text: &str) -> String {
    let mut result = Vec::new();
    for line in split_crlf_lines(text) {
        if is_train_no_metadata(line) {
            continue;
        }
        if line.contains('\t') {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() >= 4 && is_telecode(parts[3].to_uppercase().as_str()) {
                result.push(parts[..3].join("\t"));
                continue;
            }
        }
        result.push(line.to_string());
    }
    result.join("\n")
}

/// SHA-256 内容哈希，只覆盖排班正文。
pub fn snapshot_content_hash(text: &str) -> String {
    let digest = Sha256::digest(strip_snapshot_identity_metadata(text).as_bytes());
    format!("{digest:x}")
}

/// 将已知稳定身份写入快照正文；函数幂等，已有元数据先移除再按表重建。
pub fn enrich_snapshot_identity(
    text: &str,
    train_nos: &HashMap<String, String>,
    station_codes: &HashMap<String, String>,
) -> String {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let stripped = strip_snapshot_identity_metadata(text);
    let mut result = Vec::new();
    for line in stripped.split('\n') {
        if line.contains('\t') {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() >= 3
                && let Some(code) = station_codes.get(&station_key_of(parts[0]))
            {
                result.push(format!("{}\t{code}", parts[..3].join("\t")));
                continue;
            }
            result.push(line.to_string());
            continue;
        }
        if is_train_code_line(line)
            && let Some(train_no) = train_nos.get(&base_code(line))
            && is_valid_train_no(train_no)
        {
            result.push(format!("@train_no {train_no}"));
        }
        result.push(line.to_string());
    }
    result.join(newline)
}

/// 从正文的 `@train_no` 行读取车次号；格式不合法时返回空串。
pub fn train_no_of(line: &str) -> String {
    snapshot_train_no(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timetable() -> &'static str {
        "离线数据版本：test\n\
         开行日期：2026/12/07\n\
         共计1趟\n\
         \n\
         G1\n\
         北京南\t08:00\t08:00\n\
         上海虹桥\t12:00\t12:00\n"
    }

    fn identities() -> (HashMap<String, String>, HashMap<String, String>) {
        (
            HashMap::from([("G1".to_string(), "24000000G10L".to_string())]),
            HashMap::from([
                ("北京南".to_string(), "VNP".to_string()),
                ("上海虹桥".to_string(), "AOH".to_string()),
            ]),
        )
    }

    #[test]
    fn writes_identity_metadata_without_stacking() {
        let (train_nos, station_codes) = identities();
        let once = enrich_snapshot_identity(timetable(), &train_nos, &station_codes);
        let twice = enrich_snapshot_identity(&once, &train_nos, &station_codes);
        assert_eq!(twice, once);
        assert!(once.contains("@train_no 24000000G10L\nG1"));
        assert!(once.contains("北京南\t08:00\t08:00\tVNP"));
        assert!(once.contains("上海虹桥\t12:00\t12:00\tAOH"));
        assert_eq!(strip_snapshot_identity_metadata(&once), timetable());
    }

    #[test]
    fn hash_ignores_identity_metadata() {
        let (train_nos, station_codes) = identities();
        let enriched = enrich_snapshot_identity(timetable(), &train_nos, &station_codes);
        assert_eq!(
            snapshot_content_hash(&enriched),
            snapshot_content_hash(timetable())
        );
    }

    #[test]
    fn normalizes_station_keys_and_train_numbers() {
        assert_eq!(station_key_of("北京南站"), "北京南");
        assert_eq!(station_key_of(" 北京南[站] "), "北京南");
        assert_eq!(train_no_of("@train_no 24000000G10L"), "24000000G10L");
        assert_eq!(train_no_of("@train_no nope"), "");
    }
}
