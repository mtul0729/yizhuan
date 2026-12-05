import type { PlatformBridge } from './bridge';
import type { TimetableData } from './timetable';
import type { ManualApplyResult, ManualStop } from './types';
import { Train } from './types';
import { formatHm, joinLines, joinPath, parseIntStrict, splitLines } from './text';

/** 手动补站：独立文件保存、一键更新不覆盖、载入时刻表后立即合并。 */
export class ManualStopStore {
  static filePath(dataDir: string): string {
    return joinPath(dataDir, '手动停靠站.txt');
  }

  private static isComment(line: string): boolean {
    return line.charAt(0) === '#' || line.indexOf('//') === 0 || line.charAt(0) === ';';
  }

  /**
   * "HH:MM" / "次日HH:MM" / "第2天HH:MM" / "+1 HH:MM" / "自动HH:MM" → 时钟分钟与天数。
   * day=-1 表示未指定，由程序按前后站推断。
   */
  static parseClock(text: string): { ok: boolean; clock: number; day: number } {
    let clock = -1;
    let day = -1;
    if (!text) return { ok: false, clock, day };
    let s = text.trim();
    if (s.indexOf('次日') === 0) {
      day = 1;
      s = s.slice(2).trim();
    } else if (s.indexOf('第') === 0) {
      const close = s.indexOf('天');
      if (close > 1) {
        const d = parseIntStrict(s.slice(1, close));
        if (!Number.isNaN(d) && d >= 0 && d <= 9) {
          day = d;
          s = s.slice(close + 1).trim();
        }
      }
    } else if (s.charAt(0) === '+') {
      const space = s.indexOf(' ');
      if (space > 1) {
        const d = parseIntStrict(s.slice(1, space));
        if (!Number.isNaN(d) && d >= 0 && d <= 9) {
          day = d;
          s = s.slice(space + 1).trim();
        }
      }
    }
    const colon = s.indexOf(':');
    if (colon <= 0) return { ok: false, clock, day };
    const h = parseIntStrict(s.slice(0, colon));
    const m = parseIntStrict(s.slice(colon + 1));
    if (Number.isNaN(h) || Number.isNaN(m) || h < 0 || h > 23 || m < 0 || m > 59) {
      return { ok: false, clock, day };
    }
    clock = h * 60 + m;
    return { ok: true, clock, day };
  }

