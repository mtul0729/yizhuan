/** 方案列表：逐段时刻、站台、等待行、紧凑标记与单条复制。 */
import { formatDuration, todayLocalIso } from '../../shared/text';
import { journeyViewText } from '../present/journeyText';
import type { SearchResultPayload } from '../api/types';
import { button, checkbox, clear, el } from '../dom';
import { tightTagText, viewBodyNodes } from '../present/journeyView';
import { createOnlinePanel } from './onlinePanel';
import {
  filterAvailableViews,
  JOURNEY_SORT_OPTIONS,
  journeySortDirectionText,
  journeySortLabel,
  legQueries,
  queryKey,
  selectAutoBatch,
  sortJourneyViews,
  summarizePlan,
  type JourneySort,
  type JourneySortField,
  type OnlineBatchResponse,
  type OnlineResponse,
  type PlanOnlineSummary,
} from './onlineSummary';

export interface ResultListHandle {
  root: HTMLElement;
  render(outcome: SearchResultPayload): void;
}

export interface ResultListOptions {
  onError(message: string): void;
  /** 搜索使用的出发日期；跨天车次会在此基础上按天偏移。 */
  travelDate?(): string;
  /** 在线增强关闭时不发首屏批量请求。 */
  onlineEnabled?(): boolean;
}

