//! 派生数据来源审计：与快照、状态共用 `snapshots.db`。
//!
//! 记录由当前时刻表、手动补站与数据清单推导；内容指纹未变时跳过重写。

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde::Serialize;
use train_core::format_hm;
use train_core::manual_stops::ManualStop;
use train_core::types::{CityLinkSource, Timetable};

use crate::manifest::DataManifest;
use crate::snapshots::open_snapshots_db;

pub const PRIORITY_MANUAL: i64 = 400;
pub const PRIORITY_LULUTONG: i64 = 20;
pub const PRIORITY_UNKNOWN: i64 = 0;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvenanceRecord {
    pub kind: String,
    pub key: String,
    pub source: String,
    pub source_priority: i64,
    pub checked_at: String,
    pub data_version: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvenanceSummary {
    pub kind: String,
    pub source: String,
    pub source_priority: i64,
    pub rows: i64,
    pub latest_checked_at: String,
    pub data_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvenanceBuild {
    pub fingerprint: String,
    pub records: Vec<ProvenanceRecord>,
}

#[derive(Debug, Clone, Default)]
pub struct ProvenanceFilter {
    pub kind: Option<String>,
    pub source: Option<String>,
    pub key: Option<String>,
}

fn source_label(source: CityLinkSource) -> &'static str {
    match source {
        CityLinkSource::Local => "同城车站.txt",
        CityLinkSource::LocalPublic => "同城车站-公开知识.txt",
        CityLinkSource::Official => "同城换乘时间.txt（12306 relay_time）",
        CityLinkSource::Auto => "站名前缀+距离估算",
    }
}

fn pair_key(left: &str, right: &str) -> String {
    if left <= right {
        format!("{left}|{right}")
    } else {
        format!("{right}|{left}")
    }
}

/// 从已加载的时刻表生成来源记录。
pub fn build(
    timetable: &Timetable,
    manual_stops: &[ManualStop],
    manifest: Option<&DataManifest>,
    checked_at: &str,
) -> ProvenanceBuild {
    let data_version = timetable.data_version.as_str();
    let mut records = Vec::new();
    let mut counts = [0usize; 4];
    let mut pair_details = Vec::new();
    let mut auto_minutes = 0i64;

    for station in &timetable.stations {
        for link in &station.links {
            let Some(target) = timetable.stations.get(link.to) else {
                continue;
            };
            if station.name >= target.name {
                continue;
            }
            let index = match link.source {
                CityLinkSource::Local => 0,
                CityLinkSource::LocalPublic => 1,
                CityLinkSource::Official => 2,
                CityLinkSource::Auto => 3,
            };
            counts[index] += 1;
            if link.source == CityLinkSource::Auto {
                auto_minutes += i64::from(link.minutes);
                continue;
            }
            let key = pair_key(&station.name, &target.name);
            pair_details.push(format!("{}|{}|{}", key, link.minutes, link.source.as_str()));
            records.push(ProvenanceRecord {
                kind: "city-link".into(),
                key,
                source: source_label(link.source).into(),
                source_priority: i64::from(link.source.priority()),
                checked_at: if link.checked_at.is_empty() {
                    checked_at.to_string()
                } else {
                    link.checked_at.clone()
                },
                data_version: if link.data_version.is_empty() {
                    data_version.to_string()
                } else {
                    link.data_version.clone()
                },
                detail: format!("minutes={}", link.minutes),
            });
        }
    }

    let sources: [(usize, &str); 4] = [
        (0, "local"),
        (1, "local-public"),
        (2, "official"),
        (3, "auto"),
    ];
    for (index, key) in sources {
        if counts[index] == 0 {
            continue;
        }
        let source = match index {
            0 => CityLinkSource::Local,
            1 => CityLinkSource::LocalPublic,
            2 => CityLinkSource::Official,
            _ => CityLinkSource::Auto,
        };
        records.push(ProvenanceRecord {
            kind: "city-link-source".into(),
            key: key.into(),
            source: source_label(source).into(),
            source_priority: i64::from(source.priority()),
            checked_at: checked_at.to_string(),
            data_version: data_version.to_string(),
            detail: format!("pairs={}", counts[index]),
        });
    }

    for stop in manual_stops {
        records.push(ProvenanceRecord {
            kind: "manual-stop".into(),
            key: format!("{}|{}", stop.code.trim().to_uppercase(), stop.station),
            source: if stop.source.is_empty() {
                "手动停靠站.txt".into()
            } else {
                stop.source.clone()
            },
            source_priority: PRIORITY_MANUAL,
            checked_at: if stop.checked_at.is_empty() {
                checked_at.to_string()
            } else {
                stop.checked_at.clone()
            },
            data_version: data_version.to_string(),
            detail: format!(
                "line={};arr={};dep={};day={}",
                stop.source_line,
                format_hm(stop.arr),
                format_hm(stop.dep),
                stop.day
            ),
        });
    }

    let generated_at = manifest
        .map(|value| value.generated_at.clone())
        .unwrap_or_else(|| checked_at.to_string());
    let coordinates = timetable
        .stations
        .iter()
        .filter(|station| station.has_coord)
        .count();
    for (name, detail) in [
        (
            "全国火车站列表.txt".to_string(),
            format!("stations={}", timetable.stations.len()),
        ),
        (
            "火车站经纬度.txt".to_string(),
            format!("coordinates={coordinates}"),
        ),
    ] {
        let entry = manifest.and_then(|value| value.files.iter().find(|file| file.name == name));
        records.push(ProvenanceRecord {
            kind: "station".into(),
            key: name,
            source: "路路通离线包".into(),
            source_priority: PRIORITY_LULUTONG,
            checked_at: if entry.is_some() {
                generated_at.clone()
            } else {
                checked_at.to_string()
            },
            data_version: entry
                .map(|_| {
                    manifest
                        .map(|value| value.data_version.clone())
                        .unwrap_or_else(|| data_version.to_string())
                })
                .unwrap_or_else(|| data_version.to_string()),
            detail: match entry {
                Some(file) => format!("{};sha256={};size={}", detail, file.sha256, file.size),
                None => format!("{detail};missing-manifest"),
            },
        });
    }

    let platform_entry =
        manifest.and_then(|value| value.files.iter().find(|file| file.name == "站台信息.txt"));
    let platform_count = timetable.platforms.len();
    records.push(ProvenanceRecord {
        kind: "platform".into(),
        key: "站台信息.txt".into(),
        source: if platform_entry.is_some() {
            "路路通 plat.dat".into()
        } else if platform_count > 0 {
            "路路通 plat.dat（无清单）".into()
        } else {
            "unknown".into()
        },
        source_priority: if platform_entry.is_some() || platform_count > 0 {
            PRIORITY_LULUTONG
        } else {
            PRIORITY_UNKNOWN
        },
        checked_at: if platform_entry.is_some() {
            generated_at.clone()
        } else {
            checked_at.to_string()
        },
        data_version: platform_entry
            .map(|_| {
                manifest
                    .map(|value| value.data_version.clone())
                    .unwrap_or_else(|| data_version.to_string())
            })
            .unwrap_or_else(|| data_version.to_string()),
        detail: match platform_entry {
            Some(file) => format!(
                "entries={};sha256={};size={}",
                platform_count, file.sha256, file.size
            ),
            None => format!("entries={platform_count};missing-manifest"),
        },
    });

    let manual_fingerprint = manual_stops
        .iter()
        .map(|stop| {
            format!(
                "{}:{}:{}:{}:{}:{}:{}",
                stop.code,
                stop.station,
                stop.arr,
                stop.dep,
                stop.day,
                stop.source_line,
                stop.source
            )
        })
        .collect::<Vec<_>>()
        .join(";");
    let fingerprint = [
        data_version.to_string(),
        timetable.service_date.clone(),
        manifest
            .map(|value| value.generated_at.clone())
            .unwrap_or_default(),
        format!("local={}", counts[0]),
        format!("official={}", counts[1]),
        format!("auto={}:{}", counts[2], auto_minutes),
        format!("manual={manual_fingerprint}"),
        format!("platform={platform_count}"),
        format!("stations={}", timetable.stations.len()),
        format!("coordinates={coordinates}"),
        pair_details.join(";"),
    ]
    .join("|");

    ProvenanceBuild {
        fingerprint,
        records,
    }
}

pub struct SqliteProvenanceStore {
    conn: Connection,
}

pub struct RecordResult {
    pub written: usize,
    pub skipped: bool,
}

impl SqliteProvenanceStore {
    pub fn open(path: &Path) -> Result<Self> {
        Ok(Self {
            conn: open_snapshots_db(path)?,
        })
    }

    /// 内容指纹没变时跳过；变化时整批 upsert，并删除本次没出现的旧行。
    pub fn record(&mut self, build: &ProvenanceBuild, now: &str) -> Result<RecordResult> {
        let state: Option<String> = self
            .conn
            .query_row(
                "SELECT fingerprint FROM derived_provenance_state WHERE key = 'dataset'",
                [],
                |row| row.get(0),
            )
            .ok();
        if state.as_deref() == Some(build.fingerprint.as_str()) {
            return Ok(RecordResult {
                written: 0,
                skipped: true,
            });
        }

        let run_id = next_run_id(now);
        let tx = self.conn.transaction()?;
        {
            let mut upsert = tx.prepare(
                "INSERT INTO derived_provenance
                   (kind, key, source, source_priority, checked_at, data_version, detail, run_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(kind, key) DO UPDATE SET
                   source = excluded.source,
                   source_priority = excluded.source_priority,
                   checked_at = CASE
                     WHEN derived_provenance.source = excluded.source
                       AND derived_provenance.source_priority = excluded.source_priority
                       AND derived_provenance.data_version = excluded.data_version
                       AND derived_provenance.detail = excluded.detail
                     THEN derived_provenance.checked_at
                     ELSE excluded.checked_at
                   END,
                   data_version = excluded.data_version,
                   detail = excluded.detail,
                   run_id = excluded.run_id",
            )?;
            for record in &build.records {
                upsert.execute(params![
                    record.kind,
                    record.key,
                    record.source,
                    record.source_priority,
                    record.checked_at,
                    record.data_version,
                    record.detail,
                    run_id,
                ])?;
            }
            tx.execute(
                "DELETE FROM derived_provenance WHERE run_id <> ?1",
                params![run_id],
            )?;
            tx.execute(
                "INSERT INTO derived_provenance_state (key, fingerprint, updated_at)
                 VALUES ('dataset', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET
                   fingerprint = excluded.fingerprint,
                   updated_at = excluded.updated_at",
                params![build.fingerprint, now],
            )?;
        }
        tx.commit()?;
        Ok(RecordResult {
            written: build.records.len(),
            skipped: false,
        })
    }

    pub fn list(&self, filter: &ProvenanceFilter) -> Result<Vec<ProvenanceRecord>> {
        let mut where_parts = Vec::new();
        let mut values: Vec<String> = Vec::new();
        if let Some(kind) = &filter.kind {
            where_parts.push("kind = ?");
            values.push(kind.clone());
        }
        if let Some(source) = &filter.source {
            where_parts.push("source = ?");
            values.push(source.clone());
        }
        if let Some(key) = &filter.key {
            where_parts.push("key = ?");
            values.push(key.clone());
        }
        let mut sql = String::from("SELECT * FROM derived_provenance");
        if !where_parts.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&where_parts.join(" AND "));
        }
        sql.push_str(" ORDER BY kind, source_priority DESC, key");
        let mut statement = self.conn.prepare(&sql)?;
        let param_refs: Vec<&dyn rusqlite::ToSql> = values
            .iter()
            .map(|value| value as &dyn rusqlite::ToSql)
            .collect();
        let rows = statement.query_map(param_refs.as_slice(), |row| {
            Ok(ProvenanceRecord {
                kind: row.get("kind")?,
                key: row.get("key")?,
                source: row.get("source")?,
                source_priority: row.get("source_priority")?,
                checked_at: row.get("checked_at")?,
                data_version: row.get("data_version")?,
                detail: row.get("detail")?,
            })
        })?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }

    pub fn summary(&self) -> Result<Vec<ProvenanceSummary>> {
        let mut statement = self.conn.prepare(
            "SELECT kind, source, source_priority,
                    COUNT(*) AS rows,
                    MAX(checked_at) AS latest_checked_at,
                    MAX(data_version) AS data_version
             FROM derived_provenance
             GROUP BY kind, source, source_priority
             ORDER BY kind, source_priority DESC, source",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(ProvenanceSummary {
                kind: row.get("kind")?,
                source: row.get("source")?,
                source_priority: row.get("source_priority")?,
                rows: row.get("rows")?,
                latest_checked_at: row
                    .get::<_, Option<String>>("latest_checked_at")?
                    .unwrap_or_default(),
                data_version: row
                    .get::<_, Option<String>>("data_version")?
                    .unwrap_or_default(),
            })
        })?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }

    pub fn count(&self) -> Result<i64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM derived_provenance", [], |row| {
                row.get(0)
            })
            .context("统计来源记录失败")
    }
}

