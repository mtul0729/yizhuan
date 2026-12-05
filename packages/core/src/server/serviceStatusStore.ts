/** 逐车开行状态的 SQLite 仓库：与日期快照、同步账本共用 snapshots.db。 */
import { Database } from 'bun:sqlite';
import {
  isIsoDate,
} from '../datedSnapshots';
import { ServiceCalendar } from '../serviceCalendar';
import type {
  ServiceStatusCoverage,
  ServiceStatusRecord,
  ServiceStatusStore,
} from '../serviceStatus';
import { serviceStatusSourcePriority } from '../serviceStatus';
import { RunStatus } from '../types';
import { openSnapshotsDb } from './snapshotsDb';

function mapRow(
  row: Record<string, unknown> | null,
  currentRevision?: number,
  currentTrainNo?: string,
): ServiceStatusRecord | null {
  if (!row) return null;
  const snapshotRevision = Number(row.snapshot_revision || 0);
  if (currentRevision !== undefined && snapshotRevision !== currentRevision) return null;
  const trainNo = String(row.train_no || '');
  if (currentTrainNo && trainNo && currentTrainNo !== trainNo) return null;
  return {
    trainCode: String(row.train_code || ''),
    serviceDate: String(row.service_date || ''),
    status: Number(row.status || 0) as RunStatus,
    checkedAt: Number(row.checked_at || 0),
    source: String(row.source || ''),
    sourcePriority: Number(row.source_priority || 0),
    snapshotRevision,
    trainNo,
    attempts: Number(row.attempts || 0),
    lastAttemptAt: Number(row.last_attempt_at || 0),
  };
}

export class SqliteServiceStatusStore implements ServiceStatusStore {
  private readonly db: Database;
  private readonly ownsDb: boolean;

  /** 传入已有连接时由调用方负责关闭。 */
  constructor(fileOrDb: string | Database) {
    if (typeof fileOrDb === 'string') {
      this.db = openSnapshotsDb(fileOrDb);
      this.ownsDb = true;
    } else {
      this.db = fileOrDb;
      this.ownsDb = false;
    }
  }

  async read(trainCode: string, serviceDate: string): Promise<ServiceStatusRecord | null> {
    const code = ServiceCalendar.baseCode(trainCode);
    if (!code || !isIsoDate(serviceDate)) return null;
    const row = this.db
      .query(`
        SELECT s.*, COALESCE(d.revision, 0) AS current_revision,
               COALESCE(i.train_no, '') AS current_train_no
        FROM train_service_status s
        LEFT JOIN dated_snapshot d ON d.service_date = s.service_date
        LEFT JOIN train_identity i
          ON i.train_code = s.train_code AND i.service_date = s.service_date
        WHERE s.train_code = ? AND s.service_date = ?
      `)
      .get(code, serviceDate) as Record<string, unknown> | null;
    if (!row) return null;
    return mapRow(
      row,
      Number(row.current_revision || 0),
      String(row.current_train_no || ''),
    );
  }

  async revisionOf(serviceDate: string): Promise<number> {
    if (!isIsoDate(serviceDate)) return 0;
    const row = this.db
      .query('SELECT revision FROM dated_snapshot WHERE service_date = ?')
      .get(serviceDate) as { revision?: number } | null;
    return Number(row?.revision || 0);
  }

  async readMany(
    trainCodes: string[],
    serviceDate: string,
  ): Promise<Map<string, ServiceStatusRecord>> {
    const result = new Map<string, ServiceStatusRecord>();
    if (!isIsoDate(serviceDate)) return result;
    const codes: string[] = [];
    const seen = new Set<string>();
    for (const raw of trainCodes) {
      const code = ServiceCalendar.baseCode(raw);
      if (!code || seen.has(code)) continue;
      seen.add(code);
      codes.push(code);
    }
    if (codes.length === 0) return result;
    // 保守分块，避免候选车次很多时撞上 SQLite 的变量数上限。
    const chunkSize = 400;
    for (let start = 0; start < codes.length; start += chunkSize) {
      const chunk = codes.slice(start, start + chunkSize);
      const placeholders = chunk.map(() => '?').join(', ');
      const rows = this.db
        .query(`
          SELECT s.*, COALESCE(d.revision, 0) AS current_revision
                 , COALESCE(i.train_no, '') AS current_train_no
          FROM train_service_status s
          LEFT JOIN dated_snapshot d ON d.service_date = s.service_date
          LEFT JOIN train_identity i
            ON i.train_code = s.train_code AND i.service_date = s.service_date
          WHERE s.service_date = ? AND s.train_code IN (${placeholders})
        `)
        .all(serviceDate, ...chunk) as Array<Record<string, unknown>>;
      for (const row of rows) {
        const record = mapRow(
          row,
          Number(row.current_revision || 0),
          String(row.current_train_no || ''),
        );
        if (record) result.set(record.trainCode, record);
      }
    }
    return result;
  }

