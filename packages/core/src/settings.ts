import type { PlatformBridge } from './bridge';
import { PRODUCT_MAX_TRANSFERS, PRODUCT_SEARCH_DEFAULTS } from './searchRequest';
import { joinLines, joinPath, parseIntStrict, splitLines } from './text';

/** 设置与站名历史，逐项对应原版 AppSettings（设置.ini）。 */
export class AppSettings {
  dataDir: string = '';
  fromStation: string = '';
  /** 出发地选择城市时的城市名；为空表示按单站搜索。 */
  fromCity: string = '';
  toStation: string = '';
  /** 目的地选择城市时的城市名；为空表示按单站搜索。 */
  toCity: string = '';
  departDate: string = '';
  departTime: string = '07:00';
  departTimeLatest: string = '23:59';
  /** 到达时间上限（HH:mm）；空字符串表示不限。 */
  arriveBefore: string = '';
  /** 最晚到达是否为次日该时刻（勾选后仅保留次日到达的方案）。 */
  arriveNextDay: boolean = false;
  /** 最晚到达是否为出发当天（勾选后仅保留当天到达的方案）。 */
  arriveSameDay: boolean = false;
  /** 多换乘允许隔夜衔接（单次等待最多 12 小时，总时长最多 48 小时）。 */
  allowOvernightTransfer: boolean = false;
  /** 一次搜索同时比较出发日前后各一天；由 Web 端发起多次单日查询。 */
  adjacentDates: boolean = false;
  transferText: string = '';
  restrictTransfers: boolean = false;
  mustPassTransfer: boolean = false;
  maxTransfers: number = PRODUCT_SEARCH_DEFAULTS.maxTransfers;
  minTransfer: number = PRODUCT_SEARCH_DEFAULTS.minTransferMinutes;
  topK: number = PRODUCT_SEARCH_DEFAULTS.resultLimit;
  types: string = PRODUCT_SEARCH_DEFAULTS.allowedTypes.join('');
  banned: string = '';
  includeTemp: boolean = true;
  addShiGang: boolean = true;
  tkAsEmu: boolean = false;
  extraHours: number = 6;
  excludeNoHardSeat: boolean = false;
  excludeSoftOnly: boolean = false;
  anyTime: boolean = false;
  fromHistory: string[] = [];
  toHistory: string[] = [];

  static settingsPath(baseDir: string): string {
    return joinPath(baseDir, '设置.ini');
  }

  static async load(bridge: PlatformBridge, baseDir: string): Promise<AppSettings> {
    try {
      const path = AppSettings.settingsPath(baseDir);
      if (!(await bridge.exists(path))) return new AppSettings();
      return AppSettings.fromText(await bridge.readText(path));
    } catch (_error) {
      // 设置文件损坏时使用默认值
      return new AppSettings();
    }
  }

