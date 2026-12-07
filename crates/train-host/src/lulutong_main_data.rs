//! 一键更新时重写主数据文件：备份、站台导出、经纬度与失败回滚。

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use train_core::lulutong::{build_dual_numbers_text, update_station_files};
use train_core::{TimetableRecord, parse_platform_dat};

const TIMETABLE_FILE: &str = "列车时刻表.txt";
const DUAL_NUMBERS_FILE: &str = "车次双编号.txt";
const PLATFORM_FILE: &str = "站台信息.txt";
const STATION_COORD_FILE: &str = "火车站经纬度.txt";
const STATION_SUPPLEMENT_FILE: &str = "车站补充.txt";
const BACKUP_DIR: &str = "备份";
const BACKUP_FILES: [&str; 3] = [
    TIMETABLE_FILE,
    DUAL_NUMBERS_FILE,
    STATION_COORD_FILE,
];
const KEEP_BACKUPS: usize = 5;

type Originals = Vec<(PathBuf, Option<Vec<u8>>)>;

/// 一次主数据重写所需的输入。
pub(crate) struct MainDataUpdate<'a> {
    pub data_dir: &'a Path,
    pub runtime: &'a Path,
    pub now_ms: i64,
    pub remote_version: &'a str,
    pub train_names: &'a [String],
    pub station_names: &'a [String],
    pub records: &'a [TimetableRecord],
    pub timetable_text: &'a str,
    pub add_stations: bool,
}

/// 重写主数据文件；返回本次新增的站点数。
pub(crate) fn write_main_data(
    update: MainDataUpdate<'_>,
    log: &mut dyn FnMut(&str),
) -> Result<usize, String> {
    let MainDataUpdate {
        data_dir,
        runtime,
        now_ms,
        remote_version,
        train_names,
        station_names,
        records,
        timetable_text,
        add_stations,
    } = update;
    let dual_numbers = build_dual_numbers_text(
        remote_version,
        train_names,
        &dual_numbers_timestamp(now_ms)?,
    );
    let platform = platform_text(runtime, train_names, station_names);

    let coord_path = data_dir.join(STATION_COORD_FILE);
    let timetable_path = data_dir.join(TIMETABLE_FILE);
    let known_stations = known_station_names(
        &read_text(&timetable_path)?,
        &read_text(&data_dir.join(STATION_SUPPLEMENT_FILE))?,
    );
    let station_update = update_station_files(
        records,
        add_stations,
        &read_text(&coord_path)?,
        &known_stations,
    );

    backup_data_files(data_dir, now_ms, log);

    let dual_path = data_dir.join(DUAL_NUMBERS_FILE);
    let platform_path = data_dir.join(PLATFORM_FILE);
    let mut originals = capture_originals(&[
        &timetable_path,
        &dual_path,
        &platform_path,
        &coord_path,
    ])?;

    write_required_files(
        &mut originals,
        &[
            (timetable_path.clone(), timetable_text.to_string(), true),
            (dual_path.clone(), dual_numbers, true),
        ],
        log,
    )?;

    let mut platform_count = 0;
    if let Some((text, count)) = platform {
        match write_text_file(&platform_path, &text, false) {
            Ok(()) => platform_count = count,
            Err(_) => {
                restore_original(&platform_path, &originals);
            }
        }
    }

    write_required_files(
        &mut originals,
        &[
            (coord_path.clone(), station_update.coord_text, false),
        ],
        log,
    )?;

    log(&format!("已写入 {}", timetable_path.display()));
    log(&format!("已写入 {}", dual_path.display()));
    log(&format!(
        "站台信息从路路通 plat.dat 导出 {platform_count} 条"
    ));
    log(&format!(
        "经纬度已同步：本次新增站点 {} 个；当前仍有 {} 个站点缺少经纬度（不影响换乘计算）",
        station_update.added, station_update.missing_coord
    ));
    Ok(station_update.added)
}

/// 站全集来自旧时刻表与手工补充站；经纬度只补属性，不参与成员判定。
fn known_station_names(timetable: &str, supplement: &str) -> HashSet<String> {
    let mut names: HashSet<String> = timetable
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(name, _)| name.trim())
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect();
    for line in supplement.lines() {
        let name = line.trim();
        if !name.is_empty() && !name.starts_with('#') {
            names.insert(name.to_string());
        }
    }
    names
}

