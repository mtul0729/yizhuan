/**
 * 同步写入暂存：更新器先解析、不直接落库；成功后由这里在一个事务里提交
 * 快照正文、逐车状态、车次身份与账本。
 */
import type { Database } from 'bun:sqlite';
import { countTimetableTrains, isIsoDate } from '../datedSnapshots';
import type { TrainIdentityRecord, TrainIdentityWriter } from '../identity';
import type { ServiceStatusRecord, ServiceStatusStore } from '../serviceStatus';
import type {
  SnapshotMeta,
  SnapshotWriteOptions,
  SnapshotWriter,
} from '../snapshotSource';
import { SqliteIdentityStore } from './identityStore';
import type { ServiceDayRow, SnapshotLedger } from './snapshotLedger';
import { SqliteServiceStatusStore } from './serviceStatusStore';
import { SqliteSnapshotStore } from './snapshotStore';

export interface SnapshotCommitOptions {
  db: Database;
  serviceDate: string;
  store: SqliteSnapshotStore;
  status: SqliteServiceStatusStore;
  identity: SqliteIdentityStore;
}

export class StagedSnapshotCommit {
  readonly writer: SnapshotWriter;
  readonly statusWriter: ServiceStatusStore;
  readonly identityWriter: TrainIdentityWriter;

  private readonly db: Database;
  private readonly serviceDate: string;
  private readonly store: SqliteSnapshotStore;
  private readonly status: SqliteServiceStatusStore;
  private readonly identity: SqliteIdentityStore;
  private text = '';
  private writeOptions: SnapshotWriteOptions = {};
  private statuses: ServiceStatusRecord[] = [];
  private identities: TrainIdentityRecord[] = [];

  constructor(options: SnapshotCommitOptions) {
    if (!isIsoDate(options.serviceDate)) {
      throw new Error('服务日不合法：' + options.serviceDate);
    }
    this.db = options.db;
    this.serviceDate = options.serviceDate;
    this.store = options.store;
    this.status = options.status;
    this.identity = options.identity;
    const commit = this;
    this.writer = {
      async write(serviceDate, text, writeOptions = {}) {
        return commit.stageSnapshot(serviceDate, text, writeOptions);
      },
    };
    this.statusWriter = {
      read: (trainCode, serviceDate) => commit.status.read(trainCode, serviceDate),
      revisionOf: (serviceDate) => commit.status.revisionOf(serviceDate),
      readMany: (trainCodes, serviceDate) =>
        commit.status.readMany(trainCodes, serviceDate),
      async write(record) {
        commit.stageStatus(record);
      },
      async writeMany(records) {
        for (let i = 0; i < records.length; i++) commit.stageStatus(records[i]);
        return records.length;
      },
    };
    this.identityWriter = {
      async writeTrains(records) {
        for (let i = 0; i < records.length; i++) commit.identities.push({ ...records[i] });
        return records.length;
      },
    };
  }

  get hasSnapshot(): boolean {
    return this.text.length > 0;
  }

  /**
   * 单事务提交：快照正文、逐车状态、车次身份与同步账本一起落库。
   */
  commit(ledger: SnapshotLedger, row: ServiceDayRow, nowMs: number): SnapshotMeta | null {
    return this.flush({ ledger, row, nowMs });
  }

  /**
   * 手动 `update` 没有同步账本，只原子提交快照、状态与身份。
   */
  commitSnapshot(): SnapshotMeta | null {
    return this.flush(null);
  }

  private flush(
    work: { ledger: SnapshotLedger; row: ServiceDayRow; nowMs: number } | null,
  ): SnapshotMeta | null {
    const statuses = this.statuses
      .splice(0)
      .map((record) => ({
        ...record,
        // 版本以提交时为准，暂存阶段拿不到真实 revision。
        snapshotRevision: undefined,
        trainNo: undefined,
      }));
    const identities = this.identities.splice(0);
    const text = this.text;
    const writeOptions = this.writeOptions;
    this.text = '';
    this.writeOptions = {};

    const tx = this.db.transaction(() => {
      let meta: SnapshotMeta | null = this.store.read(this.serviceDate);
      if (text) {
        meta = this.store.writeSync(this.serviceDate, text, writeOptions);
      }
      if (identities.length > 0) {
        this.identity.writeTrainsUnsafe(identities);
        meta = this.store.read(this.serviceDate) || meta;
      }
      if (statuses.length > 0) {
        this.status.writeManyUnsafe(statuses);
      }
      if (work) {
        work.ledger.saveDay(work.row);
        work.ledger.finishJob(this.serviceDate, work.nowMs);
      }
      return meta;
    });
    return tx();
  }

  private stageSnapshot(
    serviceDate: string,
    text: string,
    options: SnapshotWriteOptions,
  ): SnapshotMeta {
    if (serviceDate !== this.serviceDate) {
      throw new Error('暂存服务日不一致：' + serviceDate);
    }
    if (!text || text.trim().length === 0) throw new Error('快照内容为空：' + serviceDate);
    const trainCount = options.trainCount ?? countTimetableTrains(text);
    if (trainCount <= 0) throw new Error('快照没有车次，拒绝写入：' + serviceDate);
    this.text = text;
    this.writeOptions = { ...options, trainCount };
    return {
      serviceDate,
      trainCount,
      dataVersion: options.dataVersion ?? '',
      fetchedAt: options.fetchedAt ?? new Date().toISOString(),
      source: options.source ?? '',
      revision: 0,
      contentHash: '',
    };
  }

  private stageStatus(record: ServiceStatusRecord): void {
    if (record.serviceDate !== this.serviceDate) {
      throw new Error('状态服务日不一致：' + record.serviceDate);
    }
    this.statuses.push({ ...record });
  }
}
