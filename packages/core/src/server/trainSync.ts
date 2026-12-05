/**
 * 单趟局部同步：只拉一趟车的停站，与本地合并后的正文逐站对比。
 *
 * 只写 `train_override`，不重写整日正文；相同结果只刷新核验时间。
 * 取不到停站、停站明显偏少或缺少 `train_no` 时一律保留本地数据。
 */
import type { PlatformBridge } from '../bridge';
import { isIsoDate } from '../datedSnapshots';
import { ServiceCalendar } from '../serviceCalendar';
import { normalizeStationName } from '../stationCodes';
import {
  parseTrainBlockStops,
  parseTrainStopLines,
  readTrainBlock,
  type TrainStopLine,
} from '../trainOverride';
import type { SqliteIdentityStore } from './identityStore';
import type { SqliteSnapshotStore } from './snapshotStore';

const STATION_SUFFIXES = ['火车站', '车站', '站'];

export type TrainStopSyncAction =
  | 'created'
  | 'updated'
  | 'unchanged'
  | 'skipped'
  | 'failed';

export interface TrainStopSyncResult {
  serviceDate: string;
  trainCode: string;
  trainNo: string;
  action: TrainStopSyncAction;
  stops: number;
  revision: number;
  reason: string;
}

export interface TrainStopSyncOptions {
  serviceDate: string;
  trainCode: string;
  /** 省略时从 `train_identity` 读取；仍缺失则跳过。 */
  trainNo?: string;
  bridge: PlatformBridge;
  store: SqliteSnapshotStore;
  identities?: SqliteIdentityStore;
  source?: string;
  now?: () => number;
  log?: (line: string) => void;
  /** 测试注入；默认调用 12306。 */
  fetchStops?: (
    trainNo: string,
    date: Date,
    bridge: PlatformBridge,
  ) => Promise<string[]>;
  /** 只保留按顺序经过该区间的车次；用于车站大屏发现的候选过滤。 */
  requireSequence?: { from: string; to: string };
  /** 批量写入时先不重建按站索引，由调用方最后统一重建。 */
  deferIndex?: boolean;
}

function stationKey(raw: string): string {
  let name = normalizeStationName(raw);
  for (let i = 0; i < STATION_SUFFIXES.length; i++) {
    const suffix = STATION_SUFFIXES[i];
    if (name.length > suffix.length && name.endsWith(suffix)) {
      name = name.slice(0, name.length - suffix.length);
      break;
    }
  }
  return name;
}

function clock(raw: string): string {
  const match = /^(\d{1,2}):(\d{2})$/.exec(raw.trim());
  if (!match) return raw.trim();
  return (match[1].length < 2 ? '0' + match[1] : match[1]) + ':' + match[2];
}

function sameStops(a: readonly TrainStopLine[], b: readonly TrainStopLine[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    if (stationKey(a[i].station) !== stationKey(b[i].station)) return false;
    if (clock(a[i].arr) !== clock(b[i].arr)) return false;
    if (clock(a[i].dep) !== clock(b[i].dep)) return false;
  }
  return true;
}

/** 长度一致时优先沿用本地站名，避免“甲站/甲”被当成两个站。 */
function alignStationNames(
  local: readonly TrainStopLine[],
  fetched: readonly TrainStopLine[],
): TrainStopLine[] {
  if (local.length !== fetched.length) return fetched.slice();
  const aligned: TrainStopLine[] = [];
  for (let i = 0; i < fetched.length; i++) {
    const useLocal = stationKey(fetched[i].station) === stationKey(local[i].station);
    aligned.push({
      station: useLocal ? local[i].station : fetched[i].station,
      arr: clock(fetched[i].arr),
      dep: clock(fetched[i].dep),
    });
  }
  return aligned;
}

function buildBlock(
  displayCode: string,
  trainNo: string,
  stops: readonly TrainStopLine[],
): string {
  const lines = ['@train_no ' + trainNo, displayCode];
  for (let i = 0; i < stops.length; i++) {
    lines.push(stops[i].station + '\t' + stops[i].arr + '\t' + stops[i].dep);
  }
  return lines.join('\n');
}

