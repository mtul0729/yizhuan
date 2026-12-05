/** 结果卡片的只读在线增强：手动触发，局部更新，失败不写全局错误。 */
import type { JourneyLegLine, JourneyView } from '../present/journeyText';
import { button, clear, el } from '../dom';
import {
  hasAvailableSeat,
  lowestPrice,
  queryKey,
  shiftDate,
  type OnlineBatchResponse,
  type OnlineAvailability,
  type OnlineResponse,
} from './onlineSummary';

interface LegEntry {
  line: JourneyLegLine;
  date: string;
  action: HTMLButtonElement;
  output: HTMLElement;
}

interface SeatChangeSegmentView {
  train?: string;
  date?: string;
  from?: string;
  to?: string;
  availability?: OnlineAvailability;
}

interface SeatChangeOptionView {
  changeStation?: string;
  segments?: SeatChangeSegmentView[];
  totalPrice?: number;
  warnings?: string[];
}

interface SeatChangeResponse {
  status?: string;
  message?: string;
  options?: SeatChangeOptionView[];
  warnings?: string[];
}

function availableSeatText(availability: OnlineAvailability | undefined): string {
  const items = (availability?.items || [])
    .filter(hasAvailableSeat)
    .map((item) =>
      item.seat + ' ' + item.count +
      (item.price === undefined ? '' : ' ¥' + item.price) +
      (item.discount === undefined ? '' : ' ' + item.discount + '折'))
    .join(' · ');
  return items || '有票';
}

function renderSeatChange(root: HTMLElement, body: SeatChangeResponse): void {
  if (body.status !== 'ok') {
    root.className = 'online-seat-change-result is-error';
    root.textContent = '车内换座：' + (body.message || '暂不可用');
    return;
  }
  const options = body.options || [];
  if (options.length === 0) {
    root.className = 'online-seat-change-result';
    root.textContent = '车内换座：' + (body.message || '没有找到两段同时有票的切分方案');
    return;
  }
  root.className = 'online-seat-change-result is-ok';
  const nodes: HTMLElement[] = [];
  for (const option of options) {
    const price = option.totalPrice === undefined ? '' : ' · 合计 ¥' + option.totalPrice;
    nodes.push(el('div', 'seat-change-title', (option.changeStation || '中途') + ' 换座' + price));
    const segmentDates = new Set(
      (option.segments || [])
        .map((segment) => segment.date)
        .filter((date): date is string => !!date),
    );
    const showSegmentDate = segmentDates.size > 1;
    for (const segment of option.segments || []) {
      nodes.push(el(
        'div',
        'online-line',
        (showSegmentDate && segment.date ? segment.date + ' ' : '') +
          (segment.from || '') + '→' + (segment.to || '') + ' ' +
          (segment.train || '') + ' ' + availableSeatText(segment.availability),
      ));
    }
    if (option.warnings && option.warnings.length > 0) {
      nodes.push(el('div', 'online-warn', '注：' + option.warnings.join('；')));
    }
  }
  nodes.push(el(
    'div',
    'online-note',
    '同一列车分段购票，中途不下车；重联列车前后组车厢可能不连通。',
  ));
  clear(root, ...nodes);
}

async function runSeatChange(
  buttonNode: HTMLButtonElement,
  output: HTMLElement,
  line: JourneyLegLine,
  date: string,
): Promise<void> {
  buttonNode.disabled = true;
  output.className = 'online-seat-change-result is-loading';
  output.textContent = '正在查询同车分段…';
  try {
    const url = new URL('/api/online/seat-change', window.location.href);
    url.searchParams.set('train', line.trainCode);
    url.searchParams.set('date', date);
    url.searchParams.set('from', line.fromStation);
    url.searchParams.set('to', line.toStation);
    const response = await fetch(url, {
      headers: { accept: 'application/json' },
      signal: AbortSignal.timeout(60_000),
    });
    const body = (await response.json()) as SeatChangeResponse & { error?: string };
    if (!response.ok) throw new Error(body.error || 'HTTP ' + response.status);
    renderSeatChange(output, body);
  } catch (error) {
    output.className = 'online-seat-change-result is-error';
    output.textContent =
      '车内换座查询不可用：' + (error instanceof Error ? error.message : String(error));
  } finally {
    buttonNode.disabled = false;
  }
}

/** 余票售罄时才给入口，避免把额外请求变成默认行为。 */
function appendSeatChange(root: HTMLElement, line: JourneyLegLine, date: string): void {
  if (root.querySelector('.online-seat-change-action')) return;
  const action = button('查同车分段（车内换座）', 'btn online-seat-change-action');
  const output = el('div', 'online-seat-change-result');
  action.addEventListener('click', () => {
    void runSeatChange(action, output, line, date);
  });
  root.append(action, output);
}

