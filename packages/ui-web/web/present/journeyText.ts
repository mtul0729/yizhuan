/** 行程文本格式化：文案模板与 Rust 侧共用 journeyText.json。 */
import type { CityLinkSource } from '@yizhuan/core';
import textSpec from '../../../core/src/journeyText.json';
import { addDaysIso } from '../../shared/dates';

export interface JourneyViewHeader {
  text: string;
  durationMinutes: number;
  durationText: string;
  spanDays: number;
  transferCount: number;
  highSpeedLegs: number;
  cityLegCount: number;
  rideMinutes: number;
  rideText: string;
}

export interface JourneyWaitLine {
  kind: 'wait';
  minutes: number;
}

export interface JourneyLegLine {
  kind: 'leg';
  trainCode: string;
  /** 该段列车的始发服务日；窗口模式下同号车按此区分。 */
  serviceDate: string;
  fromStation: string;
  toStation: string;
  departMinutes: number;
  arriveMinutes: number;
  departText: string;
  arriveText: string;
  durationMinutes: number;
  durationText: string;
  fromPlatform: string;
  toPlatform: string;
}

export interface JourneyCityLine {
  kind: 'city';
  fromStation: string;
  toStation: string;
  startMinutes: number;
  endMinutes: number;
  startText: string;
  endText: string;
  minutes: number;
  source?: CityLinkSource;
}

export interface JourneyArriveLine {
  kind: 'arrive';
  station: string;
  arriveMinutes: number;
  arriveText: string;
}

export type JourneyViewLine =
  | JourneyWaitLine
  | JourneyLegLine
  | JourneyCityLine
  | JourneyArriveLine;

export interface JourneyTightTransfer {
  gapMinutes: number;
  minTransferMinutes: number;
  savedMinutes: number;
}

export interface JourneyView {
  index: number;
  signature: string;
  header: JourneyViewHeader;
  lines: JourneyViewLine[];
  firstDep: number;
  arrival: number;
  departText: string;
  arriveText: string;
  durationMinutes: number;
  transferCount: number;
  highSpeedLegs: number;
  tight: JourneyTightTransfer | null;
}

function renderText(template: string, fields: Record<string, string>): string {
  return template.replace(/\{(\w+)\}/g, (match, key: string) => fields[key] ?? match);
}

export function journeyViewLineText(line: JourneyViewLine): string {
  if (line.kind === 'wait') {
    return renderText(textSpec.line.wait, { minutes: String(line.minutes) });
  }
  if (line.kind === 'city') {
    return renderText(textSpec.line.city, {
      fromStation: line.fromStation,
      toStation: line.toStation,
      minutes: String(line.minutes),
      sourceNote: line.source === 'official' ? textSpec.line.cityOfficialNote : '',
    });
  }
  if (line.kind === 'arrive') {
    return renderText(textSpec.line.arrive, {
      station: line.station,
      arriveText: line.arriveText,
    });
  }
  return renderText(textSpec.line.leg, {
    fromStation: line.fromStation,
    departText: line.departText,
    fromPlatformNote: line.fromPlatform
      ? renderText(textSpec.line.platformNote, { platform: line.fromPlatform })
      : '',
    toStation: line.toStation,
    arriveText: line.arriveText,
    toPlatformNote: line.toPlatform
      ? renderText(textSpec.line.platformNote, { platform: line.toPlatform })
      : '',
    trainCode: line.trainCode,
    durationText: line.durationText,
  });
}

export function journeyTightTransferText(tight: JourneyTightTransfer): string {
  return renderText(textSpec.tight, {
    gapMinutes: String(tight.gapMinutes),
    savedMinutes: String(tight.savedMinutes),
  });
}

export function journeyViewText(
  view: JourneyView,
  options: { index?: boolean; travelDate?: string } = {},
): string {
  let text = options.index
    ? renderText(textSpec.view.indexPrefix, { index: String(view.index) })
    : '';
  const travelDate = options.travelDate || '';
  if (travelDate) {
    text += `乘车日期：${travelDate}\r\n`;
  }
  text += renderText(textSpec.view.headerLine, { header: view.header.text });
  if (view.tight) {
    text += renderText(textSpec.view.tightLine, { tight: journeyTightTransferText(view.tight) });
  }
  const crossDay = view.lines.some((line) => {
    if (line.kind !== 'leg' || !travelDate) return false;
    return legTravelDate(line, travelDate) !== travelDate;
  });
  for (let i = 0; i < view.lines.length; i++) {
    const line = view.lines[i];
    let lineText = journeyViewLineText(line);
    if (crossDay && line.kind === 'leg') {
      const date = legTravelDate(line, travelDate);
      if (date) lineText += ` 〔乘车日 ${date}〕`;
    }
    text += renderText(textSpec.view.line, { line: lineText });
  }
  return text;
}

/** 该段实际乘车日：查询乘车日按出发日偏移；不读时刻表基线 serviceDate。 */
export function legTravelDate(line: JourneyLegLine, travelDate: string): string {
  return addDaysIso(travelDate, Math.floor(line.departMinutes / 1440));
}
