import type { SeatRules } from './seatRules';
import type { JourneyView } from './journeyView';

/** 同城接驳边的时间来源：本地核实表、12306 官方兜底、前缀距离估算。 */
export type CityLinkSource = 'local' | 'official' | 'auto';

/** 同城接驳边。to 为目标站整数 ID，minutes 为接驳耗时。 */
export interface CityLink {
  to: number;
  minutes: number;
  source?: CityLinkSource;
  /** 来源优先级；运行时由 CityLinkBuilder 填充。 */
  sourcePriority?: number;
  /** 本次载入 / 推导时间，ISO 字符串。 */
  checkedAt?: string;
  /** 生成该接驳边时的数据版本。 */
  dataVersion?: string;
}

/** 车站。坐标为 WGS84 经纬度，HasCoord 决定是否参与自动同城距离判定。 */
export class Station {
  id: number = -1;
  name: string = '';
  lon: number = 0;
  lat: number = 0;
  hasCoord: boolean = false;
  links: CityLink[] = [];
}

/** 一趟车：三列等长数组（站 ID、到达绝对分钟、出发绝对分钟）。 */
export class Train {
  code: string = '';
  typeChar: string = 'N';
  stopStation: Int32Array = new Int32Array(0);
  arr: Int32Array = new Int32Array(0);
  dep: Int32Array = new Int32Array(0);
  numberValue: number = Number.MAX_SAFE_INTEGER;
  tail: string = '';
  groupId: number = 0;
  /** 始发日（12306 的开行日期），YYYY-MM-DD；单份旧快照可能为空。 */
  serviceDate: string = '';
  /** 查询期车次实例键：`service_date:显示车次号`。 */
  scheduleKey: string = '';
  /** 12306 内部车次号；快照带 `@train_no` 时才有。 */
  trainNo: string = '';
  /** 路路通停运记录标记；在线核验时由 12306 结果覆盖，离线查询直接排除。 */
  cancelled: boolean = false;

  constructor(code: string = '', typeChar: string = 'N') {
    this.code = code;
    this.typeChar = typeChar;
  }

  stopCount(): number {
    return this.stopStation ? this.stopStation.length : 0;
  }
}

/** 搜索参数。AllowedTypes 为空表示不限车型。 */
export class SearchOptions {
  maxTransfers: number = 3;
  minTransferMinutes: number = 15;
  allowedTypes: Set<string> = new Set<string>();
  banned: string[] = [];
  /** 按服务日屏蔽的稳定键：`service_date:base_train_code`。 */
  bannedSchedules: Set<string> = new Set<string>();
  departEarliest: number = 0;
  departLatest: number = 1439;
  arriveEarliest: number = 0;
  arriveLatest: number = 1439;
  /** 勾选后 arriveLatest 只匹配出发当天；未勾次日时使用。 */
  arriveSameDay: boolean = false;
  /** 勾选后 arriveLatest 表示"次日该时刻"，截止按绝对分钟 1440+arriveLatest 计算。 */
  arriveNextDay: boolean = false;
  maxArrivalDays: number = 3;
  topK: number = 18;
  includeSameCityAtStart: boolean = false;
  /** 目的城市接受任一车站；不额外补入城接驳。 */
  includeSameCityAtDestination: boolean = false;
  anyTime: boolean = false;
  restrictTransfers: boolean = false;
  transferStations: Set<number> = new Set<number>();
  mustPassStations: number[] = [];
  transferNote: string = '';
  highSpeedTypes: Set<string> = new Set<string>(['X', 'G', 'D', 'C', 'S']);
  bedRules: SeatRules | null = null;
  excludeNoHardSeat: boolean = false;
  excludeAllSoftSleeper: boolean = false;
  allowSameCityTransfer: boolean = true;
  /** 固定查询起点（绝对分钟）；-1 = 使用 DepartEarliest。 */
  startMinutes: number = -1;
  /** 多换乘模式允许隔夜衔接：单次等待可到 12 小时，总时长可到 48 小时。 */
  allowOvernightTransfer: boolean = false;
}

/** 车上段。 */
export interface Leg {
  trainId: number;
  code: string;
  fromStation: number;
  toStation: number;
  depAbs: number;
  arrAbs: number;
  /** 该段列车的始发日，YYYY-MM-DD。 */
  serviceDate: string;
}

/** 同城接驳段。 */
export interface CityLeg {
  fromStation: number;
  toStation: number;
  startAbs: number;
  endAbs: number;
  minutes: number;
  source?: CityLinkSource;
}

export type SequenceItem = Leg | CityLeg;

