/** 日期快照盘点与按需同步：查询路径之外唯一会触发更新器的入口。 */
import {
  addDaysIso,
  formatHmWithDay,
  isFreshServiceStatus,
  isIsoDate,
  isoDate,
  RunStatus,
  type ServiceStatusRecord,
  ServiceCalendar,
} from '@yizhuan/core';
import {
  SqliteDiscoveryStatsStore,
  SqliteStationDepartureStore,
  SnapshotPrewarmer,
  SnapshotSynchronizer,
  SnapshotWorkspace,
  syncTrainStops,
  defaultUpdateCacheDir,
  importStationCodesFromRuntime,
} from '@yizhuan/core/server';
import {
  UsageError,
  assertKnown,
  assertPositionals,
  has,
  num,
  optionalNum,
  str,
  type ParsedArgs,
} from './args';
import { NodeBridge } from './bridge';
import {
  resolveDataDir,
  resolveWritableDataDir,
  snapshotDbPath,
} from './data';
import { parseDate } from './update';

export const SNAPSHOTS_OPTIONS = [
  'date', 'days', 'budget', 'ttl', 'keep-past', 'keep-future', 'keep-min',
  'with-temp', 'no-temp', 'cache-dir', 'db', 'from', 'to', 'station', 'train-no',
  'force',
];

interface SyncCliResult {
  travelDate: string;
  window: { start: string; end: string; dates: string[] };
  budget: number;
  refreshed: string[];
  failed: Array<{ serviceDate: string; status: string; message: string }>;
  skipped: string[];
  remaining: number;
  identities: number;
  entries: Array<{
    serviceDate: string;
    state: string;
    trainCount: number;
    fetchedAt: string;
    attempts: number;
    error: string;
  }>;
}

export interface SnapshotSyncCliOptions {
  dataDir: string;
  cacheDir?: string;
  dbPath?: string;
  travelDate: Date;
  days: number;
  budget: number;
  ttlMinutes?: number;
  includeTemp?: boolean;
  force?: boolean;
  log?: (line: string) => void;
}

export function snapshotCacheDir(explicit?: string): string {
  return explicit && explicit.trim() ? explicit : defaultUpdateCacheDir();
}

/** 供 `search --sync` 与 `snapshots sync` 共用。 */
export async function syncTravelWindow(options: SnapshotSyncCliOptions) {
  const dataDir = options.dataDir;
  const cacheDir = snapshotCacheDir(options.cacheDir);
  const dbPath = snapshotDbPath(dataDir, options.dbPath);
  const bridge = new NodeBridge({ root: dataDir, dataDir, cacheDir });
  const synchronizer = new SnapshotSynchronizer({
    bridge,
    dataDir,
    cacheDir,
    ledgerPath: dbPath,
    includeTemp: options.includeTemp === true,
    ttlMs: (options.ttlMinutes ?? 10) * 60 * 1000,
    log: options.log,
  });
  try {
    return await synchronizer.syncWindow(
      isoDate(options.travelDate),
      options.days,
      options.budget,
      options.force === true,
    );
  } finally {
    synchronizer.close();
  }
}

function printSync(result: SyncCliResult): void {
  process.stdout.write(
    '乘车日：' + result.travelDate + '\n' +
    '同步窗口：' + result.window.start + ' → ' + result.window.end +
    '（' + result.window.dates.length + ' 个服务日）\n' +
    '本次预算：' + result.budget + '；已刷新：' + result.refreshed.length +
    '；失败：' + result.failed.length + '；仍需刷新：' + result.remaining +
    '；补车次身份：' + result.identities + '\n',
  );
  for (let i = 0; i < result.entries.length; i++) {
    const entry = result.entries[i];
    process.stdout.write(
      '  ' + entry.serviceDate + '\t' + entry.state.padEnd(8) +
      '\t车次 ' + entry.trainCount +
      (entry.error ? '\t' + entry.error : '') + '\n',
    );
  }
}

