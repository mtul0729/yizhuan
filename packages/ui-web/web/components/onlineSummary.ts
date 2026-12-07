/** 结果页的在线摘要：批量请求、按方案汇总价格与可售状态；不含 DOM。 */
import type { JourneyLegLine, JourneyView } from '../present/journeyText';

export const AUTO_ONLINE_MAX_PLANS = 6;
export const AUTO_ONLINE_MAX_SEGMENTS = 8;

export type JourneySortField =
  | 'depart'
  | 'arrive'
  | 'duration'
  | 'price'
  | 'transfers'
  | 'ride'
  | 'wait'
  | 'highSpeed';

export type JourneySortDirection = 'asc' | 'desc';

export interface JourneySort {
  field: JourneySortField;
  direction: JourneySortDirection;
}

export const JOURNEY_SORT_OPTIONS: ReadonlyArray<{
  field: JourneySortField;
  label: string;
}> = [
  { field: 'depart', label: '出发时间' },
  { field: 'arrive', label: '到达时间' },
  { field: 'duration', label: '全程用时' },
  { field: 'price', label: '票价总额' },
  { field: 'transfers', label: '换乘次数' },
  { field: 'ride', label: '车上时间' },
  { field: 'wait', label: '等待时间' },
  { field: 'highSpeed', label: '高铁段数' },
];

export function journeySortLabel(field: JourneySortField): string {
  return JOURNEY_SORT_OPTIONS.find((option) => option.field === field)?.label || '';
}

/** 方向文案按字段语义变化，让当前排序状态在按钮上直接可读。 */
export function journeySortDirectionText(
  field: JourneySortField,
  direction: JourneySortDirection,
): string {
  const forward = direction === 'asc';
  if (field === 'depart' || field === 'arrive') {
    return forward ? '早→晚' : '晚→早';
  }
  if (field === 'duration' || field === 'ride' || field === 'wait') {
    return forward ? '短→长' : '长→短';
  }
  if (field === 'price') {
    return forward ? '低→高' : '高→低';
  }
  return forward ? '少→多' : '多→少';
}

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

function journeySortValue(
  view: JourneyView,
  summaries: ReadonlyMap<string, PlanOnlineSummary>,
  field: JourneySortField,
): number | undefined {
  if (field === 'depart') return view.firstDep;
  if (field === 'arrive') return view.arrival;
  if (field === 'duration') return view.durationMinutes;
  if (field === 'price') return summaries.get(view.signature)?.totalPrice;
  if (field === 'transfers') return view.transferCount;
  if (field === 'ride') return view.header.rideMinutes;
  if (field === 'highSpeed') return view.highSpeedLegs;
  return view.lines.reduce(
    (total, line) => (line.kind === 'wait' ? total + line.minutes : total),
    0,
  );
}

/** 未知值固定排在后面；方向只影响已知值，不会让缺价方案忽前忽后。 */
function compareSortValues(
  left: number | undefined,
  right: number | undefined,
  direction: number,
): number {
  if (left === undefined && right === undefined) return 0;
  if (left === undefined) return 1;
  if (right === undefined) return -1;
  if (left === right) return 0;
  return left < right ? -direction : direction;
}

export function sortJourneyViews(
  views: JourneyView[],
  summaries: ReadonlyMap<string, PlanOnlineSummary>,
  sort: JourneySort,
): JourneyView[] {
  const direction = sort.direction === 'asc' ? 1 : -1;
  return views
    .map((view, index) => ({
      view,
      index,
      value: journeySortValue(view, summaries, sort.field),
    }))
    .sort((left, right) => {
      const byValue = compareSortValues(left.value, right.value, direction);
      if (byValue !== 0) return byValue;
      const byDuration = left.view.durationMinutes - right.view.durationMinutes;
      if (byDuration !== 0) return byDuration;
      const byTransfers = left.view.transferCount - right.view.transferCount;
      if (byTransfers !== 0) return byTransfers;
      const byDepart = left.view.firstDep - right.view.firstDep;
      if (byDepart !== 0) return byDepart;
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
