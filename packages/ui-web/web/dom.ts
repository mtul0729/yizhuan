/** 原生 DOM 小工具：建节点、批量替换、格式化数字。 */
export type Child = Node | string | null | undefined | false;

export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  cls?: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text !== undefined) node.textContent = text;
  return node;
}

function materialize(children: Child[]): Array<Node | string> {
  return children.filter(
    (child): child is Node | string => child !== null && child !== undefined && child !== false,
  );
}

export function add(parent: Element, ...children: Child[]): void {
  parent.append(...materialize(children));
}

export function clear(parent: Element, ...children: Child[]): void {
  parent.replaceChildren(...materialize(children));
}

export function label(text: string, cls = 'field-label'): HTMLLabelElement {
  const node = el('label', cls, text);
  return node;
}

export function numberInput(
  value: number,
  min: number,
  max: number,
  cls = 'field field-sm',
): HTMLInputElement {
  const input = el('input', cls);
  input.type = 'number';
  input.min = String(min);
  input.max = String(max);
  input.value = String(value);
  return input;
}

export function timeInput(value: string, cls = 'field field-sm'): HTMLInputElement {
  const input = el('input', cls);
  input.type = 'time';
  input.value = value;
  return input;
}

export function dateInput(value: string, cls = 'field field-date'): HTMLInputElement {
  const input = el('input', cls);
  input.type = 'date';
  input.value = value;
  return input;
}

export function checkbox(checked: boolean): HTMLInputElement {
  const input = el('input');
  input.type = 'checkbox';
  input.checked = checked;
  return input;
}

export function formatCount(value: number | undefined | null): string {
  if (value === undefined || value === null) return '—';
  return value.toLocaleString('zh-CN');
}

/** 只在元素未聚焦时回写值，避免重绘抢走光标。 */
export function setValue(input: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  if (document.activeElement === input) return;
  if (input.value !== value) input.value = value;
}

export function setChecked(input: HTMLInputElement, checked: boolean): void {
  if (input.checked !== checked) input.checked = checked;
}

export function setDisabled(
  input: HTMLButtonElement | HTMLInputElement | HTMLSelectElement,
  disabled: boolean,
): void {
  if (input.disabled !== disabled) input.disabled = disabled;
}

export function button(text: string, cls = 'btn'): HTMLButtonElement {
  const node = el('button', cls, text);
  node.type = 'button';
  return node;
}