  private writeStatement() {
    return this.db.query(`
      INSERT INTO train_service_status (
        train_code, service_date, status, checked_at, source,
        source_priority, snapshot_revision, attempts, last_attempt_at, train_no
      ) VALUES (
        ?, ?, ?, ?, ?,
        ?,
        COALESCE(?, (SELECT revision FROM dated_snapshot WHERE service_date = ?), 0),
        ?, ?,
        COALESCE(?, (SELECT train_no FROM train_identity
                     WHERE train_code = ? AND service_date = ?), '')
      )
      ON CONFLICT(train_code, service_date) DO UPDATE SET
        status = excluded.status,
        checked_at = excluded.checked_at,
        source = excluded.source,
        source_priority = excluded.source_priority,
        snapshot_revision = excluded.snapshot_revision,
        attempts = excluded.attempts,
        last_attempt_at = excluded.last_attempt_at,
        train_no = excluded.train_no
      WHERE excluded.source_priority >= train_service_status.source_priority
        AND (excluded.status != ?
             OR train_service_status.status = ?)
    `);
  }

  private runWrite(
    statement: ReturnType<SqliteServiceStatusStore['writeStatement']>,
    record: ServiceStatusRecord,
  ): boolean {
    const code = ServiceCalendar.baseCode(record.trainCode);
    if (!code || !isIsoDate(record.serviceDate)) return false;
    const attempts = record.status === RunStatus.Unknown
      ? Math.max(1, Math.floor(record.attempts || 1))
      : 0;
    const lastAttemptAt = record.lastAttemptAt || record.checkedAt;
    const sourcePriority = record.sourcePriority ??
      serviceStatusSourcePriority(record.source);
    statement.run(
      code,
      record.serviceDate,
      record.status,
      record.checkedAt,
      record.source,
      sourcePriority,
      record.snapshotRevision ?? null,
      record.serviceDate,
      attempts,
      lastAttemptAt,
      record.trainNo ?? null,
      code,
      record.serviceDate,
      RunStatus.Unknown,
      RunStatus.Unknown,
    );
    return true;
  }

  /** 不自己开事务的写入；外层事务提交时使用。 */
  writeUnsafe(record: ServiceStatusRecord): boolean {
    return this.runWrite(this.writeStatement(), record);
  }

  writeManyUnsafe(records: ServiceStatusRecord[]): number {
    const statement = this.writeStatement();
    let written = 0;
    for (let i = 0; i < records.length; i++) {
      if (this.runWrite(statement, records[i])) written++;
    }
    return written;
  }

  writeManySync(records: ServiceStatusRecord[]): number {
    if (records.length === 0) return 0;
    const tx = this.db.transaction((items: ServiceStatusRecord[]) =>
      this.writeManyUnsafe(items));
    return tx(records);
  }

  async write(record: ServiceStatusRecord): Promise<void> {
    this.runWrite(this.writeStatement(), record);
  }

  async writeMany(records: ServiceStatusRecord[]): Promise<number> {
    return this.writeManySync(records);
  }

  /** 某服务日已核验过的车次号；身份补全用它作为“值得补”的集合。 */
  codes(serviceDate: string, limit: number = 2000): string[] {
    if (!isIsoDate(serviceDate)) return [];
    const rows = this.db
      .query(`
        SELECT s.train_code FROM train_service_status s
        WHERE s.service_date = ?
        ORDER BY s.train_code
        LIMIT ?
      `)
      .all(serviceDate, Math.max(1, Math.floor(limit))) as Array<{ train_code: string }>;
    return rows.map((row) => String(row.train_code));
  }

  /** 某服务日逐车状态的覆盖度；稀疏状态没有覆盖到的车次不计入 total。 */
  coverage(serviceDate: string): ServiceStatusCoverage {
    const empty: ServiceStatusCoverage = {
      serviceDate,
      total: 0,
      running: 0,
      stopped: 0,
      unknown: 0,
      latestCheckedAt: 0,
    };
    if (!isIsoDate(serviceDate)) return empty;
    const row = this.db
      .query(`
        SELECT
          COUNT(*) AS total,
          SUM(CASE WHEN status = ? THEN 1 ELSE 0 END) AS running,
          SUM(CASE WHEN status = ? THEN 1 ELSE 0 END) AS stopped,
          SUM(CASE WHEN status = ? THEN 1 ELSE 0 END) AS unknown,
          MAX(s.checked_at) AS latest
        FROM train_service_status s
        LEFT JOIN train_identity i
          ON i.train_code = s.train_code AND i.service_date = s.service_date
        WHERE s.service_date = ?
          AND s.snapshot_revision = COALESCE(
            (SELECT revision FROM dated_snapshot WHERE service_date = s.service_date), 0
          )
          AND (s.train_no = '' OR i.train_no IS NULL OR s.train_no = i.train_no)
      `)
      .get(RunStatus.Running, RunStatus.Stopped, RunStatus.Unknown, serviceDate) as
        Record<string, unknown> | null;
    if (!row) return empty;
    return {
      serviceDate,
      total: Number(row.total || 0),
      running: Number(row.running || 0),
      stopped: Number(row.stopped || 0),
      unknown: Number(row.unknown || 0),
      latestCheckedAt: Number(row.latest || 0),
    };
  }

  /** 删除核验时间早于 beforeMs 的状态，返回删除行数。 */
  prune(beforeMs: number): number {
    return Number(
      this.db.query('DELETE FROM train_service_status WHERE checked_at < ?')
        .run(Math.floor(beforeMs)).changes,
    );
  }

  close(): void {
    if (this.ownsDb) this.db.close();
  }
}