export function createResultList(options: ResultListOptions): ResultListHandle {
  const root = el('section', 'panel result-list');
  let renderToken = 0;
  let currentOutcome: SearchResultPayload | null = null;
  let baseDate = '';
  let summaries = new Map<string, PlanOnlineSummary>();
  let autoState: 'off' | 'idle' | 'loading' | 'ready' | 'error' = 'off';
  let sort: JourneySort = { field: 'duration', direction: 'asc' };
  let onlyAvailable = false;
  let requestAbort: AbortController | null = null;

  function onlineEnabled(): boolean {
    return options.onlineEnabled ? options.onlineEnabled() : true;
  }

  async function copyOne(text: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(text);
    } catch (error) {
      options.onError(error instanceof Error ? error.message : String(error));
    }
  }

  function render(outcome: SearchResultPayload): void {
    renderToken++;
    requestAbort?.abort();
    requestAbort = null;
    currentOutcome = outcome;
    baseDate = outcome.travelDate || options.travelDate?.() || todayLocalIso();
    summaries = new Map();
    onlyAvailable = false;

    const enabled = onlineEnabled();
    const batch = enabled
      ? selectAutoBatch(outcome.views, baseDate)
      : { queries: [], signatures: [] };
    if (!enabled) {
      autoState = 'off';
    } else if (batch.queries.length > 0) {
      autoState = 'loading';
      for (const signature of batch.signatures) {
        const view = outcome.views.find((item) => item.signature === signature);
        if (!view) continue;
        summaries.set(signature, {
          status: 'loading',
          queried: 0,
          total: legQueries(view, baseDate).length,
        });
      }
    } else {
      autoState = 'idle';
    }

    paint();
    if (autoState === 'loading') {
      void runAutoBatch(renderToken, batch.queries, batch.signatures);
    }
  }

  async function runAutoBatch(
    token: number,
    queries: ReturnType<typeof selectAutoBatch>['queries'],
    signatures: string[],
  ): Promise<void> {
    const controller = new AbortController();
    requestAbort = controller;
    const timeout = setTimeout(() => controller.abort(), 60_000);
    try {
      const response = await fetch('/api/online/journey', {
        method: 'POST',
        headers: {
          accept: 'application/json',
          'content-type': 'application/json',
        },
        body: JSON.stringify({ segments: queries }),
        signal: controller.signal,
      });
      if (token !== renderToken) return;
      if (!response.ok) {
        throw new Error(response.status === 404 ? '在线增强未启用' : 'HTTP ' + response.status);
      }
      const body = (await response.json()) as OnlineBatchResponse;
      if (token !== renderToken) return;
      const results = new Map<string, OnlineResponse>();
      for (const segment of body.segments || []) {
        if (segment.query && segment.result) {
          results.set(queryKey(segment.query), segment.result);
        }
      }
      const next = new Map<string, PlanOnlineSummary>();
      for (const signature of signatures) {
        const view = currentOutcome?.views.find((item) => item.signature === signature);
        if (!view) continue;
        next.set(signature, summarizePlan(legQueries(view, baseDate), results));
      }
      if (next.size === 0) throw new Error('在线增强未返回结果');
      summaries = next;
      const statuses = [...next.values()].map((summary) => summary.status);
      autoState = statuses.every((status) => status === 'unavailable') ? 'error' : 'ready';
    } catch {
      if (token !== renderToken) return;
      summaries = new Map();
      autoState = 'error';
    } finally {
      clearTimeout(timeout);
      if (token === renderToken) {
        requestAbort = null;
        paint();
      }
    }
  }

  function paint(): void {
    const outcome = currentOutcome;
    if (!outcome) return;
    const views = outcome.views;
    const filteredViews = onlyAvailable ? filterAvailableViews(views, summaries) : views;
    const displayViews = sortJourneyViews(filteredViews, summaries, sort);
    const hasAvailable = [...summaries.values()].some((summary) => summary.status === 'available');

    const head = el('div', 'result-head');
    const headMain = el('div', 'result-head-main');
    headMain.append(
      el('span', 'result-kicker', '查询结果'),
      el('strong', 'result-title', outcome.modeTitle || '中转方案'),
    );
    const headMeta = el('div', 'result-head-meta');
    const count = el('div', 'result-count');
    count.append(
      el('strong', undefined, String(displayViews.length)),
      el(
        'span',
        undefined,
        onlyAvailable ? '个有票方案 / 共 ' + views.length : '个方案',
      ),
    );
    headMeta.append(count, el('span', 'result-note', resultNote()));
    if (views.length > 0) {
      const controls = el('div', 'result-controls');
      const sortControl = el('label', 'result-sort');
      const sortSelect = el('select', 'result-sort-select');
      sortSelect.setAttribute('aria-label', '选择排序字段');
      for (const option of JOURNEY_SORT_OPTIONS) {
        const node = el('option', undefined, option.label);
        node.value = option.field;
        sortSelect.append(node);
      }
      sortSelect.value = sort.field;
      sortSelect.addEventListener('change', () => {
        sort = { ...sort, field: sortSelect.value as JourneySortField };
        paint();
      });
      const direction = button(
        journeySortDirectionText(sort.field, sort.direction),
        'btn btn-quiet result-control result-direction',
      );
      direction.title = `${journeySortLabel(sort.field)}：点击切换升序 / 降序`;
      direction.setAttribute(
        'aria-label',
        `当前按${journeySortLabel(sort.field)}${journeySortDirectionText(sort.field, sort.direction)}排序，点击切换方向`,
      );
      direction.addEventListener('click', () => {
        sort = {
          ...sort,
          direction: sort.direction === 'asc' ? 'desc' : 'asc',
        };
        paint();
      });
      sortControl.append(el('span', 'result-sort-label', '排序'), sortSelect);
      controls.append(sortControl, direction);
      if (autoState !== 'off') {
        const filter = el('label', 'result-filter');
        const filterBox = checkbox(onlyAvailable);
        filterBox.disabled = !hasAvailable;
        filterBox.addEventListener('change', () => {
          onlyAvailable = filterBox.checked;
          paint();
        });
        filter.append(filterBox, document.createTextNode('只看有票'));
        controls.append(filter);
      }
      headMeta.append(controls);
    }
    head.append(headMain, headMeta);

    const nodes: HTMLElement[] = [head];
    if (outcome.stats.trim()) {
      const stats = el('details', 'result-stats');
      stats.append(
        el('summary', undefined, '搜索统计'),
        el('p', undefined, outcome.stats),
      );
      nodes.push(stats);
    }
    if (views.length === 0) {
      nodes.push(
        el(
          'div',
          'warn-box',
          (outcome.text ||
            '没有找到符合条件的方案。可以放宽出发时间、增加中转次数或取消过滤条件。').replace(
            /\s+/g,
            ' ',
          ),
        ),
      );
      if (outcome.hubs && outcome.hubs.length > 0) {
        nodes.push(hubBox(outcome.hubs));
      }
    } else if (displayViews.length === 0) {
      nodes.push(
        el(
          'div',
          'warn-box',
          onlyAvailable
            ? '没有已核验为有票的方案。取消“只看有票”，或展开单卡手动查询余票。'
            : '当前没有可显示的方案。',
        ),
      );
    }

    for (const view of displayViews) {
      const card = el('article', 'result-card');
      const header = el('div', 'result-header');
      const copy = button('复制', 'btn btn-quiet result-copy');
      copy.addEventListener(
        'click',
        () => void copyOne(journeyViewText(view, { travelDate: baseDate })),
      );

      const summary = el('div', 'result-summary');
      const summaryTop = el('div', 'result-summary-top');
      summaryTop.append(
        el('span', 'result-duration', view.header.durationText),
        el('span', 'result-window', `${view.departText} → ${view.arriveText}`),
      );
      const facts: string[] = [`换乘 ${view.transferCount} 次`];
      if (view.highSpeedLegs > 0) facts.push(`高铁 ${view.highSpeedLegs} 段`);
      facts.push(`车上 ${view.header.rideText}`);
      if (view.header.cityLegCount > 0) facts.push(`同城接驳 ${view.header.cityLegCount} 段`);
      const factsNode = el('div', 'result-facts');
      factsNode.append(el('span', undefined, facts.join(' · ')));
      const onlineSummary = summaryBadge(summaries.get(view.signature));
      if (onlineSummary) factsNode.append(onlineSummary);
      summary.append(
        summaryTop,
        factsNode,
      );

      const actions = el('div', 'result-actions');
      if (view.tight) {
        const tag = el('span', 'tight-tag', `紧凑 ${view.tight.gapMinutes} 分钟`);
        tag.title = tightTagText(view);
        actions.append(tag);
      }
      actions.append(copy);
      header.append(
        el('span', 'result-index', String(view.index).padStart(2, '0')),
        summary,
        actions,
      );

      const body = el('div', 'result-body');
      body.append(...viewBodyNodes(view));
      card.append(header, body);
      const online = createOnlinePanel(view, baseDate, onlineEnabled());
      if (online) card.append(online);
      nodes.push(card);
    }

    clear(root, ...nodes);
  }

  function resultNote(): string {
    if (autoState === 'loading') return '正在核验首屏方案的余票与票价…';
    if (autoState === 'error') {
      const values = [...summaries.values()];
      const onlyNotFound = values.length > 0 &&
        values.every((summary) => summary.status === 'unavailable' && summary.reason === 'notFound');
      return onlyNotFound
        ? '该日期未查到在线余票，离线方案照常可用'
        : '12306 在线余票暂不可用，可稍后重查；离线方案照常可用';
    }
    if (onlyAvailable) return '仅显示已核验有票的方案';
    const note = `按${journeySortLabel(sort.field)}（${journeySortDirectionText(sort.field, sort.direction)}）排序`;
    return sort.field === 'price' ? note + '，价格未知的方案在后' : note;
  }

  return { root, render };
}

