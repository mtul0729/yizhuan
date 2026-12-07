/** Web 客户端与服务端共享的 API 契约；只放可 JSON 化的数据结构。 */
import type {
  Capabilities, Journey, ManualStop, SearchOutcome, UpdateOutcome,
} from '@yizhuan/core';
import type { SearchRequest } from '../../shared/searchRequest';

export interface HostPaths {
  root: string;
  dataDir: string;
  cacheDir: string;
  backupDir: string;
}

/** 12306 城市分组；同名车站排在最前，供出发地输入选择。 */
export interface CityInfo {
  name: string;
  stations: string[];
}

export interface DataInfo {
  version: string;
  serviceDate: string;
  stationCount: number;
  trainCount: number;
  stationNames: string[];
  cities: CityInfo[];
  paths: HostPaths;
}

export interface ApiCapabilities extends Capabilities {
  canUpdate: boolean;
  /** 服务端是否挂载了只读在线增强接口。 */
  canOnline?: boolean;
  /** 服务端是否允许本机使用 12306 只读账号登录。 */
  canAccount?: boolean;
}

export interface AppBootstrap {
  data: DataInfo;
  capabilities: ApiCapabilities;
  settings: string;
  /** 时刻表尚未初始化时给出可执行的下一步提示。 */
  dataError?: string;
}

export interface OnlineConsentStatus {
  enabled: boolean;
  consentVersion: number;
  currentVersion: number;
  message: string;
}

export interface SearchPayload {
  from: string;
  to: string;
  /** 完整候选集合，包含主站/城市；缺省表示单站查询。 */
  originCandidates?: string[];
  destinationCandidates?: string[];
  options: SearchRequest;
  mode: 'normal' | 'multi' | 'split';
  slack: number;
  travelDate: string;
  profile: 'desktop' | 'mobile';
}

export interface SearchResultPayload extends Omit<SearchOutcome, 'journeys'> {
  journeys: Journey[];
  /** 还有未补全车次时的提示；前端与 staleNotice 一起显示。 */
  discoveryNotice?: string;
}

export interface TrainStopsPayload {
  code: string;
  stops: Array<{ station: string; arr: string; dep: string; manual: boolean }>;
}

export interface ManualStopsLoadResult {
  stops: ManualStop[];
}

export interface ManualStopsSavePayload {
  stops: ManualStop[];
}

export interface ManualStopsSaveResult {
  saved: number;
}

export interface SeatRulesLoadResult {
  text: string;
}

export interface SeatRulesSavePayload {
  text: string;
}

export interface SeatRulesSaveResult {
  saved: boolean;
}

export interface UpdatePayload {
  serviceDate: string;
  includeTemp: boolean;
  addStations: boolean;
}

export interface UpdateResult extends UpdateOutcome {
  logs: string[];
}

export interface DataSourceStatus {
  configured: boolean;
  origin: 'file' | 'env' | 'none' | string;
  url: string | null;
  capabilities: {
    incrementalUpdate: boolean;
    packageImport: boolean;
    onlineOrigins: string[];
  };
  summary: string;
  path: string;
}

export interface AccountStatusPayload {
  loggedIn: boolean;
  username: string;
  loggedInAt: string;
  expiresAt: string;
}

export interface AccountQrPayload {
  id: string;
  image: string;
  expiresAt: string;
}

export interface AccountQrPollPayload {
  status: 'pending' | 'scanned' | 'confirmed' | 'expired' | 'error';
  message: string;
  account?: AccountStatusPayload;
}

export const ACCOUNT_TRIP_DISCLAIMER =
  '提醒仅供参考，不构成出行保障。若因软件缺陷（bug）、数据延迟或判断错误导致误车、漏乘或行程延误，后果由使用者自行承担；如无法接受，请使用官方 12306 App 订阅停运/晚点通知。';

export interface AccountTripSegment {
  /** 同一订单内的显示序号；不暴露 12306 sequence_no。 */
  orderIndex: number;
  train: string;
  travelDate: string;
  from: string;
  to: string;
  departTime: string;
  arriveTime: string;
  arriveDate: string;
  status: string;
  seatType: string;
}

export type AccountReminderKind = 'cancelled' | 'delay' | 'transfer';

export interface AccountTripReminder {
  kind: AccountReminderKind;
  level: 'danger' | 'warning' | 'info';
  message: string;
  train?: string;
  orderIndex?: number;
}

export interface AccountTripCoverage {
  online: boolean;
  trips: number;
  uniqueChecks: number;
  checked: number;
  failed: number;
  skipped: number;
  maxOnlineChecks: number;
}

export interface AccountTripsPayload {
  disclaimer: string;
  checkedAt: string;
  state: 'logged-out' | 'ok' | 'error';
  message?: string;
  trips: AccountTripSegment[];
  reminders: AccountTripReminder[];
  warnings: string[];
  minTransferMinutes: number;
  coverage?: AccountTripCoverage;
}
