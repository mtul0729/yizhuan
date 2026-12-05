import {
  KYFW_ORIGIN,
  LEFT_TICKET_REFERER,
  ONLINE_USER_AGENT,
} from './endpoints';
import { fetchWithTimeout } from './http';
import { SEAT_CODE_NAMES } from './seatCodes';
import {
  OnlineUpstreamError,
  type FetchLike,
  type TicketSeat,
} from './types';

export interface TicketPriceInput {
  trainNo: string;
  date: string;
  fromStationNo: string;
  toStationNo: string;
  seatTypes: string;
  cookie: string;
}

export interface TicketPrice {
  seat: string;
  price: number;
}

export interface TicketPriceDeps {
  fetchImpl: FetchLike;
  timeoutMs: number;
}

/**
 * `¥1744.0` 这种带符号或小数的是元；`17440` 这种纯整数是角。
 * 两者都换算成元，保留一位小数能覆盖 12306 的半分位票价。
 */
export function parsePriceValue(value: unknown): number | undefined {
  if (typeof value === 'number') {
    return Number.isFinite(value) && value > 0 ? value : undefined;
  }
  if (typeof value !== 'string') return undefined;
  const text = value.trim().replace(/^[¥￥]/, '');
  if (!text) return undefined;
  const numeric = Number(text);
  if (!Number.isFinite(numeric) || numeric <= 0) return undefined;
  const yuan = text.includes('.') ? numeric : numeric / 10;
  return Math.round(yuan * 10) / 10;
}

/** 解析票价接口的 `data`；只保留能映射到席别名的价格。 */
export function parseTicketPricePayload(payload: unknown): TicketPrice[] {
  const body = payload as {
    status?: unknown;
    data?: unknown;
  } | null;
  const data = body?.data;
  if (!data || typeof data !== 'object' || Array.isArray(data)) {
    throw new OnlineUpstreamError('12306 票价接口没有返回 data');
  }
  const prices = new Map<string, number>();
  for (const [code, value] of Object.entries(data as Record<string, unknown>)) {
    const seat = SEAT_CODE_NAMES[code];
    if (!seat || prices.has(seat)) continue;
    const price = parsePriceValue(value);
    if (price === undefined) continue;
    prices.set(seat, price);
  }
  return [...prices].map(([seat, price]) => ({ seat, price }));
}

function priceUrl(input: TicketPriceInput): string {
  const params = new URLSearchParams({
    train_no: input.trainNo,
    from_station_no: input.fromStationNo,
    to_station_no: input.toStationNo,
    seat_types: input.seatTypes,
    train_date: input.date,
  });
  return KYFW_ORIGIN + '/otn/leftTicket/queryTicketPrice?' + params.toString();
}

/** 请求一次票价接口并返回原始 JSON；只访问白名单化的 12306 路径。 */
export async function fetchTicketPricePayload(
  deps: TicketPriceDeps,
  input: TicketPriceInput,
): Promise<unknown> {
  if (
    !input.trainNo ||
    !input.fromStationNo ||
    !input.toStationNo ||
    !input.seatTypes
  ) {
    throw new OnlineUpstreamError('余票行缺少车次内部编号、站序或席别编码');
  }
  const headers: Record<string, string> = {
    accept: 'application/json, text/javascript, */*; q=0.01',
    referer: LEFT_TICKET_REFERER,
    'user-agent': ONLINE_USER_AGENT,
    'x-requested-with': 'XMLHttpRequest',
  };
  if (input.cookie) headers.cookie = input.cookie;
  const response = await fetchWithTimeout(
    deps.fetchImpl,
    priceUrl(input),
    { headers },
    deps.timeoutMs,
  );
  if (!response.ok) {
    throw new OnlineUpstreamError('12306 票价接口返回 HTTP ' + response.status);
  }
  const text = await response.text();
  let payload: unknown;
  try {
    payload = JSON.parse(text);
  } catch {
    throw new OnlineUpstreamError('12306 票价接口返回了非 JSON 数据');
  }
  return payload;
}

/** 查询一段行程的成人票价。 */
export async function queryTicketPrice(
  deps: TicketPriceDeps,
  input: TicketPriceInput,
): Promise<TicketPrice[]> {
  return parseTicketPricePayload(await fetchTicketPricePayload(deps, input));
}

/** 把票价合并进余票席别；未报价的席别保持原样。 */
export function attachPrices(
  items: TicketSeat[],
  prices: TicketPrice[],
): TicketSeat[] {
  if (prices.length === 0) return items;
  const bySeat = new Map(prices.map((item) => [item.seat, item.price]));
  return items.map((item) => {
    const price = bySeat.get(item.seat);
    return price === undefined ? item : { ...item, price };
  });
}