export function isLeg(item: SequenceItem): item is Leg {
  return (item as Leg).trainId !== undefined && (item as Leg).code !== undefined;
}

export function isCityLeg(item: SequenceItem): item is CityLeg {
  return (item as CityLeg).minutes !== undefined && (item as Leg).trainId === undefined;
}

/** 一条完整行程。sequence 始终按时间顺序排列。 */
export class Journey {
  legs: Leg[] = [];
  cityLegs: CityLeg[] = [];
  sequence: SequenceItem[] = [];
  firstDep: number = -1;
  arrival: number = -1;
  highSpeedLegs: number = 0;

  duration(): number {
    return this.arrival - this.firstDep;
  }

  transferCount(): number {
    return this.legs.length <= 0 ? 0 : this.legs.length - 1;
  }

  /** 到达日相对出发日的偏移：出发当天=0，次日=1，第3天=2。 */
  arrivalDayOffset(): number {
    if (this.firstDep < 0 || this.arrival < 0) return 0;
    return Math.floor(this.arrival / 1440) - Math.floor(this.firstDep / 1440);
  }

  /** T{trainId}:{from}>{to}; / C{from}>{to}; 按 sequence 顺序拼接。 */
  signature(): string {
    const parts: string[] = [];
    for (let i = 0; i < this.sequence.length; i++) {
      const item = this.sequence[i];
      if (isLeg(item)) {
        parts.push('T' + item.trainId + '@' + item.serviceDate + ':' +
          item.fromStation + '>' + item.toStation + ';');
      } else if (isCityLeg(item)) {
        parts.push('C' + item.fromStation + '>' + item.toStation + ';');
      }
    }
    return parts.join('');
  }
}

/**
 * 到达上限统一判定：planner、多换乘与 searchEngine 共用，避免各模式绕过。
 * - 未勾选"次日"：按到达钟点（%1440）比较，允许到达日为出发当天或次日（offset≤1）。
 * - 勾选"次日"：钟点须落在上限内，且到达日必须是次日（offset===1）。
 *   即"最晚次日 08:00 前"只保留次日凌晨 08:00 前到达的方案。
 */
export function passArrivalAt(
  arrAbs: number,
  firstDepAbs: number,
  opt: Pick<
    SearchOptions,
    'arriveEarliest' | 'arriveLatest' | 'arriveNextDay' | 'arriveSameDay'
  >,
): boolean {
  const clock = ((arrAbs % 1440) + 1440) % 1440;
  if (clock < opt.arriveEarliest || clock > opt.arriveLatest) return false;
  const offset = Math.floor(arrAbs / 1440) - Math.floor(firstDepAbs / 1440);
  if (opt.arriveNextDay) return offset === 1;
  if (opt.arriveSameDay) return offset === 0;
  return offset <= 1;
}

export function passArrivalLimit(j: Journey, opt: SearchOptions): boolean {
  return passArrivalAt(j.arrival, j.firstDep, opt);
}

/** 是否启用了到达上限筛选（含次日勾选）。 */
export function hasArrivalLimit(
  opt: Pick<
    SearchOptions,
    'arriveNextDay' | 'arriveSameDay' | 'arriveLatest' | 'arriveEarliest'
  >,
): boolean {
  return opt.arriveSameDay || opt.arriveNextDay ||
    opt.arriveLatest < 1439 || opt.arriveEarliest > 0;
}

/** 出发时间窗统一判定：按首段出发钟点比较，planner 与 searchEngine 共用。 */
export function passDepartureLimit(j: Journey, opt: SearchOptions): boolean {
  const clock = ((j.firstDep % 1440) + 1440) % 1440;
  return clock >= opt.departEarliest && clock <= opt.departLatest;
}

/** 与搜索模式无关的行程约束；三种模式的选项都满足这个形状。 */
export interface JourneyConstraints {
  restrictTransfers: boolean;
  transferStations: Set<number>;
  mustPassStations: number[];
  bedRules: SeatRules | null;
  excludeNoHardSeat: boolean;
  excludeAllSoftSleeper: boolean;
  maxArrivalDays: number;
}

/** 单趟车是否违反卧铺排除规则。 */
export function passBedRuleForCode(
  code: string,
  opt: Pick<JourneyConstraints, 'bedRules' | 'excludeNoHardSeat' | 'excludeAllSoftSleeper'>,
): boolean {
  if (!opt.bedRules) return true;
  if (opt.excludeNoHardSeat && opt.bedRules.isAllSleeper(code)) return false;
  if (opt.excludeAllSoftSleeper && opt.bedRules.isSoftOnly(code)) return false;
  return true;
}

