/**
 * 日期快照仓库：正文、车次数与取数信息统一存进 SQLite。
 *
 * 与刷新账本共用 `snapshots.db`，但由两张独立表维护；查询只读本表，
 * 不再生成 `时刻表-YYYY-MM-DD.txt` 或索引文件。
 */
import { Database } from 'bun:sqlite';
import {
  countTimetableTrains,
  isIsoDate,
} from '../datedSnapshots';
import type {
  SnapshotMeta,
  SnapshotRecord,
  SnapshotSource,
  SnapshotWriteOptions,
  SnapshotWriter,
} from '../snapshotSource';
import { hashSnapshotText, openSnapshotsDb } from './snapshotsDb';
import { enrichSnapshotFromDb } from './snapshotIdentity';
import { replaceStationDeparturesFromSchedules } from './stationDepartureStore';
import { deleteSchedules, replaceSchedulesFromText } from './scheduleStore';
import {
  SqliteTrainOverrideStore,
  type TrainOverrideRecord,
  type TrainOverrideWriteResult,
} from './trainOverrideStore';
import { applyTrainOverrides, type TrainOverrideLike } from '../trainOverride';

function mapMeta(row: Record<string, unknown>): SnapshotMeta {
  return {
    serviceDate: String(row.service_date || ''),
    trainCount: Number(row.train_count || 0),
    dataVersion: String(row.data_version || ''),
    fetchedAt: String(row.fetched_at || ''),
    source: String(row.source || ''),
    revision: Number(row.revision || 0),
    contentHash: String(row.content_hash || ''),
  };
}

function mapRecord(row: Record<string, unknown>): SnapshotRecord {
  return {
    ...mapMeta(row),
    text: String(row.text || ''),
  };
}

export class SqliteSnapshotStore implements SnapshotSource, SnapshotWriter {
  private readonly db: Database;
  private readonly ownsDb: boolean;
  private readonly overrides: SqliteTrainOverrideStore;

  /** 传入已有连接时由调用方负责关闭，便于同步流程共用同一事务。 */
  constructor(fileOrDb: string | Database) {
    if (typeof fileOrDb === 'string') {
      this.db = openSnapshotsDb(fileOrDb);
      this.ownsDb = true;
    } else {
      this.db = fileOrDb;
      this.ownsDb = false;
    }
    this.overrides = new SqliteTrainOverrideStore(this.db);
  }

  list(): SnapshotMeta[] {
    return this.db
      .query('SELECT * FROM dated_snapshot ORDER BY service_date')
      .all()
      .map((row) => mapMeta(row as Record<string, unknown>));
  }

  read(serviceDate: string): SnapshotRecord | null {
    if (!isIsoDate(serviceDate)) return null;
    const row = this.db
      .query('SELECT * FROM dated_snapshot WHERE service_date = ?')
      .get(serviceDate) as Record<string, unknown> | null;
    if (!row) return null;
    const record = mapRecord(row);
    return { ...record, text: this.merge(serviceDate, record.text) };
  }

  /** 整日正文 + 该服务日的按车次覆盖；覆盖不改 revision，只改读到的正文。 */
  private merge(serviceDate: string, text: string): string {
    const list = this.overrides.list(serviceDate);
    if (list.length === 0) return text;
    return applyTrainOverrides(text, list as TrainOverrideLike[]);
  }

  has(serviceDate: string): boolean {
    if (!isIsoDate(serviceDate)) return false;
    return this.db
      .query('SELECT 1 FROM dated_snapshot WHERE service_date = ? LIMIT 1')
      .get(serviceDate) !== null;
  }

  async write(
    serviceDate: string,
    text: string,
    options: SnapshotWriteOptions = {},
  ): Promise<SnapshotMeta> {
    return this.writeSync(serviceDate, text, options);
  }

  /** 同步写入，供同一连接上的外层事务直接调用。 */
  writeSync(
    serviceDate: string,
    text: string,
    options: SnapshotWriteOptions = {},
  ): SnapshotMeta {
    if (!isIsoDate(serviceDate)) throw new Error('服务日不合法：' + serviceDate);
    if (!text || text.trim().length === 0) throw new Error('快照内容为空：' + serviceDate);
    const storedText = enrichSnapshotFromDb(this.db, serviceDate, text);
    const trainCount = options.trainCount ?? countTimetableTrains(storedText);
    if (trainCount <= 0) throw new Error('快照没有车次，拒绝写入：' + serviceDate);
    const fetchedAt = options.fetchedAt ?? new Date().toISOString();
    const dataVersion = options.dataVersion ?? '';
    const source = options.source ?? '';
    const contentHash = hashSnapshotText(storedText);
    this.db
      .query(`
        INSERT INTO dated_snapshot (
          service_date, text, train_count, data_version, fetched_at, source,
          revision, content_hash
        ) VALUES (?, ?, ?, ?, ?, ?, 1, ?)
        ON CONFLICT(service_date) DO UPDATE SET
          text = excluded.text,
          train_count = excluded.train_count,
          data_version = excluded.data_version,
          fetched_at = excluded.fetched_at,
          source = excluded.source,
          revision = CASE
            WHEN dated_snapshot.content_hash = excluded.content_hash
              THEN dated_snapshot.revision
            ELSE dated_snapshot.revision + 1
          END,
          content_hash = excluded.content_hash
      `)
      .run(serviceDate, storedText, trainCount, dataVersion, fetchedAt, source, contentHash);
    const stored = this.db
      .query(`
        SELECT service_date, train_count, data_version, fetched_at, source,
               revision, content_hash
        FROM dated_snapshot WHERE service_date = ?
      `)
      .get(serviceDate) as Record<string, unknown>;
    const meta = mapMeta(stored);
    const mergedText = this.merge(serviceDate, storedText);
    const revision = Number(meta.revision || 0);
    replaceSchedulesFromText(this.db, serviceDate, mergedText, {
      dataVersion: meta.dataVersion,
      source: meta.source,
      revision,
    });
    replaceStationDeparturesFromSchedules(this.db, serviceDate, revision);
    return meta;
  }

