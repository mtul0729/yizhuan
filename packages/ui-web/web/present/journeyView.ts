/** 行程展示 DTO 的 DOM 适配器：只组织节点，不推导行程事实。 */
import type { JourneyView, JourneyViewLine } from '@train-transfer/core';
import { journeyViewLineText, journeyTightTransferText } from '@train-transfer/core';
import { el } from '../dom';

function legEndpoint(
  time: string,
  station: string,
  platform: string,
  arrival: boolean,
): HTMLElement {
  const node = el('div', 'leg-endpoint' + (arrival ? ' is-arrival' : ''));
  node.append(el('time', 'leg-time', time));
  const place = el('div', 'leg-place');
  place.append(el('span', 'leg-station', station));
  if (platform) {
    place.append(el('span', 'leg-platform', platform.includes('站台') ? platform : platform + ' 站台'));
  }
  node.append(place);
  return node;
}

export function lineNode(line: JourneyViewLine): HTMLElement {
  if (line.kind === 'leg') {
    const node = el('div', 'result-line is-leg');
    const track = el('div', 'leg-track');
    track.append(
      el('span', 'train-code', line.trainCode),
      el('span', 'leg-duration', line.durationText),
    );
    node.append(
      legEndpoint(line.departText, line.fromStation, line.fromPlatform, false),
      track,
      legEndpoint(line.arriveText, line.toStation, line.toPlatform, true),
    );
    return node;
  }

  const node = el(
    'div',
    'result-line' +
      (line.kind === 'wait' ? ' is-wait' : '') +
      (line.kind === 'city' ? ' is-city' : '') +
      (line.kind === 'arrive' ? ' is-arrive' : ''),
  );
  node.textContent = journeyViewLineText(line);
  return node;
}

export function viewBodyNodes(view: JourneyView): HTMLElement[] {
  return view.lines.map(lineNode);
}

export function tightTagText(view: JourneyView): string {
  return view.tight ? journeyTightTransferText(view.tight) : '';
}