async function runList(args: ParsedArgs): Promise<void> {
  const location = resolveDataDir(str(args, 'data-dir'));
  const bridge = new NodeBridge({
    root: location.dir,
    dataDir: location.dir,
    cacheDir: snapshotCacheDir(str(args, 'cache-dir')),
  });
  const dbPath = snapshotDbPath(location.dir, str(args, 'db'));
  const synchronizer = new SnapshotSynchronizer({
    bridge,
    dataDir: location.dir,
    cacheDir: snapshotCacheDir(str(args, 'cache-dir')),
    ledgerPath: dbPath,
  });
  let inventory;
  try {
    inventory = await synchronizer.inventory();
  } finally {
    synchronizer.close();
  }
  const dayByDate = new Map(inventory.days.map((day) => [day.serviceDate, day]));
  const statusByDate = new Map(
    inventory.serviceStatus.map((entry) => [entry.serviceDate, entry]),
  );
  const identityByDate = new Map(
    inventory.identity.trains.map((entry) => [entry.serviceDate, entry.count]),
  );
  const rows = inventory.snapshots.map((entry) => {
    const day = dayByDate.get(entry.serviceDate);
    const status = statusByDate.get(entry.serviceDate);
    return {
      serviceDate: entry.serviceDate,
      trainCount: entry.trainCount,
      revision: entry.revision,
      status: day?.status || 'snapshot-only',
      fetchedAt: day?.fetchedAt || '',
      error: day?.error || '',
      verified: status?.total || 0,
      running: status?.running || 0,
      stopped: status?.stopped || 0,
      unknown: status?.unknown || 0,
      trainIdentities: identityByDate.get(entry.serviceDate) || 0,
    };
  });

  if (has(args, 'json')) {
    process.stdout.write(JSON.stringify({
      dataDir: location.dir,
      db: dbPath,
      count: rows.length,
      stationCodes: inventory.identity.stationCodes,
      snapshots: rows,
    }, null, 2) + '\n');
    return;
  }
  if (rows.length === 0) {
    process.stdout.write('还没有日期快照。运行 snapshots sync --date YYYY-MM-DD 生成。\n');
    return;
  }
  process.stdout.write(
    '站名电报码：' + inventory.identity.stationCodes + ' 个\n' +
    '日期\t车次\trev\t状态\t已核验\t车次身份\t取数时间\n',
  );
  for (let i = 0; i < rows.length; i++) {
    const row = rows[i];
    process.stdout.write(
      row.serviceDate + '\t' + row.trainCount + '\t' + row.revision + '\t' +
      row.status + '\t' + (row.verified > 0
        ? row.verified + '（运行 ' + row.running + ' / 停运 ' + row.stopped +
          ' / 未知 ' + row.unknown + '）'
        : '—') + '\t' +
      row.trainIdentities + '\t' +
      (row.fetchedAt || '—') + (row.error ? '\t' + row.error : '') + '\n',
    );
  }
}

async function runSync(args: ParsedArgs): Promise<void> {
  const dateText = str(args, 'date');
  if (!dateText) throw new UsageError('snapshots sync 需要 --date YYYY-MM-DD（乘车日）');
  const travelDate = parseDate(dateText);
  const location = resolveWritableDataDir(str(args, 'data-dir'));
  const json = has(args, 'json');
  const log = (line: string): void => {
    if (json) process.stderr.write('[snapshots] ' + line + '\n');
  };
  const report = await syncTravelWindow({
    dataDir: location.dir,
    cacheDir: str(args, 'cache-dir'),
    dbPath: str(args, 'db'),
    travelDate,
    days: num(args, 'days', 1, 0, 5),
    budget: num(args, 'budget', 4, 0, 16),
    ttlMinutes: num(args, 'ttl', 10, 1, 1440),
    includeTemp: has(args, 'with-temp'),
    force: has(args, 'force'),
    log,
  });
  if (json) {
    process.stdout.write(JSON.stringify({
      travelDate: report.travelDate,
      window: {
        start: report.window.start,
        end: report.window.end,
        dates: report.window.dates,
      },
      budget: report.budget,
      refreshed: report.refreshed,
      failed: report.failed,
      skipped: report.skipped,
      remaining: report.remaining,
      identities: report.identities,
      entries: report.entries,
    }, null, 2) + '\n');
  } else {
    printSync(report);
  }
  if (report.failed.length > 0) process.exitCode = 1;
}

