/**
 * `snapshots.db` 的唯一建库入口：三张数据表共用一份 schema 版本。
 *
 * 旧版本只靠 `CREATE TABLE IF NOT EXISTS`，新增列时无法判断库是否需要升级。
 * 这里用 `PRAGMA user_version` 记录版本，迁移必须可重复执行（幂等），
 * 因为早期数据库虽然表已存在，user_version 仍是 0。
 */
import { Database } from 'bun:sqlite';
import { createHash } from 'node:crypto';
import { mkdirSync } from 'node:fs';
import path from 'node:path';
import { stripSnapshotIdentityMetadata } from '../snapshotIdentity';
import { applyTrainOverrides } from '../trainOverride';
import { parseSnapshotSchedules, readStationCodes, replaceSchedules } from './scheduleStore';
import { reenrichAllStoredSnapshots } from './snapshotIdentity';

export const SNAPSHOTS_SCHEMA_VERSION = 12;

/**
 * 内容哈希只覆盖排班正文。稳定身份（`@train_no`、站电报码）补齐或更正时，
 * 时刻表本身没有变化，不应让逐车开行状态失效。
 */
export function hashSnapshotText(text: string): string {
  return createHash('sha256').update(stripSnapshotIdentityMetadata(text)).digest('hex');
}

function userVersion(db: Database): number {
  const row = db.query('PRAGMA user_version').get() as { user_version?: number } | null;
  return Number(row?.user_version || 0);
}

function columns(db: Database, table: string): Set<string> {
  const rows = db.query('PRAGMA table_info(' + table + ')').all() as Array<{ name: string }>;
  return new Set(rows.map((row) => String(row.name)));
}

function addColumn(db: Database, table: string, column: string, definition: string): void {
  if (columns(db, table).has(column)) return;
  db.exec('ALTER TABLE ' + table + ' ADD COLUMN ' + column + ' ' + definition);
}

function migrateToV1(db: Database): void {
  db.exec(`
    CREATE TABLE IF NOT EXISTS dated_snapshot (
      service_date TEXT PRIMARY KEY,
      text TEXT NOT NULL,
      train_count INTEGER NOT NULL DEFAULT 0,
      data_version TEXT NOT NULL DEFAULT '',
      fetched_at TEXT NOT NULL DEFAULT '',
      source TEXT NOT NULL DEFAULT ''
    );
    CREATE TABLE IF NOT EXISTS train_service_status (
      train_code TEXT NOT NULL,
      service_date TEXT NOT NULL,
      status INTEGER NOT NULL,
      checked_at INTEGER NOT NULL,
      source TEXT NOT NULL DEFAULT '',
      PRIMARY KEY (train_code, service_date)
    );
    CREATE INDEX IF NOT EXISTS train_service_status_checked
      ON train_service_status (checked_at);
    CREATE TABLE IF NOT EXISTS service_day (
      service_date TEXT PRIMARY KEY,
      status TEXT NOT NULL,
      source TEXT NOT NULL DEFAULT '',
      data_version TEXT NOT NULL DEFAULT '',
      train_count INTEGER NOT NULL DEFAULT 0,
      fetched_at TEXT NOT NULL DEFAULT '',
      error TEXT NOT NULL DEFAULT ''
    );
    CREATE TABLE IF NOT EXISTS refresh_job (
      kind TEXT NOT NULL,
      key TEXT NOT NULL,
      service_date TEXT NOT NULL,
      state TEXT NOT NULL,
      priority INTEGER NOT NULL DEFAULT 0,
      attempts INTEGER NOT NULL DEFAULT 0,
      last_error TEXT NOT NULL DEFAULT '',
      not_before INTEGER NOT NULL DEFAULT 0,
      created_at TEXT NOT NULL,
      started_at TEXT NOT NULL DEFAULT '',
      finished_at TEXT NOT NULL DEFAULT '',
      PRIMARY KEY (kind, key)
    );
    CREATE INDEX IF NOT EXISTS refresh_job_due
      ON refresh_job (state, not_before, priority);
  `);
}

