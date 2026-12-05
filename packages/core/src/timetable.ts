import type { PlatformBridge } from './bridge';
import { Station, Train } from './types';
import type { ManualStop } from './types';
import { isoDate, joinPath, parseHm, parseIntStrict, splitLines } from './text';
import { ManualStopStore } from './manualStops';
import { CityLinkBuilder } from './cityLink';
import {
  checkManifestVersion,
  loadDataManifest,
  type DataManifest,
} from './dataManifest';
import {
  addDaysIso,
  daysBetweenIso,
  normalizeServiceDate,
} from './datedSnapshots';
import { snapshotTrainNo } from './snapshotIdentity';
import type { SnapshotSource } from './snapshotSource';

/** 时刻表内存模型。站点 ID 为整数，车次停靠/时刻为紧凑定长数组。 */
export class TimetableData {
  stations: Station[] = [];
  index: Map<string, number> = new Map<string, number>();
  trains: Train[] = [];
  displayOrder: number[] = [];
  served: Set<number> = new Set<number>();
  platforms: Map<string, string> = new Map<string, string>();
  dataVersion: string = '';
  /** 单快照模式为快照开行日期；窗口模式为窗口起点（乘车日）。 */
  serviceDate: string = '';
  /** 本次查询实际可用的快照日期，升序。 */
  snapshotDates: string[] = [];
  /** 是否按乘车日期加载了多份快照。 */
  windowed: boolean = false;
  /** 窗口起点（乘车日），YYYY-MM-DD；单快照模式为空。 */
  windowStartDate: string = '';
  /** 用于“数据取自哪天”的展示日期；窗口缺当天时取最近快照。 */
  asOfDate: string = '';
  sourcePath: string = '';
  loadedAt: number = Date.now();
  manifest: DataManifest | null = null;
  warnings: string[] = [];

  /** 站台号：先按完整车次查，日期变体车（尾字母）再按基本号回退。 */
  getPlatform(code: string, stationId: number): string {
    if (!code || stationId < 0 || stationId >= this.stations.length) return '';
    const name = this.stations[stationId].name;
    const hit = this.platforms.get(code + '\t' + name);
    if (hit !== undefined) return hit;
    let baseCode = code;
    if (baseCode.length > 2 && /[A-Za-z]/.test(baseCode.charAt(baseCode.length - 1))) {
      baseCode = baseCode.slice(0, -1);
    }
    if (baseCode !== code) {
      const fallback = this.platforms.get(baseCode + '\t' + name);
      if (fallback !== undefined) return fallback;
    }
    return '';
  }

  newStation(name: string): number {
    const n = (name === null || name === undefined) ? '' : name.trim();
    const existing = this.index.get(n);
    if (existing !== undefined) return existing;
    const s = new Station();
    s.id = this.stations.length;
    s.name = n;
    this.stations.push(s);
    this.index.set(n, s.id);
    return s.id;
  }

  findStation(name: string): number {
    if (name === null || name === undefined) return -1;
    const id = this.index.get(name.trim());
    return id === undefined ? -1 : id;
  }

  get(id: number): Station | null {
    return id >= 0 && id < this.stations.length ? this.stations[id] : null;
  }
}

/** 读取文本行；文件不存在或读取失败时返回空数组（与原版 TextUtil.ReadLines 一致）。 */
async function readLines(bridge: PlatformBridge, path: string): Promise<string[]> {
  try {
    if (!(await bridge.exists(path))) return [];
    return splitLines(await bridge.readText(path));
  } catch (_error) {
    return [];
  }
}

/** 必需文件不能静默降级为空数据：缺文件或读失败直接给出可定位的错误。 */
async function readRequiredLines(bridge: PlatformBridge, path: string): Promise<string[]> {
  if (!(await bridge.exists(path))) {
    throw new Error('缺少必需的数据文件：' + path);
  }
  try {
    return splitLines(await bridge.readText(path));
  } catch (error) {
    throw new Error(
      '读取数据文件失败：' + path + '（' +
      (error instanceof Error ? error.message : String(error)) + '）',
    );
  }
}

/** 绝对日差最小的快照；同日差时取较早日期，宁可保守地标旧。 */
function nearestSnapshotDate(dates: readonly string[], travelDate: string): string {
  let best = '';
  let bestDiff = Number.MAX_SAFE_INTEGER;
  for (let i = 0; i < dates.length; i++) {
    const diff = Math.abs(daysBetweenIso(travelDate, dates[i]));
    if (diff < bestDiff || (diff === bestDiff && (best === '' || dates[i] < best))) {
      best = dates[i];
      bestDiff = diff;
    }
  }
  return best;
}

