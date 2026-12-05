/** 橙色提示与红色错误：同一块区域按顺序渲染，空的时候整体隐藏。 */
import { clear, el } from '../dom';

export interface NoticeBarHandle {
  root: HTMLElement;
  render(notice?: string, error?: string, warnings?: string[]): void;
}

export function createNoticeBar(): NoticeBarHandle {
  const root = el('div', 'notice-stack');
  root.hidden = true;

  function render(notice = '', error = '', warnings: string[] = []): void {
    const items = [error, notice, ...warnings].filter(
      (item): item is string => Boolean(item && item.trim()),
    );
    if (items.length === 0) {
      root.hidden = true;
      clear(root);
      return;
    }
    root.hidden = false;
    clear(
      root,
      ...items.map((text, index) =>
        el('div', 'notice-bar' + (index === 0 && error ? ' is-error' : ''), text),
      ),
    );
  }

  return { root, render };
}