/** 单次空闲预建：默认覆盖未来 7 天，供 cron / systemd timer 调用。 */
async function runPrewarm(args: ParsedArgs): Promise<void> {
  const location = resolveWritableDataDir(str(args, 'data-dir'));
  const cacheDir = snapshotCacheDir(str(args, 'cache-dir'));
  const json = has(args, 'json');
  const dateText = str(args, 'date');
  const today = dateText ? isoDate(parseDate(dateText)) : isoDate(new Date());
  const log = (line: string): void => {
    process.stderr.write('[prewarm] ' + line + '\n');
  };
  const prewarmer = new SnapshotPrewarmer({
    bridge: new NodeBridge({ root: location.dir, dataDir: location.dir, cacheDir }),
    dataDir: location.dir,
    cacheDir,
    ledgerPath: snapshotDbPath(location.dir, str(args, 'db')),
    days: num(args, 'days', 6, 0, 14),
    budget: num(args, 'budget', 2, 0, 16),
    ttlMs: num(args, 'ttl', 360, 1, 10080) * 60 * 1000,
    force: has(args, 'force'),
    keepPastDays: num(args, 'keep-past', 3, 0, 365),
    keepFutureDays: optionalNum(args, 'keep-future', 0, 365),
    keepMinSnapshots: num(args, 'keep-min', 1, 1, 1000),
    includeTemp: has(args, 'with-temp'),
    today: () => today,
    log,
    onError: (error) => {
      log(error instanceof Error ? error.message : String(error));
    },
  });
  const report = await prewarmer.runOnce();
  if (!report) throw new Error('预建失败，未生成报告');
  if (json) {
    process.stdout.write(JSON.stringify({
      travelDate: report.travelDate,
      window: {
        start: report.window.start,
        end: report.window.end,
        dates: report.window.dates,
      },
      budget: report.budget,
      refreshed: report.refreshed,
      failed: report.failed,
      skipped: report.skipped,
      remaining: report.remaining,
      identities: report.identities,
      entries: report.entries,
    }, null, 2) + '\n');
  } else {
    printSync(report);
  }
  // 预售期未到、单日上游失败都是预期状态，交给账本退避，不作为进程失败。
  if (report.failed.length > 0) {
    log('有 ' + report.failed.length + ' 个服务日失败，已记入账本，后续按退避重试。');
  }
}

