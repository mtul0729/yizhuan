//! 路路通 `plat.dat` → 站台信息行解析。
//!
//! 二进制格式与 `packages/core/src/platform.ts` 的 `parseBinary` 对齐：
//! 4 字节条数；每条 = 4 字节车次索引 + 4 字节车站索引 + 1 字节长度 + UTF-8 站台号。

pub const PLATFORM_HEADER_LINES: [&str; 2] = [
    "# 站台信息由路路通 plat.dat 自动生成，一键更新会重建本文件。",
    "# 格式：车次<Tab>站名<Tab>站台号（同一趟车的双编号会分别写入）",
];

/// 解析出可直接写入 `站台信息.txt` 的行（含两行注释）。
pub fn parse_platform_dat(
    bytes: &[u8],
    train_names: &[String],
    station_names: &[String],
) -> Vec<String> {
    let mut lines: Vec<String> = PLATFORM_HEADER_LINES
        .iter()
        .map(|line| (*line).to_string())
        .collect();
    if bytes.len() < 4 {
        return lines;
    }
    let count = i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let mut offset = 4usize;
    for _ in 0..count.max(0) {
        let Some(header_end) = offset.checked_add(9) else {
            break;
        };
        if header_end > bytes.len() {
            break;
        }
        let train_index = i32::from_be_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]);
        let station_index = i32::from_be_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]);
        let length = bytes[offset + 8] as usize;
        let Some(payload_end) = header_end.checked_add(length) else {
            break;
        };
        if payload_end > bytes.len() {
            break;
        }
        let platform: String = bytes[header_end..payload_end]
            .iter()
            .map(|byte| *byte as char)
            .collect();
        let platform = platform.trim().to_string();
        offset = payload_end;
        if train_index < 0 || train_index as usize >= train_names.len() {
            continue;
        }
        if station_index < 0 || station_index as usize >= station_names.len() {
            continue;
        }
        if platform.is_empty() || platform.chars().count() > 20 {
            continue;
        }
        let station = &station_names[station_index as usize];
        for part in train_names[train_index as usize].split('/') {
            let code = part.trim().to_uppercase();
            if code.is_empty() {
                continue;
            }
            lines.push(format!("{code}\t{station}\t{platform}"));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(train: i32, station: i32, platform: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&train.to_be_bytes());
        bytes.extend_from_slice(&station.to_be_bytes());
        bytes.push(platform.len() as u8);
        bytes.extend_from_slice(platform);
        bytes
    }

    fn dat(entries: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = (entries.len() as i32).to_be_bytes().to_vec();
        for entry in entries {
            bytes.extend_from_slice(entry);
        }
        bytes
    }

    #[test]
    fn short_bytes_only_return_headers() {
        let names = vec!["G1".to_string()];
        let stations = vec!["北京南".to_string()];
        assert_eq!(
            parse_platform_dat(&[], &names, &stations),
            PLATFORM_HEADER_LINES.map(str::to_string)
        );
        assert_eq!(
            parse_platform_dat(&[0, 0, 0], &names, &stations),
            PLATFORM_HEADER_LINES.map(str::to_string)
        );
    }

    #[test]
    fn expands_dual_names_and_trims_platform() {
        let names = vec![" c15/C18 ".to_string(), "D1".to_string()];
        let stations = vec!["北京南".to_string(), "上海虹桥".to_string()];
        let bytes = dat(&[entry(0, 0, b" 3A "), entry(1, 1, b"6")]);
        assert_eq!(
            parse_platform_dat(&bytes, &names, &stations),
            vec![
                PLATFORM_HEADER_LINES[0].to_string(),
                PLATFORM_HEADER_LINES[1].to_string(),
                "C15\t北京南\t3A".to_string(),
                "C18\t北京南\t3A".to_string(),
                "D1\t上海虹桥\t6".to_string(),
            ]
        );
    }

    #[test]
    fn skips_out_of_range_entries_and_bad_platforms() {
        let names = vec!["G1".to_string()];
        let stations = vec!["北京南".to_string()];
        let long = vec![b'1'; 21];
        let bytes = dat(&[
            entry(-1, 0, b"1"),
            entry(1, 0, b"1"),
            entry(0, 1, b"1"),
            entry(0, 0, b"  "),
            entry(0, 0, &long),
        ]);
        assert_eq!(
            parse_platform_dat(&bytes, &names, &stations),
            PLATFORM_HEADER_LINES.map(str::to_string)
        );
    }

    #[test]
    fn stops_at_truncated_payload() {
        let names = vec!["G1".to_string()];
        let stations = vec!["北京南".to_string()];
        let mut bytes = 1i32.to_be_bytes().to_vec();
        bytes.extend_from_slice(&entry(0, 0, b"4")[..9]);
        assert_eq!(
            parse_platform_dat(&bytes, &names, &stations),
            PLATFORM_HEADER_LINES.map(str::to_string)
        );
    }
}