function migrateToV2(db: Database): void {
  addColumn(db, 'dated_snapshot', 'revision', 'INTEGER NOT NULL DEFAULT 0');
  addColumn(db, 'dated_snapshot', 'content_hash', "TEXT NOT NULL DEFAULT ''");
  addColumn(db, 'train_service_status', 'snapshot_revision', 'INTEGER NOT NULL DEFAULT 0');
  addColumn(db, 'train_service_status', 'attempts', 'INTEGER NOT NULL DEFAULT 0');
  addColumn(db, 'train_service_status', 'last_attempt_at', 'INTEGER NOT NULL DEFAULT 0');
  db.exec(`
    CREATE INDEX IF NOT EXISTS train_service_status_service
      ON train_service_status (service_date);
  `);

  // 旧库里的快照没有 revision：补成 1，并按正文回填内容哈希。
  db.exec('UPDATE dated_snapshot SET revision = 1 WHERE revision = 0');
  const rows = db
    .query("SELECT service_date, text FROM dated_snapshot WHERE content_hash = ''")
    .all() as Array<{ service_date: string; text: string }>;
  const update = db.query('UPDATE dated_snapshot SET content_hash = ? WHERE service_date = ?');
  for (const row of rows) update.run(hashSnapshotText(String(row.text || '')), row.service_date);

  // 旧状态是在这份快照上核验出来的，跟随补到 rev1，避免升级瞬间全部失效。
  db.exec(`
    UPDATE train_service_status
    SET snapshot_revision = 1,
        last_attempt_at = CASE WHEN last_attempt_at = 0 THEN checked_at ELSE last_attempt_at END
    WHERE snapshot_revision = 0
      AND service_date IN (SELECT service_date FROM dated_snapshot)
  `);
}

function migrateToV3(db: Database): void {
  addColumn(db, 'train_service_status', 'train_no', "TEXT NOT NULL DEFAULT ''");
  db.exec(`
    CREATE TABLE IF NOT EXISTS train_identity (
      train_code TEXT NOT NULL,
      service_date TEXT NOT NULL,
      train_no TEXT NOT NULL,
      snapshot_revision INTEGER NOT NULL DEFAULT 0,
      checked_at INTEGER NOT NULL,
      source TEXT NOT NULL DEFAULT '',
      PRIMARY KEY (train_code, service_date)
    );
    CREATE INDEX IF NOT EXISTS train_identity_checked
      ON train_identity (checked_at);
    CREATE TABLE IF NOT EXISTS station_identity (
      station_name TEXT PRIMARY KEY,
      telecode TEXT NOT NULL,
      source TEXT NOT NULL DEFAULT '',
      updated_at INTEGER NOT NULL
    );
  `);
  db.exec(`
    UPDATE train_service_status
    SET train_no = COALESCE((
      SELECT i.train_no FROM train_identity i
      WHERE i.train_code = train_service_status.train_code
        AND i.service_date = train_service_status.service_date
    ), '')
    WHERE train_no = ''
  `);
}

function migrateToV4(db: Database): void {
  addColumn(db, 'train_service_status', 'source_priority', 'INTEGER NOT NULL DEFAULT 0');
  // 旧行按来源回填：12306 权威，路路通只作为低优先级停运标记。
  db.exec(`
    UPDATE train_service_status
    SET source_priority = CASE source
      WHEN '12306' THEN 100
      WHEN 'lulutong' THEN 20
      ELSE 0
    END
    WHERE source_priority = 0
  `);
}

