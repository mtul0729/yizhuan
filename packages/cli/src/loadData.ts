/** 按命令行参数装载时刻表、快照库与规划缓存。 */
import {
  SearchEngine,
  buildDerivedProvenance,
  type TimetableData,
} from '@train-transfer/core';
import {
  SqliteDiscoveryStatsStore,
  SqliteJsonCache,
  SqlitePlannerCache,
  SqliteProvenanceStore,
  SqliteSnapshotStore,
  SqliteServiceStatusStore,
  SnapshotWorkspace,
  defaultPlannerCacheDbPath,
} from '@train-transfer/core/server';
import { str, type ParsedArgs } from './args';
import { NodeBridge } from './bridge';
import {
  resolveDataDir,
  snapshotDbPath,
  updateCacheDir,
  type DataLocation,
} from './data';
import { verbose } from './cliSupport';

export interface LoadedData {
  bridge: NodeBridge;
  engine: SearchEngine;
  data: TimetableData;
  location: DataLocation;
  snapshotStore: SqliteSnapshotStore | null;
  discoveryStats: SqliteDiscoveryStatsStore | null;
  discoveryCache: SqliteJsonCache | null;
  workspace: SnapshotWorkspace | null;
}

export async function loadData(
  args: ParsedArgs,
  platforms: boolean,
  usePlannerCache: boolean = false,
): Promise<LoadedData> {
  const location = resolveDataDir(str(args, 'data-dir'));
  const bridge = new NodeBridge({
    root: location.dir,
    dataDir: location.dir,
    cacheDir: updateCacheDir(),
  });
  const engine = new SearchEngine();
  const snapshotDb = snapshotDbPath(location.dir, str(args, 'db'));
  // 数据库不存在时也要能建库：逐车状态需要首次查询就落盘，不能等 snapshots sync。
  let snapshotSource: SqliteSnapshotStore | undefined;
  let discoveryStats: SqliteDiscoveryStatsStore | undefined;
  let serviceStatusStore: SqliteServiceStatusStore | undefined;
  let discoveryCache: SqliteJsonCache | undefined;
  let workspace: SnapshotWorkspace | undefined;
  let plannerCache: SqlitePlannerCache | undefined;
  try {
    workspace = new SnapshotWorkspace({ path: snapshotDb });
    snapshotSource = workspace.snapshots;
    discoveryStats = workspace.discoveryStats;
    serviceStatusStore = workspace.serviceStatus;
    discoveryCache = workspace.cache;
  } catch (error) {
    verbose(
      args,
      '快照数据库不可用，改用只读回退：' +
      (error instanceof Error ? error.message : String(error)),
    );
  }
  if (usePlannerCache) {
    try {
      plannerCache = new SqlitePlannerCache(defaultPlannerCacheDbPath());
    } catch (error) {
      verbose(
        args,
        '规划缓存不可用，按无缓存继续：' +
        (error instanceof Error ? error.message : String(error)),
      );
    }
  }
  await engine.init(bridge, location.dir, {
    platforms,
    snapshotSource,
    serviceStatusStore,
    plannerCache,
    plannerFrontierCache: plannerCache,
  });
  if (platforms) {
    try {
      const temporary = !workspace;
      const provenance = workspace?.provenance || new SqliteProvenanceStore(snapshotDb);
      try {
        provenance.record(buildDerivedProvenance(engine.getData(), engine.getManualStops()));
      } finally {
        if (temporary) provenance.close();
      }
    } catch (error) {
      verbose(args, '来源审计写入失败（不影响查询）：' +
        (error instanceof Error ? error.message : String(error)));
    }
  }
  verbose(args, '数据目录：' + location.dir + '（' + location.source + '）');
  return {
    bridge,
    engine,
    data: engine.getData(),
    location,
    snapshotStore: snapshotSource || null,
    discoveryStats: discoveryStats || null,
    discoveryCache: discoveryCache || null,
    workspace: workspace || null,
  };
}
