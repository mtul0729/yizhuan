/** 站名输入：自动补全 + 历史 + 中文输入法组合处理。 */
import { clear, el, setValue } from '../dom';
import { patch, patchQuiet, state } from '../state';

export interface StationHandle {
  root: HTMLElement;
  sync(): void;
}

interface Candidate {
  value: string;
  label: string;
  kind: 'station' | 'city';
  stations?: string[];
}

export function createStationInput(
  side: 'from' | 'to',
  onEnter: () => void,
  options: { allowCity?: boolean } = {},
): StationHandle {
  const isFrom = side === 'from';
  const allowCity = options.allowCity === true;
  const cityField = isFrom ? 'fromCity' : 'toCity';
  const root = el('div', 'station-wrap');
  const caption = el(
    'label',
    'field-label',
    isFrom
      ? allowCity
        ? '出发站 / 城市'
        : '出发站'
      : allowCity
        ? '目的站 / 城市'
        : '目的站',
  );
  caption.htmlFor = 'station-' + side;
  const input = el('input', 'field station-input');
  input.id = caption.htmlFor;
  input.autocomplete = 'off';
  input.spellcheck = false;
  input.placeholder = allowCity
    ? isFrom
      ? '如：石家庄或上海（城市）'
      : '如：北京朝阳或北京（城市）'
    : isFrom
      ? '如：石家庄'
      : '如：北京朝阳';
  const pop = el('div', 'station-pop');
  pop.hidden = true;

  let open = false;
  let active = 0;
  let composing = false;

  function history(): string[] {
    return isFrom ? state.fromHistory : state.toHistory;
  }

  function candidates(): Candidate[] {
    const text = input.value.trim();
    if (!text) return [];
    const lower = text.toLowerCase();
    const matched: Candidate[] = [];
    if (allowCity) {
      for (const city of state.cities) {
        if (matched.length >= 15) break;
        if (city.name.toLowerCase().indexOf(lower) < 0) continue;
        matched.push({
          value: city.name,
          label: city.name + '（城市）',
          kind: 'city',
          stations: city.stations,
        });
      }
    }
    const cityNames = new Set(allowCity ? state.cities.map((city) => city.name) : []);
    for (const name of state.stations) {
      if (matched.length >= 15) break;
      if (name.toLowerCase().indexOf(lower) < 0) continue;
      matched.push({
        value: name,
        label: cityNames.has(name) ? name + '（车站）' : name,
        kind: 'station',
      });
    }
    if (matched.length === 0 && history().indexOf(text) >= 0) {
      matched.push({ value: text, label: text, kind: 'station' });
    }
    return matched;
  }

  function renderPop(): void {
    const items = candidates();
    if (!open || items.length === 0) {
      pop.hidden = true;
      clear(pop);
      return;
    }
    if (active >= items.length) active = items.length - 1;
    if (active < 0) active = 0;
    const nodes = items.map((item, index) => {
      const node = el(
        'button',
        'station-item' + (index === active ? ' is-active' : ''),
        item.label,
      );
      node.type = 'button';
      node.addEventListener('mousedown', (event) => event.preventDefault());
      node.addEventListener('click', () => choose(item));
      return node;
    });
    clear(pop, ...nodes);
    pop.hidden = false;
  }

  function choose(item: Candidate): void {
    input.value = item.value;
    if (item.kind === 'city') {
      const primary = item.stations?.[0] || item.value;
      patch({
        [side]: primary,
        [cityField]: item.value,
        ...(isFrom
          ? { includeSameCityAtStart: true }
          : { includeSameCityAtDestination: true }),
      });
    } else {
      patchQuiet({
        [side]: item.value,
        [cityField]: '',
      } as Partial<typeof state>);
    }
    open = false;
    active = 0;
    renderPop();
  }

  function syncDomValue(): void {
    const shown = allowCity && state[cityField] ? state[cityField] : state[side];
    if (input.value !== shown) {
      patchQuiet({
        [side]: input.value,
        [cityField]: '',
      } as Partial<typeof state>);
    }
  }

  input.addEventListener('input', () => {
    patchQuiet({
      [side]: input.value,
      [cityField]: '',
    } as Partial<typeof state>);
    if (!composing) open = input.value.trim().length > 0;
    active = 0;
    renderPop();
  });

  input.addEventListener('compositionstart', () => {
    composing = true;
  });

  input.addEventListener('compositionend', () => {
    composing = false;
    syncDomValue();
    open = input.value.trim().length > 0;
    active = 0;
    renderPop();
  });

  input.addEventListener('keydown', (event) => {
    if (composing) return;
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      open = true;
      active = Math.min(active + 1, candidates().length - 1);
      renderPop();
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      active = Math.max(active - 1, 0);
      renderPop();
    } else if (event.key === 'Enter') {
      const items = candidates();
      if (open && items.length > 0 && items[active]) {
        choose(items[active]!);
      } else {
        open = false;
        renderPop();
        onEnter();
      }
    } else if (event.key === 'Escape') {
      open = false;
      renderPop();
    }
  });

  input.addEventListener('blur', () => {
    syncDomValue();
    window.setTimeout(() => {
      open = false;
      renderPop();
    }, 180);
  });

  root.append(caption, input, pop);

  return {
    root,
    sync(): void {
      setValue(input, allowCity && state[cityField] ? state[cityField] : state[side]);
      if (open) renderPop();
    },
  };
}
