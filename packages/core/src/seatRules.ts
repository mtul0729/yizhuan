import type { PlatformBridge } from './bridge';
import { joinLines, joinPath, splitLines } from './text';

/** 普速列车卧铺构成判定：黑名单 > 白名单 > 前缀。 */
export class SeatRules {
  static readonly FILE_NAME = '普速卧铺规则.txt';

  allSleeperPrefixes: string[] = [];
  allSleeperWhite: Set<string> = new Set<string>();
  allSleeperBlack: Set<string> = new Set<string>();
  softOnly: Set<string> = new Set<string>();
  loadError: string = '';

  static filePath(dataDir: string): string {
    return joinPath(dataDir, SeatRules.FILE_NAME);
  }

  static async load(bridge: PlatformBridge, dataDir: string, rawText?: string): Promise<SeatRules> {
    const rules = new SeatRules();
    const path = SeatRules.filePath(dataDir);
    // rawText 由调用方读取并复用，避免重复 IO；无则自行读取。
    let text = rawText;
    if (text === undefined) {
      let exists = false;
      try {
        exists = await bridge.exists(path);
      } catch (_error) {
        exists = false;
      }
      if (!exists) {
        try {
          await bridge.writeText(path, joinLines(SeatRules.defaultLines()), false);
        } catch (error) {
          rules.loadError = error instanceof Error ? error.message : String(error);
        }
        SeatRules.applyDefault(rules);
        return rules;
      }
      try {
        text = await bridge.readText(path);
      } catch (error) {
        rules.loadError = error instanceof Error ? error.message : String(error);
        SeatRules.applyDefault(rules);
        return rules;
      }
    }

    let hasConfig = false;
    try {
      const lines = splitLines(text || '');
      for (let i = 0; i < lines.length; i++) {
        const line = lines[i].trim();
        if (!line || line.charAt(0) === '#') continue;
        const eq = line.indexOf('=');
        const key = eq > 0 ? line.slice(0, eq).trim() : line;
        const value = eq > 0 ? line.slice(eq + 1).trim() : '';
        const items = SeatRules.splitCodes(value);
        if (key === '全卧铺前缀') {
          hasConfig = true;
          rules.allSleeperPrefixes = items;
        } else if (key === '全卧铺白名单') {
          hasConfig = true;
          rules.allSleeperWhite = new Set<string>(items);
        } else if (key === '全卧铺黑名单') {
          hasConfig = true;
          rules.allSleeperBlack = new Set<string>(items);
        } else if (key === '全软卧') {
          hasConfig = true;
          rules.softOnly = new Set<string>(items);
        }
      }
    } catch (error) {
      rules.loadError = error instanceof Error ? error.message : String(error);
    }
    if (!hasConfig) SeatRules.applyDefault(rules);
    return rules;
  }

  private static applyDefault(rules: SeatRules): void {
    rules.allSleeperPrefixes = ['Z', 'Y', 'K3', 'K4', 'K5', 'K9'];
    rules.allSleeperWhite = new Set<string>([
      'K53', 'K54', 'K601', 'K602', 'K95', 'K96', 'T109', 'T110',
      'T65', 'T66', 'T215', 'T216', 'D311', 'D312', 'D313', 'D314', 'D321', 'D322',
    ]);
    rules.allSleeperBlack = new Set<string>([
      'Z10', 'Z20', 'Z28', 'Z38', 'Z40', 'Z50', 'Z60', 'Z70', 'Z80', 'Z100', 'Z158', 'Z164',
    ]);
    rules.softOnly = new Set<string>();
  }

  private static splitCodes(value: string): string[] {
    const list: string[] = [];
    if (!value) return list;
    const parts = value.split(/[,，、;；\s\t]+/);
    for (let i = 0; i < parts.length; i++) {
      const s = parts[i].trim().toUpperCase();
      if (s) list.push(s);
    }
    return list;
  }

  static defaultLines(): string[] {
    return [
      '# 普速卧铺判定规则（列车中转查询v3.2）',
      '# 本文件决定“排除没有硬座”和“排除全软卧”两个选项的判定结果，可自行修改。',
      '# 以 # 开头的是注释；车次写“字母+数字”，如 Z19、K53、D311；多个用英文逗号分隔。',
      '',
      '# 一、全卧铺（整列车没有硬座）：命中后在勾选“排除没有硬座”时被排除',
      '#    判定顺序：黑名单 > 白名单 > 前缀。前缀 K3 表示 K3xx 全部车次。',
      '全卧铺前缀=Z,Y,K3,K4,K5,K9',
      '#    下面这些车次虽然字头不在上面，但确实是全卧铺（来自“拆分列车时刻表”脚本）',
      '全卧铺白名单=K53,K54,K601,K602,K95,K96,T109,T110,T65,T66,T215,T216,D311,D312,D313,D314,D321,D322',
      '#    下面这些是带硬座、但字头命中的例外',
      '全卧铺黑名单=Z10,Z20,Z28,Z38,Z40,Z50,Z60,Z70,Z80,Z100,Z158,Z164',
      '',
      '# 二、全软卧（只有软卧/高级软卧，连硬卧也没有）：命中后在勾选“排除全软卧”时被排除',
      '#    路路通离线数据不提供逐趟席别，无法自动判断，这里默认留空（留空=该选项不排除任何车）。',
      '#    把你确认过的全软卧车次填在等号后面，例如：全软卧=Z5,Z6',
      '全软卧=',
      '',
    ];
  }

  /** 规范化为“字母+数字”，去 / 后缀。 */
  static normalizeCode(code: string): string {
    if (!code) return '';
    const s = code.trim().toUpperCase();
    const slash = s.indexOf('/');
    return slash > 0 ? s.slice(0, slash) : s;
  }

  isAllSleeper(code: string): boolean {
    const c = SeatRules.normalizeCode(code);
    if (!c) return false;
    if (this.allSleeperBlack.has(c)) return false;
    if (this.allSleeperWhite.has(c)) return true;
    for (let i = 0; i < this.allSleeperPrefixes.length; i++) {
      const p = this.allSleeperPrefixes[i];
      if (p && c.indexOf(p) === 0) return true;
    }
    return false;
  }

  isSoftOnly(code: string): boolean {
    const c = SeatRules.normalizeCode(code);
    return c ? this.softOnly.has(c) : false;
  }
}