export async function syncTrainStops(
  options: TrainStopSyncOptions,
): Promise<TrainStopSyncResult> {
  const serviceDate = options.serviceDate;
  const displayCode = (options.trainCode || '').trim().toUpperCase();
  const baseCode = ServiceCalendar.baseCode(displayCode);
  const base: TrainStopSyncResult = {
    serviceDate,
    trainCode: baseCode,
    trainNo: '',
    action: 'skipped',
    stops: 0,
    revision: 0,
    reason: '',
  };
  if (!isIsoDate(serviceDate)) throw new Error('服务日不合法：' + serviceDate);
  if (!baseCode) throw new Error('车次不合法：' + options.trainCode);
  if (!options.store.has(serviceDate)) {
    return { ...base, reason: '该服务日没有快照，先运行 snapshots sync' };
  }

  let trainNo = (options.trainNo || '').trim();
  if (!trainNo && options.identities) {
    const identity = await options.identities.readTrain(baseCode, serviceDate);
    if (identity) trainNo = identity.trainNo;
  }
  if (!trainNo) {
    return { ...base, reason: '缺少 train_no；先运行 snapshots identity 或传 --train-no' };
  }

  const parts = serviceDate.split('-').map(Number);
  const date = new Date(parts[0], parts[1] - 1, parts[2]);
  const fetchStops = options.fetchStops || ServiceCalendar.fetchStops;
  let fetchedLines: string[] = [];
  try {
    fetchedLines = await fetchStops(trainNo, date, options.bridge);
  } catch (error) {
    return {
      ...base,
      trainNo,
      action: 'failed',
      reason: '停站请求失败：' + (error instanceof Error ? error.message : String(error)),
    };
  }
  const fetched = parseTrainStopLines(fetchedLines);
  if (fetched.length < 2) {
    return { ...base, trainNo, action: 'failed', reason: '12306 没有返回完整停站' };
  }
  if (options.requireSequence) {
    const fromKey = stationKey(options.requireSequence.from);
    const toKey = stationKey(options.requireSequence.to);
    const fromIndex = fetched.findIndex((stop) => stationKey(stop.station) === fromKey);
    const toIndex = fetched.findIndex((stop) => stationKey(stop.station) === toKey);
    if (fromIndex < 0 || toIndex < 0 || fromIndex >= toIndex) {
      return {
        ...base,
        trainNo,
        action: 'skipped',
        stops: fetched.length,
        reason: '停站不经过查询区间',
      };
    }
  }

  const snapshot = options.store.read(serviceDate);
  const localBlock = snapshot ? readTrainBlock(snapshot.text, baseCode) : null;
  const local = localBlock ? parseTrainBlockStops(localBlock) : [];
  if (local.length >= 6 && fetched.length * 2 < local.length) {
    return {
      ...base,
      trainNo,
      action: 'skipped',
      stops: fetched.length,
      reason: '12306 返回停站明显少于本地（' + fetched.length + '/' + local.length + '），保留本地',
    };
  }

  const aligned = alignStationNames(local, fetched);
  if (localBlock && sameStops(local, aligned)) {
    return {
      ...base,
      trainNo,
      action: 'unchanged',
      stops: aligned.length,
      reason: '与本地停站一致',
    };
  }

  const block = buildBlock(displayCode, trainNo, aligned);
  const written = options.store.writeTrainOverride(
    {
      serviceDate,
      trainCode: baseCode,
      trainNo,
      text: block,
      source: options.source || '12306',
      sourcePriority: 100,
      checkedAt: new Date(options.now ? options.now() : Date.now()).toISOString(),
      revision: 0,
    },
    { rebuildIndex: options.deferIndex !== true },
  );
  const action: TrainStopSyncAction = localBlock ? 'updated' : 'created';
  options.log?.(displayCode + ' ' + serviceDate + '：' + action +
    '（' + aligned.length + ' 站，revision ' + written.revision + '）');
  return {
    ...base,
    trainNo,
    action,
    stops: aligned.length,
    revision: written.revision,
    reason: action === 'created' ? '补齐缺失车次' : '更新停站',
  };
}
