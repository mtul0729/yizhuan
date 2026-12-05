/** 手动补站：车次查站、增删手工站、跨天天数与实时预览。 */
import type { ManualStop } from '@yizhuan/core';
import { api } from '../api/client';
import type { TrainStopsPayload } from '../api/types';
import { button, clear, el } from '../dom';
import { reloadCoreData } from '../actions';
import { state } from '../state';
import { parseManualClock } from '../../shared/manualStops';
import { formatHm, normalizeTrainCode } from '../../shared/text';

const DAY_OPTIONS = [
  { value: -1, label: '自动' },
  { value: 0, label: '当日' },
  { value: 1, label: '次日' },
  { value: 2, label: '第2天' },
  { value: 3, label: '第3天' },
];

export interface ManualStopDialogHandle {
  open(): void;
}

export function createManualStopDialog(): ManualStopDialogHandle {
  const dialog = el('dialog', 'dialog');
  dialog.setAttribute('aria-label', '手动补站');
  const body = el('div', 'dialog-body');
  const title = el('h3', 'dialog-title', '手动补站');

  const codeInput = el('input', 'field field-md');
  codeInput.placeholder = '如 C1102';
  const stationInput = el('input', 'field field-md');
  stationInput.placeholder = '如 博克图';
  stationInput.setAttribute('list', 'manual-station-list');
  const stationList = el('datalist');
  stationList.id = 'manual-station-list';
  const arrInput = el('input', 'field field-md');
  arrInput.value = '00:30';
  const depInput = el('input', 'field field-md');
  depInput.value = '00:32';
  const daySelect = el('select', 'field field-sm');
  for (const option of DAY_OPTIONS) {
    const node = el('option', undefined, option.label);
    node.value = String(option.value);
    daySelect.append(node);
  }
  daySelect.value = '-1';

  const addBtn = button('添加', 'btn');
  const rowInput = el('div', 'field-row');
  rowInput.append(
    el('span', 'field-label', '车次号'),
    codeInput,
    el('span', 'field-label', '站名'),
    stationInput,
    stationList,
  );
  const rowTime = el('div', 'field-row');
  rowTime.append(
    el('span', 'field-label', '到达'),
    arrInput,
    el('span', 'field-label', '出发'),
    depInput,
    el('span', 'field-label', '天数'),
    daySelect,
    addBtn,
  );

  const preview = el('div', 'notice-bar');
  const existingTitle = el('h4', 'dialog-subtitle', '该车次现有停靠站');
  const existingList = el('div', 'scroll-list compact-list');
  const pendingTitle = el('h4', 'dialog-subtitle');
  const pendingList = el('div', 'scroll-list compact-list');
  const message = el('div', 'notice-bar dialog-message');
  message.hidden = true;
  const actions = el('div', 'dialog-actions');
  const saveBtn = button('保存并重新载入', 'btn btn-primary');
  const closeBtn = button('关闭', 'btn');
  actions.append(saveBtn, closeBtn);

  body.append(
    title,
    rowInput,
    rowTime,
    preview,
    existingTitle,
    existingList,
    pendingTitle,
    pendingList,
    message,
    actions,
  );
  dialog.append(body);
  document.body.append(dialog);

  let stops: ManualStop[] = [];
  let existing: TrainStopsPayload | null = null;
  let lookupTimer = 0;

  function setMessage(text: string): void {
    message.textContent = text;
    message.hidden = !text;
  }

  function effectiveDay(): number {
    const arr = parseManualClock(arrInput.value);
    const dep = parseManualClock(depInput.value);
    const day = Number(daySelect.value);
    return day >= 0 ? day : arr.day >= 0 ? arr.day : dep.day;
  }

  function renderPreview(): void {
    const arr = parseManualClock(arrInput.value);
    const dep = parseManualClock(depInput.value);
    if (!arr.ok || !dep.ok) {
      preview.textContent = '时间格式无效：支持 HH:mm / 次日HH:mm / 第2天HH:mm / +1 HH:mm';
      return;
    }
    const day = effectiveDay();
    const label =
      day < 0
        ? '自动'
        : DAY_OPTIONS.find((item) => item.value === day)?.label || `第${day}天`;
    preview.textContent =
      '预览：' +
      normalizeTrainCode(codeInput.value || '车次') +
      '  ' +
      (stationInput.value.trim() || '站名') +
      '  ' +
      formatHm(arr.clock) +
      '/' +
      formatHm(dep.clock) +
      '  ' +
      label;
  }

  function renderExisting(): void {
    existingTitle.textContent =
      '该车次现有停靠站' + (existing?.code ? `（${existing.code}）` : '');
    if (!existing || existing.stops.length === 0) {
      existingList.replaceChildren(
        el('div', 'field-label', '未找到该车次；仍可填至少 2 站新建车次。'),
      );
      return;
    }
    clear(
      existingList,
      ...existing.stops.map((item) =>
        el(
          'div',
          'result-line',
          `${item.station}　${item.arr} / ${item.dep}${item.manual ? '　[手工补录]' : ''}`,
        ),
      ),
    );
  }

  function renderStops(): void {
    pendingTitle.textContent = `待保存的手工站（${stops.length}）`;
    if (stops.length === 0) {
      pendingList.replaceChildren(el('div', 'field-label', '暂无手工补录站。'));
      return;
    }
    const rows = stops.map((item, index) => {
      const row = el('div', 'field-row pending-row');
      const label = el(
        'span',
        'field-label pending-label',
        `${item.code}　${item.station}　${formatHm(item.arr)}/${formatHm(item.dep)}　${
          item.day < 0
            ? '自动'
            : DAY_OPTIONS.find((option) => option.value === item.day)?.label ||
              `第${item.day}天`
        }`,
      );
      const remove = button('删除', 'btn btn-danger');
      remove.addEventListener('click', () => {
        stops = stops.filter((_, i) => i !== index);
        renderStops();
      });
      row.append(label, remove);
      return row;
    });
    clear(pendingList, ...rows);
  }

  async function loadExisting(): Promise<void> {
    const code = codeInput.value.trim();
    if (!code) {
      existing = null;
      renderExisting();
      return;
    }
    try {
      existing = await api.trainStops(code);
      renderExisting();
    } catch (error) {
      setMessage(error instanceof Error ? error.message : String(error));
    }
  }

  function scheduleLookup(): void {
    window.clearTimeout(lookupTimer);
    lookupTimer = window.setTimeout(() => void loadExisting(), 280);
  }

  function renderStationList(): void {
    clear(
      stationList,
      ...state.stations.map((name) => {
        const option = el('option');
        option.value = name;
        return option;
      }),
    );
  }

  function add(): void {
    const arr = parseManualClock(arrInput.value);
    const dep = parseManualClock(depInput.value);
    if (!arr.ok || !dep.ok) {
      setMessage('到达/出发时间格式无效。');
      return;
    }
    if (!codeInput.value.trim() || !stationInput.value.trim()) {
      setMessage('请填写车次与站名。');
      return;
    }
    stops = stops.concat([
      {
        code: normalizeTrainCode(codeInput.value),
        station: stationInput.value.trim(),
        arr: arr.clock,
        dep: dep.clock,
        day: effectiveDay(),
      },
    ]);
    renderStops();
    setMessage('已加入待保存列表，点“保存”写入 手动停靠站.txt。');
  }

  async function save(): Promise<void> {
    try {
      await api.saveManualStops(stops);
      await reloadCoreData();
      setMessage('保存成功，核心数据已重新载入。');
    } catch (error) {
      setMessage('保存失败：' + (error instanceof Error ? error.message : String(error)));
    }
  }

  codeInput.addEventListener('input', scheduleLookup);
  stationInput.addEventListener('input', renderPreview);
  arrInput.addEventListener('input', renderPreview);
  depInput.addEventListener('input', renderPreview);
  daySelect.addEventListener('change', renderPreview);
  addBtn.addEventListener('click', add);
  saveBtn.addEventListener('click', () => void save());
  closeBtn.addEventListener('click', () => dialog.close());

  return {
    open(): void {
      renderStationList();
      renderPreview();
      renderStops();
      renderExisting();
      setMessage('');
      if (!dialog.open) dialog.showModal();
      void (async () => {
        try {
          const result = await api.loadManualStops();
          stops = result.stops || [];
          renderStops();
        } catch (error) {
          setMessage(error instanceof Error ? error.message : String(error));
        }
        await loadExisting();
      })();
    },
  };
}