/**
 * 经纬度合法性：经纬度数据文件中存在大量占位坐标
 * (97.3911088501482,37.3211276774614)，另有少量越界值，
 * 这些都必须视为「无坐标」，否则球面距离会算出上千公里的荒谬结果。
 */
export function isValidCoordinate(lon: number, lat: number): boolean {
  if (!Number.isFinite(lon) || !Number.isFinite(lat)) return false;
  if (Math.abs(lon - 97.3911088501482) < 1e-9 &&
      Math.abs(lat - 37.3211276774614) < 1e-9) return false;
  return lon >= 73 && lon <= 135 && lat >= 18 && lat <= 54;
}

const TRAIN_CODE_RE = /^[A-Za-z][A-Za-z0-9]*(?:\/[A-Za-z0-9]+)*$/;
const NUMBER_ONLY_RE = /^\d{1,5}$/;
const CODE_PARTS_RE = /^([A-Za-z])(\d+)(.*)$/;

/** 主表存在但一个车次都解析不出来；调用方可用日期快照兜底。 */
export class EmptyTimetableError extends Error {
  constructor(readonly path: string) {
    super('列车时刻表没有解析出任何车次：' + path);
    this.name = 'EmptyTimetableError';
  }
}

/** 数据加载器：顺序严格对齐 C# TimetableLoader.LoadAll。 */
export class TimetableLoader {
  static async loadAll(
    bridge: PlatformBridge,
    dataDir: string,
    options: { platforms?: boolean; manualStops?: ManualStop[] } = {},
  ): Promise<TimetableData> {
    const data = new TimetableData();
    const manifestState = await loadDataManifest(bridge, dataDir);
    data.manifest = manifestState.manifest;
    data.warnings.push(...manifestState.warnings);

    await TimetableLoader.loadReferenceData(data, bridge, dataDir);

    // 3) 时刻表（单份快照）
    await TimetableLoader.loadTimetable(data, bridge, joinPath(dataDir, '列车时刻表.txt'));
    if (data.trains.length === 0) {
      throw new EmptyTimetableError(joinPath(dataDir, '列车时刻表.txt'));
    }
    const serviceDate = normalizeServiceDate(data.serviceDate);
    if (serviceDate) data.serviceDate = serviceDate;
    data.asOfDate = data.serviceDate;
    data.snapshotDates = data.serviceDate ? [data.serviceDate] : [];
    if (manifestState.manifest) {
      const problems = checkManifestVersion(
        manifestState.manifest,
        data.dataVersion,
        data.serviceDate,
      );
      if (problems.length > 0) throw new Error(problems.join('；'));
    }

    await TimetableLoader.finishLoad(data, bridge, dataDir, options, serviceDate);
    return data;
  }

  /**
   * 按乘车日期加载窗口快照。窗口内没有任何快照时返回 null，
   * 调用方继续使用单份 `列车时刻表.txt`，不能因此让搜索失败。
   */
  static async loadWindow(
    bridge: PlatformBridge,
    dataDir: string,
    options: {
      travelDate: string;
      maxArrivalDays: number;
      snapshotSource: SnapshotSource;
      platforms?: boolean;
      manualStops?: ManualStop[];
      seed?: TimetableData | null;
    },
  ): Promise<TimetableData | null> {
    const travelDate = normalizeServiceDate(options.travelDate);
    if (!travelDate) return null;

    const from = addDaysIso(travelDate, -2);
    const to = addDaysIso(travelDate, Math.max(0, options.maxArrivalDays));
    const records = (await options.snapshotSource.readWindow(from, to))
      .filter((record) => record.serviceDate >= from && record.serviceDate <= to)
      .sort((a, b) => (a.serviceDate < b.serviceDate ? -1 : a.serviceDate > b.serviceDate ? 1 : 0));
    const selected = records.filter((record) => record.text.trim().length > 0);
    if (selected.length === 0) return null;

    const data = new TimetableData();
    data.windowed = true;
    data.windowStartDate = travelDate;
    data.sourcePath = 'sqlite:snapshots.db';
    const manifestState = await loadDataManifest(bridge, dataDir);
    data.manifest = manifestState.manifest;
    data.warnings.push(...manifestState.warnings);
    await TimetableLoader.loadReferenceData(data, bridge, dataDir);
    if (options.seed) TimetableLoader.seedStations(data, options.seed);

    const used: string[] = [];
    for (let i = 0; i < selected.length; i++) {
      const entry = selected[i];
      try {
        const lines = splitLines(entry.text);
        const offset = daysBetweenIso(travelDate, entry.serviceDate) * 1440;
        TimetableLoader.parseTimetableLines(data, lines, entry.serviceDate, offset);
        used.push(entry.serviceDate);
      } catch (error) {
        data.warnings.push('日期快照 ' + entry.serviceDate + ' 读取失败，已跳过：' +
          (error instanceof Error ? error.message : String(error)));
      }
    }
    if (used.length === 0 || data.trains.length === 0) return null;

    data.snapshotDates = used;
    data.serviceDate = travelDate;
    data.asOfDate = nearestSnapshotDate(used, travelDate);
    if (used.indexOf(travelDate) < 0) {
      data.warnings.push('没有 ' + travelDate + ' 当天的时刻表快照，窗口内车次可能不完整。');
    }

    await TimetableLoader.finishLoad(data, bridge, dataDir, options, travelDate);
    return data;
  }

