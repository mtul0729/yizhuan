/** 机器可读输出：把核心行程展示 DTO 转成稳定的纯数据 JSON。 */
import type {
  JourneyLegLine,
  JourneyTightTransfer,
  JourneyView,
  JourneyViewLine,
} from '@train-transfer/core';

export interface LegJson {
  train: string;
  serviceDate: string;
  from: string;
  to: string;
  depart: string;
  arrive: string;
  departMinutes: number;
  arriveMinutes: number;
  durationMinutes: number;
  fromPlatform: string;
  toPlatform: string;
}

export interface CityLegJson {
  from: string;
  to: string;
  start: string;
  end: string;
  minutes: number;
}

export interface PlanJson {
  summary: string;
  depart: string;
  arrive: string;
  duration: string;
  durationMinutes: number;
  transfers: number;
  highSpeedLegs: number;
  legs: LegJson[];
  cityLegs: CityLegJson[];
  sequence: Array<{ kind: 'train'; index: number } | { kind: 'city'; index: number }>;
  tight: JourneyTightTransfer | null;
}

function legJson(line: JourneyLegLine): LegJson {
  return {
    train: line.trainCode,
    serviceDate: line.serviceDate,
    from: line.fromStation,
    to: line.toStation,
    depart: line.departText,
    arrive: line.arriveText,
    departMinutes: line.departMinutes,
    arriveMinutes: line.arriveMinutes,
    durationMinutes: line.durationMinutes,
    fromPlatform: line.fromPlatform,
    toPlatform: line.toPlatform,
  };
}

function cityLegJson(line: Extract<JourneyViewLine, { kind: 'city' }>): CityLegJson {
  return {
    from: line.fromStation,
    to: line.toStation,
    start: line.startText,
    end: line.endText,
    minutes: line.minutes,
  };
}

export function planJson(view: JourneyView): PlanJson {
  const legs = view.lines
    .filter((line): line is JourneyLegLine => line.kind === 'leg')
    .map(legJson);
  const cityLegs = view.lines
    .filter((line): line is Extract<JourneyViewLine, { kind: 'city' }> => line.kind === 'city')
    .map(cityLegJson);
  let trainIndex = 0;
  let cityIndex = 0;
  const sequence: PlanJson['sequence'] = [];
  for (const line of view.lines) {
    if (line.kind === 'leg') sequence.push({ kind: 'train', index: trainIndex++ });
    else if (line.kind === 'city') sequence.push({ kind: 'city', index: cityIndex++ });
  }
  return {
    summary: view.header.text,
    depart: view.departText,
    arrive: view.arriveText,
    duration: view.header.durationText,
    durationMinutes: view.durationMinutes,
    transfers: view.transferCount,
    highSpeedLegs: view.highSpeedLegs,
    legs,
    cityLegs,
    sequence,
    tight: view.tight,
  };
}

export function plansJson(views: JourneyView[]): PlanJson[] {
  return views.map(planJson);
}
