/**
 * 按车次覆盖仓库：单趟补全/校正只写一行，不重写整日正文。
 *
 * 与快照共用 `snapshots.db`。`text` 是车次块正文；`revision` 只在该块
 * 内容变化时递增，重复校正相同结果只刷新 `checked_at`。
 */
import type { Database } from 'bun:sqlite';
import { isIsoDate } from '../datedSnapshots';
import { normalizeTrainBlock, type TrainOverrideLike } from '../trainOverride';
import { openSnapshotsDb } from './snapshotsDb';

export interface TrainOverrideRecord extends TrainOverrideLike {
  serviceDate: string;
  trainNo: string;
  source: string;
  sourcePriority: number;
  /** ISO 时间；只表示最近一次核验，不代表内容版本。 */
  checkedAt: string;
  revision: number;
}

export interface TrainOverrideWriteResult {
  /** 正文是否变化；false 表示只刷新了核验时间。 */
  changed: boolean;
  revision: number;
}

function mapRow(row: Record<string, unknown>): TrainOverrideRecord {
  return {
    serviceDate: String(row.service_date || ''),
    trainCode: String(row.train_code || ''),
    trainNo: String(row.train_no || ''),
    text: String(row.text || ''),
    source: String(row.source || ''),
    sourcePriority: Number(row.source_priority || 0),
    checkedAt: String(row.checked_at || ''),
    revision: Number(row.revision || 0),
  };
}

export class SqliteTrainOverrideStore {
  private readonly db: Database;
  private readonly ownsDb: boolean;

  constructor(fileOrDb: string | Database) {
    if (typeof fileOrDb === 'string') {
      this.db = openSnapshotsDb(fileOrDb);
      this.ownsDb = true;
    } else {
      this.db = fileOrDb;
      this.ownsDb = false;
    }
  }

  read(serviceDate: string, trainCode: string): TrainOverrideRecord | null {
    if (!isIsoDate(serviceDate) || !trainCode) return null;
    const row = this.db
      .query('SELECT * FROM train_override WHERE service_date = ? AND train_code = ?')
      .get(serviceDate, trainCode) as Record<string, unknown> | null;
    return row ? mapRow(row) : null;
  }

  list(serviceDate: string): TrainOverrideRecord[] {
    if (!isIsoDate(serviceDate)) return [];
    return this.db
      .query('SELECT * FROM train_override WHERE service_date = ? ORDER BY train_code')
      .all(serviceDate)
      .map((row) => mapRow(row as Record<string, unknown>));
  }

  /** 一次读取日期区间内的全部覆盖，供窗口加载合并。 */
  listRange(from: string, to: string): TrainOverrideRecord[] {
    if (!isIsoDate(from) || !isIsoDate(to) || from > to) return [];
    return this.db
      .query(`
        SELECT * FROM train_override
        WHERE service_date >= ? AND service_date <= ?
        ORDER BY service_date, train_code
      `)
      .all(from, to)
      .map((row) => mapRow(row as Record<string, unknown>));
  }

  /**
   * 写入一趟车的覆盖。内容相同只更新核验时间，不升 revision；
   * 这保证重复校正不会让当天的其他车次状态失效。
   */
  write(record: TrainOverrideRecord): TrainOverrideWriteResult {
    if (!isIsoDate(record.serviceDate)) throw new Error('服务日不合法：' + record.serviceDate);
    if (!record.trainCode) throw new Error('覆盖缺少车次');
    const text = normalizeTrainBlock(record.text);
    if (!text) throw new Error('覆盖缺少正文：' + record.trainCode);
    if (text.split('\n').length < 3) {
      throw new Error('覆盖至少需要车次行与两个停站：' + record.trainCode);
    }
    const checkedAt = record.checkedAt || new Date().toISOString();
    return this.db.transaction(() => {
      const existing = this.read(record.serviceDate, record.trainCode);
      if (!existing) {
        this.db
          .query(`
            INSERT INTO train_override (
              service_date, train_code, train_no, text,
              source, source_priority, checked_at, revision
            ) VALUES (?, ?, ?, ?, ?, ?, ?, 1)
          `)
          .run(
            record.serviceDate,
            record.trainCode,
            record.trainNo || '',
            text,
            record.source || '',
            record.sourcePriority || 0,
            checkedAt,
          );
        return { changed: true, revision: 1 };
      }
      const changed = normalizeTrainBlock(existing.text) !== text;
      const revision = changed ? existing.revision + 1 : existing.revision;
      this.db
        .query(`
          UPDATE train_override
          SET train_no = ?, text = ?, source = ?, source_priority = ?,
              checked_at = ?, revision = ?
          WHERE service_date = ? AND train_code = ?
        `)
        .run(
          record.trainNo || existing.trainNo,
          text,
          record.source || existing.source,
          record.sourcePriority || existing.sourcePriority,
          checkedAt,
          revision,
          record.serviceDate,
          record.trainCode,
        );
      return { changed, revision };
    })();
  }

  remove(serviceDate: string, trainCode: string): boolean {
    if (!isIsoDate(serviceDate) || !trainCode) return false;
    return this.db
      .query('DELETE FROM train_override WHERE service_date = ? AND train_code = ?')
      .run(serviceDate, trainCode).changes > 0;
  }

  removeDate(serviceDate: string): number {
    if (!isIsoDate(serviceDate)) return 0;
    return this.db
      .query('DELETE FROM train_override WHERE service_date = ?')
      .run(serviceDate).changes;
  }

  count(serviceDate: string): number {
    if (!isIsoDate(serviceDate)) return 0;
    const row = this.db
      .query('SELECT COUNT(*) AS n FROM train_override WHERE service_date = ?')
      .get(serviceDate) as { n?: number } | null;
    return Number(row?.n || 0);
  }

  close(): void {
    if (this.ownsDb) this.db.close();
  }
}
