/** 在线增强的公共类型：只包含展示需要的字段，不携带 Cookie 或会话。 */
import type { JsonCacheStore } from '@train-transfer/core/server';

export type FetchLike = (
  input: string | URL | Request,
  init?: RequestInit,
) => Promise<Response>;

export interface OnlineQuery {
  train: string;
  date: string;
  from: string;
  to: string;
}

/** 车内换座使用的停站；dayOffset 相对车次始发日，次日为 1。 */
export interface OnlineSeatStop {
  station: string;
  dayOffset: number;
}

export interface TicketSeat {
  seat: string;
  count: string;
  /** 成人票单价（元）；票价查询失败或该席别无报价时缺省。 */
  price?: number;
  /** 相对公布票价的折扣，例如 6.3 表示 6.3 折；无折扣时缺省。 */
  discount?: number;
}

export interface OnlineAvailability {
  status: 'ok' | 'unavailable';
  from?: string;
  to?: string;
  /**
   * 仅在 status 为 unavailable 时有意义：
   * notFound 表示 12306 正常返回但该日期没有这趟车；error 表示请求或解析失败。
   */
  reason?: 'notFound' | 'error';
  /** 12306 的 exchange_train_flag；true 表示支持积分兑换，不代表积分足够。 */
  exchange?: boolean;
  items: TicketSeat[];
  message?: string;
}

export interface OnlinePunctuality {
  status: 'ok' | 'unavailable';
  delayMinutes?: number;
  /** 12306 返回的出发或到达时刻；没有明确晚点分钟数时用于展示。 */
  expectedTime?: string;
  /** expectedTime 对应出发还是到达。 */
  expectedKind?: 'depart' | 'arrive';
  /** true 表示上游使用了“预计”措辞；false 只是时刻表时间。 */
  estimated?: boolean;
  message?: string;
}

export interface OnlineEnhancementResult {
  train: string;
  date: string;
  fetchedAt: string;
  availability: OnlineAvailability;
  punctuality: OnlinePunctuality;
  warnings: string[];
}

/** 同一列车拆成两段购票；目前只支持一个换座站。 */
export interface SeatChangeSegment {
  train: string;
  date: string;
  from: string;
  to: string;
  availability: OnlineAvailability;
}

export interface SeatChangeOption {
  changeStation: string;
  segments: SeatChangeSegment[];
  totalPrice?: number;
  warnings: string[];
}

export interface SeatChangeResult {
  train: string;
  date: string;
  from: string;
  to: string;
  fetchedAt: string;
  /** ok 表示查询完成；没有可用组合时 options 为空。 */
  status: 'ok' | 'unavailable';
  message?: string;
  options: SeatChangeOption[];
  warnings: string[];
}

export interface OnlineBatchSegment {
  query: OnlineQuery;
  result: OnlineEnhancementResult;
}

export interface OnlineBatchResponse {
  segments: OnlineBatchSegment[];
}

/** 一条行程最多 4 段；留一倍余量，批量接口最多接受 8 段。 */
export const ONLINE_BATCH_MAX_SEGMENTS = 8;

export interface OnlineEnhancerDeps {
  fetchImpl?: FetchLike;
  timeoutMs?: number;
  cacheTtlMs?: number;
  persistTtlMs?: number;
  priceTtlMs?: number;
  minIntervalMs?: number;
  now?: () => number;
  cacheStore?: JsonCacheStore;
  /** 返回该车次按顺序排列的停站；没有时刻表时缺省。 */
  stopsFor?: (input: OnlineQuery) => Promise<OnlineSeatStop[] | null>;
}

export type OnlineQueryParse =
  | { ok: true; query: OnlineQuery }
  | { ok: false; error: string };

export class OnlineUpstreamError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'OnlineUpstreamError';
  }
}

export function onlineQueryKey(query: OnlineQuery): string {
  return [query.train, query.date, query.from, query.to].join('\t');
}

export function isIsoDate(value: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value)) return false;
  const date = new Date(value + 'T00:00:00Z');
  return !Number.isNaN(date.getTime()) && date.toISOString().slice(0, 10) === value;
}

/** 车次只接受常见字母 + 数字，避免把用户输入拼进上游路径。 */
export function normalizeOnlineTrainCode(value: string): string {
  const code = value.trim().toUpperCase();
  if (!/^[A-Z]\d{1,5}$/.test(code)) return '';
  return code;
}

export function parseOnlineQuery(params: URLSearchParams): OnlineQueryParse {
  const train = normalizeOnlineTrainCode(params.get('train') || '');
  if (!train) return { ok: false, error: 'train 需要形如 G1 的车次' };

  const date = (params.get('date') || '').trim();
  if (!isIsoDate(date)) return { ok: false, error: 'date 需要 YYYY-MM-DD' };

  const from = (params.get('from') || '').trim();
  const to = (params.get('to') || '').trim();
  if (!from || !to) return { ok: false, error: 'from 与 to 不能为空' };
  if (from.length > 30 || to.length > 30) {
    return { ok: false, error: 'from 与 to 过长' };
  }
  if (/[\r\n\t|]/.test(from) || /[\r\n\t|]/.test(to)) {
    return { ok: false, error: 'from 与 to 含非法字符' };
  }

  return { ok: true, query: { train, date, from, to } };
}

export type OnlineBatchParse =
  | { ok: true; queries: OnlineQuery[] }
  | { ok: false; error: string };

function parseBatchSegment(value: unknown): OnlineQuery | string {
  if (!value || typeof value !== 'object' || Array.isArray(value)) {
    return 'segment 需要对象';
  }
  const record = value as Record<string, unknown>;
  const params = new URLSearchParams();
  for (const key of ['train', 'date', 'from', 'to'] as const) {
    const raw = record[key];
    if (typeof raw !== 'string') return key + ' 需要字符串';
    params.set(key, raw);
  }
  const parsed = parseOnlineQuery(params);
  return parsed.ok ? parsed.query : parsed.error;
}

/** 解析批量请求，按输入顺序去重；任一段不合法时整批拒绝。 */
export function parseOnlineBatchPayload(payload: unknown): OnlineBatchParse {
  if (!payload || typeof payload !== 'object' || Array.isArray(payload)) {
    return { ok: false, error: '请求体需要 JSON 对象' };
  }
  const segments = (payload as { segments?: unknown }).segments;
  if (!Array.isArray(segments) || segments.length === 0) {
    return { ok: false, error: 'segments 需要非空数组' };
  }
  if (segments.length > ONLINE_BATCH_MAX_SEGMENTS) {
    return {
      ok: false,
      error: 'segments 最多 ' + ONLINE_BATCH_MAX_SEGMENTS + ' 段',
    };
  }
  const queries: OnlineQuery[] = [];
  const seen = new Set<string>();
  for (let index = 0; index < segments.length; index++) {
    const parsed = parseBatchSegment(segments[index]);
    if (typeof parsed === 'string') {
      return { ok: false, error: 'segments[' + index + ']: ' + parsed };
    }
    const key = onlineQueryKey(parsed);
    if (seen.has(key)) continue;
    seen.add(key);
    queries.push(parsed);
  }
  return { ok: true, queries };
}
