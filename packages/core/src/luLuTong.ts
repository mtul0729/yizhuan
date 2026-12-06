import { httpGet, type LuLuTongSource, type PlatformBridge } from './bridge';
import { ServiceCalendar } from './serviceCalendar';
import { isRegionPriorityStation } from './regionPriority';
import { AppSettings } from './settings';
import {
  buildUserPairs, collectUserStations, orderStationsByUserFirst, mergeMissingUserStations,
  type UserStationPair,
} from './userRoutePriority';
import { PlatformStore } from './platform';
import { countTimetableTrains } from './datedSnapshots';
import type { TrainIdentityRecord, TrainIdentityWriter } from './identity';
import type { ServiceStatusStore } from './serviceStatus';
import { SERVICE_STATUS_PRIORITY_LULUTONG } from './serviceStatus';
import type { SnapshotSource, SnapshotWriter } from './snapshotSource';
import { dateKey, isoDate, joinLines, joinPath, slashDate, splitLines } from './text';
import type { DiscoveredTrain, TimetableRecord, UpdateOutcome } from './types';
import { emptyUpdateOutcome, RunStatus } from './types';

const TYPE_ORDER = ['X', 'G', 'T', 'D', 'C', 'S', 'K', 'L', 'Z', 'N', 'V', 'Y'];

const SHI_GANG_NAMES = [
  '衡水北', '武邑', '阜城南', '交河', '泊头西', '文庙', '沧州西', '沧州东', '黄骅新', '渤海新区西', '渤海新区',
];
const SHI_GANG_COORDS: Array<[number, number]> = [
  [115.675406, 37.745191], [115.887600, 37.799000], [116.144700, 37.869300],
  [116.300600, 38.019600], [116.520000, 38.060000], [116.660000, 38.080000],
  [116.845581, 38.310215], [116.960000, 38.305000], [117.330000, 38.370000],
  [117.550000, 38.290000], [117.750000, 38.270000],
];

interface RemoteInfo {
  data: string;
  temp: string;
  dataUrls: string[];
  tempUrls: string[];
}

/**
 * all：覆盖主表并写日期快照（手动 `update`）。
 * snapshot：只物化某一天的日期快照，不动主表（按需同步）。
 */
export type UpdateMode = 'all' | 'snapshot';

/** 一键更新：版本检查 → 临时目录验包 → 解析导出 → 安全校验 → 备份 → 覆盖。 */
export class LuLuTongUpdater {
  private bridge: PlatformBridge;
  private dataDir: string;
  private cacheRoot: string;
  private logFn: (s: string) => void;
  private snapshot: {
    writer?: SnapshotWriter;
    source?: SnapshotSource;
    identityWriter?: TrainIdentityWriter;
    statusWriter?: ServiceStatusStore;
  };

  constructor(
    bridge: PlatformBridge,
    dataDir: string,
    cacheRoot: string,
    log?: (s: string) => void,
    snapshot: {
      writer?: SnapshotWriter;
      source?: SnapshotSource;
      identityWriter?: TrainIdentityWriter;
      statusWriter?: ServiceStatusStore;
    } = {},
  ) {
    this.bridge = bridge;
    this.dataDir = dataDir;
    this.cacheRoot = cacheRoot;
    this.logFn = log || (() => undefined);
    this.snapshot = snapshot;
  }

  private log(s: string): void {
    this.logFn(s);
  }

