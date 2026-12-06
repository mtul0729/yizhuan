use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};
use train_core::{SearchOptions, SnapshotSource, direct_search, resolve_station};

use super::super::state_bundle::{bundle_id, sha256_hex};
use super::super::{
    BundleKind, BundleManifest, ExportOptions, SqliteSnapshotSource, WindowQuery, export_bundle,
    import_bundle, open_snapshots_db, read_window,
};

const DATE: &str = "2026-12-05";
const TIMETABLE: &str = "离线数据版本：test\n开行日期：2026/12/05\n共计1趟\n\n\
                        G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n";

fn temp_path(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "yizhuan-state-bundle-{label}-{}-{nanos}",
        std::process::id()
    ))
}

fn cleanup(path: &Path) {
    let _ = std::fs::remove_dir_all(path);
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(format!("{}-wal", path.display()));
    let _ = std::fs::remove_file(format!("{}-shm", path.display()));
}

fn seed_source_db(path: &Path) {
    let conn = open_snapshots_db(path).unwrap();
    conn.execute_batch(
        "INSERT INTO station_identity
           (station_name, telecode, source, updated_at, source_priority)
         VALUES ('甲站', 'JIA', 'test', 0, 20),
                ('乙站', 'YIY', 'test', 0, 20);",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO dated_snapshot
           (service_date, text, train_count, data_version, fetched_at, source,
            revision, content_hash, station_index_revision)
         VALUES (?1, '', 1, 'v1', '2026-12-01T00:00:00Z', 'test', 2, '', 0)",
        params![DATE],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO train_schedule
           (service_date, train_code, train_no, cancelled, data_version,
            source, source_priority, revision)
         VALUES (?1, 'G1', '24000000G10L', 0, 'v1', 'test', 20, 2)",
        params![DATE],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO train_stop
           (service_date, train_code, stop_sequence, station_name, station_code,
            arrival_minutes, departure_minutes)
         VALUES (?1, 'G1', 0, '甲站', 'JIA', 480, 480),
                (?1, 'G1', 1, '乙站', 'YIY', 600, 600)",
        params![DATE],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO train_identity
           (train_code, service_date, train_no, snapshot_revision, checked_at,
            source, source_priority)
         VALUES ('G1', ?1, '24000000G10L', 2, 0, '12306', 100)",
        params![DATE],
    )
    .unwrap();
}

struct Fixture {
    root: PathBuf,
    source_db: PathBuf,
    bundle_dir: PathBuf,
    target_dir: PathBuf,
    target_db: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let root = temp_path(label);
        let source_db = root.join("source").join("snapshots.db");
        let bundle_dir = root.join("state");
        let target_dir = root.join("target");
        let target_db = target_dir.join("snapshots.db");
        std::fs::create_dir_all(source_db.parent().unwrap()).unwrap();
        seed_source_db(&source_db);
        Self {
            root,
            source_db,
            bundle_dir,
            target_dir,
            target_db,
        }
    }

    async fn export(&self) {
        export_bundle(
            &self.source_db,
            ExportOptions {
                profile: BundleKind::Seed,
                service_date: DATE.to_string(),
                out: self.bundle_dir.clone(),
                force: false,
            },
        )
        .await
        .unwrap();
    }

    fn manifest(&self) -> BundleManifest {
        let bytes = std::fs::read(self.bundle_dir.join("manifest.json")).unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    fn write_manifest(&self, manifest: &BundleManifest) {
        let mut bytes = serde_json::to_vec_pretty(manifest).unwrap();
        bytes.push(b'\n');
        std::fs::write(self.bundle_dir.join("manifest.json"), bytes).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        cleanup(&self.root);
    }
}