  /**
   * 主表为空时，用离今天最近的数据库快照建立基础数据。
   * 站点 ID 与回退查询都依赖这份数据；没有可用快照时返回 null。
   */
  static async loadSeedFromSource(
    snapshotSource: SnapshotSource,
    bridge: PlatformBridge,
    dataDir: string,
    options: { platforms?: boolean; manualStops?: ManualStop[] } = {},
    today: string = isoDate(new Date()),
  ): Promise<TimetableData | null> {
    const nearest = await snapshotSource.nearest(today);
    if (!nearest || !nearest.text.trim()) return null;
    return TimetableLoader.loadWindow(bridge, dataDir, {
      travelDate: nearest.serviceDate,
      maxArrivalDays: 0,
      snapshotSource,
      platforms: options.platforms,
      manualStops: options.manualStops,
    });
  }

  /** 站名列表与经纬度决定下拉顺序和站 ID；窗口加载必须复用同一顺序。 */
  private static async loadReferenceData(
    data: TimetableData,
    bridge: PlatformBridge,
    dataDir: string,
  ): Promise<void> {
    // 1) 站名列表（决定下拉补全顺序）
    const names = await readLines(bridge, joinPath(dataDir, '全国火车站列表.txt'));
    for (let i = 0; i < names.length; i++) {
      const n = names[i].trim();
      if (!n || n.charAt(0) === '#') continue;
      const id = data.newStation(n);
      if (data.displayOrder.indexOf(id) < 0) data.displayOrder.push(id);
    }

    // 2) 经纬度
    const latLines = await readLines(bridge, joinPath(dataDir, '火车站经纬度.txt'));
    for (let i = 0; i < latLines.length; i++) {
      const line = latLines[i];
      const tab = line.indexOf('\t');
      if (tab < 0) continue;
      const parts = line.split('\t');
      if (parts.length < 2) continue;
      const nm = parts[0].trim();
      const coord = parts[1].trim();
      if (!nm || nm === '火车站名') continue;
      const comma = coord.indexOf(',');
      if (comma <= 0) continue;
      const lon = Number(coord.slice(0, comma));
      const lat = Number(coord.slice(comma + 1));
      // 占位/越界坐标按「无坐标」处理，避免同城距离计算被污染。
      if (!isValidCoordinate(lon, lat)) continue;
      const id = data.newStation(nm);
      const st = data.stations[id];
      st.lon = lon;
      st.lat = lat;
      st.hasCoord = true;
      if (data.displayOrder.indexOf(id) < 0) data.displayOrder.push(id);
    }
  }

  /** 保留上一份数据里由时刻表补出来的站，避免换日期后站 ID 漂移。 */
  private static seedStations(data: TimetableData, seed: TimetableData): void {
    for (let i = 0; i < seed.stations.length; i++) {
      const station = seed.stations[i];
      if (data.index.has(station.name)) continue;
      const id = data.newStation(station.name);
      const copy = data.stations[id];
      copy.lon = station.lon;
      copy.lat = station.lat;
      copy.hasCoord = station.hasCoord;
      if (data.displayOrder.indexOf(id) < 0) data.displayOrder.push(id);
    }
  }

