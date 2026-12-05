/** 稳定身份仓库：12306 `train_no` 与站电报码，和快照 / 状态共用 snapshots.db。 */
import { Database } from 'bun:sqlite';
import type { PlatformBridge } from '../bridge';
import { isIsoDate } from '../datedSnapshots';
import type {
  StationIdentityRecord,
  TrainIdentityRecord,
  TrainIdentityWriter,
} from '../identity';
import { identitySourcePriority } from '../identity';
import { ServiceCalendar } from '../serviceCalendar';
import { parseStationNameIndex } from '../stationCodes';
import { joinPath } from '../text';
import { reenrichAllStoredSnapshots, reenrichStoredSnapshot } from './snapshotIdentity';
import { openSnapshotsDb } from './snapshotsDb';

function mapTrain(
  row: Record<string, unknown> | null,
  currentRevision?: number,
): TrainIdentityRecord | null {
  if (!row) return null;
  const snapshotRevision = Number(row.snapshot_revision || 0);
  if (currentRevision !== undefined && snapshotRevision !== currentRevision) return null;
  const trainNo = String(row.train_no || '');
  if (!trainNo) return null;
  return {
    trainCode: String(row.train_code || ''),
    serviceDate: String(row.service_date || ''),
    trainNo,
    snapshotRevision,
    checkedAt: Number(row.checked_at || 0),
    source: String(row.source || ''),
    sourcePriority: Number(row.source_priority || 0),
  };
}

function mapStation(row: Record<string, unknown> | null): StationIdentityRecord | null {
  if (!row) return null;
  return {
    stationName: String(row.station_name || ''),
    telecode: String(row.telecode || ''),
    source: String(row.source || ''),
    updatedAt: Number(row.updated_at || 0),
    sourcePriority: Number(row.source_priority || 0),
  };
}

export class SqliteIdentityStore implements TrainIdentityWriter {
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

  async readTrain(
    trainCode: string,
    serviceDate: string,
  ): Promise<TrainIdentityRecord | null> {
    const code = ServiceCalendar.baseCode(trainCode);
    if (!code || !isIsoDate(serviceDate)) return null;
    const row = this.db
      .query(`
        SELECT i.*, COALESCE(d.revision, 0) AS current_revision
        FROM train_identity i
        LEFT JOIN dated_snapshot d ON d.service_date = i.service_date
        WHERE i.train_code = ? AND i.service_date = ?
      `)
      .get(code, serviceDate) as Record<string, unknown> | null;
    if (!row) return null;
    return mapTrain(row, Number(row.current_revision || 0));
  }

  async readManyTrains(
    trainCodes: string[],
    serviceDate: string,
  ): Promise<Map<string, TrainIdentityRecord>> {
    const result = new Map<string, TrainIdentityRecord>();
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
    const chunkSize = 400;
    for (let start = 0; start < codes.length; start += chunkSize) {
      const chunk = codes.slice(start, start + chunkSize);
      const placeholders = chunk.map(() => '?').join(', ');
      const rows = this.db
        .query(`
          SELECT i.*, COALESCE(d.revision, 0) AS current_revision
          FROM train_identity i
          LEFT JOIN dated_snapshot d ON d.service_date = i.service_date
          WHERE i.service_date = ? AND i.train_code IN (${placeholders})
        `)
        .all(serviceDate, ...chunk) as Array<Record<string, unknown>>;
      for (const row of rows) {
        const record = mapTrain(row, Number(row.current_revision || 0));
        if (record) result.set(record.trainCode, record);
      }
    }
    return result;
  }

  /**
   * 不自己开事务的写入；调用方可以在外层把快照、状态与账本放在同一事务里。
   * 身份晚到也会回写快照正文。
   */
  writeTrainsUnsafe(records: TrainIdentityRecord[]): number {
    const statement = this.db.query(`
      INSERT INTO train_identity (
        train_code, service_date, train_no, snapshot_revision, checked_at, source,
        source_priority
      ) VALUES (
        ?, ?, ?,
        COALESCE(?, (SELECT revision FROM dated_snapshot WHERE service_date = ?), 0),
        ?, ?, ?
      )
      ON CONFLICT(train_code, service_date) DO UPDATE SET
        train_no = excluded.train_no,
        snapshot_revision = excluded.snapshot_revision,
        checked_at = excluded.checked_at,
        source = excluded.source,
        source_priority = excluded.source_priority
    `);
    const linkStatus = this.db.query(`
      UPDATE train_service_status
      SET train_no = ?
      WHERE train_code = ? AND service_date = ? AND train_no = ''
    `);
    let written = 0;
    const dates = new Set<string>();
    for (const record of records) {
      const code = ServiceCalendar.baseCode(record.trainCode);
      const trainNo = record.trainNo.trim();
      if (!code || !isIsoDate(record.serviceDate)) continue;
      if (!/^[0-9A-Za-z]{6,24}$/.test(trainNo)) continue;
      statement.run(
        code,
        record.serviceDate,
        trainNo,
        record.snapshotRevision ?? null,
        record.serviceDate,
        record.checkedAt,
        record.source,
        identitySourcePriority(record.source, record.sourcePriority),
      );
      linkStatus.run(trainNo, code, record.serviceDate);
      dates.add(record.serviceDate);
      written++;
    }
    // 身份晚到也要落进正文，保证快照自身是完整副本，而不是在读取时回头查身份表。
    dates.forEach((serviceDate) => reenrichStoredSnapshot(this.db, serviceDate));
    return written;
  }

