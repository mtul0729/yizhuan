/**
 * 查询执行器端口的纯类型：不依赖 `bun:sqlite` 或 Node。
 *
 * 其他宿主复用 `SearchRunner` 时，类型检查不能因为端口类型而把服务端
 * SQLite 模块拉进宿主的编译单元。
 */

export type ServiceDayStatus = 'ok' | 'not-on-sale' | 'upstream-error' | 'invalid';
export type SnapshotPlanState = 'fresh' | 'missing' | 'stale' | 'blocked';

export interface SnapshotPlanEntry {
  serviceDate: string;
  state: SnapshotPlanState;
  trainCount: number;
  fetchedAt: string;
  attempts: number;
  notBefore: number;
  error: string;
}

export interface SnapshotWindow {
  travelDate: string;
  start: string;
  end: string;
  days: number;
  dates: string[];
}

export interface SnapshotRefreshFailure {
  serviceDate: string;
  status: ServiceDayStatus;
  message: string;
}

export interface SnapshotSyncReport {
  travelDate: string;
  window: SnapshotWindow;
  budget: number;
  refreshed: string[];
  failed: SnapshotRefreshFailure[];
  skipped: string[];
  remaining: number;
  identities: number;
  entries: SnapshotPlanEntry[];
}

export interface DiscoverWindowResult {
  serviceDate: string;
  from: string;
  to: string;
  reason: string;
  cached: boolean;
  queried: number;
  candidates: number;
  missing: number;
  /** 受预算限制、本次没有尝试补全的车次数；再查一次可继续补。 */
  remaining: number;
  /** 本次放入停站同步的车次数。 */
  attempted: number;
  created: number;
  updated: number;
  unchanged: number;
  failed: number;
  /** 因预算未尝试的候选数。 */
  budgetSkipped: number;
  /** 车站大屏请求本身失败，而不是单趟停站失败。 */
  requestFailed: boolean;
  skipped: Array<{ trainCode: string; reason: string }>;
}

export interface DiscoverTransferResult {
  changed: boolean;
  /** 各换乘段加起来仍未补全的车次数。 */
  remaining: number;
  results: DiscoverWindowResult[];
}

export interface DiscoveryPlanEffectDelta {
  serviceDate: string;
  fromStation: string;
  toStation: string;
  plansBefore: number;
  plansAfter: number;
  at?: string;
}