function maybeAppendSeatChange(
  root: HTMLElement,
  body: OnlineResponse,
  line: JourneyLegLine,
  date: string,
): void {
  const availability = body.availability;
  if (availability?.status !== 'ok') return;
  if ((availability.items || []).some(hasAvailableSeat)) return;
  appendSeatChange(root, line, date);
}

function availabilityText(body: OnlineResponse): string {
  const availability = body.availability;
  if (!availability) return '余票：在线增强返回不完整';
  if (availability.status !== 'ok') {
    if (availability.reason === 'notFound') {
      return '余票：' + (availability.message || '该日期未查到本次列车余票信息');
    }
    if (availability.reason === 'error') {
      const detail = (availability.message || '').trim();
      return '余票：12306 暂时不可用，可稍后重查' +
        (detail ? '（' + (detail.length > 60 ? detail.slice(0, 60) + '…' : detail) + '）' : '');
    }
    return '余票：' + (availability.message || '暂不可用');
  }
  const items = (availability.items || [])
    .map(
      (item) =>
        item.seat + ' ' + item.count +
        (item.price === undefined ? '' : ' ¥' + item.price) +
        (item.discount === undefined ? '' : ' ' + item.discount + '折'),
    )
    .join(' · ');
  return (
    '余票：' + (items || availability.message || '暂无可售席别') +
    (availability.exchange ? ' · 可积分兑换' : '')
  );
}

function punctualityText(body: OnlineResponse): string {
  const punctuality = body.punctuality;
  if (!punctuality) return '正晚点：在线增强返回不完整';
  if (punctuality.status !== 'ok') {
    return '正晚点：' + (punctuality.message || '暂不可用');
  }
  if (punctuality.delayMinutes !== undefined) {
    return '正晚点：' +
      (punctuality.delayMinutes > 0
        ? '晚点 ' + punctuality.delayMinutes + ' 分钟'
        : '正点');
  }
  if (punctuality.expectedTime) {
    return '正晚点：' +
      (punctuality.estimated ? '预计 ' : '时刻表 ') +
      punctuality.expectedTime +
      (punctuality.expectedKind === 'arrive' ? ' 到达' : ' 出发');
  }
  return '正晚点：' + (punctuality.message || '暂不可用');
}

function renderResponse(root: HTMLElement, body: OnlineResponse): void {
  const availability = body.availability;
  const punctuality = body.punctuality;
  const anyOk = availability?.status === 'ok' || punctuality?.status === 'ok';
  root.className = 'online-result ' + (anyOk ? 'is-ok' : 'is-error');
  const nodes: HTMLElement[] = [
    el('div', 'online-line', availabilityText(body)),
    el('div', 'online-line', punctualityText(body)),
  ];
  const warnings = body.warnings || [];
  if (warnings.length > 0) {
    nodes.push(el('div', 'online-warn', '注：' + warnings.join('；')));
  }
  if (body.fetchedAt) {
    const at = new Date(body.fetchedAt);
    if (!Number.isNaN(at.getTime())) {
      nodes.push(el(
        'div',
        'online-note',
        '查询时间 ' + at.toLocaleTimeString('zh-CN', { hour: '2-digit', minute: '2-digit' }),
      ));
    }
  }
  clear(root, ...nodes);
}

async function queryOne(
  endpoint: string,
  line: JourneyLegLine,
  date: string,
  buttonNode: HTMLButtonElement,
  output: HTMLElement,
): Promise<void> {
  buttonNode.disabled = true;
  output.className = 'online-result is-loading';
  output.textContent = '正在查询 12306…';
  try {
    const url = new URL(endpoint, window.location.href);
    url.searchParams.set('train', line.trainCode);
    url.searchParams.set('date', date);
    url.searchParams.set('from', line.fromStation);
    url.searchParams.set('to', line.toStation);
    const response = await fetch(url, {
      headers: { accept: 'application/json' },
      signal: AbortSignal.timeout(20_000),
    });
    const body = (await response.json()) as OnlineResponse & { error?: string };
    if (!response.ok) {
      throw new Error(body.error || 'HTTP ' + response.status);
    }
    renderResponse(output, body);
    maybeAppendSeatChange(output, body, line, date);
  } catch (error) {
    output.className = 'online-result is-error';
    output.textContent =
      '在线增强不可用：' + (error instanceof Error ? error.message : String(error));
  } finally {
    buttonNode.disabled = false;
  }
}

