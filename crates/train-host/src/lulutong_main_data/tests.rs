use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use train_core::TimetableRecord;

use super::{MainDataUpdate, capture_originals, write_main_data, write_required_files};

const NOW_MS: i64 = 1_700_000_000_000;

struct TempTree(PathBuf);

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn temp_root(label: &str) -> TempTree {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "train-host-main-data-{label}-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir_all(&root).unwrap();
    TempTree(root)
}

fn write(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
}

fn plat_dat() -> Vec<u8> {
    let mut bytes = 1i32.to_be_bytes().to_vec();
    bytes.extend_from_slice(&0i32.to_be_bytes());
    bytes.extend_from_slice(&0i32.to_be_bytes());
    bytes.push(2);
    bytes.extend_from_slice(b"3A");
    bytes
}

#[test]
fn writes_main_files_and_creates_backup() {
    let root = temp_root("write");
    let data_dir = root.0.join("data");
    let runtime = root.0.join("runtime");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&runtime).unwrap();
    write(&data_dir.join("列车时刻表.txt"), "old timetable");
    write(&data_dir.join("车次双编号.txt"), "old dual");
    write(&data_dir.join("全国火车站列表.txt"), "北京南\r\n");
    write(
        &data_dir.join("火车站经纬度.txt"),
        "火车站名\t经纬度\r\n北京南\t1.000000000000,2.000000000000\r\n",
    );
    fs::write(runtime.join("plat.dat"), plat_dat()).unwrap();

    let train_names = vec!["G1".to_string()];
    let station_names = vec!["北京南".to_string()];
    let records = vec![TimetableRecord::new(
        0,
        "G1",
        vec![
            "北京南\t06:30\t06:30".to_string(),
            "上海虹桥\t11:24\t11:24".to_string(),
        ],
    )];
    let mut logs = Vec::new();
    let added = write_main_data(
        MainDataUpdate {
            data_dir: &data_dir,
            runtime: &runtime,
            now_ms: NOW_MS,
            remote_version: "20261205",
            train_names: &train_names,
            station_names: &station_names,
            records: &records,
            timetable_text: "new timetable",
            add_stations: false,
        },
        &mut |line| logs.push(line.to_string()),
    )
    .unwrap();

    assert_eq!(added, 1);
    let timetable = fs::read(data_dir.join("列车时刻表.txt")).unwrap();
    assert!(timetable.starts_with(&[0xef, 0xbb, 0xbf]));
    assert_eq!(&timetable[3..], b"new timetable");
    let dual = fs::read(data_dir.join("车次双编号.txt")).unwrap();
    assert!(dual.starts_with(&[0xef, 0xbb, 0xbf]));
    let dual_text = String::from_utf8_lossy(&dual[3..]);
    assert!(dual_text.contains("离线数据版本：20261205"));
    assert_eq!(
        fs::read_to_string(data_dir.join("站台信息.txt")).unwrap(),
        "# 站台信息由路路通 plat.dat 自动生成，一键更新会重建本文件。\r\n\
         # 格式：车次<Tab>站名<Tab>站台号（同一趟车的双编号会分别写入）\r\n\
         G1\t北京南\t3A\r\n"
    );
    assert_eq!(
        fs::read_to_string(data_dir.join("全国火车站列表.txt")).unwrap(),
        "北京南\r\n上海虹桥\r\n"
    );
    assert_eq!(
        fs::read_to_string(data_dir.join("火车站经纬度.txt")).unwrap(),
        "火车站名\t经纬度\r\n北京南\t1.000000000000,2.000000000000\r\n"
    );
    assert!(
        logs.iter()
            .any(|line| line.starts_with("已备份原初始化文件到"))
    );
    assert!(
        logs.iter()
            .any(|line| line == "站台信息从路路通 plat.dat 导出 1 条")
    );

    let backups: Vec<_> = fs::read_dir(data_dir.join("备份"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(
        fs::read_to_string(backups[0].join("列车时刻表.txt")).unwrap(),
        "old timetable"
    );
    assert_eq!(
        fs::read_to_string(backups[0].join("车次双编号.txt")).unwrap(),
        "old dual"
    );

    drop(root);
}

#[test]
fn keeps_only_the_newest_five_backups() {
    let root = temp_root("cleanup");
    let data_dir = root.0.join("data");
    fs::create_dir_all(&data_dir).unwrap();
    write(&data_dir.join("全国火车站列表.txt"), "北京南\r\n");
    write(&data_dir.join("火车站经纬度.txt"), "火车站名\t经纬度\r\n");
    for name in [
        "20000101_000000",
        "20000102_000000",
        "20000103_000000",
        "20000104_000000",
        "20000105_000000",
        "20000106_000000",
    ] {
        fs::create_dir_all(data_dir.join("备份").join(name)).unwrap();
    }
    let mut logs = Vec::new();
    write_main_data(
        MainDataUpdate {
            data_dir: &data_dir,
            runtime: &root.0.join("runtime"),
            now_ms: NOW_MS,
            remote_version: "20261205",
            train_names: &[],
            station_names: &[],
            records: &[],
            timetable_text: "timetable",
            add_stations: false,
        },
        &mut |line| logs.push(line.to_string()),
    )
    .unwrap();

    let mut backups: Vec<String> = fs::read_dir(data_dir.join("备份"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    backups.sort();
    assert_eq!(backups.len(), 5);
    assert!(!backups.contains(&"20000101_000000".to_string()));
    assert!(!backups.contains(&"20000102_000000".to_string()));
    drop(root);
}

#[test]
fn write_failure_restores_previous_files() {
    let root = temp_root("rollback");
    let first = root.0.join("a.txt");
    write(&first, "old-a");
    let missing = root.0.join("missing").join("b.txt");
    let mut originals = capture_originals(&[&first, &missing]).unwrap();
    let mut logs = Vec::new();
    let error = write_required_files(
        &mut originals,
        &[
            (first.clone(), "new-a".to_string(), false),
            (missing, "new-b".to_string(), false),
        ],
        &mut |line| logs.push(line.to_string()),
    )
    .unwrap_err();

    assert!(error.contains("写入"));
    assert_eq!(fs::read_to_string(&first).unwrap(), "old-a");
    drop(root);
}