fn write_required_files(
    originals: &mut Originals,
    files: &[(PathBuf, String, bool)],
    log: &mut dyn FnMut(&str),
) -> Result<(), String> {
    for (path, text, bom) in files {
        if let Err(error) = write_text_file(path, text, *bom) {
            for (original_path, original) in originals.iter() {
                if let Err(restore_error) = restore(original_path, original) {
                    log(&format!(
                        "回滚 {} 失败：{restore_error}",
                        original_path.display()
                    ));
                }
            }
            return Err(format!("写入 {} 失败：{error}", path.display()));
        }
    }
    Ok(())
}

fn capture_originals(paths: &[&Path]) -> Result<Originals, String> {
    let mut originals = Vec::with_capacity(paths.len());
    for path in paths {
        let original = match fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(format!("读取 {} 失败：{error}", path.display())),
        };
        originals.push((path.to_path_buf(), original));
    }
    Ok(originals)
}

fn restore_original(path: &Path, originals: &Originals) {
    if let Some((_, original)) = originals.iter().find(|(item, _)| item == path)
        && let Err(error) = restore(path, original)
    {
        eprintln!("回滚 {} 失败：{error}", path.display());
    }
}

fn restore(path: &Path, original: &Option<Vec<u8>>) -> io::Result<()> {
    match original {
        Some(bytes) => fs::write(path, bytes),
        None => match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        },
    }
}

fn write_text_file(path: &Path, text: &str, bom: bool) -> io::Result<()> {
    let mut bytes = Vec::with_capacity(text.len() + 3);
    if bom {
        bytes.extend_from_slice(&[0xef, 0xbb, 0xbf]);
    }
    bytes.extend_from_slice(text.as_bytes());
    fs::write(path, bytes)
}

fn read_text(path: &Path) -> Result<String, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(format!("读取 {} 失败：{error}", path.display())),
    }
}

fn platform_text(
    runtime: &Path,
    train_names: &[String],
    station_names: &[String],
) -> Option<(String, usize)> {
    let bytes = fs::read(runtime.join("plat.dat")).ok()?;
    let lines = parse_platform_dat(&bytes, train_names, station_names);
    if lines.len() <= 2 {
        return None;
    }
    let count = lines.len() - 2;
    Some((join_lines(&lines), count))
}

fn join_lines(lines: &[String]) -> String {
    let mut text = String::new();
    for line in lines {
        text.push_str(line);
        text.push_str("\r\n");
    }
    text
}

fn backup_data_files(data_dir: &Path, now_ms: i64, log: &mut dyn FnMut(&str)) {
    let result = (|| -> Result<(), String> {
        let root = data_dir.join(BACKUP_DIR);
        let dir = root.join(backup_stamp(now_ms)?);
        fs::create_dir_all(&dir).map_err(|error| format!("创建备份目录失败：{error}"))?;
        for name in BACKUP_FILES {
            let src = data_dir.join(name);
            if src.is_file() {
                fs::copy(&src, dir.join(name))
                    .map_err(|error| format!("备份 {name} 失败：{error}"))?;
            }
        }
        log(&format!("已备份原初始化文件到 {}", dir.display()));
        cleanup_backups(&root);
        Ok(())
    })();
    if let Err(error) = result {
        log(&format!("备份失败（不影响更新）：{error}"));
    }
}

fn cleanup_backups(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut excess = names.len().saturating_sub(KEEP_BACKUPS);
    for name in names {
        if excess == 0 {
            break;
        }
        let path = root.join(name);
        let removed = if path.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
        if removed.is_ok() {
            excess -= 1;
        }
    }
}

fn backup_stamp(now_ms: i64) -> Result<String, String> {
    let time = local_time(now_ms)?;
    Ok(format!(
        "{:04}{:02}{:02}_{:02}{:02}{:02}",
        time.year(),
        time.month(),
        time.day(),
        time.hour(),
        time.minute(),
        time.second()
    ))
}

fn dual_numbers_timestamp(now_ms: i64) -> Result<String, String> {
    let time = local_time(now_ms)?;
    Ok(format!(
        "{:04}/{:02}/{:02} {:02}:{:02}:{:02}",
        time.year(),
        time.month(),
        time.day(),
        time.hour(),
        time.minute(),
        time.second()
    ))
}

fn local_time(now_ms: i64) -> Result<jiff::ZonedDateTime, String> {
    jiff::Timestamp::from_millisecond(now_ms)
        .map_err(|error| format!("时间戳超出可表示范围：{error}"))
        .map(|timestamp| timestamp.to_zoned_datetime(jiff::tz::TimeZone::system()))
}

#[cfg(test)]
mod tests;