/** 主动核验某站某日发车的 12306 开行状态，结果写入逐车状态表。 */
async function runStatus(args: ParsedArgs): Promise<void> {
  assertPositionals(
    args,
    1,
    1,
    'yizhuan snapshots status --date YYYY-MM-DD --station <站名> [选项]',
  );
  const dateText = str(args, 'date');
  if (!dateText) throw new UsageError('snapshots status 需要 --date YYYY-MM-DD');
  if (!isIsoDate(dateText)) throw new UsageError('--date 需要 YYYY-MM-DD');
  const station = str(args, 'station');
  if (!station) throw new UsageError('snapshots status 需要 --station <站名>');
  const budget = num(args, 'budget', 24, 0, 128);
  const force = has(args, 'force');
  const json = has(args, 'json');
  const location = resolveWritableDataDir(str(args, 'data-dir'));
  const dbPath = snapshotDbPath(location.dir, str(args, 'db'));
  const cacheDir = snapshotCacheDir(str(args, 'cache-dir'));
  const bridge = new NodeBridge({ root: location.dir, dataDir: location.dir, cacheDir });
  const workspace = new SnapshotWorkspace({ path: dbPath });
  let rows: Array<{ trainCode: string; status: RunStatus }> = [];
  let departures = 0;
  let remaining = 0;
  try {
    const codes: string[] = [];
    const seen = new Set<string>();
    const found = workspace.stationDepartures.query(station, dateText, dateText).rows;
    for (let i = 0; i < found.length; i++) {
      const code = ServiceCalendar.baseCode(found[i].trainCode);
      if (!code || seen.has(code)) continue;
      seen.add(code);
      codes.push(code);
    }
    departures = codes.length;
    const stored = force
      ? new Map<string, ServiceStatusRecord>()
      : await workspace.serviceStatus.readMany(codes, dateText);
    const nowMs = Date.now();
    const pending = codes.filter((code) =>
      force || !isFreshServiceStatus(stored.get(code) || null, nowMs));
    if (!force) {
      pending.sort((left, right) =>
        (stored.get(left)?.checkedAt || 0) - (stored.get(right)?.checkedAt || 0));
    }
    const selected = pending.slice(0, budget);
    remaining = pending.length - selected.length;
    const statuses = selected.length > 0
      ? await ServiceCalendar.statuses(selected, parseDate(dateText), bridge, {
        store: workspace.serviceStatus,
        force,
      })
      : new Map<string, RunStatus>();
    rows = selected.map((trainCode) => ({
      trainCode,
      status: statuses.get(trainCode) ?? RunStatus.Unknown,
    }));
  } finally {
    workspace.close();
  }
  const running = rows.filter((row) => row.status === RunStatus.Running).length;
  const stopped = rows.filter((row) => row.status === RunStatus.Stopped).length;
  const unknown = rows.length - running - stopped;
  if (json) {
    process.stdout.write(JSON.stringify({
      station,
      serviceDate: dateText,
      departures,
      budget,
      checked: rows.length,
      running,
      stopped,
      unknown,
      remaining,
      trains: rows,
    }, null, 2) + '\n');
    return;
  }
  process.stdout.write(
    '站名：' + station + '\n' +
    '服务日：' + dateText + '\n' +
    '发车车次：' + departures + '；本次核验：' + rows.length +
    '；运行 ' + running + ' / 停运 ' + stopped + ' / 未知 ' + unknown +
    '；待核验：' + remaining + '\n',
  );
  for (let i = 0; i < rows.length; i++) {
    process.stdout.write(
      rows[i].trainCode + '\t' + runStatusText(rows[i].status) + '\n',
    );
  }
}

function runStatusText(status: RunStatus): string {
  if (status === RunStatus.Running) return '运行';
  if (status === RunStatus.Stopped) return '停运';
  return '未知';
}

/** 为已经核验过的车次补 12306 `train_no`，并刷新站名电报码。 */
async function runIdentity(args: ParsedArgs): Promise<void> {
  const dateText = str(args, 'date');
  if (!dateText) throw new UsageError('snapshots identity 需要 --date YYYY-MM-DD');
  const travelDate = parseDate(dateText);
  const serviceDate = isoDate(travelDate);
  const location = resolveWritableDataDir(str(args, 'data-dir'));
  const cacheDir = snapshotCacheDir(str(args, 'cache-dir'));
  const dbPath = snapshotDbPath(location.dir, str(args, 'db'));
  const bridge = new NodeBridge({ root: location.dir, dataDir: location.dir, cacheDir });
  const workspace = new SnapshotWorkspace({ path: dbPath });
  try {
    const stationCodes = await importStationCodesFromRuntime(
      bridge,
      cacheDir,
      workspace.identity,
    );
    const linkedStatuses = workspace.identity.linkStatuses(serviceDate);
    const codes = workspace.serviceStatus.codes(serviceDate);
    const existing = await workspace.identity.readManyTrains(codes, serviceDate);
    const missing = codes.filter((code) => !existing.has(code));
    const budget = num(args, 'budget', 8, 0, 64);
    const found = missing.length > 0 && budget > 0
      ? await ServiceCalendar.fetchTrainNumbers(missing, travelDate, bridge, {
        budget,
        log: (line) => process.stderr.write('[identity] ' + line + '\n'),
      })
      : new Map<string, string>();
    if (found.size > 0) {
      const snapshot = workspace.snapshots.read(serviceDate);
      const checkedAt = Date.now();
      await workspace.identity.writeTrains(
        Array.from(found.entries()).map(([trainCode, trainNo]) => ({
          trainCode,
          serviceDate,
          trainNo,
          snapshotRevision: snapshot?.revision ?? 0,
          checkedAt,
          source: '12306-search',
        })),
      );
    }
    const result = {
      dataDir: location.dir,
      db: dbPath,
      serviceDate,
      budget,
      stationCodes,
      verifiedTrains: codes.length,
      identifiedBefore: existing.size,
      found: found.size,
      identifiedAfter: workspace.identity.trainCount(serviceDate),
      linkedStatuses,
      missing: Math.max(0, missing.length - found.size),
    };
    if (has(args, 'json')) {
      process.stdout.write(JSON.stringify(result, null, 2) + '\n');
      return;
    }
    process.stdout.write(
      '服务日：' + serviceDate + '\n' +
      '站名电报码：导入 ' + stationCodes + ' 个\n' +
      '已核验车次：' + result.verifiedTrains + '\n' +
      '已有车次身份：' + result.identifiedBefore +
      '；本次补到：' + result.found +
      '；当前共：' + result.identifiedAfter +
      '；回填状态：' + result.linkedStatuses +
      '；仍缺：' + result.missing + '\n',
    );
  } finally {
    workspace.close();
  }
}