  private static async finishLoad(
    data: TimetableData,
    bridge: PlatformBridge,
    dataDir: string,
    options: { platforms?: boolean; manualStops?: ManualStop[] },
    serviceDate: string,
  ): Promise<void> {
    // 站台信息（可能不存在）。Web 端可延后加载，避免首屏多下载 2.4 MB。
    if (options.platforms !== false) {
      await TimetableLoader.loadPlatforms(data, bridge, dataDir);
    }

    // 手动补站（单独文件，一键更新不会冲掉）
    let manualStops = options.manualStops;
    if (manualStops === undefined) {
      try {
        manualStops = await ManualStopStore.load(bridge, dataDir);
      } catch (_error) {
        // 手工文件损坏时不能影响正常时刻表载入
        manualStops = [];
      }
    }
    ManualStopStore.apply(data, manualStops);
    for (let i = 0; i < data.trains.length; i++) {
      if (!data.trains[i].serviceDate && serviceDate) {
        data.trains[i].serviceDate = serviceDate;
        data.trains[i].scheduleKey = serviceDate + ':' + data.trains[i].code;
      }
    }

    // 补全未在列表中的时刻表站点顺序
    for (let i = 0; i < data.stations.length; i++) {
      if (data.displayOrder.indexOf(i) < 0) data.displayOrder.push(i);
    }

    // 双编号归组：时刻序列完全相同 → 同一 groupID，禁止互换乘
    TimetableLoader.assignGroups(data);

    // 同城换乘关系
    await CityLinkBuilder.build(data, bridge, dataDir);
  }

  /** 独立加载站台信息；失败视为无站台数据，不影响查询。 */
  static async loadPlatforms(data: TimetableData, bridge: PlatformBridge, dataDir: string): Promise<void> {
    const platformLines = await readLines(bridge, joinPath(dataDir, '站台信息.txt'));
    for (let i = 0; i < platformLines.length; i++) {
      const line = platformLines[i];
      if (!line || line.charAt(0) === '#') continue;
      const p = line.split('\t');
      if (p.length < 3) continue;
      const key = p[0].trim().toUpperCase() + '\t' + p[1].trim();
      if (!data.platforms.has(key)) data.platforms.set(key, p[2].trim());
    }
  }

  static async loadTimetable(data: TimetableData, bridge: PlatformBridge, path: string): Promise<void> {
    data.sourcePath = path;
    const lines = await readRequiredLines(bridge, path);
    TimetableLoader.parseTimetableLines(data, lines, '', 0);
  }