function migrateToV5(db: Database): void {
  addColumn(db, 'dated_snapshot', 'station_index_revision', 'INTEGER NOT NULL DEFAULT 0');
  db.exec(`
    CREATE TABLE IF NOT EXISTS station_departure (
      service_date TEXT NOT NULL,
      station_name TEXT NOT NULL,
      station_code TEXT NOT NULL DEFAULT '',
      train_code TEXT NOT NULL,
      dep_min INTEGER NOT NULL,
      stop_seq INTEGER NOT NULL DEFAULT 0,
      cancelled INTEGER NOT NULL DEFAULT 0,
      PRIMARY KEY (service_date, station_name, train_code, stop_seq)
    );
    CREATE INDEX IF NOT EXISTS station_departure_query
      ON station_departure (station_name, service_date, dep_min);
  `);
}

function migrateToV6(db: Database): void {
  // v6：快照正文携带稳定身份。把身份表里已有的 train_no / 站码回填进旧正文，
  // 迁移后不再存在“有无身份元数据”两种正文。
  reenrichAllStoredSnapshots(db);

  const rows = db
    .query('SELECT service_date, text FROM dated_snapshot')
    .all() as Array<{ service_date: string; text: string }>;
  const update = db.query('UPDATE dated_snapshot SET content_hash = ? WHERE service_date = ?');
  for (const row of rows) {
    update.run(hashSnapshotText(String(row.text || '')), row.service_date);
  }
}

function migrateToV7(db: Database): void {
  // v7：上游只读增强的持久缓存。按 namespace + key 隔离整条结果与票价，
  // 过期行在读取时删除，不参与快照、状态或账本的版本判断。
  db.exec(`
    CREATE TABLE IF NOT EXISTS upstream_cache (
      namespace TEXT NOT NULL,
      key TEXT NOT NULL,
      value TEXT NOT NULL,
      fetched_at INTEGER NOT NULL,
      expires_at INTEGER NOT NULL,
      PRIMARY KEY (namespace, key)
    );
    CREATE INDEX IF NOT EXISTS upstream_cache_expiry
      ON upstream_cache (expires_at);
  `);
}

function migrateToV8(db: Database): void {
  // v8：按车次覆盖。单趟补全/校正只写一行，不重写整日正文，也不改
  // `dated_snapshot.revision`，避免校正一趟车就让当天全部状态失效。
  db.exec(`
    CREATE TABLE IF NOT EXISTS train_override (
      service_date TEXT NOT NULL,
      train_code TEXT NOT NULL,
      train_no TEXT NOT NULL DEFAULT '',
      text TEXT NOT NULL,
      source TEXT NOT NULL DEFAULT '',
      source_priority INTEGER NOT NULL DEFAULT 0,
      checked_at TEXT NOT NULL DEFAULT '',
      revision INTEGER NOT NULL DEFAULT 1,
      PRIMARY KEY (service_date, train_code)
    );
    CREATE INDEX IF NOT EXISTS train_override_date
      ON train_override (service_date);
  `);
}