  /** 从 INI 正文解析；服务端与 CLI 共用，不依赖文件桥。 */
  static fromText(text: string): AppSettings {
    const s = new AppSettings();
    const lines = splitLines(text);
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i];
      const eq = line.indexOf('=');
      if (eq <= 0) continue;
      const key = line.slice(0, eq).trim();
      const value = line.slice(eq + 1).trim();
      const intValue = (): number => {
        const n = parseIntStrict(value);
        return Number.isNaN(n) ? Number.NaN : n;
      };
      switch (key) {
        case 'DataDir': s.dataDir = value; break;
        case 'FromStation': s.fromStation = value; break;
        case 'FromCity': s.fromCity = value; break;
        case 'ToStation': s.toStation = value; break;
        case 'ToCity': s.toCity = value; break;
        case 'DepartDate': s.departDate = value; break;
        case 'DepartTime': s.departTime = value; break;
        case 'DepartTimeLatest': s.departTimeLatest = value; break;
        case 'ArriveBefore': s.arriveBefore = value; break;
        case 'ArriveNextDay': s.arriveNextDay = value !== '0'; break;
        case 'ArriveSameDay': s.arriveSameDay = value !== '0'; break;
        case 'AllowOvernightTransfer':
          s.allowOvernightTransfer = value !== '0'; break;
        case 'AdjacentDates': s.adjacentDates = value !== '0'; break;
        case 'TransferText': s.transferText = value; break;
        case 'RestrictTransfers': s.restrictTransfers = value !== '0'; break;
        case 'MustPassTransfer': s.mustPassTransfer = value !== '0'; break;
        case 'MaxTransfers': {
          const n = intValue();
          if (!Number.isNaN(n)) s.maxTransfers = Math.min(PRODUCT_MAX_TRANSFERS, Math.max(0, n));
          break;
        }
        case 'MinTransfer': { const n = intValue(); if (!Number.isNaN(n)) s.minTransfer = n; break; }
        case 'TopK': { const n = intValue(); if (!Number.isNaN(n)) s.topK = n; break; }
        case 'Types': if (value.length > 0) s.types = value; break;
        case 'Banned': s.banned = value.replace(/\\n/g, '\n'); break;
        case 'IncludeTemp': s.includeTemp = value !== '0'; break;
        case 'AddShiGang': s.addShiGang = value !== '0'; break;
        case 'TkAsEmu': s.tkAsEmu = value !== '0'; break;
        case 'ExtraHours': { const n = intValue(); if (!Number.isNaN(n)) s.extraHours = n; break; }
        case 'ExcludeNoHardSeat': s.excludeNoHardSeat = value !== '0'; break;
        case 'ExcludeSoftOnly': s.excludeSoftOnly = value !== '0'; break;
        case 'AnyTime': s.anyTime = value !== '0'; break;
        case 'FromHistory': s.fromHistory = AppSettings.splitHistory(value); break;
        case 'ToHistory': s.toHistory = AppSettings.splitHistory(value); break;
        default: break;
      }
    }
    return s;
  }

  /** 序列化成 INI 正文；服务端保存设置时使用。 */
  toText(): string {
    const lines: string[] = [
        'DataDir=' + this.dataDir,
        'FromStation=' + this.fromStation,
        'FromCity=' + this.fromCity,
        'ToStation=' + this.toStation,
        'ToCity=' + this.toCity,
        'DepartDate=' + this.departDate,
        'DepartTime=' + this.departTime,
        'DepartTimeLatest=' + this.departTimeLatest,
        'ArriveBefore=' + this.arriveBefore,
        'ArriveNextDay=' + (this.arriveNextDay ? '1' : '0'),
        'ArriveSameDay=' + (this.arriveSameDay ? '1' : '0'),
        'AllowOvernightTransfer=' + (this.allowOvernightTransfer ? '1' : '0'),
        'AdjacentDates=' + (this.adjacentDates ? '1' : '0'),
        'TransferText=' + this.transferText,
        'RestrictTransfers=' + (this.restrictTransfers ? '1' : '0'),
        'MustPassTransfer=' + (this.mustPassTransfer ? '1' : '0'),
        'MaxTransfers=' + this.maxTransfers,
        'MinTransfer=' + this.minTransfer,
        'TopK=' + this.topK,
        'Types=' + this.types,
        'Banned=' + this.banned.replace(/\r/g, ' ').replace(/\n/g, '\\n'),
        'IncludeTemp=' + (this.includeTemp ? '1' : '0'),
        'AddShiGang=' + (this.addShiGang ? '1' : '0'),
        'TkAsEmu=' + (this.tkAsEmu ? '1' : '0'),
        'ExtraHours=' + this.extraHours,
        'ExcludeNoHardSeat=' + (this.excludeNoHardSeat ? '1' : '0'),
        'ExcludeSoftOnly=' + (this.excludeSoftOnly ? '1' : '0'),
        'AnyTime=' + (this.anyTime ? '1' : '0'),
        'FromHistory=' + AppSettings.joinHistory(this.fromHistory),
        'ToHistory=' + AppSettings.joinHistory(this.toHistory),
    ];
    return joinLines(lines);
  }

  async save(bridge: PlatformBridge, baseDir: string): Promise<void> {
    try {
      await bridge.writeText(AppSettings.settingsPath(baseDir), this.toText(), false);
    } catch (_error) {
      // 设置保存失败不影响查询
    }
  }

  private static splitHistory(value: string): string[] {
    const list: string[] = [];
    if (!value) return list;
    const parts = value.split('|');
    for (let i = 0; i < parts.length; i++) {
      const s = parts[i].trim();
      if (s.length > 0 && list.indexOf(s) < 0) list.push(s);
    }
    return list;
  }

  private static joinHistory(list: string[]): string {
    if (!list) return '';
    const out: string[] = [];
    for (let i = 0; i < list.length; i++) out.push(list[i].replace(/\|/g, ''));
    return out.join('|');
  }

  /** 站名历史上限 15，最新在前。 */
  static pushHistory(list: string[], name: string): void {
    const trimmed = (name || '').trim();
    if (!trimmed) return;
    const index = list.indexOf(trimmed);
    if (index >= 0) list.splice(index, 1);
    list.unshift(trimmed);
    while (list.length > 15) list.pop();
  }
}