async function runPrune(args: ParsedArgs): Promise<void> {
  const location = resolveWritableDataDir(str(args, 'data-dir'));
  const cacheDir = snapshotCacheDir(str(args, 'cache-dir'));
  const dateText = str(args, 'date');
  const today = dateText ? isoDate(parseDate(dateText)) : undefined;
  const synchronizer = new SnapshotSynchronizer({
    bridge: new NodeBridge({ root: location.dir, dataDir: location.dir, cacheDir }),
    dataDir: location.dir,
    cacheDir,
    ledgerPath: snapshotDbPath(location.dir, str(args, 'db')),
  });
  let report;
  try {
    report = await synchronizer.prune({
      today,
      keepPastDays: num(args, 'keep-past', 3, 0, 365),
      keepFutureDays: optionalNum(args, 'keep-future', 0, 365),
      keepMinSnapshots: num(args, 'keep-min', 1, 1, 1000),
    });
  } finally {
    synchronizer.close();
  }
  if (has(args, 'json')) {
    process.stdout.write(JSON.stringify(report, null, 2) + '\n');
    return;
  }
  process.stdout.write(
    '保留窗口：' + report.keepFrom + ' → ' +
    (report.keepTo === '9999-12-31' ? '未来全保留' : report.keepTo) +
    '（今天 ' + report.today + '）\n' +
    '已删除快照：' + report.removed.length +
    (report.removed.length > 0 ? '（' + report.removed.join('、') + '）' : '') + '\n' +
    '已清理账本行：' + report.ledgerRows + '\n' +
    '已清理逐车开行状态：' + report.serviceStatusRows + '\n' +
    '已清理车次身份：' + report.identityRows + '\n',
  );
}

async function runStation(args: ParsedArgs): Promise<void> {
  assertPositionals(args, 2, 2, 'yizhuan snapshots station <站名> --from --to [选项]');
  const station = args.positionals[1].trim();
  const today = isoDate(new Date());
  const from = str(args, 'from') || addDaysIso(today, -2);
  const to = str(args, 'to') || addDaysIso(today, 7);
  if (!isIsoDate(from) || !isIsoDate(to) || from > to) {
    throw new UsageError('--from / --to 需要 YYYY-MM-DD，且 from 不能晚于 to');
  }
  const location = resolveDataDir(str(args, 'data-dir'));
  const dbPath = snapshotDbPath(location.dir, str(args, 'db'));
  const store = new SqliteStationDepartureStore(dbPath);
  let result;
  try {
    result = store.query(station, from, to);
  } finally {
    store.close();
  }
  if (has(args, 'json')) {
    process.stdout.write(JSON.stringify({
      station,
      from,
      to,
      dates: result.dates,
      count: result.rows.length,
      departures: result.rows,
    }, null, 2) + '\n');
    return;
  }
  process.stdout.write(
    '站名：' + station + '\n' +
    '服务日：' + from + ' → ' + to +
    (result.dates.length > 0 ? '（覆盖 ' + result.dates.length + ' 天）' : '（没有快照）') + '\n' +
    '发车：' + result.rows.length + ' 条\n',
  );
  for (let i = 0; i < result.rows.length; i++) {
    const row = result.rows[i];
    process.stdout.write(
      row.serviceDate + '\t' +
      formatHmWithDay(row.depMin, 0) + '\t' +
      row.trainCode + '\t' +
      (row.stationCode || '-') + '\t' +
      (row.cancelled ? '停运' : '') + '\n',
    );
  }
}