function migrateToV9(db: Database): void {
  // v9：按查询补全的观测数据。只做聚合，不记录每次查询事件；同一服务日、
  // 站对与来源共用一行，长期运行也不会按查询次数线性膨胀。
  db.exec(`
    CREATE TABLE IF NOT EXISTS discovery_audit (
      service_date TEXT NOT NULL,
      from_station TEXT NOT NULL,
      to_station TEXT NOT NULL,
      source TEXT NOT NULL,
      runs INTEGER NOT NULL DEFAULT 0,
      cached_runs INTEGER NOT NULL DEFAULT 0,
      queried INTEGER NOT NULL DEFAULT 0,
      candidates INTEGER NOT NULL DEFAULT 0,
      missing INTEGER NOT NULL DEFAULT 0,
      attempted INTEGER NOT NULL DEFAULT 0,
      created INTEGER NOT NULL DEFAULT 0,
      updated INTEGER NOT NULL DEFAULT 0,
      unchanged INTEGER NOT NULL DEFAULT 0,
      skipped INTEGER NOT NULL DEFAULT 0,
      failed INTEGER NOT NULL DEFAULT 0,
      request_failures INTEGER NOT NULL DEFAULT 0,
      budget_skipped INTEGER NOT NULL DEFAULT 0,
      last_remaining INTEGER NOT NULL DEFAULT 0,
      last_at TEXT NOT NULL DEFAULT '',
      PRIMARY KEY (service_date, from_station, to_station, source)
    );
    CREATE INDEX IF NOT EXISTS discovery_audit_date
      ON discovery_audit (service_date);
    CREATE TABLE IF NOT EXISTS discovery_plan_effect (
      service_date TEXT NOT NULL,
      from_station TEXT NOT NULL,
      to_station TEXT NOT NULL,
      runs INTEGER NOT NULL DEFAULT 0,
      plans_before INTEGER NOT NULL DEFAULT 0,
      plans_after INTEGER NOT NULL DEFAULT 0,
      plans_added INTEGER NOT NULL DEFAULT 0,
      improved_runs INTEGER NOT NULL DEFAULT 0,
      unchanged_runs INTEGER NOT NULL DEFAULT 0,
      last_at TEXT NOT NULL DEFAULT '',
      PRIMARY KEY (service_date, from_station, to_station)
    );
    CREATE INDEX IF NOT EXISTS discovery_plan_effect_date
      ON discovery_plan_effect (service_date);
  `);
}

function migrateToV10(db: Database): void {
  // v10：跳过归因。分母不变，只把原因拆成四类；旧行保持 0，
  // 统计时用 skipped 与四项之和的差额显示“未归因”。
  addColumn(db, 'discovery_audit', 'skip_no_train_no', 'INTEGER NOT NULL DEFAULT 0');
  addColumn(db, 'discovery_audit', 'skip_not_in_sequence', 'INTEGER NOT NULL DEFAULT 0');
  addColumn(db, 'discovery_audit', 'skip_sparse_stops', 'INTEGER NOT NULL DEFAULT 0');
  addColumn(db, 'discovery_audit', 'skip_other', 'INTEGER NOT NULL DEFAULT 0');
}

function migrateToV11(db: Database): void {
  // v11：派生数据来源。城市接驳按站对、手动补站按行、站台与站点文件按版本
  // 记录来源；身份表补 source_priority，旧行按现有 source 回填。
  addColumn(db, 'train_identity', 'source_priority', 'INTEGER NOT NULL DEFAULT 0');
  addColumn(db, 'station_identity', 'source_priority', 'INTEGER NOT NULL DEFAULT 0');
  db.exec(`
    UPDATE train_identity
    SET source_priority = CASE
      WHEN source LIKE '12306%' THEN 100
      WHEN source = 'lulutong' THEN 20
      WHEN source = 'manual' THEN 400
      ELSE 0
    END
    WHERE source_priority = 0;
    UPDATE station_identity
    SET source_priority = CASE
      WHEN source LIKE '12306%' THEN 100
      WHEN source = 'lulutong' THEN 20
      WHEN source = 'manual' THEN 400
      ELSE 0
    END
    WHERE source_priority = 0;
  `);
  db.exec(`
    CREATE TABLE IF NOT EXISTS derived_provenance (
      kind TEXT NOT NULL,
      key TEXT NOT NULL,
      source TEXT NOT NULL,
      source_priority INTEGER NOT NULL DEFAULT 0,
      checked_at TEXT NOT NULL DEFAULT '',
      data_version TEXT NOT NULL DEFAULT '',
      detail TEXT NOT NULL DEFAULT '',
      run_id TEXT NOT NULL DEFAULT '',
      PRIMARY KEY (kind, key)
    );
    CREATE INDEX IF NOT EXISTS derived_provenance_source
      ON derived_provenance (source, source_priority);
    CREATE INDEX IF NOT EXISTS derived_provenance_run
      ON derived_provenance (run_id);
    CREATE TABLE IF NOT EXISTS derived_provenance_state (
      key TEXT PRIMARY KEY,
      fingerprint TEXT NOT NULL,
      updated_at TEXT NOT NULL
    );
  `);
}