/** 必经站：任一段到站或发站经过即可。 */
export function passMustPassStations(j: Journey, opt: JourneyConstraints): boolean {
  if (opt.mustPassStations.length === 0) return true;
  const visited = new Set<number>();
  for (let i = 0; i < j.sequence.length; i++) {
    visited.add(j.sequence[i].fromStation);
    visited.add(j.sequence[i].toStation);
  }
  for (let i = 0; i < opt.mustPassStations.length; i++) {
    if (!visited.has(opt.mustPassStations[i])) return false;
  }
  return true;
}

/** 限定换乘站：首次上车不受限；之后上一段下车站或本站至少一个在集合内。 */
export function passTransferStations(j: Journey, opt: JourneyConstraints): boolean {
  if (!opt.restrictTransfers || opt.transferStations.size === 0) return true;
  let previousAlight = -1;
  let boarded = 0;
  for (let i = 0; i < j.sequence.length; i++) {
    const item = j.sequence[i];
    if (!isLeg(item)) continue;
    if (boarded > 0 &&
      !opt.transferStations.has(previousAlight) &&
      !opt.transferStations.has(item.fromStation)) return false;
    boarded++;
    previousAlight = item.toStation;
  }
  return true;
}

/** 卧铺规则：逐段检查车次。 */
export function passBedRules(j: Journey, opt: JourneyConstraints): boolean {
  for (let i = 0; i < j.legs.length; i++) {
    if (!passBedRuleForCode(j.legs[i].code, opt)) return false;
  }
  return true;
}

/** 到达日上限：与 planner 一致，按绝对到达日索引比较。 */
export function passMaxArrivalDays(j: Journey, opt: JourneyConstraints): boolean {
  return Math.floor(j.arrival / 1440) <= opt.maxArrivalDays;
}

/** 多换乘 / 拆段共用的出口约束。时间窗与换乘次数仍由各入口单独处理。 */
export function passJourneyConstraints(j: Journey, opt: JourneyConstraints): boolean {
  return passMustPassStations(j, opt) &&
    passTransferStations(j, opt) &&
    passBedRules(j, opt) &&
    passMaxArrivalDays(j, opt);
}

/** 屏蔽规则：车次字母 + 数字区间；Tail 仅多换乘搜索使用。 */
export interface BanRule {
  type: string;
  min: number;
  max: number;
  matchAny: boolean;
  tail: string;
}

/** 多换乘（束搜索）参数。 */
export class MultiOptions {
  maxTransfers: number = 3;
  minTransfers: number = 3;
  minTransferMinutes: number = 8;
  maxTotalMinutes: number = 16 * 60;
  maxWaitMinutes: number = 240;
  maxAlightStops: number = 14;
  topK: number = 12;
  beamWidth: number = 4000;
  /** 允许隔夜衔接；开启后放宽等待 / 总时长，并保留长线枢纽状态。 */
  allowOvernightTransfer: boolean = false;
  /** 确定性展开预算：状态数上限；0 表示不限。 */
  maxExpandedStates: number = 5_000_000;
  /** 墙钟硬中断：仅异常保护，正常终止由 maxExpandedStates 决定。 */
  searchSeconds: number = 30;
  departEarliest: number = 0;
  departLatest: number = 1439;
  allowedTypes: Set<string> = new Set<string>();
  banned: string[] = [];
  /** 按服务日屏蔽的稳定键：`service_date:base_train_code`。 */
  bannedSchedules: Set<string> = new Set<string>();
  maxArrivalDays: number = 3;
  arriveEarliest: number = 0;
  arriveLatest: number = 1439;
  arriveSameDay: boolean = false;
  arriveNextDay: boolean = false;
  allowSameCityTransfer: boolean = true;
  includeSameCityAtStart: boolean = false;
  includeSameCityAtDestination: boolean = false;
  restrictTransfers: boolean = false;
  transferStations: Set<number> = new Set<number>();
  mustPassStations: number[] = [];
  bedRules: SeatRules | null = null;
  excludeNoHardSeat: boolean = false;
  excludeAllSoftSleeper: boolean = false;
}

/** 拆段替换参数。 */
export class SplitOptions {
  maxTransfers: number = 3;
  minTransferMinutes: number = 8;
  lateMinutes: number = 120;
  baseCount: number = 3;
  replacePerLeg: number = 6;
  subMaxTransfers: number = 3;
  topK: number = 20;
  departEarliest: number = 0;
  departLatest: number = 1439;
  maxArrivalDays: number = 2;
  allowedTypes: Set<string> = new Set<string>();
  banned: string[] = [];
  /** 按服务日屏蔽的稳定键：`service_date:base_train_code`。 */
  bannedSchedules: Set<string> = new Set<string>();
  restrictTransfers: boolean = false;
  transferStations: Set<number> = new Set<number>();
  mustPassStations: number[] = [];
  bedRules: SeatRules | null = null;
  excludeNoHardSeat: boolean = false;
  excludeAllSoftSleeper: boolean = false;
  /** 基础搜索是否接受目的城市任一车站；替换子段不展开。 */
  includeSameCityAtDestination: boolean = false;
}

