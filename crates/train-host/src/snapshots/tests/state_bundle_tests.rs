use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};
use train_core::{SearchOptions, SnapshotSource, direct_search, resolve_station};

use super::super::state_bundle::{bundle_id, sha256_hex};
use super::super::{
    BundleKind, BundleManifest, ConflictSelector, DiffStatus, DiffTable, ExportOptions,
    MergeOptions, SqliteSnapshotSource, WindowQuery, diff_bundle, export_bundle, import_bundle,
    merge_bundle, open_snapshots_db, read_window,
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
                base: None,
                data_dir: PathBuf::new(),
                with_base: false,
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
async fn exports_only_high_confidence_candidate_rows() {
    let fixture = Fixture::new("candidate");
    fixture.export().await;
    let base = fixture.manifest();
    let conn = Connection::open(&fixture.source_db).unwrap();
    conn.execute_batch(&format!(
        "UPDATE station_identity
           SET telecode = 'JIA', source = '12306', updated_at = 1000, source_priority = 100
         WHERE station_name = '甲站';
         UPDATE station_identity
           SET telecode = 'YIZ', source = '12306', updated_at = 1000, source_priority = 100
         WHERE station_name = '乙站';
         INSERT INTO station_identity
           (station_name, telecode, source, updated_at, source_priority)
         VALUES ('丙站', 'BIN', '12306', 1000, 100),
                ('丁站', 'DIN', 'unknown', 1000, 0),
                ('戊站', 'WUU', 'lulutong', 1000, 20),
                ('己站', 'BAD1', '12306', 1000, 100);
         UPDATE train_identity
           SET checked_at = 5000
         WHERE train_code = 'G1';
         INSERT INTO train_identity
           (train_code, service_date, train_no, snapshot_revision, checked_at,
            source, source_priority)
         VALUES ('G2', '{DATE}', '24000000G20L', 2, 2000, '12306', 100),
                ('G3', '{DATE}', '24000000G30L', 2, 2000, 'lulutong', 20),
                ('G4', '{DATE}', 'bad', 2, 2000, '12306', 100);
         INSERT INTO train_override
           (service_date, train_code, train_no, text, source, source_priority,
            checked_at, revision)
         VALUES ('{DATE}', 'G1', '24000000G10L',
                 'G1\n甲站\t08:10\t08:10\n乙站\t10:10\t10:10',
                 '12306', 100, '2026-12-06T12:00:00+08:00', 1),
                ('{DATE}', 'G2', '24000000G20L',
                 'G2\n甲站\t08:10\t08:10',
                 '12306', 100, '2026-12-06T12:00:00+08:00', 1),
                ('{DATE}', 'G3', '24000000G30L',
                 'G3\n甲站\t08:10\t08:10\n乙站\t10:10\t10:10',
                 'lulutong', 20, '2026-12-06T12:00:00+08:00', 1);",
    ))
    .unwrap();
    drop(conn);

    let candidate_dir = fixture.root.join("candidate");
    let summary = export_bundle(
        &fixture.source_db,
        ExportOptions {
            profile: BundleKind::Candidate,
            service_date: DATE.to_string(),
            out: candidate_dir.clone(),
            force: false,
            base: Some(fixture.bundle_dir.clone()),
            data_dir: PathBuf::new(),
            with_base: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(summary.manifest.kind, BundleKind::Candidate);
    assert_eq!(
        summary.manifest.base_bundle_id.as_deref(),
        Some(base.bundle_id.as_str())
    );
    assert_eq!(
        summary
            .manifest
            .tables
            .iter()
            .map(|table| table.name.as_str())
            .collect::<Vec<_>>(),
        ["station_identity", "train_identity", "train_override"]
    );

    let stations = jsonl_values(&candidate_dir.join("station_identity.jsonl"));
    assert_eq!(stations.len(), 2);
    assert!(stations.iter().any(|row| row["station_name"] == "乙站"));
    assert!(stations.iter().any(|row| row["station_name"] == "丙站"));
    assert!(!stations.iter().any(|row| row["station_name"] == "甲站"));
    assert!(!stations.iter().any(|row| row["station_name"] == "丁站"));
    assert!(!stations.iter().any(|row| row["station_name"] == "戊站"));
    assert!(!stations.iter().any(|row| row["station_name"] == "己站"));

    let identities = jsonl_values(&candidate_dir.join("train_identity.jsonl"));
    assert_eq!(identities.len(), 2);
    assert!(identities.iter().any(|row| row["train_code"] == "G1"));
    assert!(identities.iter().any(|row| row["train_code"] == "G2"));
    assert!(!identities.iter().any(|row| row["train_code"] == "G3"));
    assert!(!identities.iter().any(|row| row["train_code"] == "G4"));

    let overrides = jsonl_values(&candidate_dir.join("train_override.jsonl"));
    assert_eq!(overrides.len(), 1);
    assert_eq!(overrides[0]["train_code"], "G1");
}

#[tokio::test]
async fn diffs_and_merges_candidate_into_new_seed() {
    let fixture = Fixture::new("merge");
    fixture.export().await;
    let seed_manifest = fixture.manifest();
    let conn = Connection::open(&fixture.source_db).unwrap();
    conn.execute_batch(&format!(
        "UPDATE station_identity
           SET telecode = 'YIZ', source = '12306', updated_at = 1000, source_priority = 100
         WHERE station_name = '乙站';
         INSERT INTO station_identity
           (station_name, telecode, source, updated_at, source_priority)
         VALUES ('丙站', 'BIN', '12306', 1000, 100);
         UPDATE train_identity
           SET train_no = '24000000G11L', checked_at = 5000,
               source = 'manual', source_priority = 400
         WHERE train_code = 'G1';
         INSERT INTO train_override
           (service_date, train_code, train_no, text, source, source_priority,
            checked_at, revision)
         VALUES ('{DATE}', 'G1', '24000000G11L',
                 'G1\n甲站\t08:10\t08:10\n乙站\t10:10\t10:10',
                 '12306', 100, '2026-12-06T12:00:00+08:00', 1);"
    ))
    .unwrap();
    drop(conn);

    let candidate_dir = fixture.root.join("candidate");
    export_bundle(
        &fixture.source_db,
        ExportOptions {
            profile: BundleKind::Candidate,
            service_date: DATE.to_string(),
            out: candidate_dir.clone(),
            force: false,
            base: Some(fixture.bundle_dir.clone()),
            data_dir: PathBuf::new(),
            with_base: false,
        },
    )
    .await
    .unwrap();
    let diff = diff_bundle(&fixture.bundle_dir, &candidate_dir)
        .await
        .unwrap();
    assert!(diff.base_matches);
    assert_eq!(diff.counts.invalid, 0);
    assert_eq!(diff.counts.stale, 0);
    assert_eq!(diff.counts.conflict, 0);
    assert_eq!(
        entry_status(&diff, DiffTable::StationIdentity, "乙站"),
        Some(DiffStatus::Update)
    );
    assert_eq!(
        entry_status(&diff, DiffTable::StationIdentity, "丙站"),
        Some(DiffStatus::Add)
    );
    assert_eq!(
        entry_status(&diff, DiffTable::TrainIdentity, &format!("{DATE}:G1")),
        Some(DiffStatus::Update)
    );
    assert_eq!(
        entry_status(&diff, DiffTable::TrainOverride, &format!("{DATE}:G1")),
        Some(DiffStatus::Update)
    );
    assert!(diff.counts.ignored >= 1);

    let merged_dir = fixture.root.join("merged");
    let merged = merge_bundle(
        &fixture.bundle_dir,
        &candidate_dir,
        MergeOptions {
            out: merged_dir.clone(),
            force: false,
            accept_conflicts: Vec::new(),
        },
    )
    .await
    .unwrap();
    assert!(merged.changed);
    assert_eq!(merged.manifest.kind, BundleKind::Seed);
    assert!(merged.manifest.base_bundle_id.is_none());
    assert_ne!(merged.manifest.bundle_id, seed_manifest.bundle_id);
    assert!(!merged_dir.join("train_override.jsonl").exists());

    let target = fixture.root.join("merged-target").join("snapshots.db");
    import_bundle(&merged_dir, &target).await.unwrap();
    let conn = Connection::open(&target).unwrap();
    let code: String = conn
        .query_row(
            "SELECT telecode FROM station_identity WHERE station_name = '乙站'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(code, "YIZ");
    let added: String = conn
        .query_row(
            "SELECT telecode FROM station_identity WHERE station_name = '丙站'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(added, "BIN");
    let identity: String = conn
        .query_row(
            "SELECT train_no FROM train_identity WHERE train_code = 'G1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(identity, "24000000G11L");
    let schedule: String = conn
        .query_row(
            "SELECT train_no FROM train_schedule WHERE train_code = 'G1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(schedule, "24000000G11L");
    let arrival: i64 = conn
        .query_row(
            "SELECT arrival_minutes FROM train_stop
             WHERE train_code = 'G1' AND stop_sequence = 0",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(arrival, 490);
}

#[tokio::test]
async fn merge_requires_explicit_conflict_acceptance() {
    let fixture = Fixture::new("merge-conflict");
    let conn = Connection::open(&fixture.source_db).unwrap();
    conn.execute(
        "UPDATE station_identity
         SET source = '12306', source_priority = 100, updated_at = 100
         WHERE station_name = '乙站'",
        [],
    )
    .unwrap();
    drop(conn);
    fixture.export().await;

    let conn = Connection::open(&fixture.source_db).unwrap();
    conn.execute(
        "UPDATE station_identity
         SET telecode = 'YIZ', updated_at = 200
         WHERE station_name = '乙站'",
        [],
    )
    .unwrap();
    drop(conn);
    let candidate_dir = fixture.root.join("candidate");
    export_bundle(
        &fixture.source_db,
        ExportOptions {
            profile: BundleKind::Candidate,
            service_date: DATE.to_string(),
            out: candidate_dir.clone(),
            force: false,
            base: Some(fixture.bundle_dir.clone()),
            data_dir: PathBuf::new(),
            with_base: false,
        },
    )
    .await
    .unwrap();
    let diff = diff_bundle(&fixture.bundle_dir, &candidate_dir)
        .await
        .unwrap();
    assert_eq!(diff.counts.conflict, 1);

    let merged_dir = fixture.root.join("merged");
    let error = merge_bundle(
        &fixture.bundle_dir,
        &candidate_dir,
        MergeOptions {
            out: merged_dir.clone(),
            force: false,
            accept_conflicts: Vec::new(),
        },
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("未确认冲突"), "{error}");

    let selector: ConflictSelector = "station_identity:乙站".parse().unwrap();
    merge_bundle(
        &fixture.bundle_dir,
        &candidate_dir,
        MergeOptions {
            out: merged_dir.clone(),
            force: false,
            accept_conflicts: vec![selector],
        },
    )
    .await
    .unwrap();
    let target = fixture.root.join("merged-target").join("snapshots.db");
    import_bundle(&merged_dir, &target).await.unwrap();
    let conn = Connection::open(&target).unwrap();
    let code: String = conn
        .query_row(
            "SELECT telecode FROM station_identity WHERE station_name = '乙站'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(code, "YIZ");
}

#[tokio::test]
async fn rejects_candidate_without_base_bundle_id() {
    let fixture = Fixture::new("candidate-base");
    fixture.export().await;
    let conn = Connection::open(&fixture.source_db).unwrap();
    conn.execute(
        "UPDATE train_identity SET checked_at = 5000 WHERE train_code = 'G1'",
        [],
    )
    .unwrap();
    drop(conn);
    let candidate_dir = fixture.root.join("candidate");
    export_bundle(
        &fixture.source_db,
        ExportOptions {
            profile: BundleKind::Candidate,
            service_date: DATE.to_string(),
            out: candidate_dir.clone(),
            force: false,
            base: Some(fixture.bundle_dir.clone()),
            data_dir: PathBuf::new(),
            with_base: false,
        },
    )
    .await
    .unwrap();

    let path = candidate_dir.join("manifest.json");
    let mut manifest: BundleManifest =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    manifest.base_bundle_id = None;
    let mut bytes = serde_json::to_vec_pretty(&manifest).unwrap();
    bytes.push(b'\n');
    std::fs::write(&path, bytes).unwrap();

    let error = diff_bundle(&fixture.bundle_dir, &candidate_dir)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("baseBundleId"), "{error}");
}

fn entry_status(
    summary: &super::super::DiffSummary,
    table: DiffTable,
    key: &str,
) -> Option<DiffStatus> {
    summary
        .entries
        .iter()
        .find(|entry| entry.table == table && entry.key == key)
        .map(|entry| entry.status)
}

fn jsonl_values(path: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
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
            base: None,
            data_dir: PathBuf::new(),
            with_base: false,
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
