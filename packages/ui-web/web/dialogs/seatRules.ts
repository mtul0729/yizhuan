/** 普速卧铺规则编辑：黑名单 > 白名单 > 前缀，保存后下次搜索生效。 */
import { api } from '../api/client';
import { button, clear, el } from '../dom';
import { addLog } from '../state';

const TEMPLATE = [
  '# 全卧铺前缀=Z,Y,K3,K4,K5,K9',
  '# 全卧铺白名单=',
  '# 全卧铺黑名单=',
  '# 全软卧=',
].join('\r\n');

export interface SeatRulesDialogHandle {
  open(): void;
}

export function createSeatRulesDialog(): SeatRulesDialogHandle {
  const dialog = el('dialog', 'dialog');
  dialog.setAttribute('aria-label', '编辑卧铺规则');
  const body = el('div', 'dialog-body');
  const title = el('h3', 'dialog-title', '编辑普速卧铺规则');
  const notice = el(
    'div',
    'notice-bar',
    '判定顺序：全卧铺黑名单 > 白名单 > 前缀；车次用逗号分隔。',
  );
  const textarea = el('textarea', 'field rules-textarea');
  textarea.value = TEMPLATE;
  const message = el('div', 'notice-bar dialog-message');
  message.hidden = true;
  const actions = el('div', 'dialog-actions');
  const saveBtn = button('保存', 'btn btn-primary');
  const closeBtn = button('关闭', 'btn');
  actions.append(saveBtn, closeBtn);
  body.append(title, notice, textarea, message, actions);
  dialog.append(body);
  document.body.append(dialog);

  function setMessage(text: string): void {
    message.textContent = text;
    message.hidden = !text;
  }

  async function load(): Promise<void> {
    setMessage('');
    try {
      const result = await api.loadSeatRules();
      textarea.value = result.text || TEMPLATE;
    } catch (error) {
      setMessage(error instanceof Error ? error.message : String(error));
    }
  }

  async function save(): Promise<void> {
    try {
      await api.saveSeatRules(textarea.value);
      setMessage('规则已保存，下一次搜索会自动重新读取。');
      addLog('卧铺规则已保存。');
    } catch (error) {
      setMessage('保存失败：' + (error instanceof Error ? error.message : String(error)));
    }
  }

  saveBtn.addEventListener('click', () => void save());
  closeBtn.addEventListener('click', () => dialog.close());

  return {
    open(): void {
      void load();
      if (!dialog.open) dialog.showModal();
    },
  };
}

/** 测试和调试时清理 dialog 内容用；正常页面不需要。 */
export function clearDialog(dialog: HTMLDialogElement): void {
  clear(dialog);
}
