import { describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { NodeBridge } from './nodeBridge';
import {
  AppSettings,
  formatDuration, formatHm, formatHmWithDay, parseHm, splitLines,
  isoDate, todayLocalIso,
} from '../src/index';

const here = path.dirname(fileURLToPath(import.meta.url));
const srcDir = path.resolve(here, '../src');

describe('时间与文本工具（TextUtil 1:1）', () => {
  it('解析与格式化', () => {
    expect(parseHm('07:05')).toBe(425);
    expect(parseHm('')).toBe(-1);
    expect(parseHm('xx:12')).toBe(-1);
    expect(formatHm(425)).toBe('07:05');
    expect(formatHm(-10)).toBe('23:50');
    expect(formatHmWithDay(200 + 1440, 0)).toBe('次日03:20');
    expect(formatHmWithDay(200 + 2880, 0)).toBe('第3天03:20');
    expect(formatHmWithDay(1500, 1)).toBe('01:00');
    expect(formatDuration(0)).toBe('0分钟');
    expect(formatDuration(65)).toBe('1小时5分钟');
    expect(splitLines('\uFEFFa\r\nb\rc\n').slice(0, 3)).toEqual(['a', 'b', 'c']);
  });

  it('todayLocalIso 返回本地时区当天日期，不因 UTC 偏移到前一天', () => {
    // 传入本地凌晨时刻：toISOString() 会得到前一天，todayLocalIso 必须仍返回本地当天。
    const localEarly = new Date(2026, 10, 28, 0, 30, 0);
    expect(todayLocalIso(localEarly)).toBe('2026-11-28');
    // 测试进程可能被 bun test 固定成 UTC；只有本地时区有偏移时才存在 UTC 陷阱。
    if (localEarly.getTimezoneOffset() !== 0) {
      expect(localEarly.toISOString().slice(0, 10)).not.toBe('2026-11-28');
    }
    const localNoon = new Date(2026, 0, 5, 12, 0, 0);
    expect(todayLocalIso(localNoon)).toBe('2026-01-05');
    expect(isoDate(localNoon)).toBe(todayLocalIso(localNoon));
    // 不传参数时应等于当前本地日期。
    expect(todayLocalIso()).toBe(isoDate(new Date()));
  });

  it('跨天接续 dayK 公式与原版一致', () => {
    const ready = 1440 + 120;
    const dep = 1400;
    expect(Math.floor((ready - dep + 1439) / 1440)).toBe(1);
    expect(Math.floor((dep - dep + 1439) / 1440)).toBe(0);
    expect(Math.floor((2880 + 10 - dep + 1439) / 1440)).toBe(2);
  });
});

describe('设置与历史上限', () => {
  it('pushHistory 最多保留 15 条且最新在前', () => {
    const list: string[] = [];
    for (let i = 0; i < 20; i++) AppSettings.pushHistory(list, '站' + i);
    expect(list.length).toBe(15);
    expect(list[0]).toBe('站19');
    AppSettings.pushHistory(list, '站10');
    expect(list[0]).toBe('站10');
    expect(list.length).toBe(15);
  });

  it('从 ini 读回布尔与数字值', async () => {
    const dir = path.join(os.tmpdir(), 'yizhuan-test-settings-' + Date.now());
    const bridge = new NodeBridge();
    const s = new AppSettings();
    s.fromStation = '北京南';
    s.fromCity = '北京';
    s.maxTransfers = 5;
    s.minTransfer = 20;
    s.anyTime = true;
    s.adjacentDates = true;
    await s.save(bridge, dir);
    const loaded = await AppSettings.load(bridge, dir);
    expect(loaded.fromStation).toBe('北京南');
    expect(loaded.fromCity).toBe('北京');
    expect(loaded.maxTransfers, '旧设置中的超限值应收紧到产品上限').toBe(3);
    expect(loaded.minTransfer).toBe(20);
    expect(loaded.anyTime).toBe(true);
    expect(loaded.adjacentDates).toBe(true);
  });
});

describe('核心零平台依赖', () => {
  it('算法与数据层不直接引用 window/wx/electron/fs', () => {
    const algorithmFiles = [
      'types.ts', 'text.ts', 'timetable.ts', 'cityLink.ts',
      'manualStops.ts', 'platform.ts',
      'serviceCalendar.ts', 'luLuTong.ts',
    ];
    const forbidden = /\b(window|wx|electron)\b|require\s*\(\s*['"]fs['"]\s*\)|from\s+['"](?:node:)?fs['"]/;
    for (const file of algorithmFiles) {
      const text = fs.readFileSync(path.join(srcDir, file), 'utf8');
      expect(forbidden.test(text), file + ' 含平台全局引用').toBe(false);
    }
  });
});