async function queryJourney(
  endpoint: string,
  entries: LegEntry[],
  totalNode: HTMLElement,
  journeyAction: HTMLButtonElement,
): Promise<void> {
  journeyAction.disabled = true;
  for (const entry of entries) {
    entry.action.disabled = true;
    entry.output.className = 'online-result is-loading';
    entry.output.textContent = '正在查询 12306…';
  }
  totalNode.className = 'online-total is-loading';
  totalNode.textContent = '正在查询全程…';
  try {
    const response = await fetch(endpoint, {
      method: 'POST',
      headers: {
        accept: 'application/json',
        'content-type': 'application/json',
      },
      body: JSON.stringify({
        segments: entries.map((entry) => ({
          train: entry.line.trainCode,
          date: entry.date,
          from: entry.line.fromStation,
          to: entry.line.toStation,
        })),
      }),
      signal: AbortSignal.timeout(60_000),
    });
    const body = (await response.json()) as OnlineBatchResponse;
    if (!response.ok) {
      throw new Error(body.error || 'HTTP ' + response.status);
    }
    const results = new Map<string, OnlineResponse>();
    for (const segment of body.segments || []) {
      if (segment.query && segment.result) {
        results.set(queryKey(segment.query), segment.result);
      }
    }

    let total = 0;
    let missing = false;
    for (const entry of entries) {
      const result = results.get(
        queryKey({
          train: entry.line.trainCode,
          date: entry.date,
          from: entry.line.fromStation,
          to: entry.line.toStation,
        }),
      );
      if (!result) {
        entry.output.className = 'online-result is-error';
        entry.output.textContent = '在线增强未返回这一段';
        missing = true;
        continue;
      }
      renderResponse(entry.output, result);
      maybeAppendSeatChange(entry.output, result, entry.line, entry.date);
      const price = lowestPrice(result);
      if (price === undefined) missing = true;
      else total += price;
    }
    if (missing) {
      totalNode.className = 'online-total is-error';
      totalNode.textContent = '全程合计：部分段未查询到价格';
    } else {
      totalNode.className = 'online-total is-ok';
      totalNode.textContent =
        '全程合计 ¥' + Math.round(total * 10) / 10 +
        '（分段成人票，不含联程优惠）';
    }
  } catch (error) {
    totalNode.className = 'online-total is-error';
    totalNode.textContent =
      '全程查询不可用：' + (error instanceof Error ? error.message : String(error));
  } finally {
    journeyAction.disabled = false;
    for (const entry of entries) entry.action.disabled = false;
  }
}

/** 没有车次段时不渲染入口。 */
export function createOnlinePanel(
  view: JourneyView,
  baseDate: string,
  enabled = true,
): HTMLElement | null {
  if (!enabled) return null;
  const endpoint = '/api/online/train';
  const journeyEndpoint = '/api/online/journey';
  const legs = view.lines.filter(
    (line): line is JourneyLegLine => line.kind === 'leg',
  );
  if (legs.length === 0) return null;

  const panel = el('details', 'online-panel');
  const summary = el('summary', 'online-summary');
  summary.append(
    el('span', 'online-title', '12306 在线核验'),
    el('span', 'online-hint', '余票、票价与正晚点'),
  );
  const body = el('div', 'online-body');
  body.append(
    el('div', 'online-note', '手动查询，不会改变离线方案'),
  );
  panel.append(summary, body);
  const journeyAction = button('查询全程余票 / 票价', 'btn online-action');
  journeyAction.classList.add('btn-primary');
  const journeyTotal = el('div', 'online-total');
  const journeyRow = el('div', 'online-row');
  journeyRow.append(journeyAction, journeyTotal);
  body.append(journeyRow);
  const entries: LegEntry[] = [];
  for (const line of legs) {
    const date = shiftDate(baseDate, Math.floor(line.departMinutes / 1440));
    const row = el('div', 'online-row');
    const action = button(
      line.trainCode + ' 查余票 / 正晚点',
      'btn online-action',
    );
    action.title = date + ' ' + line.fromStation + ' → ' + line.toStation;
    const output = el('div', 'online-result');
    action.addEventListener('click', () => {
      void queryOne(endpoint, line, date, action, output);
    });
    row.append(action, output);
    body.append(row);
    entries.push({ line, date, action, output });
  }
  journeyAction.addEventListener('click', () => {
    void queryJourney(journeyEndpoint, entries, journeyTotal, journeyAction);
  });
  return panel;
}
