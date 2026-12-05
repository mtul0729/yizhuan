/** 数据更新/设置页：更新面板 + 手动补站 / 卧铺规则弹窗。 */
import { createNoticeBar } from '../components/noticeBar';
import { createUpdatePanel } from '../components/updatePanel';
import { createManualStopDialog } from '../dialogs/manualStop';
import { createSeatRulesDialog } from '../dialogs/seatRules';
import { el } from '../dom';
import { state } from '../state';
import type { ViewHandle } from './search';

export function createDataView(): ViewHandle {
  const root = el('div', 'view view-data');
  const manualStop = createManualStopDialog();
  const seatRules = createSeatRulesDialog();
  const notice = createNoticeBar();
  const panel = createUpdatePanel({
    openManualStops: () => manualStop.open(),
    openSeatRules: () => seatRules.open(),
  });

  root.append(notice.root, panel.root);

  function render(): void {
    notice.render('', state.error);
    panel.render();
  }

  return { root, render };
}
