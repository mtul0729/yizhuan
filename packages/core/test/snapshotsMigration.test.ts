/** 旧版 snapshots.db 升级：补 revision / 内容哈希 / 状态版本列，且可重复打开。 */
import { afterEach, describe, expect, it } from 'bun:test';
import { Database } from 'bun:sqlite';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { SqliteServiceStatusStore } from '../src/server/serviceStatusStore';
import { SqliteSnapshotStore } from '../src/server/snapshotStore';
import { hashSnapshotText, SNAPSHOTS_SCHEMA_VERSION } from '../src/server/snapshotsDb';
import { RunStatus } from '../src/types';

const dirs: string[] = [];

function tempDir(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'yizhuan-migration-'));
  dirs.push(dir);
  return dir;
}

function createV1Database(file: string): void {
  const db = new Database(file, { create: true });
  db.exec(`
    CREATE TABLE dated_snapshot (
      service_date TEXT PRIMARY KEY,
      text TEXT NOT NULL,
      train_count INTEGER NOT NULL DEFAULT 0,
      data_version TEXT NOT NULL DEFAULT '',
      fetched_at TEXT NOT NULL DEFAULT '',
      source TEXT NOT NULL DEFAULT ''
    );
    CREATE TABLE train_service_status (
      train_code TEXT NOT NULL,
      service_date TEXT NOT NULL,
      status INTEGER NOT NULL,
      checked_at INTEGER NOT NULL,
      source TEXT NOT NULL DEFAULT '',
      PRIMARY KEY (train_code, service_date)
    );
  `);
  const text = [
    '离线数据版本：old',
    '开行日期：2026/12/07',
    '共计1趟',
    '',
    'G1', '甲站\t08:00\t08:00', '乙站\t10:00\t10:00', '',
  ].join('\n');
  db.query(`
    INSERT INTO dated_snapshot
      (service_date, text, train_count, data_version, fetched_at, source)
    VALUES ('2026-12-07', ?, 1, 'old', '2026-11-30T00:00:00.000Z', 'lulutong')
  `).run(text);
  db.query(`
    INSERT INTO train_service_status
      (train_code, service_date, status, checked_at, source)
    VALUES ('G1', '2026-12-07', ?, 1000, '12306')
  `).run(RunStatus.Running);
  db.close();
}

afterEach(() => {
  while (dirs.length > 0) fs.rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('snapshots.db 迁移', () => {
  it('旧库升级后保留现有快照与状态，并写入 schema 版本', async () => {
    const dir = tempDir();
    const file = path.join(dir, 'snapshots.db');
    createV1Database(file);

    const snapshot = new SqliteSnapshotStore(file);
    const status = new SqliteServiceStatusStore(file);
    try {
      const meta = snapshot.list()[0];
      expect(meta.revision).toBe(1);
      expect(meta.contentHash?.length).toBe(64);
      expect((await status.read('G1', '2026-12-07'))?.status).toBe(RunStatus.Running);
      expect((await status.read('G1', '2026-12-07'))?.snapshotRevision).toBe(1);
    } finally {
      snapshot.close();
      status.close();
    }

    const raw = new Database(file);
    const version = raw.query('PRAGMA user_version').get() as { user_version: number };
    expect(Number(version.user_version)).toBe(SNAPSHOTS_SCHEMA_VERSION);
    const statusColumns = raw.query('PRAGMA table_info(train_service_status)')
      .all() as Array<{ name: string }>;
    expect(statusColumns.some((column) => column.name === 'train_no')).toBe(true);
    expect(statusColumns.some((column) => column.name === 'source_priority')).toBe(true);
    const migrated = raw.query(
      "SELECT source_priority FROM train_service_status WHERE train_code = 'G1'",
    ).get() as { source_priority: number };
    expect(migrated.source_priority).toBe(100);
    const tables = raw.query(
      "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name",
    ).all() as Array<{ name: string }>;
    expect(tables.map((table) => table.name)).toContain('train_identity');
    expect(tables.map((table) => table.name)).toContain('station_identity');
    expect(tables.map((table) => table.name)).toContain('station_departure');
    expect(tables.map((table) => table.name)).toContain('train_schedule');
    expect(tables.map((table) => table.name)).toContain('train_stop');
    expect(tables.map((table) => table.name)).toContain('discovery_audit');
    expect(tables.map((table) => table.name)).toContain('discovery_plan_effect');
    expect(tables.map((table) => table.name)).toContain('derived_provenance');
    expect(tables.map((table) => table.name)).toContain('derived_provenance_state');
    const auditColumns = raw.query('PRAGMA table_info(discovery_audit)')
      .all() as Array<{ name: string }>;
    expect(auditColumns.map((column) => column.name)).toEqual(expect.arrayContaining([
      'skip_no_train_no',
      'skip_not_in_sequence',
      'skip_sparse_stops',
      'skip_other',
    ]));
    const snapshotColumns = raw.query('PRAGMA table_info(dated_snapshot)')
      .all() as Array<{ name: string }>;
    expect(snapshotColumns.some((column) => column.name === 'station_index_revision')).toBe(true);
    const trainIdentityColumns = raw.query('PRAGMA table_info(train_identity)')
      .all() as Array<{ name: string }>;
    expect(trainIdentityColumns.some((column) => column.name === 'source_priority')).toBe(true);
    const stationIdentityColumns = raw.query('PRAGMA table_info(station_identity)')
      .all() as Array<{ name: string }>;
    expect(stationIdentityColumns.some((column) => column.name === 'source_priority')).toBe(true);
    raw.close();

    // 再次打开不应重复加列或改写 revision。
    const reopened = new SqliteSnapshotStore(file);
    try {
      expect(reopened.list()[0].revision).toBe(1);
    } finally {
      reopened.close();
    }
  });

  it('v5 升级时把身份表回填进正文，而不是给旧正文留兼容分支', async () => {
    const dir = tempDir();
    const file = path.join(dir, 'snapshots.db');
    const text = [
      '离线数据版本：test',
      '开行日期：2026/12/07',
      '共计1趟',
      '',
      'G1', '甲站\t08:00\t08:00', '乙站\t10:00\t10:00', '',
    ].join('\n');
    const store = new SqliteSnapshotStore(file);
    await store.write('2026-12-07', text);
    store.close();

    const raw = new Database(file);
    raw.exec('PRAGMA user_version = 5');
    raw.query(`
      INSERT INTO train_identity
        (train_code, service_date, train_no, snapshot_revision, checked_at, source)
      VALUES ('G1', '2026-12-07', '24000000G10L', 1, 1000, '12306')
    `).run();
    raw.query(`
      INSERT INTO station_identity (station_name, telecode, source, updated_at)
      VALUES ('甲站', 'JIA', 'lulutong', 1000), ('乙站', 'YIZ', 'lulutong', 1000)
    `).run();
    raw.close();

    const migrated = new SqliteSnapshotStore(file);
    try {
      const body = migrated.read('2026-12-07')?.text || '';
      expect(body).toContain('@train_no 24000000G10L\nG1');
      expect(body).toContain('甲站\t08:00\t08:00\tJIA');
      expect(migrated.list()[0].contentHash).toBe(hashSnapshotText(text));
      expect(migrated.list()[0].revision).toBe(1);
    } finally {
      migrated.close();
    }

    // 再次打开不应重复插入身份行。
    const reopened = new SqliteSnapshotStore(file);
    try {
      expect((reopened.read('2026-12-07')?.text.match(/@train_no/g) || []).length).toBe(1);
    } finally {
      reopened.close();
    }
  });
});
