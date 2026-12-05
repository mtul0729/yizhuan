/**
 * 把稳定身份写进快照正文：`@train_no` 与停靠站电报码。
 *
 * 身份表是采集入口，正文是长期副本；两者由同一套迁移 / 回填函数保持一致，
 * 不给旧正文保留第二条解析路径。
 */
import type { Database } from 'bun:sqlite';
import { enrichSnapshotIdentity, stationKeyOf } from '../snapshotIdentity';
import { replaceSchedulesFromText } from './scheduleStore';

interface SnapshotIdentityMaps {
  trainNos: Map<string, string>;
  stationCodes: Map<string, string>;
}

function loadIdentityMaps(db: Database, serviceDate: string): SnapshotIdentityMaps {
  const trainNos = new Map<string, string>();
  const trainRows = db
    .query(`
      SELECT train_code, train_no FROM train_identity
      WHERE service_date = ? AND train_no <> ''
    `)
    .all(serviceDate) as Array<{ train_code: string; train_no: string }>;
  for (let i = 0; i < trainRows.length; i++) {
    const code = String(trainRows[i].train_code || '');
    const trainNo = String(trainRows[i].train_no || '');
    if (code && trainNo) trainNos.set(code, trainNo);
  }

  const stationCodes = new Map<string, string>();
  const stationRows = db
    .query('SELECT station_name, telecode FROM station_identity')
    .all() as Array<{ station_name: string; telecode: string }>;
  for (let i = 0; i < stationRows.length; i++) {
    const name = stationKeyOf(String(stationRows[i].station_name || ''));
    const code = String(stationRows[i].telecode || '').toUpperCase();
    if (name && /^[A-Z]{3}$/.test(code)) stationCodes.set(name, code);
  }
  return { trainNos, stationCodes };
}

/** 写入前补齐正文身份；没有任何身份数据时原样返回。 */
export function enrichSnapshotFromDb(
  db: Database,
  serviceDate: string,
  text: string,
): string {
  const maps = loadIdentityMaps(db, serviceDate);
  if (maps.trainNos.size === 0 && maps.stationCodes.size === 0) return text;
  return enrichSnapshotIdentity(text, maps.trainNos, maps.stationCodes);
}

/** 身份晚到后就地重写已存正文，返回正文是否变化。 */
export function reenrichStoredSnapshot(db: Database, serviceDate: string): boolean {
  const row = db
    .query(`
      SELECT text, data_version, source, revision
      FROM dated_snapshot WHERE service_date = ?
    `)
    .get(serviceDate) as {
    text?: string;
    data_version?: string;
    source?: string;
    revision?: number;
  } | null;
  if (!row) return false;
  const text = String(row.text || '');
  const enriched = enrichSnapshotFromDb(db, serviceDate, text);
  if (enriched === text) return false;
  db.query('UPDATE dated_snapshot SET text = ? WHERE service_date = ?')
    .run(enriched, serviceDate);
  replaceSchedulesFromText(db, serviceDate, enriched, {
    dataVersion: String(row.data_version || ''),
    source: String(row.source || ''),
    revision: Number(row.revision || 0),
  });
  db.query('UPDATE dated_snapshot SET station_index_revision = 0 WHERE service_date = ?')
    .run(serviceDate);
  return true;
}

/** 站码是全局资产，变化后所有已存快照都要重建正文身份。 */
export function reenrichAllStoredSnapshots(db: Database): number {
  const dates = db
    .query('SELECT service_date FROM dated_snapshot ORDER BY service_date')
    .all() as Array<{ service_date: string }>;
  let changed = 0;
  for (const row of dates) {
    if (reenrichStoredSnapshot(db, String(row.service_date || ''))) changed++;
  }
  return changed;
}