#[tokio::test]
async fn exports_and_imports_seed_roundtrip() {
    let fixture = Fixture::new("roundtrip");
    fixture.export().await;

    let imported = import_bundle(&fixture.bundle_dir, &fixture.target_db)
        .await
        .unwrap();
    assert_eq!(imported.manifest.service_date, DATE);
    assert_eq!(imported.manifest.bundle_id, fixture.manifest().bundle_id);
    assert_eq!(imported.station_departure_rows, 1);
    assert_eq!(
        imported.table_rows,
        vec![
            ("station_identity".to_string(), 2),
            ("dated_snapshot".to_string(), 1),
            ("train_schedule".to_string(), 1),
            ("train_stop".to_string(), 2),
            ("train_identity".to_string(), 1),
        ]
    );

    let source = SqliteSnapshotSource::open(&fixture.target_db).unwrap();
    let records = source.read_window(DATE, DATE).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].schedules.len(), 1);
    assert_eq!(records[0].schedules[0].stops.len(), 2);
    assert!(records[0].text.contains("甲站\t08:00\t08:00\tJIA"));

    let window = read_window(
        &fixture.target_dir,
        WindowQuery::Range {
            from: DATE.to_string(),
            to: DATE.to_string(),
        },
    )
    .unwrap();
    assert_eq!(window.records.len(), 1);

    let conn = Connection::open(&fixture.target_db).unwrap();
    let revision: i64 = conn
        .query_row(
            "SELECT snapshot_revision FROM train_identity WHERE train_code = 'G1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(revision, 2);
    let departures: i64 = conn
        .query_row(
            "SELECT count(*) FROM station_departure WHERE service_date = ?1",
            params![DATE],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(departures, 1);
}

#[tokio::test]
async fn imported_seed_is_searchable() {
    let fixture = Fixture::new("search");
    fixture.export().await;
    import_bundle(&fixture.bundle_dir, &fixture.target_db)
        .await
        .unwrap();
    std::fs::write(fixture.target_dir.join("列车时刻表.txt"), TIMETABLE).unwrap();

    let loaded =
        crate::data::load_search_data(&fixture.target_dir, Some(DATE), Some(&fixture.target_db), 0)
            .unwrap();
    let from = resolve_station(&loaded.timetable, "甲站").unwrap();
    let to = resolve_station(&loaded.timetable, "乙站").unwrap();
    let journeys = direct_search(&loaded.timetable, from, to, &SearchOptions::default());
    assert_eq!(journeys.len(), 1);
    assert_eq!(journeys[0].legs[0].code, "G1");
}

#[tokio::test]
async fn rejects_table_with_mismatched_sha256() {
    let fixture = Fixture::new("sha");
    fixture.export().await;

    let path = fixture.bundle_dir.join("train_stop.jsonl");
    let mut bytes = std::fs::read(&path).unwrap();
    let position = bytes.iter().position(|byte| *byte == b'0').unwrap();
    bytes[position] = b'9';
    std::fs::write(&path, bytes).unwrap();

    let error = import_bundle(&fixture.bundle_dir, &fixture.target_db)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("SHA-256"), "{error}");
}

#[tokio::test]
async fn rejects_state_schema_mismatch() {
    let fixture = Fixture::new("schema");
    fixture.export().await;

    let mut manifest = fixture.manifest();
    manifest.state_schema_version -= 1;
    fixture.write_manifest(&manifest);

    let error = import_bundle(&fixture.bundle_dir, &fixture.target_db)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("stateSchemaVersion"), "{error}");
}

#[tokio::test]
async fn rejects_duplicate_primary_keys() {
    let fixture = Fixture::new("duplicate");
    fixture.export().await;

    let path = fixture.bundle_dir.join("train_stop.jsonl");
    let text = std::fs::read_to_string(&path).unwrap();
    let first = text.lines().next().unwrap();
    let duplicated = format!("{text}{first}\n");
    std::fs::write(&path, &duplicated).unwrap();

    let mut manifest = fixture.manifest();
    let table = manifest
        .tables
        .iter_mut()
        .find(|table| table.name == "train_stop")
        .unwrap();
    table.rows += 1;
    table.size = duplicated.len() as u64;
    table.sha256 = sha256_hex(duplicated.as_bytes());
    manifest.bundle_id = bundle_id(&manifest.tables);
    fixture.write_manifest(&manifest);

    let error = import_bundle(&fixture.bundle_dir, &fixture.target_db)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("重复主键"), "{error}");
}

#[tokio::test]
async fn rejects_non_empty_target_database() {
    let fixture = Fixture::new("non-empty");
    fixture.export().await;

    let target = open_snapshots_db(&fixture.target_db).unwrap();
    target
        .execute(
            "INSERT INTO station_identity
               (station_name, telecode, source, updated_at, source_priority)
             VALUES ('丙站', 'BIN', 'test', 0, 20)",
            [],
        )
        .unwrap();
    drop(target);

    let error = import_bundle(&fixture.bundle_dir, &fixture.target_db)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("目标数据库非空"), "{error}");
}

#[tokio::test]
async fn export_refuses_old_schema_without_migrating_source() {
    let fixture = Fixture::new("read-only");
    let conn = Connection::open(&fixture.source_db).unwrap();
    conn.execute_batch("PRAGMA user_version = 11;").unwrap();
    drop(conn);

    let error = export_bundle(
        &fixture.source_db,
        ExportOptions {
            profile: BundleKind::Seed,
            service_date: DATE.to_string(),
            out: fixture.bundle_dir.clone(),
            force: false,
        },
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("schema 版本为 11"), "{error}");

    let conn = Connection::open(&fixture.source_db).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 11);
}