interface DiscoveryAuditSummary {
  runs: number;
  cachedRuns: number;
  queried: number;
  candidates: number;
  missing: number;
  attempted: number;
  created: number;
  updated: number;
  unchanged: number;
  skipped: number;
  skipNoTrainNo: number;
  skipNotInSequence: number;
  skipSparseStops: number;
  skipOther: number;
  unattributedSkips: number;
  failed: number;
  requestFailures: number;
  budgetSkipped: number;
  writeRate: number;
}

function sumAudit(
  rows: ReturnType<SqliteDiscoveryStatsStore['list']>,
): DiscoveryAuditSummary {
  const summary: DiscoveryAuditSummary = {
    runs: 0,
    cachedRuns: 0,
    queried: 0,
    candidates: 0,
    missing: 0,
    attempted: 0,
    created: 0,
    updated: 0,
    unchanged: 0,
    skipped: 0,
    skipNoTrainNo: 0,
    skipNotInSequence: 0,
    skipSparseStops: 0,
    skipOther: 0,
    unattributedSkips: 0,
    failed: 0,
    requestFailures: 0,
    budgetSkipped: 0,
    writeRate: 0,
  };
  for (let i = 0; i < rows.length; i++) {
    const row = rows[i];
    summary.runs += row.runs;
    summary.cachedRuns += row.cachedRuns;
    summary.queried += row.queried;
    summary.candidates += row.candidates;
    summary.missing += row.missing;
    summary.attempted += row.attempted;
    summary.created += row.created;
    summary.updated += row.updated;
    summary.unchanged += row.unchanged;
    summary.skipped += row.skipped;
    summary.skipNoTrainNo += row.skipNoTrainNo;
    summary.skipNotInSequence += row.skipNotInSequence;
    summary.skipSparseStops += row.skipSparseStops;
    summary.skipOther += row.skipOther;
    summary.failed += row.failed;
    summary.requestFailures += row.requestFailures;
    summary.budgetSkipped += row.budgetSkipped;
  }
  summary.writeRate = summary.attempted > 0
    ? (summary.created + summary.updated) / summary.attempted
    : 0;
  summary.unattributedSkips = Math.max(
    0,
    summary.skipped -
      summary.skipNoTrainNo -
      summary.skipNotInSequence -
      summary.skipSparseStops -
      summary.skipOther,
  );
  return summary;
}

function skipBreakdown(counts: {
  skipped: number;
  skipNoTrainNo: number;
  skipNotInSequence: number;
  skipSparseStops: number;
  skipOther: number;
}): string {
  const parts: string[] = [];
  if (counts.skipNoTrainNo > 0) parts.push('缺 train_no ' + counts.skipNoTrainNo);
  if (counts.skipNotInSequence > 0) parts.push('不经区间 ' + counts.skipNotInSequence);
  if (counts.skipSparseStops > 0) parts.push('停站过少 ' + counts.skipSparseStops);
  if (counts.skipOther > 0) parts.push('其他 ' + counts.skipOther);
  const attributed =
    counts.skipNoTrainNo +
    counts.skipNotInSequence +
    counts.skipSparseStops +
    counts.skipOther;
  const unattributed = Math.max(0, counts.skipped - attributed);
  if (unattributed > 0) parts.push('旧记录未归因 ' + unattributed);
  return parts.length > 0 ? parts.join(' / ') : '—';
}