function migrateToV12(db: Database): void {
  db.exec(`
    CREATE TABLE IF NOT EXISTS train_schedule (
      service_date TEXT NOT NULL,
      train_code TEXT NOT NULL,
      train_no TEXT NOT NULL DEFAULT '',
      cancelled INTEGER NOT NULL DEFAULT 0,
      data_version TEXT NOT NULL DEFAULT '',
      source TEXT NOT NULL DEFAULT '',
      source_priority INTEGER NOT NULL DEFAULT 0,
      revision INTEGER NOT NULL DEFAULT 0,
      PRIMARY KEY (service_date, train_code)
    );
    CREATE INDEX IF NOT EXISTS train_schedule_date
      ON train_schedule (service_date);
    CREATE TABLE IF NOT EXISTS train_stop (
      service_date TEXT NOT NULL,
      train_code TEXT NOT NULL,
      stop_sequence INTEGER NOT NULL,
      station_name TEXT NOT NULL,
      station_code TEXT NOT NULL DEFAULT '',
      arrival_minutes INTEGER NOT NULL,
      departure_minutes INTEGER NOT NULL,
      PRIMARY KEY (service_date, train_code, stop_sequence)
    );
    CREATE INDEX IF NOT EXISTS train_stop_station
      ON train_stop (station_name, service_date, departure_minutes);
    CREATE INDEX IF NOT EXISTS train_stop_train
      ON train_stop (service_date, train_code);
  `);

  const stationCodes = readStationCodes(db);

  const overridesByDate = new Map<string, Array<{ trainCode: string; text: string }>>();
  const overrideRows = db
    .query('SELECT service_date, train_code, text FROM train_override')
    .all() as Array<{ service_date: string; train_code: string; text: string }>;
  for (const row of overrideRows) {
    const list = overridesByDate.get(row.service_date) || [];
    list.push({ trainCode: row.train_code, text: row.text });
    overridesByDate.set(row.service_date, list);
  }

  const snapshots = db
    .query('SELECT service_date, text, data_version, source, revision FROM dated_snapshot')
    .all() as Array<{
    service_date: string;
    text: string;
    data_version: string;
    source: string;
    revision: number;
  }>;
  for (const snapshot of snapshots) {
    const merged = applyTrainOverrides(
      snapshot.text,
      overridesByDate.get(snapshot.service_date) || [],
    );
    const schedules = parseSnapshotSchedules(snapshot.service_date, merged, stationCodes);
    replaceSchedules(db, snapshot.service_date, schedules, {
      dataVersion: snapshot.data_version,
      source: snapshot.source,
      revision: snapshot.revision,
    });
  }
  db.exec('UPDATE dated_snapshot SET station_index_revision = 0;');
}

const MIGRATIONS: Array<(db: Database) => void> = [
  migrateToV1,
  migrateToV2,
  migrateToV3,
  migrateToV4,
  migrateToV5,
  migrateToV6,
  migrateToV7,
  migrateToV8,
  migrateToV9,
  migrateToV10,
  migrateToV11,
  migrateToV12,
];

/** 打开并升级数据库；调用方共享同一连接即可参与事务。 */
export function openSnapshotsDb(file: string): Database {
  mkdirSync(path.dirname(file), { recursive: true });
  const db = new Database(file, { create: true });
  db.exec('PRAGMA journal_mode = WAL;');
  db.exec('PRAGMA busy_timeout = 3000;');
  const current = userVersion(db);
  for (let version = current; version < MIGRATIONS.length; version++) {
    db.transaction(() => {
      MIGRATIONS[version](db);
      db.exec('PRAGMA user_version = ' + (version + 1));
    })();
  }
  return db;
}
