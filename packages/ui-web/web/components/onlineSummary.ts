/** 结果页的在线摘要：批量请求、按方案汇总价格与可售状态；不含 DOM。 */
import type { JourneyLegLine, JourneyView } from '../present/journeyText';

export const AUTO_ONLINE_MAX_PLANS = 6;
export const AUTO_ONLINE_MAX_SEGMENTS = 8;

export interface OnlineTicketItem {
  seat: string;
  count: string;
  price?: number;
  discount?: number;
}

export interface OnlineAvailability {
  status?: string;
  from?: string;
  to?: string;
  reason?: 'notFound' | 'error';
  exchange?: boolean;
  items?: OnlineTicketItem[];
  message?: string;
}

export interface OnlinePunctuality {
  status?: string;
  delayMinutes?: number;
  expectedTime?: string;
  expectedKind?: 'depart' | 'arrive';
  estimated?: boolean;
  message?: string;
}

export interface OnlineResponse {
  fetchedAt?: string;
  availability?: OnlineAvailability;
  punctuality?: OnlinePunctuality;
  warnings?: string[];
}

export interface OnlineQueryView {
  train?: string;
  date?: string;
  from?: string;
  to?: string;
}

export interface OnlineBatchSegmentView {
  query?: OnlineQueryView;
  result?: OnlineResponse;
}

export interface OnlineBatchResponse {
  segments?: OnlineBatchSegmentView[];
  error?: string;
}

export type PlanOnlineStatus = 'loading' | 'available' | 'soldOut' | 'unavailable' | 'partial';

export interface PlanOnlineSummary {
  status: PlanOnlineStatus;
  /** status 为 unavailable 时说明原因：查无此车还是 12306 查询失败。 */
  reason?: 'notFound' | 'error';
  totalPrice?: number;
  queried: number;
  total: number;
}

export function shiftDate(value: string, days: number): string {
  const parts = value.split('-').map(Number);
  if (parts.length !== 3 || parts.some((part) => !Number.isFinite(part))) return value;
  const date = new Date(Date.UTC(parts[0], parts[1] - 1, parts[2] + days));
  return date.toISOString().slice(0, 10);
}

export function queryKey(query: OnlineQueryView): string {
  return [
    query.train || '',
    query.date || '',
    query.from || '',
    query.to || '',
  ].join('\t');
}

export function legQueries(view: JourneyView, baseDate: string): OnlineQueryView[] {
  return view.lines
    .filter((line): line is JourneyLegLine => line.kind === 'leg')
    .map((line) => ({
      train: line.trainCode,
      date: shiftDate(baseDate, Math.floor(line.departMinutes / 1440)),
      from: line.fromStation,
      to: line.toStation,
    }));
}

export function hasAvailableSeat(item: OnlineTicketItem): boolean {
  const count = (item.count || '').trim();
  if (!count || count === '无' || count === '--') return false;
  if (/^\d+$/.test(count)) return Number(count) > 0;
  return count === '有' || count === '充足';
}

export function lowestPrice(body: OnlineResponse): number | undefined {
  const prices = (body.availability?.items || [])
    .filter(hasAvailableSeat)
    .map((item) => item.price)
    .filter((price): price is number => price !== undefined);
  return prices.length > 0 ? Math.min(...prices) : undefined;
}

export function summarizePlan(
  queries: OnlineQueryView[],
  results: ReadonlyMap<string, OnlineResponse>,
): PlanOnlineSummary {
  let queried = 0;
  let allOk = true;
  let notFound = false;
  let failed = false;
  let allAvailable = true;
  let priceKnown = true;
  let totalPrice = 0;

  for (const query of queries) {
    const result = results.get(queryKey(query));
    if (!result) {
      priceKnown = false;
      allOk = false;
      allAvailable = false;
      continue;
    }
    queried++;
    const availability = result.availability;
    if (!availability || availability.status !== 'ok') {
      allOk = false;
      allAvailable = false;
      priceKnown = false;
      if (availability?.reason === 'notFound') notFound = true;
      else failed = true;
      continue;
    }
    if (!(availability.items || []).some(hasAvailableSeat)) allAvailable = false;
    const price = lowestPrice(result);
    if (price === undefined) priceKnown = false;
    else totalPrice += price;
  }

  let status: PlanOnlineStatus;
  if (queried === 0) status = 'loading';
  else if (queried < queries.length) status = 'partial';
  else if (!allOk) status = 'unavailable';
  else if (!allAvailable) status = 'soldOut';
  else status = 'available';

  const summary: PlanOnlineSummary = {
    status,
    totalPrice: priceKnown ? Math.round(totalPrice * 10) / 10 : undefined,
    queried,
    total: queries.length,
  };
  if (status === 'unavailable') summary.reason = failed ? 'error' : 'notFound';
  return summary;
}

export interface AutoBatch {
  queries: OnlineQueryView[];
  signatures: string[];
}

/** 按方案顺序取前几份，分段去重；放不下整份方案时停止，避免只查半条行程。 */
export function selectAutoBatch(
  views: JourneyView[],
  baseDate: string,
  maxPlans = AUTO_ONLINE_MAX_PLANS,
  maxSegments = AUTO_ONLINE_MAX_SEGMENTS,
): AutoBatch {
  const queries: OnlineQueryView[] = [];
  const signatures: string[] = [];
  const seen = new Set<string>();
  const limit = Math.min(views.length, Math.max(0, maxPlans));

  for (let i = 0; i < limit; i++) {
    const view = views[i];
    const planQueries = legQueries(view, baseDate);
    const added: OnlineQueryView[] = [];
    for (const query of planQueries) {
      const key = queryKey(query);
      if (seen.has(key) || added.some((item) => queryKey(item) === key)) continue;
      added.push(query);
    }
    if (queries.length + added.length > maxSegments) break;
    for (const query of added) {
      seen.add(queryKey(query));
      queries.push(query);
    }
    signatures.push(view.signature);
  }

  return { queries, signatures };
}

export function sortJourneyViews(
  views: JourneyView[],
  summaries: ReadonlyMap<string, PlanOnlineSummary>,
  mode: 'time' | 'price',
): JourneyView[] {
  if (mode === 'time') return views.slice();
  return views
    .map((view, index) => ({
      view,
      index,
      price: summaries.get(view.signature)?.totalPrice,
    }))
    .sort((left, right) => {
      if (left.price !== undefined && right.price !== undefined) {
        const byPrice = left.price - right.price;
        if (byPrice !== 0) return byPrice;
      } else if (left.price !== undefined) {
        return -1;
      } else if (right.price !== undefined) {
        return 1;
      }
      return left.index - right.index;
    })
    .map((entry) => entry.view);
}

export function filterAvailableViews(
  views: JourneyView[],
  summaries: ReadonlyMap<string, PlanOnlineSummary>,
): JourneyView[] {
  return views.filter((view) => summaries.get(view.signature)?.status === 'available');
}
