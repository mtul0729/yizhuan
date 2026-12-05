import { normalizeTrainCode } from '@train-transfer/core';
import {
  LEFT_TICKET_REFERER,
  KYFW_ORIGIN,
  ONLINE_ENDPOINTS,
  ONLINE_USER_AGENT,
  SEAT_COLUMNS,
  normalizeLeftTicketPath,
} from './endpoints';
import { fetchWithRetry, fetchWithTimeout, setCookieHeader } from './http';
import {
  parseSeatDiscounts,
  type SeatDiscount,
} from './seatCodes';
import {
  OnlineUpstreamError,
  type FetchLike,
  type TicketSeat,
} from './types';

export interface LeftTicketInput {
  train: string;
  date: string;
  fromCode: string;
  toCode: string;
}

export interface LeftTicketLookup {
  trainNo: string;
  fromStationNo: string;
  toStationNo: string;
  seatTypes: string;
  exchange: boolean;
  discounts: SeatDiscount[];
  items: TicketSeat[];
  warnings: string[];
}

export interface LeftTicketClient {
  lookup(input: LeftTicketInput): Promise<LeftTicketLookup | null>;
  cookie(): string;
}

export interface LeftTicketDeps {
  fetchImpl: FetchLike;
  timeoutMs: number;
  now: () => number;
}

export interface TicketSession {
  cookie: string;
  path: string;
  /** 初始化页声明的原始路径，用于契约检查；正常请求只用 path。 */
  declaredPath?: string;
}

interface SessionState extends TicketSession {
  expiresAt: number;
}

export interface TicketPayload {
  httpstatus?: number;
  data?: { result?: unknown };
  c_url?: unknown;
  messages?: unknown;
}

export interface ParsedTicketRow {
  train: string;
  trainNo: string;
  fromCode: string;
  toCode: string;
  fromStationNo: string;
  toStationNo: string;
  /** 该区间可售席别编码，如 `9MOO`；优先取字段 35，缺失时回退 34。 */
  seatTypes: string;
  /** 字段 36：12306 `exchange_train_flag`，1 表示支持积分兑换。 */
  exchange: boolean;
  /** 字段 54：各席别相对公布票价的折扣。 */
  discounts: SeatDiscount[];
  departTime: string;
  arriveTime: string;
  seats: TicketSeat[];
}

const SESSION_TTL_MS = 10 * 60 * 1000;

function isSeatValue(value: string): boolean {
  return value !== '' && value !== '--';
}

/** 从余票初始化页提取 `CLeftTicketUrl`；缺失时返回 undefined。 */
export function parseLeftTicketInit(html: string): string | undefined {
  return /CLeftTicketUrl\s*=\s*['"]([^'"]+)['"]/.exec(html)?.[1];
}

/** 解析单条 `|` 分隔的余票记录；短行返回 null。 */
export function parseTicketRow(row: string): ParsedTicketRow | null {
  const fields = row.split('|');
  if (fields.length < 34) return null;
  const train = (fields[3] || '').trim().toUpperCase();
  const trainNo = (fields[2] || '').trim();
  if (!train || !trainNo) return null;
  const seats: TicketSeat[] = [];
  for (const [index, seat] of SEAT_COLUMNS) {
    const value = (fields[index] || '').trim();
    if (isSeatValue(value)) seats.push({ seat, count: value });
  }
  return {
    train,
    trainNo,
    fromCode: (fields[6] || '').trim(),
    toCode: (fields[7] || '').trim(),
    fromStationNo: (fields[16] || '').trim(),
    toStationNo: (fields[17] || '').trim(),
    seatTypes: (fields[35] || fields[34] || '').trim(),
    exchange: (fields[36] || '').trim() === '1',
    discounts: parseSeatDiscounts((fields[54] || '').trim()),
    departTime: (fields[8] || '').trim(),
    arriveTime: (fields[9] || '').trim(),
    seats,
  };
}

export function parseTicketPayload(
  payload: unknown,
  train: string,
): ParsedTicketRow | null {
  const body = payload as TicketPayload | null;
  const rows = body?.data?.result;
  if (!Array.isArray(rows)) {
    throw new OnlineUpstreamError('12306 余票接口没有返回 data.result');
  }
  const wanted = normalizeTrainCode(train);
  for (const row of rows) {
    if (typeof row !== 'string') continue;
    const parsed = parseTicketRow(row);
    if (parsed && normalizeTrainCode(parsed.train) === wanted) return parsed;
  }
  return null;
}

function leftTicketUrl(path: string, input: LeftTicketInput): string {
  const params = new URLSearchParams({
    'leftTicketDTO.train_date': input.date,
    'leftTicketDTO.from_station': input.fromCode,
    'leftTicketDTO.to_station': input.toCode,
    purpose_codes: 'ADULT',
  });
  return KYFW_ORIGIN + '/otn/' + path + '?' + params.toString();
}

