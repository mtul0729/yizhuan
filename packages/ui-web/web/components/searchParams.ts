/** 查询工作台：路线与日期优先，其余参数按需展开。 */
import { todayLocalIso } from '../../shared/text';
import { PRODUCT_MAX_TRANSFERS } from '../../shared/searchRequest';
import {
  button,
  checkbox,
  dateInput,
  el,
  numberInput,
  setChecked,
  setDisabled,
  setValue,
  timeInput,
} from '../dom';
import { patch, patchQuiet, state } from '../state';
import { createStationInput } from './stationInput';

export interface SearchParamsActions {
  run(): void;
  example(): void;
  copy(): void;
  openFolder(): void;
}

export interface SearchParamsHandle {
  root: HTMLElement;
  render(): void;
}

function shiftDate(offset: number): string {
  const now = new Date();
  const date = new Date(now.getFullYear(), now.getMonth(), now.getDate() + offset);
  const year = date.getFullYear();
  const month = String(date.getMonth() + 1).padStart(2, '0');
  const day = String(date.getDate()).padStart(2, '0');
  return `${year}-${month}-${day}`;
}

function dateCaption(offset: number): string {
  if (offset === 0) return '今天';
  if (offset === 1) return '明天';
  if (offset === 2) return '后天';
  return '周' + '日一二三四五六'[new Date(shiftDate(offset) + 'T00:00:00').getDay()];
}