/** 候选 15 观察：统计按查询补全的产出与重查效果，不触发任何联网。 */
async function runDiscoveryStats(args: ParsedArgs): Promise<void> {
  const from = str(args, 'from');
  const to = str(args, 'to');
  if (from !== undefined && !isIsoDate(from)) {
    throw new UsageError('--from 需要 YYYY-MM-DD');
  }
  if (to !== undefined && !isIsoDate(to)) {
    throw new UsageError('--to 需要 YYYY-MM-DD');
  }
  if (from !== undefined && to !== undefined && from > to) {
    throw new UsageError('--from 不能晚于 --to');
  }
  const station = str(args, 'station');
  const location = resolveDataDir(str(args, 'data-dir'));
  const dbPath = snapshotDbPath(location.dir, str(args, 'db'));
  const store = new SqliteDiscoveryStatsStore(dbPath);
  let rows;
  let planEffects;
  try {
    const filter = { from, to, station };
    rows = store.list(filter);
    planEffects = store.listPlanEffects(filter);
  } finally {
    store.close();
  }
  const summary = sumAudit(rows);
  const planSummary = planEffects.reduce(
    (sum, row) => {
      sum.runs += row.runs;
      sum.plansBefore += row.plansBefore;
      sum.plansAfter += row.plansAfter;
      sum.plansAdded += row.plansAdded;
      sum.improvedRuns += row.improvedRuns;
      sum.unchangedRuns += row.unchangedRuns;
      return sum;
    },
    {
      runs: 0,
      plansBefore: 0,
      plansAfter: 0,
      plansAdded: 0,
      improvedRuns: 0,
      unchangedRuns: 0,
    },
  );

  if (has(args, 'json')) {
    process.stdout.write(JSON.stringify({
      dataDir: location.dir,
      db: dbPath,
      from: from || '',
      to: to || '',
      station: station || '',
      count: rows.length,
      summary,
      rows,
      planEffect: {
        count: planEffects.length,
        ...planSummary,
        rows: planEffects,
      },
    }, null, 2) + '\n');
    return;
  }

  if (rows.length === 0 && planEffects.length === 0) {
    process.stdout.write('还没有按查询补全的观测记录。\n');
    return;
  }
  process.stdout.write(
    '数据库：' + dbPath + '\n' +
    '发现观测：' + rows.length + ' 组；运行 ' + summary.runs +
    ' 次（未命中缓存 ' + (summary.runs - summary.cachedRuns) +
    ' 次，缓存命中 ' + summary.cachedRuns + ' 次）\n' +
    '候选 ' + summary.candidates + '；缺口 ' + summary.missing +
    '；尝试 ' + summary.attempted +
    '；写入 ' + (summary.created + summary.updated) +
    '（新增 ' + summary.created + ' / 更新 ' + summary.updated + '）' +
    '；未变 ' + summary.unchanged +
    '；跳过 ' + summary.skipped +
    '；失败 ' + summary.failed +
    '；请求失败 ' + summary.requestFailures +
    '；预算外 ' + summary.budgetSkipped +
    '；写入率 ' + (summary.writeRate * 100).toFixed(1) + '%\n' +
    '跳过归因：' + skipBreakdown(summary) + '\n',
  );
  if (rows.length > 0) {
    process.stdout.write(
      '\n服务日\t站对\t来源\t运行\t尝试\t写入\t未变\t跳过\t跳因\t失败\t预算外\t剩余\t最近\n',
    );
    for (let i = 0; i < rows.length; i++) {
      const row = rows[i];
      process.stdout.write(
        row.serviceDate + '\t' +
        row.fromStation + '→' + row.toStation + '\t' +
        row.source + '\t' +
        row.runs + '\t' +
        row.attempted + '\t' +
        (row.created + row.updated) + '\t' +
        row.unchanged + '\t' +
        row.skipped + '\t' +
        skipBreakdown(row) + '\t' +
        (row.failed + row.requestFailures) + '\t' +
        row.budgetSkipped + '\t' +
        row.lastRemaining + '\t' +
        (row.lastAt || '—') + '\n',
      );
    }
  }
  if (planEffects.length > 0) {
    process.stdout.write(
      '\n换乘段重查：' + planEffects.length + ' 组；运行 ' + planSummary.runs +
      ' 次；方案合计 ' + planSummary.plansBefore + ' → ' + planSummary.plansAfter +
      '（增加 ' + planSummary.plansAdded + '）；有增加 ' + planSummary.improvedRuns +
      ' 次；未增加 ' + planSummary.unchangedRuns + ' 次\n' +
      '服务日\t查询站对\t运行\t方案前\t方案后\t增加\t最近\n',
    );
    for (let i = 0; i < planEffects.length; i++) {
      const row = planEffects[i];
      process.stdout.write(
        row.serviceDate + '\t' +
        row.fromStation + '→' + row.toStation + '\t' +
        row.runs + '\t' +
        row.plansBefore + '\t' +
        row.plansAfter + '\t' +
        row.plansAdded + '\t' +
        (row.lastAt || '—') + '\n',
      );
    }
  }
}

