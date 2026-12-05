/** 更多筛选：车型、屏蔽车次、中转站、席别与紧凑换乘。 */
import {
  ALL_TRAIN_TYPES,
  DEFAULT_SLACK,
  patch,
  patchQuiet,
  state,
  toggleType,
} from '../state';
import { button, checkbox, el, numberInput, setChecked, setValue } from '../dom';

export interface FilterPanelHandle {
  root: HTMLElement;
  render(): void;
}

const DEFAULT_TYPES = 'GDCSTKZNVY';

export function createFilterPanel(onEditSeatRules: () => void): FilterPanelHandle {
  const root = el('details', 'panel filter-panel params-advanced');
  const head = el('summary', 'filter-summary');
  const count = el('span', 'filter-count');
  head.append(
    el('span', 'filter-title', '筛选与偏好'),
    el('span', 'filter-hint', '车型、中转站与席别'),
    count,
  );
  const body = el('div', 'filter-body');

  const chipGroup = el('div', 'chip-group');
  const unlimited = button('不限', 'chip');
  unlimited.dataset.type = '';
  unlimited.addEventListener('click', () => patch({ types: '' }));
  chipGroup.append(unlimited);
  const chips = new Map<string, HTMLButtonElement>();
  for (const type of ALL_TRAIN_TYPES) {
    const chip = button(type, 'chip');
    chip.addEventListener('click', () => toggleType(type));
    chips.set(type, chip);
    chipGroup.append(chip);
  }
  const chipCell = el('div', 'field-cell field-cell-block');
  chipCell.append(el('span', 'field-label', '车型'), chipGroup);

  const banned = el('input', 'field field-lg');
  banned.placeholder = '如 Z9830-9999,K1234';
  banned.addEventListener('input', () => patchQuiet({ banned: banned.value }));

  const slackCheck = checkbox(state.slack > 0);
  slackCheck.addEventListener('change', () =>
    patch({ slack: slackCheck.checked ? state.slack || 15 : 0 }),
  );
  const slackLabel = el('label', 'field-label check');
  slackLabel.append(slackCheck, document.createTextNode('紧凑换乘'));
  const slackNumber = numberInput(state.slack, 0, 60);
  slackNumber.addEventListener('input', () =>
    patchQuiet({ slack: Math.max(0, Number(slackNumber.value) || 0) }),
  );

  const transfer = el('input', 'field field-lg');
  transfer.placeholder = '多个站用逗号分隔，如 郑州,武汉';
  transfer.addEventListener('input', () => patchQuiet({ transferText: transfer.value }));

  const radioNoLimit = radio('transfer-mode', !state.restrictTransfers && !state.mustPass);
  radioNoLimit.addEventListener('change', () =>
    patch({ restrictTransfers: false, mustPass: false }),
  );
  const radioRestrict = radio('transfer-mode', state.restrictTransfers);
  radioRestrict.addEventListener('change', () =>
    patch({ restrictTransfers: true, mustPass: false }),
  );
  const radioMustPass = radio('transfer-mode', state.mustPass);
  radioMustPass.addEventListener('change', () =>
    patch({ restrictTransfers: false, mustPass: true }),
  );

  const excludeNoHardSeat = checkbox(state.excludeNoHardSeat);
  excludeNoHardSeat.addEventListener('change', () =>
    patch({ excludeNoHardSeat: excludeNoHardSeat.checked }),
  );
  const excludeSoftOnly = checkbox(state.excludeSoftOnly);
  excludeSoftOnly.addEventListener('change', () =>
    patch({ excludeSoftOnly: excludeSoftOnly.checked }),
  );

  const seatBtn = button('编辑卧铺规则', 'btn');
  seatBtn.id = 'seat-rules-btn';
  seatBtn.addEventListener('click', onEditSeatRules);

  function checkLabel(input: HTMLInputElement, text: string): HTMLLabelElement {
    const node = el('label', 'field-label check');
    node.append(input, document.createTextNode(text));
    return node;
  }

  const rowChips = el('div', 'field-row');
  rowChips.append(chipCell);

  const rowBanned = el('div', 'field-row');
  const bannedCell = el('div', 'field-cell');
  bannedCell.append(el('span', 'field-label', '屏蔽车次'), banned);
  const slackCell = el('div', 'field-cell');
  slackCell.append(el('span', 'field-label', '可少等 N 分钟'), slackNumber);
  rowBanned.append(
    bannedCell,
    el('div', 'field-cell field-cell-check', undefined),
  );
  const slackCheckCell = rowBanned.lastElementChild as HTMLElement;
  slackCheckCell.append(slackLabel);
  rowBanned.append(slackCell, el('span', 'field-label field-note', '（0 = 严格按最小换乘）'));

  const transferCell = el('div', 'field-cell field-cell-transfer');
  transferCell.append(el('span', 'field-label', '中转站'), transfer);
  const rowTransfer = el('div', 'field-row');
  rowTransfer.append(
    transferCell,
    wrapCheck(radioNoLimit, '不限制'),
    wrapCheck(radioRestrict, '只在这些站换乘'),
    wrapCheck(radioMustPass, '必须经过这些站'),
  );

  const rowSeat = el('div', 'field-row');
  rowSeat.append(
    wrapCheck(excludeNoHardSeat, '排除没有硬座'),
    wrapCheck(excludeSoftOnly, '排除全软卧'),
    seatBtn,
  );

  body.append(rowChips, rowBanned, rowTransfer, rowSeat);
  root.append(head, body);

  function render(): void {
    const selected = new Set(state.types.split('').filter(Boolean));
    unlimited.classList.toggle('is-on', selected.size === 0);
    for (const [type, chip] of chips) chip.classList.toggle('is-on', selected.has(type));
    setValue(banned, state.banned);
    setChecked(slackCheck, state.slack > 0);
    setValue(slackNumber, String(state.slack));
    setValue(transfer, state.transferText);
    radioNoLimit.checked = !state.restrictTransfers && !state.mustPass;
    radioRestrict.checked = state.restrictTransfers;
    radioMustPass.checked = state.mustPass;
    setChecked(excludeNoHardSeat, state.excludeNoHardSeat);
    setChecked(excludeSoftOnly, state.excludeSoftOnly);

    let activeCount = 0;
    const typeSignature = [...selected].sort().join('');
    const defaultTypeSignature = DEFAULT_TYPES.split('').sort().join('');
    if (typeSignature !== defaultTypeSignature) activeCount++;
    if (state.banned.trim()) activeCount++;
    if (state.slack !== DEFAULT_SLACK) activeCount++;
    if (state.transferText.trim()) activeCount++;
    if (state.restrictTransfers || state.mustPass) activeCount++;
    if (state.excludeNoHardSeat) activeCount++;
    if (state.excludeSoftOnly) activeCount++;
    count.textContent = activeCount > 0 ? `${activeCount} 项已启用` : '默认';
    count.classList.toggle('is-on', activeCount > 0);
  }

  return { root, render };
}

function radio(name: string, checked: boolean): HTMLInputElement {
  const input = el('input');
  input.type = 'radio';
  input.name = name;
  input.checked = checked;
  return input;
}

function wrapCheck(input: HTMLInputElement, text: string): HTMLElement {
  const cell = el('div', 'field-cell field-cell-check');
  const label = el('label', 'field-label check');
  label.append(input, document.createTextNode(text));
  cell.append(label);
  return cell;
}
