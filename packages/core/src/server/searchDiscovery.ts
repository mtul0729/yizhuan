/**
 * 查询补全端口：把车站大屏与换乘段补全组装成 `SearchRunDiscoveryPort`。
 *
 * 依赖 Bun 的 SQLite store，只能由 Web / CLI 引入；`SearchRunner` 本身不引
 * 本文件，其他宿主可以只复用执行器。
 */
import type { PlatformBridge } from '../bridge';
import type {
  DiscoveryPlanEffectDelta,
  DiscoveryStatsSink,
} from './discoveryStatsStore';
import type { SearchRunDiscoveryPort } from './searchRun';
import { DEFAULT_TRANSFER_MAX_HUBS } from './searchNotice';
import type { SqliteSnapshotStore } from './snapshotStore';
import {
  discoverTransferSegments,
  discoverWindowTrains,
} from './trainDiscovery';
import type { JsonCacheStore } from './upstreamCache';

export interface SearchDiscoveryOptions {
  bridge: PlatformBridge;
  store: SqliteSnapshotStore;
  runtimeDir: string;
  cache?: JsonCacheStore | null;
  stats?: (DiscoveryStatsSink & {
    recordPlanEffect?(delta: DiscoveryPlanEffectDelta): boolean;
  }) | null;
  stationName: (id: number) => string;
  budget: number;
  ttlMs?: number;
  log?: (line: string) => void;
}

/** 把补全函数收成一个端口，Web / CLI 不再各自拼预算与统计参数。 */
export function createSearchDiscovery(
  options: SearchDiscoveryOptions,
): SearchRunDiscoveryPort {
  const budget = Math.max(0, Math.floor(options.budget));
  const perHubBudget = Math.max(
    1,
    Math.ceil(budget / DEFAULT_TRANSFER_MAX_HUBS),
  );
  return {
    direct(input) {
      return discoverWindowTrains({
        serviceDate: input.serviceDate,
        from: input.from,
        to: input.to,
        bridge: options.bridge,
        store: options.store,
        runtimeDir: options.runtimeDir,
        cache: options.cache,
        budget,
        ttlMs: options.ttlMs,
        stats: options.stats || undefined,
        log: options.log,
      });
    },
    transfer(input) {
      return discoverTransferSegments({
        journeys: input.journeys,
        stationName: options.stationName,
        to: input.to,
        exclude: [input.from],
        maxHubs: DEFAULT_TRANSFER_MAX_HUBS,
        perHubBudget,
        bridge: options.bridge,
        store: options.store,
        runtimeDir: options.runtimeDir,
        cache: options.cache,
        ttlMs: options.ttlMs,
        stats: options.stats || undefined,
        log: options.log,
      });
    },
    recordPlanEffect(delta) {
      options.stats?.recordPlanEffect?.(delta);
    },
  };
}