fn next_run_id(now: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or_default();
    format!(
        "{now}-{:x}{:x}",
        nanos,
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(label: &str) -> TempDir {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "train-provenance-{label}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }

    fn record(kind: &str, key: &str, detail: &str, checked_at: &str) -> ProvenanceRecord {
        ProvenanceRecord {
            kind: kind.into(),
            key: key.into(),
            source: "测试来源".into(),
            source_priority: PRIORITY_MANUAL,
            checked_at: checked_at.into(),
            data_version: "20261130".into(),
            detail: detail.into(),
        }
    }

    #[test]
    fn fingerprint_skips_duplicates_and_prunes_replaced_rows() {
        let temp = temp_dir("dedupe");
        let mut store = SqliteProvenanceStore::open(&temp.0.join("snapshots.db")).unwrap();
        let build = ProvenanceBuild {
            fingerprint: "dataset-v1".into(),
            records: vec![
                record(
                    "city-link",
                    "上海|北京",
                    "minutes=30",
                    "2026-11-30T02:00:00.000Z",
                ),
                record(
                    "platform",
                    "站台信息.txt",
                    "entries=1;sha256=abc123;size=42",
                    "2026-11-30T01:00:00.000Z",
                ),
            ],
        };

        let first = store.record(&build, "2026-11-30T04:00:00.000Z").unwrap();
        assert!(!first.skipped);
        assert_eq!(first.written, build.records.len());
        assert_eq!(store.count().unwrap(), build.records.len() as i64);

        let again = store.record(&build, "2026-11-30T05:00:00.000Z").unwrap();
        assert!(again.skipped);
        assert_eq!(store.count().unwrap(), build.records.len() as i64);

        let changed = ProvenanceBuild {
            fingerprint: "dataset-v1-changed".into(),
            records: vec![record(
                "city-link",
                "上海|北京",
                "minutes=99",
                "2026-12-01T00:00:00.000Z",
            )],
        };
        let third = store.record(&changed, "2026-12-01T04:00:00.000Z").unwrap();
        assert!(!third.skipped);

        assert!(
            store
                .list(&ProvenanceFilter {
                    kind: Some("platform".into()),
                    ..ProvenanceFilter::default()
                })
                .unwrap()
                .is_empty()
        );
        let city = store
            .list(&ProvenanceFilter {
                kind: Some("city-link".into()),
                ..ProvenanceFilter::default()
            })
            .unwrap();
        assert_eq!(city.len(), 1);
        assert_eq!(city[0].detail, "minutes=99");
        assert_eq!(city[0].checked_at, "2026-12-01T00:00:00.000Z");
        assert!(
            store
                .summary()
                .unwrap()
                .iter()
                .any(|row| row.kind == "city-link")
        );
    }
}
