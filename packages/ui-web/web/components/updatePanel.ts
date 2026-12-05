/** 数据更新/设置：版本状态、开行日期、重新载入、导入与日志。 */
import { todayLocalIso } from '@train-transfer/core';
import { reloadCoreData, runUpdate } from '../actions';
import { api } from '../api/client';
import { button, checkbox, el, setChecked, setDisabled, setValue } from '../dom';
import { addLog, patch, state } from '../state';

export interface UpdatePanelHandle {
  root: HTMLElement;
  render(): void;
}

export interface UpdatePanelActions {
  openManualStops(): void;
  openSeatRules(): void;
}

export function createUpdatePanel(actions: UpdatePanelActions): UpdatePanelHandle {
  const root = el('div', 'update-panel');
  const serviceDate = todayLocalIso();
  let busy = false;
  let importMessage = '';

  const statusPanel = el('section', 'panel');
  statusPanel.append(el('h2', 'panel-title', '本地数据状态'));
  const grid = el('div', 'data-grid');
  const cards: Record<string, HTMLElement> = {};
  for (const [key, caption] of [
    ['version', '数据版本'],
    ['serviceDate', '开行日期'],
    ['trainCount', '车次数'],
    ['stationCount', '站数'],
    ['dataDir', '初始化文件目录'],
    ['cacheDir', '数据缓存目录'],
    ['backupDir', '备份目录'],
  ] as const) {
    const card = el('div', 'data-card');
    card.append(el('div', 'k', caption));
    const value = el('div', 'v', '—');
    card.append(value);
    cards[key] = value;
    grid.append(card);
  }
  statusPanel.append(grid);

  const updatePanel = el('section', 'panel');
  updatePanel.append(el('h2', 'panel-title', '数据更新'));
  const dateInput = el('input', 'field field-md');
  dateInput.type = 'date';
  dateInput.value = serviceDate;
  const includeTemp = checkbox(state.includeTemp);
  const addStations = checkbox(state.addStations);
  const tempLabel = el('label', 'field-label check');
  tempLabel.append(includeTemp, document.createTextNode('包含临客数据'));
  const stationLabel = el('label', 'field-label check');
  stationLabel.append(addStations, document.createTextNode('新建车站（补齐站名与坐标）'));

  const settingRow = el('div', 'field-row');
  settingRow.append(el('span', 'field-label', '开行日期'), dateInput, tempLabel, stationLabel);

  const updateBtn = button('一键更新初始化文件', 'btn btn-primary');
  const reloadBtn = button('重新载入数据', 'btn');
  const seatBtn = button('编辑卧铺规则', 'btn');
  const manualBtn = button('手动补站', 'btn');
  const importBtn = button('导入数据文件', 'btn');
  const folderBtn = button('打开数据文件夹', 'btn');
  const fileInput = el('input');
  fileInput.type = 'file';
  fileInput.hidden = true;
  const actionRow = el('div', 'field-row');
  actionRow.append(updateBtn, reloadBtn, seatBtn, manualBtn, importBtn, folderBtn, fileInput);

  const capabilityNotice = el('div', 'notice-bar');
  capabilityNotice.hidden = true;
  const importNotice = el('div', 'notice-bar');
  importNotice.hidden = true;
  const logArea = el('div', 'log-area');
  updatePanel.append(settingRow, actionRow, capabilityNotice, importNotice, logArea);

  root.append(statusPanel, updatePanel);

  function setBusy(next: boolean): void {
    busy = next;
    render();
  }

  function setImportMessage(text: string): void {
    importMessage = text;
    render();
  }

  async function update(): Promise<void> {
    if (busy) return;
    setBusy(true);
    try {
      await runUpdate({
        serviceDate: dateInput.value || serviceDate,
        includeTemp: includeTemp.checked,
        addStations: addStations.checked,
      });
    } finally {
      setBusy(false);
    }
  }

  async function reload(): Promise<void> {
    if (busy) return;
    setBusy(true);
    try {
      await reloadCoreData();
      addLog('数据已重新载入，内存与磁盘一致。');
    } catch (error) {
      addLog('重新载入失败：' + (error instanceof Error ? error.message : String(error)));
    } finally {
      setBusy(false);
    }
  }

  async function openFolder(): Promise<void> {
    setImportMessage('请在服务器上打开：' + (state.dataInfo?.paths.dataDir || ''));
  }

  async function importFile(file: File | undefined): Promise<void> {
    const info = state.dataInfo;
    if (!file || !info) return;
    try {
      const bytes = new Uint8Array(await file.arrayBuffer());
      await api.importDataFile(file.name, bytes);
      await reloadCoreData();
      setImportMessage('已导入 ' + file.name + ' 并重新载入。');
      addLog('已导入数据文件：' + file.name);
    } catch (error) {
      setImportMessage('导入失败：' + (error instanceof Error ? error.message : String(error)));
    }
  }

  function render(): void {
    const info = state.dataInfo;
    const capabilities = state.capabilities;
    const canNetwork = capabilities.canNetwork;
    const canUpdate = capabilities.canUpdate ?? canNetwork;
    const canOpenFolder = capabilities.canOpenFolder;

    cards.version!.textContent = info?.version || '未识别';
    cards.serviceDate!.textContent = info?.serviceDate || '未识别';
    cards.trainCount!.textContent = info ? String(info.trainCount) : '—';
    cards.stationCount!.textContent = info ? String(info.stationCount) : '—';
    cards.dataDir!.textContent = info?.paths.dataDir || '—';
    cards.cacheDir!.textContent = info?.paths.cacheDir || '—';
    cards.backupDir!.textContent = info?.paths.backupDir || '—';

    setValue(dateInput, dateInput.value || serviceDate);
    setChecked(includeTemp, state.includeTemp);
    setChecked(addStations, state.addStations);
    setDisabled(updateBtn, busy || !canUpdate);
    setDisabled(reloadBtn, busy);
    setDisabled(seatBtn, busy);
    setDisabled(manualBtn, busy);
    folderBtn.hidden = !canOpenFolder;

    capabilityNotice.hidden = canUpdate;
    if (!canUpdate) {
      capabilityNotice.textContent = canNetwork
        ? '停运核验已通过本机服务启用；时刻表由服务端每日自动更新，页面内的一键更新不可用。'
        : '当前环境未联网，停运核验与一键更新不可用；离线查询与导入文件仍可使用。';
    }
    importNotice.hidden = !importMessage;
    importNotice.textContent = importMessage;
    logArea.textContent =
      state.logs.join('\n') || '日志区：更新步骤与失败原因会显示在这里。';
  }

  dateInput.addEventListener('change', () => {
    dateInput.value = dateInput.value || serviceDate;
  });
  includeTemp.addEventListener('change', () =>
    patch({ includeTemp: includeTemp.checked }),
  );
  addStations.addEventListener('change', () =>
    patch({ addStations: addStations.checked }),
  );
  updateBtn.addEventListener('click', () => void update());
  reloadBtn.addEventListener('click', () => void reload());
  seatBtn.addEventListener('click', actions.openSeatRules);
  manualBtn.addEventListener('click', actions.openManualStops);
  importBtn.addEventListener('click', () => fileInput.click());
  folderBtn.addEventListener('click', () => void openFolder());
  fileInput.addEventListener('change', () => {
    void importFile(fileInput.files?.[0]);
    fileInput.value = '';
  });

  return { root, render };
}