function summaryBadge(summary: PlanOnlineSummary | undefined): HTMLElement | null {
  if (!summary) return null;
  const badge = el('span', 'result-online');
  let title = '来自 12306 在线增强，余票与票价可能变化';
  if (summary.status === 'loading') {
    badge.classList.add('is-loading');
    badge.textContent = '核验余票 / 票价…';
    return badge;
  }
  const price = summary.totalPrice === undefined ? '' : '全程 ¥' + summary.totalPrice + ' · ';
  if (summary.status === 'available') {
    badge.classList.add('is-ok');
    badge.textContent = price + '有票';
  } else if (summary.status === 'soldOut') {
    badge.classList.add('is-warn');
    badge.textContent = price + '部分段无票';
  } else if (summary.status === 'unavailable') {
    badge.classList.add('is-warn');
    if (summary.reason === 'notFound') {
      badge.textContent = '该日期未查到余票';
      title = '12306 正常返回，但该日期没有查到本方案的车次；可能停运、未开售或当日时刻不同';
    } else {
      badge.textContent = '12306 暂不可用，可稍后重查';
      title = '查询 12306 失败或超时，重查可能恢复；离线方案不受影响';
    }
  } else {
    badge.textContent = '已核验 ' + summary.queried + '/' + summary.total + ' 段';
  }
  badge.title = title;
  return badge;
}

function hubBox(hubs: NonNullable<SearchResultPayload['hubs']>): HTMLElement {
  const box = el('div', 'hub-box');
  box.append(
    el('strong', undefined, '可考虑这些中转枢纽'),
    el('div', 'hub-note', '仅统计两端直达车次，按两段车程之和排序；不含候车与同城接驳。'),
  );
  const limit = Math.min(10, hubs.length);
  for (let i = 0; i < limit; i++) {
    const hub = hubs[i];
    const row = el('div', 'hub-row');
    row.append(
      el('span', 'hub-name', hub.station),
      el(
        'span',
        'hub-meta',
        '前段 ' + formatDuration(hub.prevMinutes) + ' / ' + hub.prevTrains + ' 趟' +
          '　后段 ' + formatDuration(hub.nextMinutes) + ' / ' + hub.nextTrains + ' 趟' +
          '　合计约 ' + formatDuration(hub.totalMinutes),
      ),
    );
    box.append(row);
  }
  if (hubs.length > limit) {
    box.append(el('div', 'hub-note', '还有 ' + (hubs.length - limit) + ' 个，可用 CLI hubs 命令查看。'));
  }
  return box;
}