  async update(
    serviceDate: Date,
    includeTemp: boolean,
    addStations: boolean,
    log?: (s: string) => void,
    mode: UpdateMode = 'all',
  ): Promise<UpdateOutcome> {
    if (log) this.logFn = log;
    const outcome = emptyUpdateOutcome();
    try {
      await this.bridge.makeDir(this.cacheRoot);
      const runtime = joinPath(this.cacheRoot, 'runtime');

      const source = this.bridge.lulutongSource;
      if (!source?.versionUrl) {
        outcome.message = '未配置路路通数据源；请先导入数据包，或由宿主设置来源';
        outcome.failure = 'network';
        return outcome;
      }
      this.log('正在检查路路通数据版本 ...');
      const info = await this.fetchVersion(source);
      const remoteVersion = info.data;
      const dataUrls = info.dataUrls.length > 0 ? info.dataUrls : source.dataUrls;
      if (!remoteVersion) {
        outcome.message = '无法获取远端数据版本号';
        outcome.failure = 'network';
        return outcome;
      }
      outcome.version = remoteVersion;
      this.log('远端数据版本：' + remoteVersion + (info.temp ? '，临客版本：' + info.temp : ''));

      const localVersion = await LuLuTongUpdater.readTextFile(this.bridge, joinPath(runtime, 'ver.txt'));
      const runtimeOk = (await this.bridge.exists(joinPath(runtime, 't_i'))) &&
        (await this.bridge.exists(joinPath(runtime, 's_i'))) &&
        (await this.bridge.exists(joinPath(runtime, 't_rule')));
      const remoteNewer = LuLuTongUpdater.isNewerVersion(remoteVersion, localVersion);
      if (!runtimeOk || remoteNewer) {
        this.log('开始下载离线数据包 ...');
        const zip = joinPath(this.cacheRoot, 'an.db.zip');
        if (!(await this.downloadFirst(dataUrls, zip))) {
          outcome.message = '离线数据包下载失败，请检查网络后重试';
          outcome.failure = 'network';
          return outcome;
        }
        this.log('下载完成，正在解包 ...');
        await this.extractArchive(zip, runtime);
        this.log('离线数据已更新（包内版本 ' +
          (await LuLuTongUpdater.readTextFile(this.bridge, joinPath(runtime, 'ver.txt'))) + '）');
      } else {
        if (localVersion !== remoteVersion) {
          this.log('本地数据版本 ' + localVersion + ' 比远端 ' + remoteVersion + ' 新，保留本地数据');
        }
        this.log('使用本地离线数据（版本 ' + localVersion + '）');
      }

      if (includeTemp) this.log('临客数据将从 12306 在线清单补录（路路通临时数据包地址已停用）');

      this.log('正在解析图定列车数据 ...');
      const trainNames = await LuLuTongUpdater.readIndexFile(this.bridge, joinPath(runtime, 't_i'));
      const stationNames = await LuLuTongUpdater.readIndexFile(this.bridge, joinPath(runtime, 's_i'));
      const rules = await LuLuTongUpdater.readRuleFile(this.bridge, joinPath(runtime, 't_rule'));
      if (trainNames.length === 0 || stationNames.length === 0) {
        outcome.message = '离线数据文件不完整（缺少 t_i 或 s_i）';
        outcome.failure = 'validation';
        return outcome;
      }

      let records = await LuLuTongUpdater.parseAllBuckets(this.bridge, runtime, 't', serviceDate, trainNames, stationNames, rules);
      this.log('图定列车匹配到 ' + records.length + ' 趟');
      if (records.length === 0) {
        outcome.message = '按 ' + slashDate(serviceDate) + ' 没有匹配到任何车次，未覆盖原有数据。请检查开行日期是否在数据版本 ' + remoteVersion + ' 的有效期内。';
        outcome.failure = 'no-service';
        this.log(outcome.message);
        return outcome;
      }

      const cancellations = await LuLuTongUpdater.readCancellations(this.bridge, joinPath(runtime, 'sch.dat'));
      let cancelledCodes: string[] = [];
      if (cancellations.size > 0) {
        cancelledCodes = LuLuTongUpdater.markCancelled(records, serviceDate, cancellations);
        this.log('按路路通停运记录标记 ' + cancelledCodes.length + ' 趟为低优先级停运');
      }

      let addedFrom12306 = 0;
      if (includeTemp) {
        addedFrom12306 = await this.supplementFrom12306(records, serviceDate, runtime);
        this.log('从 12306 补录临客/缺失车次 ' + addedFrom12306 + ' 趟（停运车在搜索时实时核验）');
      }

      const snapshotDate = isoDate(serviceDate);
      if (mode === 'snapshot' && !this.snapshot.writer) {
        outcome.message = '快照模式需要 SQLite 快照写入器';
        outcome.failure = 'validation';
        return outcome;
      }
      let existingTrains = 0;
      if (mode === 'snapshot') {
        if (this.snapshot.source) {
          const existing = await this.snapshot.source.readWindow(snapshotDate, snapshotDate);
          existingTrains = existing.length > 0
            ? existing[0].trainCount || countTimetableTrains(existing[0].text)
            : 0;
        }
      } else {
        existingTrains = await LuLuTongUpdater.countTrainsInFile(
          this.bridge,
          joinPath(this.dataDir, '列车时刻表.txt'),
        );
      }
      if (existingTrains > 1000 && records.length * 3 < existingTrains) {
        outcome.message = '按 ' + slashDate(serviceDate) + ' 只匹配到 ' + records.length + ' 趟车，而现有数据有 ' +
          existingTrains + ' 趟，日期可能填错了，已取消写入（原有数据未改动）。';
        outcome.failure = 'validation';
        this.log(outcome.message);
        return outcome;
      }

      const timetableText = LuLuTongUpdater.buildTimetableText(serviceDate, remoteVersion, records);
      let newStations = 0;
      if (mode === 'all') {
        await this.backupDataFiles();
        await this.bridge.writeText(joinPath(this.dataDir, '列车时刻表.txt'), timetableText, true);
        this.log('已写入 ' + joinPath(this.dataDir, '列车时刻表.txt'));
        await LuLuTongUpdater.writeDualNumbers(this.bridge, joinPath(this.dataDir, '车次双编号.txt'), remoteVersion, trainNames);
        this.log('已写入 ' + joinPath(this.dataDir, '车次双编号.txt'));

        const platformCount = await PlatformStore.exportFromRuntime(this.bridge, runtime, this.dataDir, trainNames, stationNames);
        this.log('站台信息从路路通 plat.dat 导出 ' + platformCount + ' 条');

        const stationResult = await LuLuTongUpdater.updateStationFiles(this.bridge, this.dataDir, records, addStations);
        newStations = stationResult.added;
        this.log('站点清单已同步：本次新增站点 ' + stationResult.added + ' 个；当前仍有 ' +
          stationResult.missingCoord + ' 个站点缺少经纬度（不影响换乘计算）');
      }

      if (this.snapshot.writer) {
        const meta = await this.snapshot.writer.write(snapshotDate, timetableText, {
          trainCount: records.length,
          dataVersion: remoteVersion,
          fetchedAt: new Date().toISOString(),
          source: 'lulutong',
        });
        this.log('已写入日期快照 ' + snapshotDate + '（SQLite）');
        if (this.snapshot.statusWriter && cancelledCodes.length > 0) {
          const checkedAt = Date.now();
          const revision = meta.revision ?? 0;
          for (let i = 0; i < cancelledCodes.length; i++) {
            try {
              await this.snapshot.statusWriter.write({
                trainCode: cancelledCodes[i],
                serviceDate: snapshotDate,
                status: RunStatus.Stopped,
                checkedAt,
                source: 'lulutong',
                sourcePriority: SERVICE_STATUS_PRIORITY_LULUTONG,
                snapshotRevision: revision,
              });
            } catch (error) {
              this.log('写入路路通停运状态失败（不影响快照）：' + String(error));
            }
          }
          this.log('已写入 ' + cancelledCodes.length + ' 条路路通停运状态（低优先级）');
        }
      } else {
        this.log('未配置快照仓库，仅更新主表');
      }

      outcome.success = true;
      outcome.trainCount = records.length;
      outcome.tempTrains = addedFrom12306;
      outcome.stationCount = stationNames.length;
      outcome.newStations = newStations;
      outcome.serviceDate = slashDate(serviceDate);
      if (this.snapshot.writer) outcome.snapshotDate = snapshotDate;
      outcome.message = mode === 'snapshot' ? '日期快照已更新' : '更新完成';
      return outcome;
    } catch (error) {
      outcome.success = false;
      outcome.message = error instanceof Error ? error.message : String(error);
      outcome.failure = 'unknown';
      this.log('更新失败：' + outcome.message);
      return outcome;
    }
  }

