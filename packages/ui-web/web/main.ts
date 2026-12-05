/** 应用入口：静态壳 + 两视图 + 订阅重绘，并保留桌面冒烟测试 API。 */
import {
  copyResult,
  initializeApp,
  runSearch,
} from './actions';
import { journeyViewLineText } from './present/journeyText';
import { el } from './dom';
import { createAccountDialog } from './dialogs/account';
import { state, subscribe, setTab, type TabKey } from './state';
import { createDataView } from './views/data';
import { createSearchView } from './views/search';

const TABS: Array<{ key: TabKey; label: string }> = [
  { key: 'search', label: '换乘查询' },
  { key: 'data', label: '数据更新/设置' },
];

interface SmokeApi {
  ready: () => Promise<boolean>;
  info: () => Promise<Record<string, unknown>>;
  query: (from: string, to: string) => Promise<Record<string, unknown>>;
  copy: () => Promise<boolean>;
}

declare global {
  interface Window {
    __trainSmoke?: SmokeApi;
  }
}

function mount(): void {
  const shell = el('div', 'app-shell');
  const header = el('header', 'app-header');
  const brand = el('div', 'app-brand');
  const mark = el('span', 'brand-mark', '驿');
  mark.setAttribute('aria-hidden', 'true');
  const brandCopy = el('div', 'brand-copy');
  brandCopy.append(
    el('div', 'app-title', '驿转'),
    el('div', 'brand-subtitle', '列车中转查询 · 本机服务'),
  );
  brand.append(mark, brandCopy);

  const nav = el('nav', 'app-tabs');
  nav.setAttribute('aria-label', '主导航');

  const meta = el('div', 'app-meta');
  const accountBtn = el('button', 'account-button', '账号');
  accountBtn.type = 'button';
  const accountDialog = createAccountDialog();
  accountBtn.addEventListener('click', () => accountDialog.open());
  const metaTrain = el('span', 'meta-value', '—');
  const metaStation = el('span', 'meta-value', '—');
  const metaDate = el('span', 'meta-value', '—');
  const metaItems: Array<[string, HTMLElement]> = [
    ['车次', metaTrain],
    ['站数', metaStation],
    ['开行日期', metaDate],
  ];
  for (const [label, value] of metaItems) {
    const item = el('div', 'app-meta-item');
    item.append(el('span', 'meta-label', label), value);
    meta.append(item);
  }
  meta.append(accountBtn);

  const tabButtons = new Map<TabKey, HTMLButtonElement>();
  for (const item of TABS) {
    const button = el('button', 'app-tab', item.label);
    button.type = 'button';
    button.addEventListener('click', () => setTab(item.key));
    tabButtons.set(item.key, button);
    nav.append(button);
  }
  header.append(brand, nav, meta);

  const main = el('main', 'app-main');
  const search = createSearchView();
  const data = createDataView();
  main.append(search.root, data.root);
  shell.append(header, main);

  const host = document.getElementById('root') || document.body;
  host.replaceChildren(shell);

  function render(): void {
    for (const [key, button] of tabButtons) {
      const active = key === state.tab;
      button.classList.toggle('is-active', active);
      if (active) button.setAttribute('aria-current', 'page');
      else button.removeAttribute('aria-current');
    }
    const info = state.dataInfo;
    metaTrain.textContent = info ? String(info.trainCount) : '—';
    metaStation.textContent = info ? String(info.stationCount) : '—';
    metaDate.textContent = info?.serviceDate || '—';
    accountBtn.hidden = state.capabilities.canAccount !== true;

    search.root.hidden = state.tab !== 'search';
    data.root.hidden = state.tab !== 'data';
    if (state.tab === 'search') search.render();
    else data.render();
  }

  subscribe(render);
  render();
  void initializeApp();
}

const api: SmokeApi = {
  ready: async () => {
    await initializeApp();
    return state.initialized;
  },
  info: async () => {
    await initializeApp();
    return {
      dataInfo: state.dataInfo,
      stationCount: state.stations.length,
      hasShiJiaZhuang: state.stations.indexOf('石家庄') >= 0,
      hasBeiJingChaoYang: state.stations.indexOf('北京朝阳') >= 0,
      error: state.error,
    };
  },
  query: async (from, to) => {
    await initializeApp();
    const outcome = await runSearch({
      from,
      to,
      mode: 'normal',
      slack: 0,
      departDate: '',
    });
    if (!outcome) return { ok: false, error: state.error };
    const first = outcome.views.length > 0 ? outcome.views[0] : null;
    const legLine = first?.lines.find((line) => line.kind === 'leg');
    const platforms = new Set<string>();
    for (const view of outcome.views) {
      for (const line of view.lines) {
        if (line.kind !== 'leg') continue;
        if (line.fromPlatform) platforms.add(line.trainCode + '\t' + line.fromStation);
        if (line.toPlatform) platforms.add(line.trainCode + '\t' + line.toStation);
      }
    }
    return {
      ok: true,
      count: outcome.views.length,
      modeTitle: outcome.modeTitle,
      firstHeader: first ? first.header.text : '',
      firstLegLine: legLine ? journeyViewLineText(legLine) : '',
      hasPlatform: platforms.size > 0,
      platformCount: platforms.size,
      textLength: outcome.text.length,
      stats: outcome.stats,
    };
  },
  copy: async () => copyResult(),
};

if (typeof window !== 'undefined') {
  window.__trainSmoke = api;
}

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', mount, { once: true });
} else {
  mount();
}

