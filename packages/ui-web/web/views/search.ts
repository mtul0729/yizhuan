/** 换乘查询页：参数 + 过滤 + 结果。 */
import { copyResult, runSearch } from '../actions';
import { createFilterPanel } from '../components/filterPanel';
import { createNoticeBar } from '../components/noticeBar';
import { createResultList } from '../components/resultList';
import { createSearchParams } from '../components/searchParams';
import { createSeatRulesDialog } from '../dialogs/seatRules';
import { el } from '../dom';
import { emptyDiagnoses } from '../emptyDiagnoses';
import { patch, patchQuiet, state } from '../state';

export interface ViewHandle {
  root: HTMLElement;
  render(): void;
}

export function createSearchView(): ViewHandle {
  const root = el('div', 'view view-search');
  const seatRules = createSeatRulesDialog();

  const params = createSearchParams({
    run: () => void runSearch(),
    example: () => {
      patchQuiet({ from: '石家庄', to: '北京朝阳' });
      void runSearch();
    },
    copy: () => void copyResult(),
    openFolder: () => {
      patch({ error: '请在本机文件管理器打开：' + (state.dataInfo?.paths.dataDir || '') });
    },
  });
  const filter = createFilterPanel(() => seatRules.open());
  const notice = createNoticeBar();
  const resultList = createResultList({
    onError: (message) => patch({ error: message }),
    travelDate: () => state.departDate,
    onlineEnabled: () => state.capabilities.canOnline ?? state.capabilities.canNetwork,
  });
  const dateTabs = el('div', 'date-compare-tabs');
  const diagnosis = el('div', 'panel empty-diagnosis');
  const empty = el(
    'div',
    'panel empty-hint',
    '填写出发站与目的站后点“搜索中转方案”，或点“示例”直接查看 石家庄 → 北京朝阳 的结果。',
  );

  resultList.root.hidden = true;
  diagnosis.hidden = true;
  root.append(
    params.root,
    filter.root,
    notice.root,
    dateTabs,
    resultList.root,
    diagnosis,
    empty,
  );

  let lastOutcome: unknown = null;

  function render(): void {
    params.render();
    filter.render();
    notice.render(state.notice, state.error);

    const outcome = state.outcome;
    dateTabs.replaceChildren();
    dateTabs.hidden = state.dateOutcomes.length <= 1;
    if (!dateTabs.hidden) {
      for (const item of state.dateOutcomes) {
        const tab = el('button', 'date-compare-tab');
        tab.type = 'button';
        const count = item.outcome?.journeys.length ?? 0;
        tab.textContent =
          item.label + ' ' + item.date + ' · ' + (item.error ? '查询失败' : count + ' 条');
        const active = Boolean(item.outcome) && item.outcome === outcome;
        tab.classList.toggle('is-on', active);
        tab.setAttribute('aria-pressed', String(active));
        tab.disabled = !item.outcome;
        tab.addEventListener('click', () => {
          if (!item.outcome) return;
          patch({ outcome: item.outcome, error: '', notice: '' });
        });
        dateTabs.append(tab);
      }
    }
    resultList.root.hidden = !outcome;
    const noJourneys = Boolean(outcome) && (outcome?.journeys.length ?? 0) === 0;
    diagnosis.hidden = !noJourneys;
    if (noJourneys) {
      const list = el('ul');
      for (const hint of emptyDiagnoses(state)) {
        list.append(el('li', undefined, hint));
      }
      diagnosis.replaceChildren(
        el('div', 'empty-diagnosis-title', '没有方案，可以这样排查：'),
        list,
      );
    } else {
      diagnosis.replaceChildren();
    }
    empty.hidden = Boolean(outcome) || state.loading;

    if (outcome) {
      if (outcome !== lastOutcome) {
        resultList.render(outcome);
        lastOutcome = outcome;
      }
    } else {
      lastOutcome = null;
    }
  }

  return { root, render };
}