  writeTrainsSync(records: TrainIdentityRecord[]): number {
    const tx = this.db.transaction((items: TrainIdentityRecord[]) =>
      this.writeTrainsUnsafe(items));
    return tx(records);
  }

  async writeTrains(records: TrainIdentityRecord[]): Promise<number> {
    return this.writeTrainsSync(records);
  }

  /** 身份先于状态落库时，把同一车次 / 服务日下空的 train_no 补上。 */
  linkStatuses(serviceDate: string): number {
    if (!isIsoDate(serviceDate)) return 0;
    return Number(this.db
      .query(`
        UPDATE train_service_status
        SET train_no = (
          SELECT i.train_no FROM train_identity i
          WHERE i.train_code = train_service_status.train_code
            AND i.service_date = train_service_status.service_date
        )
        WHERE service_date = ?
          AND train_no = ''
          AND EXISTS (
            SELECT 1 FROM train_identity i
            WHERE i.train_code = train_service_status.train_code
              AND i.service_date = train_service_status.service_date
          )
      `)
      .run(serviceDate).changes);
  }

  async importStations(
    stations: ReadonlyMap<string, string>,
    source: string,
    nowMs: number = Date.now(),
  ): Promise<number> {
    const statement = this.db.query(`
      INSERT INTO station_identity
        (station_name, telecode, source, updated_at, source_priority)
      VALUES (?, ?, ?, ?, ?)
      ON CONFLICT(station_name) DO UPDATE SET
        telecode = excluded.telecode,
        source = excluded.source,
        updated_at = excluded.updated_at,
        source_priority = excluded.source_priority
      WHERE station_identity.telecode <> excluded.telecode
    `);
    let written = 0;
    this.db.transaction(() => {
      stations.forEach((telecode, name) => {
        const code = telecode.trim().toUpperCase();
        if (!name || !/^[A-Z]{3}$/.test(code)) return;
        statement.run(name, code, source, nowMs, identitySourcePriority(source));
        written++;
      });
    })();
    if (written > 0) reenrichAllStoredSnapshots(this.db);
    return written;
  }

  async readStation(name: string): Promise<StationIdentityRecord | null> {
    return mapStation(this.db
      .query('SELECT * FROM station_identity WHERE station_name = ?')
      .get(name) as Record<string, unknown> | null);
  }

  stationCount(): number {
    const row = this.db
      .query('SELECT COUNT(*) AS n FROM station_identity')
      .get() as { n?: number } | null;
    return Number(row?.n || 0);
  }

  /** 当前快照版本下已获取 `train_no` 的车次数。 */
  trainCount(serviceDate: string): number {
    if (!isIsoDate(serviceDate)) return 0;
    const row = this.db
      .query(`
        SELECT COUNT(*) AS n FROM train_identity i
        WHERE i.service_date = ?
          AND i.train_no <> ''
          AND i.snapshot_revision = COALESCE(
            (SELECT revision FROM dated_snapshot WHERE service_date = i.service_date), 0
          )
      `)
      .get(serviceDate) as { n?: number } | null;
    return Number(row?.n || 0);
  }

  /** 删除已清理服务日的车次身份；站码是长期资产，不随快照删除。 */
  removeTrains(serviceDates: string[]): number {
    if (serviceDates.length === 0) return 0;
    const statement = this.db.query(
      'DELETE FROM train_identity WHERE service_date = ?',
    );
    let removed = 0;
    this.db.transaction(() => {
      for (const serviceDate of serviceDates) {
        if (isIsoDate(serviceDate)) removed += Number(statement.run(serviceDate).changes);
      }
    })();
    return removed;
  }

  close(): void {
    if (this.ownsDb) this.db.close();
  }
}

/** 从路路通 runtime/station_name.js 导入站名 → 电报码；文件缺失时返回 0。 */
export async function importStationCodesFromRuntime(
  bridge: PlatformBridge,
  cacheDir: string,
  store: SqliteIdentityStore,
  nowMs: number = Date.now(),
): Promise<number> {
  const path = joinPath(joinPath(cacheDir, 'runtime'), 'station_name.js');
  if (!(await bridge.exists(path))) return 0;
  const stations = parseStationNameIndex(await bridge.readText(path));
  return store.importStations(stations, 'lulutong', nowMs);
}
