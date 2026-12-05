/**
 * `snapshots.db` 的工作区：连接、迁移与全部派生 store 的共同所有者。
 *
 * 快照正文、逐车状态、车次身份、发现观测、来源审计与缓存表共用一份 schema，
 * 调用方只应通过本工作区组合它们，避免同一文件被多次打开成独立连接，
 * 也避免事务只覆盖其中一个 store。
 */
import type { Database } from 'bun:sqlite';
import { SqliteDiscoveryStatsStore } from './discoveryStatsStore';
import { SqliteIdentityStore } from './identityStore';
import { SqliteProvenanceStore } from './provenanceStore';
import { SqliteServiceStatusStore } from './serviceStatusStore';
import { SqliteSnapshotStore } from './snapshotStore';
import { SqliteStationDepartureStore } from './stationDepartureStore';
import { SnapshotLedger } from './snapshotLedger';
import { SnapshotSynchronizer, type SnapshotSynchronizerOptions } from './snapshotSync';
import { openSnapshotsDb } from './snapshotsDb';
import { SqliteTrainOverrideStore } from './trainOverrideStore';
import { SqliteJsonCache } from './upstreamCache';

export interface SnapshotWorkspaceOptions {
  /** 数据库文件路径；不存在时由工作区建库并迁移到最新 schema。 */
  path: string;
  now?: () => number;
}

/** 工作区已接管连接的同步器配置：不再需要也不允许另传数据库。 */
export type SnapshotWorkspaceSynchronizerOptions = Omit<
  SnapshotSynchronizerOptions,
  'db' | 'ledgerPath'
>;

export class SnapshotWorkspace {
  readonly path: string;
  readonly db: Database;
  readonly snapshots: SqliteSnapshotStore;
  readonly serviceStatus: SqliteServiceStatusStore;
  readonly identity: SqliteIdentityStore;
  readonly discoveryStats: SqliteDiscoveryStatsStore;
  readonly provenance: SqliteProvenanceStore;
  readonly cache: SqliteJsonCache;
  readonly ledger: SnapshotLedger;
  readonly trainOverrides: SqliteTrainOverrideStore;
  readonly stationDepartures: SqliteStationDepartureStore;
  private closed = false;

  constructor(options: SnapshotWorkspaceOptions) {
    this.path = options.path;
    this.db = openSnapshotsDb(options.path);
    const now = options.now;
    this.snapshots = new SqliteSnapshotStore(this.db);
    this.serviceStatus = new SqliteServiceStatusStore(this.db);
    this.identity = new SqliteIdentityStore(this.db);
    this.discoveryStats = new SqliteDiscoveryStatsStore(this.db, { now });
    this.provenance = new SqliteProvenanceStore(this.db);
    this.cache = new SqliteJsonCache(this.db, { now });
    this.ledger = new SnapshotLedger(this.db);
    this.trainOverrides = new SqliteTrainOverrideStore(this.db);
    this.stationDepartures = new SqliteStationDepartureStore(this.db);
  }

  /** 在共享连接上执行一次事务；回调内可使用任意工作区 store。 */
  transaction<T>(run: () => T): T {
    return this.db.transaction(run)();
  }

  /** 创建复用本工作区连接的同步器；同步器自身不关闭连接。 */
  createSynchronizer(
    options: SnapshotWorkspaceSynchronizerOptions,
  ): SnapshotSynchronizer {
    return new SnapshotSynchronizer({
      ...options,
      ledgerPath: this.path,
      db: this.db,
    });
  }

  /** 只关闭底层连接一次；各 store 不拥有连接，无需逐个关闭。 */
  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.db.close();
  }
}