function redirectPath(response: Response): string | undefined {
  const location = response.headers.get('location');
  if (!location) return undefined;
  try {
    const url = new URL(location, KYFW_ORIGIN + '/otn/');
    const match = /^\/otn\/(leftTicket\/[A-Za-z0-9]+)$/.exec(url.pathname);
    return match?.[1];
  } catch {
    return undefined;
  }
}

export function createLeftTicketClient(deps: LeftTicketDeps): LeftTicketClient {
  let session: SessionState | null = null;
  let lastCookie = '';

  async function loadSession(): Promise<SessionState> {
    if (session && session.expiresAt > deps.now()) {
      lastCookie = session.cookie;
      return session;
    }
    const opened = await openTicketSession(deps);
    session = {
      ...opened,
      expiresAt: deps.now() + SESSION_TTL_MS,
    };
    lastCookie = session.cookie;
    return session;
  }

  return {
    async lookup(input: LeftTicketInput): Promise<LeftTicketLookup | null> {
      const current = await loadSession();
      const { payload, warnings } = await fetchLeftTicketPayload(deps, current, input);
      const parsed = parseTicketPayload(payload, input.train);
      if (!parsed) return null;
      return {
        trainNo: parsed.trainNo,
        fromStationNo: parsed.fromStationNo,
        toStationNo: parsed.toStationNo,
        seatTypes: parsed.seatTypes,
        exchange: parsed.exchange,
        discounts: parsed.discounts,
        items: parsed.seats,
        warnings,
      };
    },
    cookie(): string {
      return lastCookie;
    },
  };
}

/** 建立 12306 余票会话；Cookie 只留在服务端内存。 */
export async function openTicketSession(
  deps: Pick<LeftTicketDeps, 'fetchImpl' | 'timeoutMs'>,
): Promise<TicketSession> {
  const response = await fetchWithRetry(
    deps.fetchImpl,
    ONLINE_ENDPOINTS.leftTicketInit,
    {
      headers: {
        accept: 'text/html,application/xhtml+xml',
        'user-agent': ONLINE_USER_AGENT,
      },
    },
    deps.timeoutMs,
  );
  if (!response.ok) {
    throw new OnlineUpstreamError('12306 余票会话初始化返回 HTTP ' + response.status);
  }
  const html = await response.text();
  const declaredPath = parseLeftTicketInit(html);
  return {
    cookie: setCookieHeader(response),
    path: normalizeLeftTicketPath(declaredPath),
    declaredPath,
  };
}

/** 请求一次余票接口；`session.path` 会在接口换路径时更新。 */
export async function fetchLeftTicketPayload(
  deps: Pick<LeftTicketDeps, 'fetchImpl' | 'timeoutMs'>,
  session: TicketSession,
  input: LeftTicketInput,
  allowRedirect = true,
): Promise<{ payload: TicketPayload; warnings: string[] }> {
  const headers: Record<string, string> = {
    accept: 'application/json, text/javascript, */*; q=0.01',
    referer: LEFT_TICKET_REFERER,
    'user-agent': ONLINE_USER_AGENT,
    'x-requested-with': 'XMLHttpRequest',
  };
  if (session.cookie) headers.cookie = session.cookie;
  const response = await fetchWithTimeout(
    deps.fetchImpl,
    leftTicketUrl(session.path, input),
    { headers, redirect: 'manual' },
    deps.timeoutMs,
  );

  const fromRedirect = redirectPath(response);
  if (response.status >= 300 && response.status < 400) {
    const next = normalizeLeftTicketPath(fromRedirect);
    if (allowRedirect && next !== session.path) {
      session.path = next;
      const retried = await fetchLeftTicketPayload(deps, session, input, false);
      return {
        payload: retried.payload,
        warnings: ['12306 余票接口已切换到 ' + next, ...retried.warnings],
      };
    }
    throw new OnlineUpstreamError('12306 余票接口发生重定向（HTTP ' + response.status + '）');
  }
  if (!response.ok) {
    throw new OnlineUpstreamError('12306 余票接口返回 HTTP ' + response.status);
  }

  const text = await response.text();
  let payload: TicketPayload;
  try {
    payload = JSON.parse(text) as TicketPayload;
  } catch {
    throw new OnlineUpstreamError('12306 余票接口返回了非 JSON 数据');
  }
  if (allowRedirect && typeof payload.c_url === 'string') {
    const next = normalizeLeftTicketPath(payload.c_url);
    if (next !== session.path) {
      session.path = next;
      const retried = await fetchLeftTicketPayload(deps, session, input, false);
      return {
        payload: retried.payload,
        warnings: ['12306 余票接口已切换到 ' + next, ...retried.warnings],
      };
    }
  }
  return { payload, warnings: [] };
}
