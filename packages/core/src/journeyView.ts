/** 行程展示 DTO；推导与渲染由 Rust 核心和 Web 展示层负责。 */
import type { CityLinkSource } from './types';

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