/** 单趟局部同步：只补/改一趟车的停站，不重抓整天。 */
async function runTrain(args: ParsedArgs): Promise<void> {
  assertPositionals(args, 2, 2, 'yizhuan snapshots train <车次> --date YYYY-MM-DD [选项]');
  const dateText = str(args, 'date');
  if (!dateText) throw new UsageError('snapshots train 需要 --date YYYY-MM-DD（服务日）');
  if (!isIsoDate(dateText)) throw new UsageError('--date 需要 YYYY-MM-DD');
  const location = resolveWritableDataDir(str(args, 'data-dir'));
  const dbPath = snapshotDbPath(location.dir, str(args, 'db'));
  const cacheDir = snapshotCacheDir(str(args, 'cache-dir'));
  const bridge = new NodeBridge({ root: location.dir, dataDir: location.dir, cacheDir });
  const workspace = new SnapshotWorkspace({ path: dbPath });
  const json = has(args, 'json');
  let result;
  try {
    result = await syncTrainStops({
      serviceDate: dateText,
      trainCode: args.positionals[1].trim(),
      trainNo: str(args, 'train-no'),
      bridge,
      store: workspace.snapshots,
      identities: workspace.identity,
      log: json ? (line) => process.stderr.write('[train] ' + line + '\n') : undefined,
    });
  } finally {
    workspace.close();
  }
  if (json) {
    process.stdout.write(JSON.stringify(result, null, 2) + '\n');
  } else {
    process.stdout.write(
      '车次：' + result.trainCode + '（' + result.serviceDate + '）\n' +
      'train_no：' + (result.trainNo || '—') + '\n' +
      '动作：' + result.action + '；停站：' + result.stops +
      '；覆盖 revision：' + result.revision + '\n' +
      (result.reason ? '说明：' + result.reason + '\n' : ''),
    );
  }
  if (result.action === 'failed' || result.action === 'skipped') process.exitCode = 1;
}

export async function runSnapshots(args: ParsedArgs): Promise<void> {
  assertKnown(args, SNAPSHOTS_OPTIONS);
  const sub = args.positionals[0] || 'list';
  if (sub === 'list') {
    assertPositionals(args, 0, 1, 'yizhuan snapshots list [选项]');
    await runList(args);
    return;
  }
  if (sub === 'sync') {
    assertPositionals(args, 1, 1, 'yizhuan snapshots sync --date YYYY-MM-DD [选项]');
    await runSync(args);
    return;
  }
  if (sub === 'prewarm') {
    assertPositionals(args, 0, 1, 'yizhuan snapshots prewarm [选项]');
    await runPrewarm(args);
    return;
  }
  if (sub === 'status') {
    assertPositionals(
      args,
      1,
      1,
      'yizhuan snapshots status --date YYYY-MM-DD --station <站名> [选项]',
    );
    await runStatus(args);
    return;
  }
  if (sub === 'identity') {
    assertPositionals(args, 1, 1, 'yizhuan snapshots identity --date YYYY-MM-DD [选项]');
    await runIdentity(args);
    return;
  }
  if (sub === 'prune') {
    assertPositionals(args, 0, 1, 'yizhuan snapshots prune [选项]');
    await runPrune(args);
    return;
  }
  if (sub === 'station') {
    await runStation(args);
    return;
  }
  if (sub === 'discovery-stats') {
    assertPositionals(args, 1, 1, 'yizhuan snapshots discovery-stats [选项]');
    await runDiscoveryStats(args);
    return;
  }
  if (sub === 'train') {
    await runTrain(args);
    return;
  }
  throw new UsageError(
    'snapshots 只支持 list、sync、prewarm、status、identity、prune、station、discovery-stats 或 train，收到：' + sub,
  );
}

