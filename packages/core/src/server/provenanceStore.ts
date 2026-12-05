/** 派生数据来源审计：与快照、状态共用 snapshots.db。 */
import { Database } from 'bun:sqlite';
import type {
  DerivedProvenanceBuild,
  DerivedProvenanceRecord,
} from '../provenance';
import { openSnapshotsDb } from './snapshotsDb';

export interface ProvenanceFilter {
  kind?: string;
  source?: string;
  key?: string;
  limit?: number;
}

export interface ProvenanceSummaryRow {
  kind: string;
  source: string;
  sourcePriority: number;
  rows: number;
  latestCheckedAt: string;
  dataVersion: string;
}

export interface ProvenanceRecordResult {
  written: number;
  skipped: boolean;
  fingerprint: string;
}

function mapRow(row: Record<string, unknown>): DerivedProvenanceRecord {
  return {
    kind: String(row.kind || '') as DerivedProvenanceRecord['kind'],
    key: String(row.key || ''),
    source: String(row.source || ''),
    sourcePriority: Number(row.source_priority || 0),
    checkedAt: String(row.checked_at || ''),
    dataVersion: String(row.data_version || ''),
    detail: String(row.detail || ''),
  };
}

export class SqliteProvenanceStore {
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

  /**
   * 内容指纹没变时跳过；变化时整批 upsert，并删除本次没出现的旧行。
   * `checked_at` 在同内容下保持首次记录时间，避免每次查询都刷新。
   */
  record(build: DerivedProvenanceBuild, now: string = new Date().toISOString()): ProvenanceRecordResult {
    const state = this.db
      .query("SELECT fingerprint FROM derived_provenance_state WHERE key = 'dataset'")
      .get() as { fingerprint?: string } | null;
    if (state?.fingerprint === build.fingerprint) {
      return { written: 0, skipped: true, fingerprint: build.fingerprint };
    }

    const runId = now + '-' + Math.random().toString(36).slice(2);
    const upsert = this.db.query(`
      INSERT INTO derived_provenance
        (kind, key, source, source_priority, checked_at, data_version, detail, run_id)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?)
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
        run_id = excluded.run_id
    `);
    const stateUpsert = this.db.query(`
      INSERT INTO derived_provenance_state (key, fingerprint, updated_at)
      VALUES ('dataset', ?, ?)
      ON CONFLICT(key) DO UPDATE SET
        fingerprint = excluded.fingerprint,
        updated_at = excluded.updated_at
    `);
    const removeStale = this.db.query('DELETE FROM derived_provenance WHERE run_id <> ?');

    const tx = this.db.transaction(() => {
      for (let i = 0; i < build.records.length; i++) {
        const record = build.records[i];
        upsert.run(
          record.kind,
          record.key,
          record.source,
          record.sourcePriority,
          record.checkedAt,
          record.dataVersion,
          record.detail,
          runId,
        );
      }
      removeStale.run(runId);
      stateUpsert.run(build.fingerprint, now);
    });
    tx();
    return { written: build.records.length, skipped: false, fingerprint: build.fingerprint };
  }

  list(filter: ProvenanceFilter = {}): DerivedProvenanceRecord[] {
    const where: string[] = [];
    const params: Array<string | number> = [];
    if (filter.kind) {
      where.push('kind = ?');
      params.push(filter.kind);
    }
    if (filter.source) {
      where.push('source = ?');
      params.push(filter.source);
    }
    if (filter.key) {
      where.push('key = ?');
      params.push(filter.key);
    }
    let sql = 'SELECT * FROM derived_provenance';
    if (where.length > 0) sql += ' WHERE ' + where.join(' AND ');
    sql += ' ORDER BY kind, source_priority DESC, key';
    if (filter.limit && filter.limit > 0) {
      sql += ' LIMIT ?';
      params.push(filter.limit);
    }
    const rows = this.db.query(sql).all(...params) as Array<Record<string, unknown>>;
    return rows.map(mapRow);
  }

  summary(): ProvenanceSummaryRow[] {
    const rows = this.db.query(`
      SELECT kind, source, source_priority,
             COUNT(*) AS rows,
             MAX(checked_at) AS latest_checked_at,
             MAX(data_version) AS data_version
      FROM derived_provenance
      GROUP BY kind, source, source_priority
      ORDER BY kind, source_priority DESC, source
    `).all() as Array<Record<string, unknown>>;
    return rows.map((row) => ({
      kind: String(row.kind || ''),
      source: String(row.source || ''),
      sourcePriority: Number(row.source_priority || 0),
      rows: Number(row.rows || 0),
      latestCheckedAt: String(row.latest_checked_at || ''),
      dataVersion: String(row.data_version || ''),
    }));
  }

  count(): number {
    const row = this.db.query('SELECT COUNT(*) AS n FROM derived_provenance')
      .get() as { n?: number } | null;
    return Number(row?.n || 0);
  }

  close(): void {
    if (this.ownsDb) this.db.close();
  }
}