  // ---------- 版本 / 下载 / 解包 ----------

  private async fetchVersion(source: LuLuTongSource): Promise<RemoteInfo> {
    let text = '';
    try {
      const resp = await this.bridge.http(httpGet(source.versionUrl, 30000));
      text = (resp.text || '').replace(/^\uFEFF/, '');
    } catch (_error) {
      text = '';
    }
    const info: RemoteInfo = { data: '', temp: '', dataUrls: [], tempUrls: [] };
    const versionBlock = /"version"\s*:\s*\{([^{}]*)\}/.exec(text);
    const scope = versionBlock ? versionBlock[1] : text;
    let m = /"data"\s*:\s*"(\d{8})"/.exec(scope);
    if (m) info.data = m[1];
    m = /"temp"\s*:\s*"(\d{8})"/.exec(scope);
    if (m) info.temp = m[1];
    if (!info.data) {
      m = /"data"\s*:\s*"(\d{8})"/.exec(text);
      if (m) info.data = m[1];
    }
    info.dataUrls = LuLuTongUpdater.extractUrls(text, 'dataUrl');
    info.tempUrls = LuLuTongUpdater.extractUrls(text, 'tempUrl');
    return info;
  }

  private static extractUrls(text: string, key: string): string[] {
    const list: string[] = [];
    const m = new RegExp('"' + key + '"\\s*:\\s*\\[([\\s\\S]*?)\\]').exec(text);
    if (!m) return list;
    const re = /"(https?:\/\/[^"]+)"/g;
    let u: RegExpExecArray | null;
    while ((u = re.exec(m[1])) !== null) list.push(u[1]);
    return list;
  }

  private async downloadFirst(urls: string[], target: string): Promise<boolean> {
    for (let i = 0; i < urls.length; i++) {
      try {
        await this.bridge.download(urls[i], target);
        if (await this.bridge.exists(target)) return true;
      } catch (error) {
        this.log('下载失败（' + urls[i] + '）：' + String(error));
      }
    }
    return false;
  }

  /** 先解包到临时目录验包，确认关键文件存在后才覆盖 runtime。 */
  private async extractArchive(zipPath: string, destination: string): Promise<void> {
    const staging = joinPath(this.cacheRoot, '_unzip');
    await this.bridge.removePath(staging);
    await this.bridge.makeDir(staging);
    await this.bridge.unzip(zipPath, staging);
    const names = await this.bridge.listDir(staging);
    // 路路通新版数据包使用 t.i / s.i / t.rule，旧包可能使用 t_i / s_i / t_rule。
    // 两种命名都要认，否则会把正常数据包误判成坏包。
    const upper = names.map((n) => n.toUpperCase());
    const hasTrainIndex = upper.indexOf('T.I') >= 0 || upper.indexOf('T_I') >= 0;
    const hasStationIndex = upper.indexOf('S.I') >= 0 || upper.indexOf('S_I') >= 0;
    const hasRule = upper.indexOf('T.RULE') >= 0 || upper.indexOf('T_RULE') >= 0;
    if (!hasTrainIndex || !hasStationIndex || !hasRule) {
      throw new Error('离线数据包缺少 t_i / s_i / t_rule（或 t.i / s.i / t.rule），已放弃写入；实际文件：' + names.join(', '));
    }
    let datCount = 0;
    await this.bridge.makeDir(destination);
    for (let i = 0; i < names.length; i++) {
      const name = names[i];
      const u = name.toUpperCase();
      let target: string | null = null;
      let m = /^S(\d+)\.DAT$/.exec(u);
      if (m) {
        target = 's' + m[1] + '.dat';
      } else {
        m = /^T(\d+)\.DAT$/.exec(u);
        if (m) {
          target = 't' + m[1] + '.dat';
          datCount++;
        } else if (u === 'S.I') target = 's_i';
        else if (u === 'T.I') target = 't_i';
        else if (u === 'T.RULE') target = 't_rule';
        else target = name;
      }
      const bytes = await this.bridge.readBytes(joinPath(staging, name));
      await this.bridge.writeBytes(joinPath(destination, target), bytes);
    }
    if (datCount === 0) throw new Error('离线数据包中没有 t*.dat，已放弃写入');
    await this.bridge.removePath(staging);
  }

  private static isNewerVersion(remote: string, local: string): boolean {
    if (!local) return !!remote;
    if (!remote) return false;
    const a = Number(remote);
    const b = Number(local);
    if (Number.isFinite(a) && Number.isFinite(b)) return a > b;
    return remote > local;
  }

  private static async readTextFile(bridge: PlatformBridge, path: string): Promise<string> {
    try {
      if (!(await bridge.exists(path))) return '';
      return (await bridge.readText(path)).trim();
    } catch (_error) {
      return '';
    }
  }

  private static async readIndexFile(bridge: PlatformBridge, path: string): Promise<string[]> {
    const items: string[] = [];
    try {
      if (!(await bridge.exists(path))) return items;
      const bytes = await bridge.readBytes(path);
      if (bytes.length < 2) return items;
      const count = ((bytes[0] << 8) | bytes[1]) >>> 0;
      let offset = 2;
      for (let i = 0; i < count && offset + 2 <= bytes.length; i++) {
        const len = ((bytes[offset] << 8) | bytes[offset + 1]) >>> 0;
        offset += 2;
        if (offset + len > bytes.length) break;
        let text = '';
        for (let k = offset; k < offset + len; k++) text += String.fromCharCode(bytes[k]);
        // 索引文件为 UTF-8；桥接层不参与二进制解析时用 TextDecoder 可用则解码
        items.push(decodeUtf8(bytes.subarray(offset, offset + len), text));
        offset += len;
      }
    } catch (_error) {
      return [];
    }
    return items;
  }

  private static async readRuleFile(bridge: PlatformBridge, path: string): Promise<string[]> {
    const rules: string[] = [];
    try {
      if (!(await bridge.exists(path))) return rules;
      const lines = splitLines(await bridge.readText(path));
      for (let i = 0; i < lines.length; i++) {
        const t = lines[i].trim();
        if (t) rules.push(t);
      }
    } catch (_error) {
      return [];
    }
    return rules;
  }

  // ---------- t*.dat 解析 ----------

  private static readUInt16BE255(b: Uint8Array, o: number): number {
    return b[o] * 255 + b[o + 1];
  }

  private static readUInt32Base128(b: Uint8Array, o: number): number {
    return b[o] + b[o + 1] * 128 + b[o + 2] * 16384 + b[o + 3] * 2097152;
  }

  static async parseAllBuckets(
    bridge: PlatformBridge,
    root: string,
    prefix: string,
    date: Date,
    trainNames: string[],
    stationNames: string[],
    rules: string[],
  ): Promise<TimetableRecord[]> {
    const results: TimetableRecord[] = [];
    let files: string[] = [];
    try {
      files = await bridge.listDir(root);
    } catch (_error) {
      return results;
    }
    const ordered = files.filter((f) => new RegExp('^' + prefix + '\\d+\\.dat$', 'i').test(f));
    ordered.sort((a, b) => LuLuTongUpdater.bucketNumber(a, prefix) - LuLuTongUpdater.bucketNumber(b, prefix));
    for (let f = 0; f < ordered.length; f++) {
      let bytes: Uint8Array;
      try {
        bytes = await bridge.readBytes(joinPath(root, ordered[f]));
      } catch (_error) {
        continue;
      }
      let offset = 0;
      while (offset + 16 < bytes.length) {
        const trainIndex = LuLuTongUpdater.readUInt16BE255(bytes, offset);
        const stationCount = LuLuTongUpdater.readUInt16BE255(bytes, offset + 15);
        const payloadLength = 15 + stationCount * 7;
        const total = 2 + payloadLength;
        if (payloadLength <= 15 || offset + total > bytes.length) break;
        const payload = offset + 2;
        const startInt = LuLuTongUpdater.readUInt32Base128(bytes, payload + 3);
        const endInt = LuLuTongUpdater.readUInt32Base128(bytes, payload + 7);
        const ruleIndex = LuLuTongUpdater.readUInt16BE255(bytes, payload + 11);
        const startDate = LuLuTongUpdater.tryParseDate(startInt);
        const endDate = LuLuTongUpdater.tryParseDate(endInt);
        if (startDate !== null && endDate !== null &&
            LuLuTongUpdater.ruleRunsOnDate(startDate, endDate, date, ruleIndex, rules)) {
          const trainName = trainIndex < trainNames.length ? trainNames[trainIndex] : '';
          const displayNames = LuLuTongUpdater.expandTrainDisplayNames(trainName);
          if (displayNames.length > 0) {
            const stopLines: string[] = [];
            for (let i = 0; i < stationCount; i++) {
              const so = payload + 15 + i * 7;
              if (so + 6 >= bytes.length) break;
              const sidx = LuLuTongUpdater.readUInt16BE255(bytes, so);
              const arrH = bytes[so + 2];
              const arrM = bytes[so + 3];
              const stop = bytes[so + 4];
              if (sidx < 0 || sidx >= stationNames.length) continue;
              const sname = stationNames[sidx];
              if (!sname) continue;
              const depTotal = arrH * 60 + arrM + stop;
              const depH = Math.floor(depTotal / 60) % 24;
              const depM = depTotal % 60;
              if (arrH > 23 || arrM > 59) continue;
              stopLines.push(sname + '\t' + LuLuTongUpdater.hm(arrH, arrM) + '\t' + LuLuTongUpdater.hm(depH, depM));
            }
            for (let d = 0; d < displayNames.length; d++) {
              const rec = LuLuTongUpdater.makeRecord(trainIndex, displayNames[d], stopLines);
              results.push(rec);
            }
          }
        }
        offset += total;
      }
    }
    return results;
  }

  private static makeRecord(trainIndex: number, displayName: string, stopLines: string[]): TimetableRecord {
    const code = displayName;
    const typeChar = code.length > 0 ? code.charAt(0) : 'N';
    let typeRank = TYPE_ORDER.length;
    for (let i = 0; i < TYPE_ORDER.length; i++) {
      if (TYPE_ORDER[i] === typeChar) {
        typeRank = i;
        break;
      }
    }
    const m = /^([A-Z])(\d+)(.*)$/.exec(code);
    const numberValue = m ? Math.min(Number(m[2]), 2147483647) : Number.MAX_SAFE_INTEGER;
    return {
      trainIndex, displayName, typeChar, typeRank,
      numberValue: Number.isFinite(numberValue) ? numberValue : Number.MAX_SAFE_INTEGER,
      tail: m ? m[3] : code,
      stationLines: stopLines.slice(),
    };
  }

  private static bucketNumber(path: string, prefix: string): number {
    const m = new RegExp(prefix + '(\\d+)\\.dat', 'i').exec(path);
    if (!m) return Number.MAX_SAFE_INTEGER;
    const n = Number(m[1]);
    return Number.isFinite(n) ? n : Number.MAX_SAFE_INTEGER;
  }

  private static tryParseDate(value: number): Date | null {
    if (value <= 19000101 || value >= 30000101) return null;
    const s = '' + value;
    if (s.length !== 8) return null;
    const y = Number(s.slice(0, 4));
    const m = Number(s.slice(4, 6));
    const d = Number(s.slice(6, 8));
    const date = new Date(y, m - 1, d);
    if (date.getFullYear() !== y || date.getMonth() !== m - 1 || date.getDate() !== d) return null;
    return date;
  }

  private static ruleRunsOnDate(start: Date, end: Date, target: Date, ruleIndex: number, rules: string[]): boolean {
    if (target < start || target > end) return false;
    if (ruleIndex < 0 || ruleIndex >= rules.length) return true;
    const parts = rules[ruleIndex].split(/[\s\t]+/).filter((x) => x.length > 0);
    if (parts.length < 2) return true;
    const periodNumber = Number(parts[0]);
    const mask = Number(parts[1]);
    if (!Number.isFinite(periodNumber) || !Number.isFinite(mask)) return true;
    const period = periodNumber <= 0 ? 1 : periodNumber;
    const days = Math.floor((target.getTime() - start.getTime()) / 86400000);
    let bit = days % period;
    if (bit < 0) bit += period;
    return Math.floor(mask / Math.pow(2, bit)) % 2 !== 0;
  }

  private static hm(h: number, m: number): string {
    return (h < 10 ? '0' + h : '' + h) + ':' + (m < 10 ? '0' + m : '' + m);
  }

  private static expandTrainDisplayNames(trainName: string): string[] {
    const names: string[] = [];
    if (!trainName) return names;
    const parts = trainName.split('/');
    for (let i = 0; i < parts.length; i++) {
      const item = ServiceCalendar.baseCode(parts[i]);
      if (!item) continue;
      if (names.indexOf(item) < 0) names.push(item);
    }
    return names;
  }

  // ---------- sch.dat 停运 ----------

  private static async readCancellations(bridge: PlatformBridge, path: string): Promise<Map<number, number[][]>> {
    const result = new Map<number, number[][]>();
    try {
      if (!(await bridge.exists(path))) return result;
      const b = await bridge.readBytes(path);
      let o = 0;
      while (o + 4 <= b.length) {
        const train = b[o] * 255 + b[o + 1];
        const station = b[o + 2] * 255 + b[o + 3];
        o += 4;
        if (o >= b.length) break;
        const n = b[o++];
        for (let i = 0; i < n; i++) {
          if (o + 9 > b.length) return result;
          const kind = b[o++];
          const from = LuLuTongUpdater.readDate128(b, o);
          const to = LuLuTongUpdater.readDate128(b, o + 4);
          o += 8;
          if (kind === 0) o += 3;
          if (station === 16384) {
            let list = result.get(train);
            if (!list) {
              list = [];
              result.set(train, list);
            }
            list.push([kind, from, to]);
          }
        }
      }
    } catch (_error) {
      return result;
    }
    return result;
  }

  private static readDate128(b: Uint8Array, o: number): number {
    return b[o] + b[o + 1] * 128 + b[o + 2] * 16384 + b[o + 3] * 2097152;
  }

  private static markCancelled(
    records: TimetableRecord[], date: Date, cancellations: Map<number, number[][]>,
  ): string[] {
    const day = Number(dateKey(date.getFullYear(), date.getMonth() + 1, date.getDate()));
    const codes: string[] = [];
    const seen = new Set<string>();
    for (let i = 0; i < records.length; i++) {
      const rec = records[i];
      const list = cancellations.get(rec.trainIndex);
      if (!list) continue;
      let state = -1;
      for (let k = 0; k < list.length; k++) {
        const r = list[k];
        if (day < r[1] || day > r[2]) continue;
        if (state === -1 && r[0] !== 2) state = r[0];
        else if (state === 0 && r[0] === 1) state = 1;
        else if (state === 1 && r[0] === 2) state = 2;
        else if (state === 2 && r[0] === 0) state = 0;
      }
      if (state !== 1) continue;
      rec.cancelled = true;
      const parts = rec.displayName.split('/');
      for (let k = 0; k < parts.length; k++) {
        const code = ServiceCalendar.baseCode(parts[k]);
        if (!code || seen.has(code)) continue;
        seen.add(code);
        codes.push(code);
      }
    }
    return codes;
  }

  // ---------- 12306 补录 / 安全规则 ----------

  /**
   * 读取用户地点对：安卓/浏览器设置文件就在 dataDir，桌面端在 dataDir 的上一级
   * （去掉末尾的「初始化文件」）。任一路径不存在、无有效地点对或读取异常时继续下一处，
   * 全部失败返回空数组，绝不阻塞一键更新。
   */
  private async readUserPairs(): Promise<UserStationPair[]> {
    const candidates: string[] = [this.dataDir];
    const parent = (this.dataDir || '').replace(/[\\/]初始化文件\s*$/, '');
    if (parent && parent !== this.dataDir) candidates.push(parent);
    for (let i = 0; i < candidates.length; i++) {
      const baseDir = candidates[i];
      try {
        if (!(await this.bridge.exists(AppSettings.settingsPath(baseDir)))) continue;
        const settings = await AppSettings.load(this.bridge, baseDir);
        const pairs = buildUserPairs(settings);
        if (pairs.length > 0) return pairs;
      } catch (_error) {
        // 设置文件损坏或平台桥异常：按空历史处理，继续尝试下一个候选目录
      }
    }
    return [];
  }

  private async supplementFrom12306(records: TimetableRecord[], date: Date, runtime: string): Promise<number> {
    const existing = new Set<string>();
    for (let i = 0; i < records.length; i++) {
      const parts = records[i].displayName.split('/');
      for (let k = 0; k < parts.length; k++) {
        const code = ServiceCalendar.baseCode(parts[k]);
        if (code) existing.add(code);
      }
    }
    const freq = new Map<string, number>();
    for (let i = 0; i < records.length; i++) {
      const seenInTrain = new Set<string>();
      const lines = records[i].stationLines;
      for (let k = 0; k < lines.length; k++) {
        const tab = lines[k].indexOf('\t');
        if (tab <= 0) continue;
        const name = lines[k].slice(0, tab).trim();
        if (!name || seenInTrain.has(name)) continue;
        seenInTrain.add(name);
        freq.set(name, (freq.get(name) || 0) + 1);
      }
    }
    const ranked = Array.from(freq.entries()).sort((a, b) => b[1] - a[1]);
    const userPairs = await this.readUserPairs();
    const userStations = collectUserStations(records, userPairs);
    // 表外用户站（离线表没有、但用户输过的冷门/临客站）先补入候选，避免被频率榜过滤掉。
    const candidates = mergeMissingUserStations(ranked.map((entry) => entry[0]), userStations);
    // 三段式排序：用户相关站 → 京津冀/东北 → 其余高频站；组内保持频率降序，总数上限 200。
    const stations = orderStationsByUserFirst(candidates, userStations);

    if (!this.bridge.capabilities.canNetwork) {
      this.log('当前环境没有联网能力，跳过 12306 临客补录');
      return 0;
    }
    let userCount = 0;
    let regionCount = 0;
    for (let i = 0; i < stations.length; i++) {
      if (userStations.has(stations[i])) userCount++;
      else if (isRegionPriorityStation(stations[i])) regionCount++;
    }
    const restCount = stations.length - userCount - regionCount;
    this.log('车站大屏优先查询：用户相关站 ' + userCount + ' 站、京津冀/东北 ' + regionCount +
      ' 站、其余 ' + restCount + ' 站（总上限200，实际查询上限160）');
    const result = await ServiceCalendar.discoverByStations(date, stations, this.bridge, runtime, (s) => this.log(s));
    if (this.snapshot.identityWriter && result.trains.length > 0) {
      const serviceDate = isoDate(date);
      const checkedAt = Date.now();
      const identities: TrainIdentityRecord[] = [];
      for (let i = 0; i < result.trains.length; i++) {
        const train = result.trains[i];
        if (!train.trainNo) continue;
        identities.push({
          trainCode: train.code,
          serviceDate,
          trainNo: train.trainNo,
          checkedAt,
          source: '12306-station-board',
        });
      }
      try {
        const written = await this.snapshot.identityWriter.writeTrains(identities);
        if (written > 0) this.log('已记录 ' + written + ' 趟 12306 车次身份');
      } catch (error) {
        this.log('车次身份写入失败（不影响同步）：' + String(error));
      }
    }
    let added = 0;
    for (let i = 0; i < result.trains.length; i++) {
      const d: DiscoveredTrain = result.trains[i];
      if (existing.has(d.code)) continue;
      if (await ServiceCalendar.check(d.code, date, this.bridge) !== 1) continue;
      const stops = await ServiceCalendar.fetchStops(d.trainNo, date, this.bridge);
      if (stops.length < 2) continue;
      records.push(LuLuTongUpdater.makeRecord(-1, d.code, stops));
      existing.add(d.code);
      added++;
      if (added % 20 === 0) this.log('已补录 ' + added + ' 趟 12306 车次 ...');
      await this.bridge.sleep(60);
    }
    return added;
  }

  private async backupDataFiles(): Promise<void> {
    try {
      const now = new Date();
      const stamp = dateKey(now.getFullYear(), now.getMonth() + 1, now.getDate()) + '_' +
        (now.getHours() < 10 ? '0' + now.getHours() : '' + now.getHours()) +
        (now.getMinutes() < 10 ? '0' + now.getMinutes() : '' + now.getMinutes()) +
        (now.getSeconds() < 10 ? '0' + now.getSeconds() : '' + now.getSeconds());
      const dir = joinPath(joinPath(this.dataDir, '备份'), stamp);
      await this.bridge.makeDir(dir);
      const names = ['列车时刻表.txt', '车次双编号.txt', '全国火车站列表.txt', '火车站经纬度.txt'];
      for (let i = 0; i < names.length; i++) {
        const src = joinPath(this.dataDir, names[i]);
        if (await this.bridge.exists(src)) await this.bridge.copyFile(src, joinPath(dir, names[i]));
      }
      this.log('已备份原初始化文件到 ' + dir);
      await LuLuTongUpdater.cleanupBackups(this.bridge, joinPath(this.dataDir, '备份'));
    } catch (error) {
      this.log('备份失败（不影响更新）：' + String(error));
    }
  }

  private static async cleanupBackups(bridge: PlatformBridge, root: string): Promise<void> {
    try {
      if (!(await bridge.exists(root))) return;
      const dirs = (await bridge.listDir(root)).slice().sort();
      while (dirs.length > 5) {
        await bridge.removePath(joinPath(root, dirs.shift() as string));
      }
    } catch (_error) {
      // 清理失败不影响更新
    }
  }

  private static async countTrainsInFile(bridge: PlatformBridge, path: string): Promise<number> {
    if (!(await bridge.exists(path))) return 0;
    const lines = splitLines(await bridge.readText(path));
    let count = 0;
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i].trim();
      if (!line || line.indexOf('\t') >= 0) continue;
      if (/^[A-Za-z][A-Za-z0-9]*(?:\/[A-Za-z0-9]+)*$/.test(line) || /^\d{1,5}$/.test(line)) count++;
    }
    return count;
  }

  // ---------- 导出 ----------

  /** 生成一份时刻表文本；主表与日期快照共用同一份内容。 */
  static buildTimetableText(date: Date, version: string, records: TimetableRecord[]): string {
    records.sort((a, b) => {
      if (a.typeRank !== b.typeRank) return a.typeRank - b.typeRank;
      if (a.numberValue !== b.numberValue) return a.numberValue - b.numberValue;
      let c = a.tail < b.tail ? -1 : (a.tail > b.tail ? 1 : 0);
      if (c !== 0) return c;
      c = a.displayName < b.displayName ? -1 : (a.displayName > b.displayName ? 1 : 0);
      if (c !== 0) return c;
      return a.trainIndex - b.trainIndex;
    });
    const counts = new Map<string, number>();
    for (let i = 0; i < records.length; i++) {
      const t = records[i].typeChar;
      counts.set(t, (counts.get(t) || 0) + 1);
    }
    const parts: string[] = [];
    for (let i = 0; i < TYPE_ORDER.length; i++) {
      const t = TYPE_ORDER[i];
      if (counts.has(t)) parts.push(t + '有' + counts.get(t) + '趟');
    }
    let other = 0;
    counts.forEach((count, t) => {
      if (TYPE_ORDER.indexOf(t) < 0) other += count;
    });
    if (other > 0) parts.push('其他有' + other + '趟');

    const lines: string[] = [
      '此文件由 列车中转查询v3.2 根据 LuLuTong 离线时刻表生成，并按 12306 当日车次清单补录临客',
      '离线数据版本：' + version,
      '开行日期：' + slashDate(date),
      '本日，全国列车' + parts.join('，') + '，共计' + records.length + '趟。',
      '没有车型字母的车次，导出时统一加字母 N 开头。',
      '时刻仅显示 HH:mm，不额外标注跨日信息。',
      '车次与车次之间使用空行分隔。',
      '',
    ];
    for (let i = 0; i < records.length; i++) {
      if (records[i].cancelled) lines.push('@cancelled');
      lines.push(records[i].displayName);
      for (let j = 0; j < records[i].stationLines.length; j++) lines.push(records[i].stationLines[j]);
      lines.push('');
    }
    return joinLines(lines);
  }

  static async writeTimetable(
    bridge: PlatformBridge, path: string, date: Date, version: string, records: TimetableRecord[],
  ): Promise<void> {
    await bridge.writeText(path, LuLuTongUpdater.buildTimetableText(date, version, records), true);
  }

  static async writeDualNumbers(
    bridge: PlatformBridge, path: string, version: string, trainNames: string[],
  ): Promise<void> {
    const pairs: string[][] = [];
    const seen = new Set<string>();
    const skipped: string[] = [];
    for (let i = 0; i < trainNames.length; i++) {
      const name = trainNames[i];
      if (!name || name.indexOf('/') < 0) continue;
      const names = LuLuTongUpdater.expandTrainDisplayNames(name);
      if (names.length !== 2) {
        skipped.push(name);
        continue;
      }
      const a = LuLuTongUpdater.toDualCode(names[0]);
      const b = LuLuTongUpdater.toDualCode(names[1]);
      if (a === b) continue;
      const key = a + '|' + b;
      if (seen.has(key)) continue;
      seen.add(key);
      pairs.push([a, b]);
    }
    pairs.sort((x, y) => {
      const c = x[1] < y[1] ? -1 : (x[1] > y[1] ? 1 : 0);
      return c !== 0 ? c : (x[0] < y[0] ? -1 : (x[0] > y[0] ? 1 : 0));
    });
    const now = new Date();
    const pad = (n: number): string => (n < 10 ? '0' + n : '' + n);
    const stamp = now.getFullYear() + '/' + pad(now.getMonth() + 1) + '/' + pad(now.getDate()) + ' ' +
      pad(now.getHours()) + ':' + pad(now.getMinutes()) + ':' + pad(now.getSeconds());
    const lines: string[] = [
      stamp,
      '列车朝向北京行驶时（从支线到干线）称为上行，编号通常为偶数车次，',
      '列车背向北京行驶时（从干线到支线）称为下行，编号通常为奇数车次。',
      '因此，有些列车会双编号。',
      '本文件由 列车中转查询v3.2 根据 LuLuTong 离线时刻表自动生成，记录了全国有哪些车次是双编号的。',
      '离线数据版本：' + version,
      '本次共写入 ' + pairs.length + ' 组双编号车次。',
      '每行2个车次之间以tab键分隔，允许有任意个空行。',
      '像 C15/C18 这样的合并车次名，也会拆分后写入本文件。',
    ];
    if (skipped.length > 0) {
      skipped.sort();
      lines.push('以下多编号车次因超过2个编号，未按双编号格式写入：' + skipped.join('，'));
    }
    lines.push('');
    for (let i = 0; i < pairs.length; i++) lines.push(pairs[i][0] + '\t' + pairs[i][1]);
    await bridge.writeText(path, joinLines(lines), true);
  }

  private static toDualCode(name: string): string {
    const m = /^([A-Z])(\d+)/.exec(name);
    return m ? m[1] + m[2] : name;
  }

  static async updateStationFiles(
    bridge: PlatformBridge,
    dataDir: string,
    records: TimetableRecord[],
    addShiGang: boolean,
  ): Promise<{ added: number; missingCoord: number }> {
    let added = 0;
    let missingCoord = 0;
    const listPath = joinPath(dataDir, '全国火车站列表.txt');
    const coordPath = joinPath(dataDir, '火车站经纬度.txt');

    const names: string[] = [];
    const seen = new Set<string>();
    const listLines = splitLines(await bridge.readText(listPath));
    for (let i = 0; i < listLines.length; i++) {
      const n = listLines[i].trim();
      if (!n || seen.has(n)) continue;
      seen.add(n);
      names.push(n);
    }
    const coords = new Map<string, string>();
    const coordOrder: string[] = [];
    const coordLines = splitLines(await bridge.readText(coordPath));
    for (let i = 0; i < coordLines.length; i++) {
      const parts = coordLines[i].split('\t');
      if (parts.length < 2) continue;
      const n = parts[0].trim();
      const v = parts[1].trim();
      if (!n || n === '火车站名' || coords.has(n)) continue;
      coords.set(n, v);
      coordOrder.push(n);
    }

    if (addShiGang) {
      for (let i = 0; i < SHI_GANG_NAMES.length; i++) {
        const name = SHI_GANG_NAMES[i];
        if (!seen.has(name)) {
          seen.add(name);
          names.push(name);
          added++;
        }
        if (!coords.has(name)) {
          coords.set(name, SHI_GANG_COORDS[i][0].toFixed(12) + ',' + SHI_GANG_COORDS[i][1].toFixed(12));
          coordOrder.push(name);
        }
      }
    }
    for (let i = 0; i < records.length; i++) {
      const lines = records[i].stationLines;
      for (let j = 0; j < lines.length; j++) {
        const tab = lines[j].indexOf('\t');
        if (tab <= 0) continue;
        const n = lines[j].slice(0, tab).trim();
        if (!n) continue;
        if (!seen.has(n)) {
          seen.add(n);
          names.push(n);
          added++;
        }
      }
    }
    for (let i = 0; i < names.length; i++) {
      const n = names[i];
      if (coords.has(n)) continue;
      const index = SHI_GANG_NAMES.indexOf(n);
      if (index >= 0) {
        coords.set(n, SHI_GANG_COORDS[index][0].toFixed(12) + ',' + SHI_GANG_COORDS[index][1].toFixed(12));
        coordOrder.push(n);
      } else {
        missingCoord++;
      }
    }
    await bridge.writeText(listPath, joinLines(names), false);
    const outLines = ['火车站名\t经纬度'];
    for (let i = 0; i < coordOrder.length; i++) outLines.push(coordOrder[i] + '\t' + coords.get(coordOrder[i]));
    await bridge.writeText(coordPath, joinLines(outLines), false);
    return { added, missingCoord };
  }
}

/** 纯 TS UTF-8 解码（含中文），避免依赖宿主 TextDecoder，兼容低版本运行时。 */
function decodeUtf8(bytes: Uint8Array, _fallback: string): string {
  let out = '';
  for (let i = 0; i < bytes.length;) {
    const b0 = bytes[i];
    if (b0 < 0x80) {
      out += String.fromCharCode(b0);
      i += 1;
      continue;
    }
    let cp = 0;
    let len = 0;
    if ((b0 & 0xe0) === 0xc0) {
      cp = b0 & 0x1f;
      len = 2;
    } else if ((b0 & 0xf0) === 0xe0) {
      cp = b0 & 0x0f;
      len = 3;
    } else if ((b0 & 0xf8) === 0xf0) {
      cp = b0 & 0x07;
      len = 4;
    } else {
      out += String.fromCharCode(b0);
      i += 1;
      continue;
    }
    if (i + len > bytes.length) break;
    for (let k = 1; k < len; k++) cp = (cp << 6) | (bytes[i + k] & 0x3f);
    out += String.fromCharCode(cp);
    i += len;
  }
  return out;
}