  /**
   * 解析一份时刻表文本。`serviceDate` 非空时优先于文件头，用于日期化窗口；
   * `offsetMinutes` 把该快照平移到查询日时间轴（乘车日 00:00 = 0）。
   */
  private static parseTimetableLines(
    data: TimetableData,
    lines: string[],
    serviceDate: string,
    offsetMinutes: number,
  ): void {
    let headerDate = '';
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i];
      if (!line || line.indexOf('\t') >= 0) continue;
      if (line.indexOf('离线数据版本：') === 0) {
        data.dataVersion = line.slice('离线数据版本：'.length).trim();
      } else if (line.indexOf('开行日期：') === 0) {
        headerDate = normalizeServiceDate(line.slice('开行日期：'.length));
      }
    }
    const effectiveDate = serviceDate || headerDate;
    if (!serviceDate && headerDate && !data.serviceDate) data.serviceDate = headerDate;

    let stopStations: number[] = [];
    let arrive: number[] = [];
    let depart: number[] = [];
    let code: string | null = null;
    let currentCancelled = false;
    let nextCancelled = false;
    let currentTrainNo = '';
    let nextTrainNo = '';
    let skippedStops = 0;
    let orphanStops = 0;

    for (let i = 0; i < lines.length; i++) {
      const line = lines[i];
      if (!line) continue;
      if (line.trim() === '@cancelled') {
        nextCancelled = true;
        continue;
      }
      if (/^@train_no(?:[=:：\s]|$)/.test(line.trim())) {
        nextTrainNo = snapshotTrainNo(line);
        continue;
      }
      if (line.indexOf('\t') >= 0) {
        if (code === null) {
          orphanStops++;
          continue;
        }
        const parts = line.split('\t');
        if (parts.length < 3) {
          skippedStops++;
          continue;
        }
        const name = parts[0].trim();
        const arr = parseHm(parts[1]);
        const dep = parseHm(parts[2]);
        if (!name || arr < 0 || dep < 0) {
          skippedStops++;
          continue;
        }
        const sid = data.newStation(name);
        stopStations.push(sid);
        arrive.push(arr);
        depart.push(dep);
        continue;
      }

      if (!TimetableLoader.isTrainCode(line)) {
        continue;
      }

      if (code !== null && stopStations.length >= 2) {
        TimetableLoader.flushTrain(
          data, code, stopStations, arrive, depart, effectiveDate, offsetMinutes,
          currentCancelled, currentTrainNo,
        );
      }
      stopStations = [];
      arrive = [];
      depart = [];
      currentCancelled = nextCancelled;
      nextCancelled = false;
      currentTrainNo = nextTrainNo;
      nextTrainNo = '';
      code = line.trim().toUpperCase();
    }
    if (code !== null && stopStations.length >= 2) {
      TimetableLoader.flushTrain(
        data, code, stopStations, arrive, depart, effectiveDate, offsetMinutes,
        currentCancelled, currentTrainNo,
      );
    }
    if (skippedStops > 0) {
      data.warnings.push('列车时刻表有 ' + skippedStops + ' 行停靠站格式不完整，已跳过。');
    }
    if (orphanStops > 0) {
      data.warnings.push('列车时刻表有 ' + orphanStops + ' 行停靠站没有所属车次，已跳过。');
    }
  }

  static assignGroups(data: TimetableData): void {
    const map = new Map<string, number>();
    for (let i = 0; i < data.trains.length; i++) {
      const t = data.trains[i];
      // 不同服务日的同号车是不同实例，不能因为时刻相同而被归为同一组。
      let key = t.serviceDate + '|';
      for (let k = 0; k < t.stopCount(); k++) {
        key += t.stopStation[k] + ':' + t.arr[k] + ':' + t.dep[k] + ';';
      }
      let gid = map.get(key);
      if (gid === undefined) {
        gid = map.size;
        map.set(key, gid);
      }
      t.groupId = gid;
    }
  }

  private static isTrainCode(line: string): boolean {
    const t = line.trim();
    if (!t || t.length > 24) return false;
    if (t.indexOf('：') >= 0 || t.indexOf('，') >= 0 || t.indexOf('。') >= 0) return false;
    return NUMBER_ONLY_RE.test(t) || TRAIN_CODE_RE.test(t);
  }

  private static flushTrain(
    data: TimetableData,
    code: string,
    stations: number[],
    arrRaw: number[],
    depRaw: number[],
    serviceDate: string,
    offsetMinutes: number,
    cancelled: boolean = false,
    trainNo: string = '',
  ): void {
    const n = stations.length;
    if (n < 2) return;
    const tr = new Train(code, /^[A-Za-z]/.test(code) ? code.charAt(0).toUpperCase() : 'N');
    tr.cancelled = cancelled;
    tr.trainNo = trainNo;
    const arrAbs = new Int32Array(n);
    const depAbs = new Int32Array(n);

    const dwell0 = (depRaw[0] - arrRaw[0] + 1440) % 1440;
    arrAbs[0] = arrRaw[0];
    depAbs[0] = arrRaw[0] + dwell0;
    for (let i = 1; i < n; i++) {
      const travel = (arrRaw[i] - depRaw[i - 1] + 1440) % 1440;
      const dwell = (depRaw[i] - arrRaw[i] + 1440) % 1440;
      arrAbs[i] = depAbs[i - 1] + travel;
      depAbs[i] = arrAbs[i] + dwell;
    }
    if (offsetMinutes !== 0) {
      for (let i = 0; i < n; i++) {
        arrAbs[i] += offsetMinutes;
        depAbs[i] += offsetMinutes;
      }
    }

    // 去相邻同名站
    const ss: number[] = [];
    const aa: number[] = [];
    const dd: number[] = [];
    for (let i = 0; i < n; i++) {
      if (ss.length > 0 && ss[ss.length - 1] === stations[i]) continue;
      ss.push(stations[i]);
      aa.push(arrAbs[i]);
      dd.push(depAbs[i]);
    }
    if (ss.length < 2) return;
    for (let i = 0; i < ss.length; i++) data.served.add(ss[i]);
    tr.stopStation = new Int32Array(ss);
    tr.arr = new Int32Array(aa);
    tr.dep = new Int32Array(dd);

    const match = CODE_PARTS_RE.exec(code);
    if (match) {
      const num = parseIntStrict(match[2]);
      tr.numberValue = Number.isNaN(num) ? Number.MAX_SAFE_INTEGER : Math.min(num, 2147483647);
      tr.tail = match[3];
    } else {
      tr.numberValue = Number.MAX_SAFE_INTEGER;
      tr.tail = code;
    }
    tr.serviceDate = serviceDate;
    tr.scheduleKey = serviceDate ? serviceDate + ':' + code : '';
    data.trains.push(tr);
  }
}
