/** `search` 命令：多日期查询、按需同步、补全与结果渲染。 */
import {
  DESKTOP_PROFILE,
  MOBILE_PROFILE,
  PRODUCT_MAX_TRANSFERS,
  PRODUCT_SEARCH_DEFAULTS,
  SearchEngine,
  SearchRequestError,
  createSearchRequest,
  hubRecommendationText,
  isoDate,
  resolveSearchOptions,
  type PerfProfile,
} from '@train-transfer/core';
import {
  SearchRunner,
  createSearchDiscovery,
} from '@train-transfer/core/server';
import path from 'node:path';
import {
  UsageError,
  assertKnown,
  assertPositionals,
  has,
  list,
  num,
  str,
  type ParsedArgs,
} from './args';
import {
  SEARCH_OPTIONS,
  parseMode,
  parseTime,
  parseTravelDates,
  parseTypes,
  verbose,
  writeJson,
} from './cliSupport';
import { updateCacheDir } from './data';
import { plansJson } from './json';
import { loadData } from './loadData';
import { syncTravelWindow } from './snapshots';
import { parseDate } from './update';

export async function runSearch(args: ParsedArgs): Promise<void> {
  assertKnown(args, SEARCH_OPTIONS);
  assertPositionals(args, 2, 2, 'train-transfer search <出发站> <目的站> [选项]');

  const from = args.positionals[0].trim();
  const to = args.positionals[1].trim();
  if (!from || !to) throw new UsageError('出发站和目的站不能为空');

  // 每个日期独立查询、独立核验；结果不得跨日期合并同号车。
  const travelDates = parseTravelDates(args);
  const multiDate = travelDates.length > 1;
  type SyncReport = Awaited<ReturnType<typeof syncTravelWindow>>;
  const syncReports = new Map<string, SyncReport | null>();

  const { bridge, engine, data, location, snapshotStore, discoveryStats, discoveryCache } =
    await loadData(args, true, true);

  const fromId = engine.resolveStation(from);
  const toId = engine.resolveStation(to);
  const fromName = fromId >= 0 ? data.stations[fromId].name : from;
  const toName = toId >= 0 ? data.stations[toId].name : to;

  const anyTime = has(args, 'any-time');
  const transferNames = list(args, 'transfer-station');
  const mustPassNames = list(args, 'must-pass');
  const request = createSearchRequest({
    maxTransfers: num(
      args, 'max-transfers', PRODUCT_SEARCH_DEFAULTS.maxTransfers, 0, PRODUCT_MAX_TRANSFERS,
    ),
    minTransferMinutes: num(
      args, 'min-transfer', PRODUCT_SEARCH_DEFAULTS.minTransferMinutes, 0, 240,
    ),
    resultLimit: num(args, 'top', PRODUCT_SEARCH_DEFAULTS.resultLimit, 1, 200),
    allowedTypes: parseTypes(args),
    bannedTrainNumbers: list(args, 'ban'),
    earliestDeparture: anyTime ? 0 : parseTime(args, 'depart', 0),
    latestDeparture: anyTime ? 1439 : parseTime(args, 'depart-before', 1439),
    earliestArrival: parseTime(args, 'arrive-after', 0),
    latestArrival: parseTime(args, 'arrive-before', 1439),
    arrivalMustBeSameDay: has(args, 'same-day'),
    arrivalMustBeNextDay: has(args, 'next-day'),
    anyDepartureTime: anyTime,
    includeSameCityAtOrigin: has(args, 'same-city'),
    transferStations: transferNames,
    mustPassStations: mustPassNames,
    restrictTransfersToStations: transferNames.length > 0,
    excludeNoHardSeat: has(args, 'exclude-no-hard-seat'),
    excludeAllSoftSleeper: has(args, 'exclude-soft-sleeper'),
    allowOvernightTransfer: has(args, 'overnight'),
  });
  let opt: ReturnType<typeof resolveSearchOptions>;
  try {
    opt = resolveSearchOptions(request, data);
  } catch (error) {
    if (error instanceof SearchRequestError) throw new UsageError(error.message);
    throw error;
  }

  const mode = parseMode(args);
  const slack = num(args, 'slack', 0, 0, 240);
  const profileName = str(args, 'profile') || 'desktop';
  if (profileName !== 'desktop' && profileName !== 'mobile') {
    throw new UsageError('--profile 只能是 desktop 或 mobile');
  }
  const profile: PerfProfile = profileName === 'mobile' ? MOBILE_PROFILE : DESKTOP_PROFILE;

  const verify = !has(args, 'no-verify');
  const discoveryBudget = num(args, 'discover-budget', 4, 0, 8);
  const discoverEnabled =
    !has(args, 'no-discover') && discoveryBudget > 0 && !!snapshotStore &&
    fromId >= 0 && toId >= 0 && fromId !== toId;
  const runtimeDir = path.join(updateCacheDir(), 'runtime');
  const syncBudget = num(args, 'sync-budget', 4, 0, 16);
  const runner = new SearchRunner({
    engine,
    snapshot: snapshotStore
      ? {
          has: (serviceDate) => snapshotStore.has(serviceDate),
          sync: (serviceDate, days) => syncTravelWindow({
            dataDir: location.dir,
            travelDate: parseDate(serviceDate),
            days,
            budget: syncBudget,
            log: (line) => process.stderr.write(
              '[sync][' + serviceDate + '] ' + line + '\n',
            ),
          }),
        }
      : undefined,
    discovery: discoverEnabled && snapshotStore
      ? createSearchDiscovery({
          bridge,
          store: snapshotStore,
          runtimeDir,
          cache: discoveryCache,
          stats: discoveryStats,
          stationName: (id) => data.stations[id]?.name || '',
          budget: discoveryBudget,
          log: (line) => verbose(args, '[补全] ' + line),
        })
      : undefined,
    syncPolicy: has(args, 'sync') && snapshotStore ? 'always' : 'off',
    log: (line) => verbose(args, line),
  });
  const startedAt = Date.now();
  type SearchOutcome = Awaited<ReturnType<SearchEngine['search']>>;
  const results: Array<{ travelDate: string; outcome: SearchOutcome; discoveryNotice: string }> = [];
  for (let i = 0; i < travelDates.length; i++) {
    const travelDate = travelDates[i];
    const travelIso = isoDate(travelDate);
    const prefix = multiDate ? '[' + travelIso + '] ' : '';
    const dateStartedAt = Date.now();
    const run = await runner.run({
      from,
      to,
      options: opt,
      profile,
      mode,
      slack,
      travelDate,
      verifyOnline: verify,
    });
    if (run.sync.report) {
      syncReports.set(travelIso, run.sync.report);
      process.stderr.write(
        prefix + '按需同步：刷新 ' + run.sync.report.refreshed.length +
        ' 个服务日，失败 ' + run.sync.report.failed.length +
        '，仍需刷新 ' + run.sync.report.remaining + '\n',
      );
      if (run.sync.report.failed.length > 0) {
        process.stderr.write(
          prefix + '同步失败但不影响查询：' +
          run.sync.report.failed
            .map((item) => item.serviceDate + '（' + item.status + '）')
            .join('、') + '\n',
        );
      }
    } else if (run.sync.notice) {
      process.stderr.write(prefix + '提示：' + run.sync.notice + '\n');
    }
    const cache = engine.cacheStats();
    const activeCache = cache.windowPlanner || cache.base;
    if (activeCache) {
      verbose(
        args,
        '规划缓存：内存 ' + activeCache.hits + ' 命中 / ' + activeCache.misses +
        ' 未命中，候选池持久层 ' + activeCache.persistentHits + ' 命中 / ' +
        activeCache.persistentMisses + ' 未命中，前沿持久层 ' +
        activeCache.frontierPersistentHits + ' 命中 / ' +
        activeCache.frontierPersistentMisses + ' 未命中',
      );
    }
    results.push({
      travelDate: travelIso,
      outcome: run.outcome,
      discoveryNotice: run.discoveryNotice,
    });
    if (multiDate) {
      verbose(args, travelIso + ' 查询耗时 ' + (Date.now() - dateStartedAt) + 'ms');
    }
  }
  const elapsed = Date.now() - startedAt;
  verbose(args, '初始化与查询耗时 ' + elapsed + 'ms');
  const first = results[0];
  if (!first) throw new Error('没有执行任何日期查询');

  const syncJson = (travelDate: string): Record<string, unknown> | undefined => {
    const report = syncReports.get(travelDate);
    if (!report) return undefined;
    return {
      refreshed: report.refreshed,
      failed: report.failed,
      skipped: report.skipped,
      remaining: report.remaining,
    };
  };
  const outcomeJson = (outcome: SearchOutcome): Record<string, unknown> => ({
    dataDate: outcome.dataAsOf,
    dataAsOf: outcome.dataAsOf,
    travelDate: outcome.travelDate,
    staleNotice: outcome.staleNotice,
    stats: outcome.stats,
    notice: outcome.networkNotice,
    count: outcome.journeys.length,
    hubs: outcome.hubs || [],
    plans: plansJson(outcome.views),
  });

  if (has(args, 'json')) {
    if (!multiDate) {
      writeJson({
        from: fromName,
        to: toName,
        mode,
        verified: verify,
        dataVersion: data.dataVersion,
        ...outcomeJson(first.outcome),
        discoveryNotice: first.discoveryNotice,
        sync: syncJson(first.travelDate),
        dataDir: location.dir,
      });
      return;
    }
    writeJson({
      from: fromName,
      to: toName,
      mode,
      verified: verify,
      dataVersion: data.dataVersion,
      dataDir: location.dir,
      travelDates: results.map((result) => result.travelDate),
      count: results.reduce((sum, result) => sum + result.outcome.journeys.length, 0),
      dates: results.map((result) => ({
        travelDate: result.travelDate,
        ...outcomeJson(result.outcome),
        discoveryNotice: result.discoveryNotice,
        sync: syncJson(result.travelDate),
      })),
    });
    return;
  }

  const texts: string[] = [];
  for (let i = 0; i < results.length; i++) {
    const result = results[i];
    let text = result.outcome.text || result.outcome.networkNotice || '没有找到符合条件的方案。';
    if (result.outcome.hubs && result.outcome.hubs.length > 0) {
      text = text.replace(/\s+$/, '') + '\r\n\r\n' + hubRecommendationText(result.outcome.hubs);
    }
    texts.push(
      (multiDate ? '===== 乘车日 ' + result.travelDate + ' =====\n' : '') +
      text.replace(/\s+$/, ''),
    );
    if (result.outcome.staleNotice && text.indexOf(result.outcome.staleNotice) < 0) {
      process.stderr.write(
        (multiDate ? '[' + result.travelDate + '] ' : '') +
        '提示：' + result.outcome.staleNotice + '\n',
      );
    }
    if (result.discoveryNotice) {
      process.stderr.write(
        (multiDate ? '[' + result.travelDate + '] ' : '') +
        '提示：' + result.discoveryNotice + '\n',
      );
    }
  }
  process.stdout.write(texts.join('\n\n') + '\n');
  if (!verify) {
    process.stderr.write('提示：已用 --no-verify 关闭 12306 停运核验，结果基于离线数据。\n');
  }
}