export function createSearchParams(actions: SearchParamsActions): SearchParamsHandle {
  const root = el('section', 'panel search-card params-basic');
  const head = el('div', 'search-head');
  const heading = el('div', 'search-heading');
  heading.append(
    el('span', 'search-kicker', '行程规划'),
    el('h2', 'search-title', '查询中转方案'),
  );
  const hint = el('p', 'search-hint', '选择出发日期，按 12306 当日开行情况匹配车次');
  head.append(heading, hint);

  const from = createStationInput('from', actions.run, { allowCity: true });
  const to = createStationInput('to', actions.run, { allowCity: true });
  from.root.classList.add('route-station');
  to.root.classList.add('route-station');
  const swapBtn = button('⇄', 'btn swap-btn');
  swapBtn.title = '对换出发站与目的站';
  swapBtn.setAttribute('aria-label', '对换出发站与目的站');
  swapBtn.addEventListener('click', () => {
    const value = state.from;
    const city = state.fromCity;
    patchQuiet({
      from: state.to,
      fromCity: state.toCity,
      to: value,
      toCity: city,
      fromCandidates: state.toCandidates,
      toCandidates: state.fromCandidates,
    });
    from.sync();
    to.sync();
  });

  const sameCity = checkbox(state.includeSameCityAtStart);
  const sameCityLabel = el('label', 'field-label check same-city-label');
  sameCityLabel.append(sameCity, document.createTextNode('出发站含同城站'));
  sameCity.addEventListener('change', () => {
    patch({ includeSameCityAtStart: sameCity.checked });
  });
  const sameCityTo = checkbox(state.includeSameCityAtDestination);
  const sameCityToLabel = el('label', 'field-label check same-city-label');
  sameCityToLabel.append(sameCityTo, document.createTextNode('目的站含同城站'));
  sameCityTo.addEventListener('change', () => {
    patch({ includeSameCityAtDestination: sameCityTo.checked });
  });

  const stationRow = el('div', 'route-planner station-row');
  stationRow.append(from.root, swapBtn, to.root);
  const routeOptions = el('div', 'route-options');
  routeOptions.append(sameCityLabel, sameCityToLabel);
  const fromCandidatesInput = el('input', 'field field-sm');
  fromCandidatesInput.type = 'text';
  fromCandidatesInput.placeholder = '如：天津南、唐山';
  fromCandidatesInput.setAttribute('aria-label', '备选出发站或城市');
  fromCandidatesInput.addEventListener('input', () => {
    patchQuiet({ fromCandidates: fromCandidatesInput.value });
  });
  const fromCandidatesLabel = el('label', 'field-label candidate-field');
  fromCandidatesLabel.append(
    document.createTextNode('备选出发（最多 4 个）'),
    fromCandidatesInput,
  );
  const toCandidatesInput = el('input', 'field field-sm');
  toCandidatesInput.type = 'text';
  toCandidatesInput.placeholder = '如：杭州东、南京南';
  toCandidatesInput.setAttribute('aria-label', '备选目的站或城市');
  toCandidatesInput.addEventListener('input', () => {
    patchQuiet({ toCandidates: toCandidatesInput.value });
  });
  const toCandidatesLabel = el('label', 'field-label candidate-field');
  toCandidatesLabel.append(
    document.createTextNode('备选目的（最多 4 个）'),
    toCandidatesInput,
  );
  routeOptions.append(fromCandidatesLabel, toCandidatesLabel);

  const date = dateInput(state.departDate);
  date.id = 'search-date';
  date.addEventListener('change', () => {
    patch({ departDate: date.value || todayLocalIso() });
  });
  const dateLabel = el('label', 'field-label', '出发日期');
  dateLabel.htmlFor = date.id;

  const dateChips = el('div', 'date-chips');
  const quickDates: Array<{ node: HTMLButtonElement; value: string }> = [];
  for (let offset = 0; offset < 7; offset++) {
    const value = shiftDate(offset);
    const node = button('', 'date-chip');
    const [, month, day] = value.split('-');
    node.append(
      el('span', 'date-chip-day', dateCaption(offset)),
      el('span', 'date-chip-date', `${month}/${day}`),
    );
    node.dataset.date = value;
    node.setAttribute('aria-label', `${dateCaption(offset)} ${value}`);
    node.addEventListener('click', () => patch({ departDate: value }));
    quickDates.push({ node, value });
    dateChips.append(node);
  }

  const dateField = el('div', 'date-field');
  dateField.append(dateLabel, date);
  const quickField = el('div', 'date-quick-field');
  quickField.append(el('span', 'field-label', '未来 7 天'), dateChips);
  const dateRow = el('div', 'date-row');
  dateRow.append(dateField, quickField);

  const adjacentDates = checkbox(state.adjacentDates);
  const adjacentLabel = el('label', 'field-label check');
  adjacentLabel.title = '开启后分别查询前一天、当天、后一天，结果可切换比较';
  adjacentLabel.append(adjacentDates, document.createTextNode('同时比较前后一天'));
  adjacentDates.addEventListener('change', () => {
    patch({ adjacentDates: adjacentDates.checked, dateOutcomes: [] });
  });
  const dateCompare = el('div', 'route-options');
  dateCompare.append(adjacentLabel);

  const departTime = timeInput(state.departTime);
  const departLatest = timeInput(state.departTimeLatest);
  const arriveBefore = timeInput(state.arriveBefore);
  const arriveSameDay = checkbox(state.arriveSameDay);
  const arriveNextDay = checkbox(state.arriveNextDay);
  const anyTime = checkbox(state.anyTime);
  const maxTransfers = numberInput(state.maxTransfers, 0, PRODUCT_MAX_TRANSFERS);
  const minTransfer = numberInput(state.minTransfer, 0, 240);
  const topK = numberInput(state.topK, 1, 200);

  departTime.addEventListener('input', () => patchQuiet({ departTime: departTime.value }));
  departLatest.addEventListener('input', () =>
    patchQuiet({ departTimeLatest: departLatest.value }),
  );
  arriveBefore.addEventListener('input', () =>
    patchQuiet({ arriveBefore: arriveBefore.value }),
  );
  arriveSameDay.addEventListener('change', () => {
    if (arriveSameDay.checked && arriveNextDay.checked) {
      arriveNextDay.checked = false;
    }
    patch({ arriveSameDay: arriveSameDay.checked, arriveNextDay: arriveNextDay.checked });
  });
  arriveNextDay.addEventListener('change', () => {
    if (arriveNextDay.checked && arriveSameDay.checked) {
      arriveSameDay.checked = false;
    }
    patch({ arriveSameDay: arriveSameDay.checked, arriveNextDay: arriveNextDay.checked });
  });
  anyTime.addEventListener('change', () => patch({ anyTime: anyTime.checked }));
  maxTransfers.addEventListener('input', () => patchQuiet({
    maxTransfers: Math.min(PRODUCT_MAX_TRANSFERS, Math.max(0, Number(maxTransfers.value) || 0)),
  }));
  minTransfer.addEventListener('input', () =>
    patchQuiet({ minTransfer: Number(minTransfer.value) || 0 }),
  );
  topK.addEventListener('input', () => patchQuiet({ topK: Number(topK.value) || 1 }));

  const anyTimeLabel = el('label', 'field-label check');
  anyTimeLabel.append(anyTime, document.createTextNode('出发时间不限'));
  const sameDayLabel = el('label', 'field-label check next-day-label');
  sameDayLabel.title = '勾选后只保留出发当天到达的方案';
  sameDayLabel.append(arriveSameDay, document.createTextNode('当天'));
  const nextDayLabel = el('label', 'field-label check next-day-label');
  nextDayLabel.title = '勾选后只保留次日到达的方案';
  nextDayLabel.append(arriveNextDay, document.createTextNode('次日'));

  const arriveInline = el('div', 'arrive-inline');
  arriveInline.append(arriveBefore, sameDayLabel, nextDayLabel);

  function cell(labelText: string, control: Node): HTMLElement {
    const node = el('div', 'field-cell');
    node.append(el('span', 'field-label', labelText), control);
    return node;
  }

  const arriveCell = el('div', 'field-cell arrive-cell');
  arriveCell.append(el('span', 'field-label', '最晚到达'), arriveInline);

  const anyTimeCell = el('div', 'field-cell field-cell-check');
  anyTimeCell.append(anyTimeLabel);

  const timeRow = el('div', 'time-row');
  timeRow.append(
    cell('最早出发', departTime),
    cell('最晚出发', departLatest),
    anyTimeCell,
  );

  const paramGrid = el('div', 'field-row param-grid advanced-grid');
  paramGrid.append(
    arriveCell,
    cell('最多中转', maxTransfers),
    cell('最小换乘', minTransfer),
    cell('前 K 条', topK),
  );

  const mode = el('select', 'field field-md');
  for (const [value, text] of [
    ['normal', '普通（最快）'],
    ['multi', '多换乘（换乘次数优先）'],
    ['split', '拆段替换'],
  ] as const) {
    const option = el('option', undefined, text);
    option.value = value;
    mode.append(option);
  }
  mode.value = state.mode;
  mode.addEventListener('change', () => {
    patchQuiet({ mode: mode.value as typeof state.mode });
  });

  const modeCell = el('div', 'field-cell');
  modeCell.append(el('span', 'field-label', '搜索模式'), mode);
  paramGrid.append(modeCell);

  const overnight = checkbox(state.allowOvernightTransfer);
  overnight.addEventListener('change', () =>
    patch({ allowOvernightTransfer: overnight.checked }),
  );
  const overnightLabel = el('label', 'field-label check');
  overnightLabel.title = '多换乘模式下允许跨夜等待：单次最多 12 小时，总时长最多 48 小时';
  overnightLabel.append(overnight, document.createTextNode('允许隔夜换乘'));
  const overnightCell = el('div', 'field-cell field-cell-check');
  overnightCell.append(overnightLabel);
  paramGrid.append(overnightCell);

  const advanced = el('details', 'advanced-params');
  const advancedSummary = el('summary', 'advanced-summary');
  advancedSummary.append(
    el('span', 'advanced-title', '更多条件'),
    el('span', 'advanced-hint', '到达限制、换乘次数与排序'),
  );
  advanced.append(advancedSummary, paramGrid);

  const runBtn = button('搜索中转方案', 'btn btn-primary search-submit');
  runBtn.addEventListener('click', actions.run);
  const exampleBtn = button('示例', 'btn');
  exampleBtn.id = 'example-btn';
  exampleBtn.addEventListener('click', actions.example);
  const copyBtn = button('复制结果', 'btn btn-quiet');
  copyBtn.addEventListener('click', actions.copy);
  const folderBtn = button('打开数据文件夹', 'btn btn-quiet');
  folderBtn.addEventListener('click', actions.openFolder);
  const dataLabel = el('span', 'data-stamp');
  const secondaryActions = el('div', 'search-secondary');
  secondaryActions.append(exampleBtn, copyBtn, folderBtn, dataLabel);

  const searchBar = el('div', 'search-bar');
  searchBar.append(runBtn, secondaryActions);

  root.append(
    head,
    stationRow,
    routeOptions,
    dateRow,
    dateCompare,
    timeRow,
    advanced,
    searchBar,
  );

  function render(): void {
    from.sync();
    to.sync();
    setValue(fromCandidatesInput, state.fromCandidates);
    setValue(toCandidatesInput, state.toCandidates);
    setChecked(sameCity, state.includeSameCityAtStart);
    setChecked(adjacentDates, state.adjacentDates);
    setValue(date, state.departDate);
    for (const item of quickDates) {
      const active = item.value === state.departDate;
      item.node.classList.toggle('is-on', active);
      item.node.setAttribute('aria-pressed', String(active));
    }
    setValue(departTime, state.departTime);
    setValue(departLatest, state.departTimeLatest);
    setValue(arriveBefore, state.arriveBefore);
    setDisabled(departTime, state.anyTime);
    setDisabled(departLatest, state.anyTime);
    setChecked(arriveSameDay, state.arriveSameDay);
    setChecked(arriveNextDay, state.arriveNextDay);
    setChecked(overnight, state.allowOvernightTransfer);
    setChecked(anyTime, state.anyTime);
    setValue(maxTransfers, String(state.maxTransfers));
    setValue(minTransfer, String(state.minTransfer));
    setValue(topK, String(state.topK));
    if (mode.value !== state.mode) mode.value = state.mode;
    runBtn.textContent = state.loading ? '正在搜索…' : '搜索中转方案';
    setDisabled(runBtn, state.loading);
    setDisabled(copyBtn, !state.outcome);
    const canOpen = Boolean(state.dataInfo?.paths?.root) && state.capabilities.canOpenFolder;
    folderBtn.hidden = !canOpen;
    dataLabel.textContent = state.dataInfo
      ? `数据版本 ${state.dataInfo.version} · 开行 ${state.dataInfo.serviceDate || '—'}`
      : '数据未载入';
    setDisabled(exampleBtn, state.loading);
  }

  return { root, render };
}