  static async load(bridge: PlatformBridge, dataDir: string): Promise<ManualStop[]> {
    const list: ManualStop[] = [];
    const checkedAt = new Date().toISOString();
    let lines: string[] = [];
    try {
      if (await bridge.exists(ManualStopStore.filePath(dataDir))) {
        lines = splitLines(await bridge.readText(ManualStopStore.filePath(dataDir)));
      }
    } catch (_error) {
      return list;
    }
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i].trim();
      if (!line || ManualStopStore.isComment(line)) continue;
      let p = line.split('\t');
      if (p.length < 4) p = line.split(/[\u3000 ,]+/).filter((s) => s.length > 0);
      if (p.length < 4) continue;
      const arr = ManualStopStore.parseClock(p[2]);
      const dep = ManualStopStore.parseClock(p[3]);
      if (!arr.ok || !dep.ok) continue;
      let day = arr.day >= 0 ? arr.day : dep.day;
      if (p.length >= 5) {
        const d = p[4].trim();
        if (d === '自动') day = -1;
        else {
          const explicitDay = parseIntStrict(d);
          if (!Number.isNaN(explicitDay) && explicitDay >= 0 && explicitDay <= 9) day = explicitDay;
        }
      }
      const code = p[0].trim().toUpperCase();
      const station = p[1].trim();
      if (!code || !station) continue;
      list.push({
        code,
        station,
        arr: arr.clock,
        dep: dep.clock,
        day,
        sourceLine: i + 1,
        source: '手动停靠站.txt',
        checkedAt,
      });
    }
    return list;
  }

  static async save(bridge: PlatformBridge, dataDir: string, stops: ManualStop[]): Promise<void> {
    const userComments: string[] = [];
    const path = ManualStopStore.filePath(dataDir);
    try {
      if (await bridge.exists(path)) {
        const lines = splitLines(await bridge.readText(path));
        for (let i = 0; i < lines.length; i++) {
          const line = lines[i].trim();
          if (!ManualStopStore.isComment(line)) continue;
          if (line.indexOf('格式：') >= 0 || line.indexOf('跨天由程序') >= 0) continue;
          userComments.push(line);
        }
      }
    } catch (_error) {
      // 保留旧注释失败时仍可写入补站数据
    }

    const lines: string[] = [
      '# 手工补录的停靠站：12306/离线库未显示、但实际停靠的站。',
      '# 格式：车次<Tab>站名<Tab>到达<Tab>出发<Tab>天数（每行一个站）',
      '# 天数列：自动=按前后站推断，0=当日，1=次日，2=第2天……',
      '# 时间也可以直接写 次日00:30 / 第2天00:30 / +1 00:30（优先于天数列）。',
      '# 也可以在软件的 “一键更新” 页点 “手动补站” 窗口添加。',
    ];
    for (let i = 0; i < userComments.length; i++) lines.push(userComments[i]);
    lines.push('');
    if (stops) {
      for (let i = 0; i < stops.length; i++) {
        const s = stops[i];
        lines.push(s.code + '\t' + s.station + '\t' + formatHm(s.arr) + '\t' +
          formatHm(s.dep) + '\t' + (s.day < 0 ? '自动' : '' + s.day));
      }
    }
    await bridge.writeText(path, joinLines(lines), false);
  }

  static normalize(code: string): string {
    return code ? code.trim().toUpperCase() : '';
  }

  /** 支持 G1234/G1235 双编号：输入任意编号都能找到。 */
  static findTrains(data: TimetableData, code: string): Train[] {
    const result: Train[] = [];
    const key = ManualStopStore.normalize(code);
    if (!key || !data) return result;
    for (let i = 0; i < data.trains.length; i++) {
      const t = data.trains[i];
      const parts = t.code.split('/');
      for (let k = 0; k < parts.length; k++) {
        if (ManualStopStore.normalize(parts[k]) === key) {
          result.push(t);
          break;
        }
      }
    }
    return result;
  }

  /** 必须在 AssignGroups 之前调用。 */
  static apply(data: TimetableData, stops: ManualStop[]): ManualApplyResult {
    const result: ManualApplyResult = { applied: 0, created: 0, skipped: 0, warnings: [] };
    if (!data || !stops || stops.length === 0) return result;

    const groups = new Map<string, ManualStop[]>();
    for (let i = 0; i < stops.length; i++) {
      const s = stops[i];
      const key = ManualStopStore.normalize(s.code);
      if (!key || !s.station) {
        result.skipped++;
        continue;
      }
      let group = groups.get(key);
      if (!group) {
        group = [];
        groups.set(key, group);
      }
      group.push(s);
    }

    groups.forEach((groupStops, key) => {
      const trains = ManualStopStore.findTrains(data, key);
      if (trains.length > 0) {
        // 双编号车次时刻完全相同，补站要同时作用到所有编号
        const targets: Train[] = [];
        const seen = new Set<Train>();
        for (let t = 0; t < trains.length; t++) {
          const same = ManualStopStore.findSameSchedule(data, trains[t]);
          for (let k = 0; k < same.length; k++) {
            if (!seen.has(same[k])) {
              seen.add(same[k]);
              targets.push(same[k]);
            }
          }
        }
        for (let t = 0; t < targets.length; t++) {
          for (let s = 0; s < groupStops.length; s++) {
            if (ManualStopStore.insertStop(data, targets[t], groupStops[s])) result.applied++;
            else result.skipped++;
          }
        }
        return;
      }

      if (groupStops.length >= 2) {
        const tr = ManualStopStore.buildManualTrain(data, key, groupStops);
        if (tr) {
          data.trains.push(tr);
          result.created++;
        } else {
          result.skipped++;
          result.warnings.push('车次 ' + key + ' 的手工站时间无法排序，已跳过');
        }
      } else {
        result.skipped++;
        result.warnings.push('车次 ' + key + ' 不在时刻表中，手工站不足 2 个，已跳过');
      }
    });
    return result;
  }

  private static findSameSchedule(data: TimetableData, refTrain: Train): Train[] {
    const result: Train[] = [];
    const key = ManualStopStore.scheduleKey(refTrain);
    if (!key) return result;
    for (let i = 0; i < data.trains.length; i++) {
      if (ManualStopStore.scheduleKey(data.trains[i]) === key) result.push(data.trains[i]);
    }
    return result;
  }

  private static scheduleKey(t: Train): string {
    if (!t || !t.stopStation) return '';
    let key = '';
    for (let i = 0; i < t.stopCount(); i++) {
      key += t.stopStation[i] + ':' + t.arr[i] + ':' + t.dep[i] + ';';
    }
    return key;
  }

  /** 按钟表时间与前后站推断天数并插入；原有各站时刻不变。 */
  static insertStop(data: TimetableData, tr: Train, stop: ManualStop): boolean {
    if (!data || !tr || !stop || !tr.stopStation) return false;
    if (stop.arr < 0 || stop.arr > 1439) return false;

    const sid = data.newStation(stop.station);
    for (let i = 0; i < tr.stopCount(); i++) if (tr.stopStation[i] === sid) return false;
    data.served.add(sid);

    const n = tr.stopCount();
    let dwell = stop.dep - stop.arr;
    if (dwell <= 0) dwell += 1440;
    if (dwell <= 0 || dwell > 240) dwell = 1;

    let bestAbs: number;
    let bestIdx: number;
    if (stop.day >= 0) {
      bestAbs = stop.arr + stop.day * 1440;
      bestIdx = n;
      for (let i = 0; i < n; i++) {
        if (tr.arr[i] > bestAbs) {
          bestIdx = i;
          break;
        }
      }
    } else {
      bestAbs = stop.arr;
      bestIdx = n;
      let bestScore = Number.MAX_SAFE_INTEGER;
      for (let day = 0; day <= 3; day++) {
        const abs = stop.arr + day * 1440;
        let idx = n;
        for (let i = 0; i < n; i++) {
          if (tr.arr[i] > abs) {
            idx = i;
            break;
          }
        }
        const lo = idx > 0 ? tr.dep[idx - 1] : 0;
        const hasHi = idx < n;
        const hi = hasHi ? tr.arr[idx] : 0;
        let score: number;
        if (abs < lo) score = lo - abs;
        else if (hasHi && abs > hi) score = abs - hi;
        else score = 0;
        if (score < bestScore) {
          bestScore = score;
          bestAbs = abs;
          bestIdx = idx;
        }
        if (score === 0) break;
      }
    }

    const ss = new Int32Array(n + 1);
    const aa = new Int32Array(n + 1);
    const dd = new Int32Array(n + 1);
    for (let i = 0; i < bestIdx; i++) {
      ss[i] = tr.stopStation[i];
      aa[i] = tr.arr[i];
      dd[i] = tr.dep[i];
    }
    ss[bestIdx] = sid;
    aa[bestIdx] = bestAbs;
    dd[bestIdx] = bestAbs + dwell;
    for (let i = bestIdx; i < n; i++) {
      ss[i + 1] = tr.stopStation[i];
      aa[i + 1] = tr.arr[i];
      dd[i + 1] = tr.dep[i];
    }
    tr.stopStation = ss;
    tr.arr = aa;
    tr.dep = dd;
    return true;
  }

  private static buildManualTrain(data: TimetableData, code: string, stops: ManualStop[]): Train | null {
    const ss: number[] = [];
    const aa: number[] = [];
    const dd: number[] = [];
    let day = 0;
    let lastDep = -1;
    for (let i = 0; i < stops.length; i++) {
      const s = stops[i];
      if (s.arr < 0 || s.arr > 1439) continue;
      let abs: number;
      if (s.day >= 0) {
        abs = s.arr + s.day * 1440;
        let bump = 0;
        while (abs < lastDep && bump < 5) {
          bump++;
          abs += 1440;
        }
      } else {
        abs = s.arr + day * 1440;
        while (abs < lastDep && day < 5) {
          day++;
          abs = s.arr + day * 1440;
        }
      }
      let dwell = s.dep - s.arr;
      if (dwell <= 0) dwell += 1440;
      if (dwell <= 0 || dwell > 240) dwell = 1;
      const sid = data.newStation(s.station);
      if (ss.length > 0 && ss[ss.length - 1] === sid) continue;
      ss.push(sid);
      aa.push(abs);
      dd.push(abs + dwell);
      lastDep = abs + dwell;
    }
    if (ss.length < 2) return null;

    const tr = new Train(code, /^[A-Za-z]/.test(code) ? code.charAt(0).toUpperCase() : 'N');
    tr.stopStation = new Int32Array(ss);
    tr.arr = new Int32Array(aa);
    tr.dep = new Int32Array(dd);
    tr.numberValue = Number.MAX_SAFE_INTEGER;
    tr.tail = code;
    for (let i = 0; i < ss.length; i++) data.served.add(ss[i]);
    return tr;
  }
}
