/** 逐车开行状态：日期化时刻表的一部分，不是最终查询结果缓存。 */
import { RunStatus } from './types';

export interface ServiceStatusRecord {
  /** 12306 基本车次号，例如 G1。 */
  trainCode: string;
  /** 列车始发日，YYYY-MM-DD。 */
  serviceDate: string;
  status: RunStatus;
  /** 核验完成时间，Unix 毫秒。 */
  checkedAt: number;
  source: string;
  /** 来源优先级；同车同日冲突时高优先级覆盖低优先级。 */
  sourcePriority?: number;
  /** 核验时对应日期快照的 revision；快照更新后旧状态自动失效。 */
  snapshotRevision?: number;
  /** 核验时已知的 12306 内部车次号；车次号变化会让旧状态失效。 */
  trainNo?: string;
  /** 连续 Unknown 次数；确定结果会清零。 */
  attempts?: number;
  /** 最后一次尝试时间；Unknown 的较短 TTL 以它为准。 */
  lastAttemptAt?: number;
}

/** 12306 是权威来源，路路通停运只作为低优先级 tombstone。 */
export const SERVICE_STATUS_PRIORITY_12306 = 100;
export const SERVICE_STATUS_PRIORITY_LULUTONG = 20;

export function serviceStatusSourcePriority(source: string): number {
  if (source === '12306') return SERVICE_STATUS_PRIORITY_12306;
  if (source === 'lulutong') return SERVICE_STATUS_PRIORITY_LULUTONG;
  return 0;
}

/** 持久化逐车开行状态的最小接口；服务端用 SQLite 实现。 */
export interface ServiceStatusStore {
  read(trainCode: string, serviceDate: string): Promise<ServiceStatusRecord | null>;
  /** 当前服务日快照版本；没有快照时为 0。进程内缓存用它淘汰旧结论。 */
  revisionOf?(serviceDate: string): Promise<number>;
  /** 批量读取同一服务日的状态，避免一次查询发几十条 SQL。 */
  readMany?(
    trainCodes: string[],
    serviceDate: string,
  ): Promise<Map<string, ServiceStatusRecord>>;
  write(record: ServiceStatusRecord): Promise<void>;
  /** 一次写入多条；没有批量能力的实现可退回逐条 write。 */
  writeMany?(records: ServiceStatusRecord[]): Promise<number>;
}

/** 逐车状态是稀疏表：total 只统计已经核验过的车次，不代表整日车次总数。 */
export interface ServiceStatusCoverage {
  serviceDate: string;
  total: number;
  running: number;
  stopped: number;
  unknown: number;
  latestCheckedAt: number;
}

/** 12306 状态变化频繁，默认 10 分钟后重新核验。 */
export const DEFAULT_SERVICE_STATUS_TTL_MS = 10 * 60 * 1000;
/** 网络失败 / 未收录只做短负缓存，避免每个候选车次反复打 12306。 */
export const DEFAULT_SERVICE_STATUS_UNKNOWN_TTL_MS = 2 * 60 * 1000;

export function isFreshServiceStatus(
  record: ServiceStatusRecord | null,
  nowMs: number,
  ttlMs: number = DEFAULT_SERVICE_STATUS_TTL_MS,
  unknownTtlMs: number = DEFAULT_SERVICE_STATUS_UNKNOWN_TTL_MS,
): boolean {
  if (!record) return false;
  const unknown = record.status === RunStatus.Unknown;
  const since = unknown
    ? (record.lastAttemptAt || record.checkedAt)
    : record.checkedAt;
  const age = nowMs - since;
  return age >= 0 && age <= Math.max(0, unknown ? unknownTtlMs : ttlMs);
}
