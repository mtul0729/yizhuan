/** 全局 UI 状态：普通对象 + 订阅，按视图局部重绘，不做组件树。 */
import { todayLocalIso } from '../shared/text';
import { PRODUCT_SEARCH_DEFAULTS } from '../shared/searchRequest';
import type {
  ApiCapabilities,
  CityInfo,
  DataInfo,
  SearchResultPayload,
} from './api/types';

export type TabKey = 'search' | 'data';
export type SearchMode = 'normal' | 'multi' | 'split';

export const ALL_TRAIN_TYPES = ['G', 'D', 'C', 'S', 'T', 'K', 'Z', 'N', 'V', 'Y', 'X'] as const;
/** 默认严格按最小换乘；紧凑换乘由用户显式开启。 */
export const DEFAULT_SLACK = 0;

export interface AppState {
  tab: TabKey;
  from: string;
  /** 出发地选的是城市时记住城市名；`from` 保留首个车站用于展示和索引缺失时回退。 */
  fromCity: string;
  to: string;
  /** 目的地选的是城市时记住城市名；`to` 保留首个车站用于展示和索引缺失时回退。 */
  toCity: string;
  /** 备选出发站/城市，逗号或空格分隔；为空时只查主站。 */
  fromCandidates: string;
  /** 备选目的站/城市，逗号或空格分隔；为空时只查主站。 */
  toCandidates: string;
  departDate: string;
  /** 同时比较出发日前后各一天；结果按日期分组。 */
  adjacentDates: boolean;
  departTime: string;
  departTimeLatest: string;
  arriveBefore: string;
  arriveSameDay: boolean;
  arriveNextDay: boolean;
  allowOvernightTransfer: boolean;
  anyTime: boolean;
  includeSameCityAtStart: boolean;
  /** 目的城市接受任一车站；不额外补入城接驳。 */
  includeSameCityAtDestination: boolean;
  maxTransfers: number;
  minTransfer: number;
  topK: number;
  types: string;
  banned: string;
  restrictTransfers: boolean;
  transferText: string;
  mustPass: boolean;
  slack: number;
  mode: SearchMode;
  excludeNoHardSeat: boolean;
  excludeSoftOnly: boolean;
  includeTemp: boolean;
  addStations: boolean;
  fromHistory: string[];
  toHistory: string[];
  stations: string[];
  cities: CityInfo[];
  dataInfo: DataInfo | null;
  capabilities: ApiCapabilities;
  outcome: SearchResultPayload | null;
  /** 多次单日查询的结果；只保留最近一次搜索，空数组表示单日查询。 */
  dateOutcomes: DateOutcome[];
  loading: boolean;
  error: string;
  notice: string;
  logs: string[];
  initialized: boolean;
}

export interface DateOutcome {
  date: string;
  label: string;
  outcome: SearchResultPayload | null;
  error: string;
}

export const state: AppState = {
  tab: 'search',
  from: '',
  fromCity: '',
  to: '',
  toCity: '',
  fromCandidates: '',
  toCandidates: '',
  departDate: todayLocalIso(),
  adjacentDates: false,
  departTime: '07:00',
  departTimeLatest: '23:59',
  arriveBefore: '',
  arriveSameDay: false,
  arriveNextDay: false,
  allowOvernightTransfer: false,
  anyTime: false,
  includeSameCityAtStart: false,
  includeSameCityAtDestination: false,
  maxTransfers: PRODUCT_SEARCH_DEFAULTS.maxTransfers,
  minTransfer: PRODUCT_SEARCH_DEFAULTS.minTransferMinutes,
  topK: PRODUCT_SEARCH_DEFAULTS.resultLimit,
  types: PRODUCT_SEARCH_DEFAULTS.allowedTypes.join(''),
  banned: '',
  restrictTransfers: false,
  transferText: '',
  mustPass: false,
  slack: DEFAULT_SLACK,
  mode: 'normal',
  excludeNoHardSeat: false,
  excludeSoftOnly: false,
  includeTemp: true,
  addStations: true,
  fromHistory: [],
  toHistory: [],
  stations: [],
  cities: [],
  dataInfo: null,
  capabilities: {
    canNetwork: true,
    canUpdate: true,
    canOpenFolder: false,
    canImportFile: true,
    canAccount: false,
    platform: 'server',
  },
  outcome: null,
  dateOutcomes: [],
  loading: false,
  error: '',
  notice: '',
  logs: [],
  initialized: false,
};

type Listener = () => void;

const listeners = new Set<Listener>();
let scheduled = false;

export function subscribe(listener: Listener): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function notify(): void {
  if (scheduled) return;
  scheduled = true;
  queueMicrotask(() => {
    scheduled = false;
    for (const listener of listeners) listener();
  });
}

/** 写入并触发重绘；连续同步写入会被合并到一次微任务。 */
export function patch(next: Partial<AppState>): void {
  Object.assign(state, next);
  notify();
}

/** 只同步数据、不重绘；用于输入框和下拉选择这类 DOM 自己保持状态的地方。 */
export function patchQuiet(next: Partial<AppState>): void {
  Object.assign(state, next);
}

export function setTab(tab: TabKey): void {
  if (state.tab === tab) return;
  state.tab = tab;
  notify();
}

export function pushHistory(side: 'from' | 'to', name: string): void {
  const trimmed = (name || '').trim();
  if (!trimmed) return;
  const key = side === 'from' ? 'fromHistory' : 'toHistory';
  const list = state[key].filter((item) => item !== trimmed);
  list.unshift(trimmed);
  while (list.length > 15) list.pop();
  state[key] = list;
}

export function addLog(text: string): void {
  state.logs = [...state.logs, text].slice(-600);
  notify();
}

export function clearLogs(): void {
  state.logs = [];
  notify();
}

export function toggleType(type: string): void {
  const current = new Set(state.types.split('').filter(Boolean));
  if (current.has(type)) current.delete(type);
  else current.add(type);
  state.types = ALL_TRAIN_TYPES.filter((item) => current.has(item)).join('');
  notify();
}