/** 按端分级的性能档位：只改束宽、预算与标签上限，不改算法。 */
export interface PerfProfile {
  beamWidth: number;
  searchSeconds: number;
  multiStateBudget: number;
  maxLabels: number;
}

export const DESKTOP_PROFILE: PerfProfile = {
  beamWidth: 4000, searchSeconds: 30, multiStateBudget: 5_000_000, maxLabels: 12,
};

export const MOBILE_PROFILE: PerfProfile = {
  beamWidth: 1400, searchSeconds: 12, multiStateBudget: 2_000_000, maxLabels: 10,
};

/** 门面统一输出。 */
export interface SearchOutcome {
  journeys: Journey[];
  views: JourneyView[];
  stats: string;
  text: string;
  networkNotice: string;
  modeTitle: string;
  /** 多换乘搜索是否因预算上限提前停止；true 时结果可能不完整。 */
  truncated: boolean;
  /** 无方案时的中转枢纽推荐；仅统计两端直达车次。 */
  hubs?: HubRecommendation[];
  /** 本次结果实际使用的时刻表快照日期，YYYY-MM-DD。 */
  dataAsOf: string;
  /** 本次查询的乘车日，YYYY-MM-DD；未指定时为空。 */
  travelDate: string;
  /** 快照日期与乘车日不一致时的显式提示；一致或未指定日期时为空。 */
  staleNotice: string;
}

/** 中转枢纽推荐项：两端各取一趟直达车，用于无解时给出可尝试的换乘站。 */
export interface HubRecommendation {
  stationId: number;
  station: string;
  /** 出发站（或同城站）到枢纽的最快直达车程。 */
  prevMinutes: number;
  /** 出发端直达枢纽的车次数。 */
  prevTrains: number;
  /** 枢纽到目的站（或同城站）的最快直达车程。 */
  nextMinutes: number;
  /** 枢纽直达目的端的车次数。 */
  nextTrains: number;
  /** 前段与后段车程之和，不含换乘等待。 */
  totalMinutes: number;
}

/** 一键更新结果。 */
export interface UpdateOutcome {
  success: boolean;
  message: string;
  trainCount: number;
  stationCount: number;
  newStations: number;
  tempTrains: number;
  version: string;
  serviceDate: string;
  /** 本次写入的服务日；未配置快照仓库时为空。 */
  snapshotDate?: string;
  /** 失败分类：用于按需同步区分“未到预售期 / 网络 / 校验 / 未知”。 */
  failure?: UpdateFailure;
}

export type UpdateFailure = 'network' | 'no-service' | 'validation' | 'unknown';

export function emptyUpdateOutcome(): UpdateOutcome {
  return {
    success: false, message: '', trainCount: 0, stationCount: 0,
    newStations: 0, tempTrains: 0, version: '', serviceDate: '',
  };
}

/** 12306 开车日历状态。Unknown = 网络异常或未收录，按离线规则保留。 */
export enum RunStatus {
  Unknown = 0,
  Running = 1,
  Stopped = 2,
}

/** 12306 枚举出的车次。 */
export interface DiscoveredTrain {
  code: string;
  trainNo: string;
  from: string;
  to: string;
  stopLines: string[];
}

/** 手工补录停靠站。day=-1 表示自动推断。 */
export interface ManualStop {
  code: string;
  station: string;
  arr: number;
  dep: number;
  day: number;
  /** 从文件载入时的 1 起始行号；页面新增的补站没有行号。 */
  sourceLine?: number;
  /** 来源文件；默认 `手动停靠站.txt`。 */
  source?: string;
  /** 载入或保存时间，ISO 字符串。 */
  checkedAt?: string;
}

export interface ManualApplyResult {
  applied: number;
  created: number;
  skipped: number;
  warnings: string[];
}

/** 一键更新中间结构：一趟待导出的车。 */
export interface TimetableRecord {
  trainIndex: number;
  displayName: string;
  typeChar: string;
  typeRank: number;
  numberValue: number;
  tail: string;
  stationLines: string[];
  /** 路路通明确标记停运；仍写入快照，供 12306 覆盖判断。 */
  cancelled?: boolean;
}