  remove(serviceDate: string): void {
    if (!isIsoDate(serviceDate)) return;
    const tx = this.db.transaction(() => {
      this.db.query('DELETE FROM station_departure WHERE service_date = ?').run(serviceDate);
      this.overrides.removeDate(serviceDate);
      deleteSchedules(this.db, serviceDate);
      this.db.query('DELETE FROM dated_snapshot WHERE service_date = ?').run(serviceDate);
    });
    tx();
  }

  /**
   * 写入单趟覆盖并重建该日按站索引。
   *
   * 覆盖不改整日 revision；索引必须跟着合并后的正文重建，否则按站查询
   * 看不到新增或改点的车次。调用方应优先用本方法，而不是直接写覆盖表。
   */
  writeTrainOverride(
    record: TrainOverrideRecord,
    options: { rebuildIndex?: boolean } = {},
  ): TrainOverrideWriteResult {
    return this.db.transaction(() => {
      const result = this.overrides.write(record);
      if (options.rebuildIndex !== false) this.rebuildIndex(record.serviceDate);
      return result;
    })();
  }

  /** 批量写入覆盖后统一重建一次索引。 */
  rebuildStationIndex(serviceDate: string): void {
    this.rebuildIndex(serviceDate);
  }

  removeTrainOverride(serviceDate: string, trainCode: string): boolean {
    return this.db.transaction(() => {
      const removed = this.overrides.remove(serviceDate, trainCode);
      if (removed) this.rebuildIndex(serviceDate);
      return removed;
    })();
  }

  /** 用“整日正文 + 覆盖”重建索引；没有快照时留待写入时处理。 */
  private rebuildIndex(serviceDate: string): void {
    const row = this.db
      .query(`
        SELECT revision, text, data_version, source
        FROM dated_snapshot WHERE service_date = ?
      `)
      .get(serviceDate) as {
      revision?: number;
      text?: string;
      data_version?: string;
      source?: string;
    } | null;
    if (!row) return;
    const merged = this.merge(serviceDate, String(row.text || ''));
    const revision = Number(row.revision || 0);
    replaceSchedulesFromText(this.db, serviceDate, merged, {
      dataVersion: String(row.data_version || ''),
      source: String(row.source || ''),
      revision,
    });
    replaceStationDeparturesFromSchedules(this.db, serviceDate, revision);
  }

  /** 只保留最新的 keep 份快照，返回被删除的日期。 */
  prune(keep: number): string[] {
    const limit = Math.max(0, Math.floor(keep));
    const rows = this.db
      .query('SELECT service_date FROM dated_snapshot ORDER BY service_date')
      .all() as Array<{ service_date: string }>;
    if (rows.length <= limit) return [];
    const removed = rows.slice(0, rows.length - limit).map((row) => row.service_date);
    const removeIndex = this.db.query('DELETE FROM station_departure WHERE service_date = ?');
    const remove = this.db.query('DELETE FROM dated_snapshot WHERE service_date = ?');
    const transaction = this.db.transaction((dates: string[]) => {
      for (const date of dates) {
        removeIndex.run(date);
        this.overrides.removeDate(date);
        deleteSchedules(this.db, date);
        remove.run(date);
      }
    });
    transaction(removed);
    return removed;
  }

  async readWindow(from: string, to: string): Promise<SnapshotRecord[]> {
    if (!isIsoDate(from) || !isIsoDate(to) || from > to) return [];
    const records = this.db
      .query(`
        SELECT * FROM dated_snapshot
        WHERE service_date >= ? AND service_date <= ?
        ORDER BY service_date
      `)
      .all(from, to)
      .map((row) => mapRecord(row as Record<string, unknown>));
    const byDate = new Map<string, TrainOverrideLike[]>();
    const overrides = this.overrides.listRange(from, to);
    for (let i = 0; i < overrides.length; i++) {
      const entry = overrides[i];
      let list = byDate.get(entry.serviceDate);
      if (!list) {
        list = [];
        byDate.set(entry.serviceDate, list);
      }
      list.push(entry);
    }
    for (let i = 0; i < records.length; i++) {
      const list = byDate.get(records[i].serviceDate);
      if (list && list.length > 0) {
        records[i] = { ...records[i], text: applyTrainOverrides(records[i].text, list) };
      }
    }
    return records;
  }

  async nearest(referenceDate: string): Promise<SnapshotRecord | null> {
    if (!isIsoDate(referenceDate)) return null;
    const row = this.db
      .query(`
        SELECT * FROM dated_snapshot
        ORDER BY ABS(julianday(service_date) - julianday(?)), service_date
        LIMIT 1
      `)
      .get(referenceDate) as Record<string, unknown> | null;
    if (!row) return null;
    const record = mapRecord(row);
    return { ...record, text: this.merge(record.serviceDate, record.text) };
  }

  close(): void {
    if (this.ownsDb) this.db.close();
  }
}
