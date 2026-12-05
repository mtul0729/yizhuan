/** 行程展示 DTO：文本、DOM、CLI JSON 共用的唯一推导结果。 */
import type { TimetableData } from './timetable';
import type { CityLinkSource, Journey, Leg } from './types';
import { isCityLeg, isLeg } from './types';
import { formatDuration, formatHmWithDay } from './text';
import textSpec from './journeyText.json';

function renderText(template: string, fields: Record<string, string>): string {
  return template.replace(/\{(\w+)\}/g, (match, key: string) => fields[key] ?? match);
}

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

export interface JourneyViewOptions {
  index?: number;
  baseDay?: number;
  tight?: JourneyTightTransfer | null;
}

function stationName(data: TimetableData, id: number): string {
  const station = data.get(id);
  return station ? station.name : String(id);
}

function legLine(leg: Leg, data: TimetableData, baseDay: number): JourneyLegLine {
  const durationMinutes = leg.arrAbs - leg.depAbs;
  return {
    kind: 'leg',
    trainCode: leg.code,
    serviceDate: leg.serviceDate,
    fromStation: stationName(data, leg.fromStation),
    toStation: stationName(data, leg.toStation),
    departMinutes: leg.depAbs,
    arriveMinutes: leg.arrAbs,
    departText: formatHmWithDay(leg.depAbs, baseDay),
    arriveText: formatHmWithDay(leg.arrAbs, baseDay),
    durationMinutes,
    durationText: formatDuration(durationMinutes),
    fromPlatform: data.getPlatform(leg.code, leg.fromStation),
    toPlatform: data.getPlatform(leg.code, leg.toStation),
  };
}

export function journeyHeaderText(
  durationText: string,
  spanDays: number,
  transferCount: number,
  highSpeedLegs: number,
  cityLegCount: number,
  rideText: string,
): string {
  const spanDaysText = spanDays > 0
    ? renderText(textSpec.header.spanDays, { spanDays: String(spanDays) })
    : '';
  const highSpeedText = highSpeedLegs > 0
    ? renderText(textSpec.header.highSpeed, { highSpeedLegs: String(highSpeedLegs) })
    : '';
  const cityLegsText = cityLegCount > 0
    ? renderText(textSpec.header.cityLegs, { cityLegCount: String(cityLegCount) })
    : '';
  return renderText(textSpec.header.base, {
    durationText,
    spanDays: spanDaysText,
    transferCount: String(transferCount),
    highSpeed: highSpeedText,
    cityLegs: cityLegsText,
    rideText,
  });
}

/** 从核心 Journey 生成纯数据展示 DTO，不保留任何原型方法。 */
export function buildJourneyView(
  journey: Journey,
  data: TimetableData,
  options: JourneyViewOptions = {},
): JourneyView {
  const baseDay = options.baseDay === undefined
    ? Math.floor(journey.firstDep / 1440)
    : options.baseDay;
  const durationMinutes = journey.arrival - journey.firstDep;
  const durationText = formatDuration(durationMinutes);
  const transferCount = journey.legs.length <= 0 ? 0 : journey.legs.length - 1;
  const spanDays = Math.floor(journey.arrival / 1440) - baseDay;
  let rideMinutes = 0;
  for (let i = 0; i < journey.legs.length; i++) {
    rideMinutes += journey.legs[i].arrAbs - journey.legs[i].depAbs;
  }
  const rideText = formatDuration(rideMinutes);
  const headerText = journeyHeaderText(
    durationText,
    spanDays,
    transferCount,
    journey.highSpeedLegs,
    journey.cityLegs.length,
    rideText,
  );

  const lines: JourneyViewLine[] = [];
  let previousLeg: Leg | null = null;
  for (let i = 0; i < journey.sequence.length; i++) {
    const item = journey.sequence[i];
    if (isLeg(item)) {
      if (previousLeg !== null) {
        const wait = item.depAbs - previousLeg.arrAbs;
        if (wait > 0) lines.push({ kind: 'wait', minutes: wait });
      }
      lines.push(legLine(item, data, baseDay));
      previousLeg = item;
    } else if (isCityLeg(item)) {
      lines.push({
        kind: 'city',
        fromStation: stationName(data, item.fromStation),
        toStation: stationName(data, item.toStation),
        startMinutes: item.startAbs,
        endMinutes: item.endAbs,
        startText: formatHmWithDay(item.startAbs, baseDay),
        endText: formatHmWithDay(item.endAbs, baseDay),
        minutes: item.minutes,
        source: item.source,
      });
    }
  }

  let lastStation = journey.legs.length > 0
    ? journey.legs[journey.legs.length - 1].toStation
    : -1;
  if (journey.sequence.length > 0) {
    const last = journey.sequence[journey.sequence.length - 1];
    if (isCityLeg(last)) lastStation = last.toStation;
  }
  lines.push({
    kind: 'arrive',
    station: stationName(data, lastStation),
    arriveMinutes: journey.arrival,
    arriveText: formatHmWithDay(journey.arrival, baseDay),
  });

  return {
    index: options.index === undefined ? 1 : options.index,
    signature: journey.signature(),
    header: {
      text: headerText,
      durationMinutes,
      durationText,
      spanDays,
      transferCount,
      highSpeedLegs: journey.highSpeedLegs,
      cityLegCount: journey.cityLegs.length,
      rideMinutes,
      rideText,
    },
    lines,
    firstDep: journey.firstDep,
    arrival: journey.arrival,
    departText: formatHmWithDay(journey.firstDep, baseDay),
    arriveText: formatHmWithDay(journey.arrival, baseDay),
    durationMinutes,
    transferCount,
    highSpeedLegs: journey.highSpeedLegs,
    tight: options.tight || null,
  };
}

/** 单行文本适配器；DOM 适配器复用同一组字段，但自行组织节点。 */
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
  options: { index?: boolean } = {},
): string {
  let text = options.index
    ? renderText(textSpec.view.indexPrefix, { index: String(view.index) })
    : '';
  text += renderText(textSpec.view.headerLine, { header: view.header.text });
  if (view.tight) {
    text += renderText(textSpec.view.tightLine, { tight: journeyTightTransferText(view.tight) });
  }
  for (let i = 0; i < view.lines.length; i++) {
    text += renderText(textSpec.view.line, { line: journeyViewLineText(view.lines[i]) });
  }
  return text;
}
