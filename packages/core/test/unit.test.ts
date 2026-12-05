import { describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { NodeBridge } from './nodeBridge';
import {
  AppSettings, CityLinkBuilder, ManualStopStore, Planner, PlatformStore,
  SeatRules, TimetableLoader, MultiTransferSearch,
  formatDuration, formatHm, formatHmWithDay, parseHm, splitLines,
  isoDate, todayLocalIso,
} from '../src/index';

const here = path.dirname(fileURLToPath(import.meta.url));
const dataDir = path.resolve(here, '../../../data/base');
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

describe('屏蔽规则', () => {
  it('普通搜索：首字母 + 区间', () => {
    const bans = Planner.parseBans(['Z9830-9999，G1', 'K']);
    expect(bans.length).toBe(3);
    expect(bans[0]).toMatchObject({ type: 'Z', min: 9830, max: 9999 });
    expect(bans[1]).toMatchObject({ type: 'G', min: 1, max: 1 });
    expect(bans[2]).toMatchObject({ type: 'K', matchAny: true });
  });

  it('多换乘搜索：支持尾缀', () => {
    const bans = MultiTransferSearch.parseBans(['G1234A', 'K1-99']);
    expect(bans[0]).toMatchObject({ type: 'G', min: 1234, tail: 'A' });
    expect(bans[1]).toMatchObject({ type: 'K', min: 1, max: 99 });
  });
});

describe('席别规则：黑名单 > 白名单 > 前缀', () => {
  it('按文件解析并正确判定', async () => {
    const bridge = new NodeBridge();
    const rules = await SeatRules.load(bridge, dataDir);
    expect(rules.allSleeperPrefixes).toEqual(['Z', 'Y', 'K3', 'K4', 'K5', 'K9']);
    expect(rules.isAllSleeper('Z1')).toBe(true);      // 前缀
    expect(rules.isAllSleeper('Z10')).toBe(false);    // 黑名单优先
    expect(rules.isAllSleeper('K53')).toBe(true);     // 白名单优先
    expect(rules.isAllSleeper('K2')).toBe(false);
    expect(rules.isAllSleeper('Z10/G123')).toBe(false); // 去 / 后缀
    expect(rules.isSoftOnly('Z1')).toBe(false);       // 全软卧名单默认空
    expect(rules.loadError).toBe('');
  });
});

describe('手动补站', () => {
  it('解析多种天数写法', () => {
    expect(ManualStopStore.parseClock('次日00:30')).toEqual({ ok: true, clock: 30, day: 1 });
    expect(ManualStopStore.parseClock('第2天00:30')).toEqual({ ok: true, clock: 30, day: 2 });
    expect(ManualStopStore.parseClock('+3 01:20')).toEqual({ ok: true, clock: 80, day: 3 });
    expect(ManualStopStore.parseClock('07:05')).toEqual({ ok: true, clock: 425, day: -1 });
    expect(ManualStopStore.parseClock('25:00').ok).toBe(false);
  });

  it('V623 博克图次日补站生效且保存不丢用户数据', async () => {
    const bridge = new NodeBridge();
    const data = await TimetableLoader.loadAll(bridge, dataDir);
    const v623 = data.trains.filter((t) => t.code === 'V623');
    expect(v623.length).toBeGreaterThan(0);
    const boketu = data.findStation('博克图');
    expect(boketu).toBeGreaterThanOrEqual(0);
    let found = false;
    for (let i = 0; i < v623[0].stopCount(); i++) {
      if (v623[0].stopStation[i] === boketu) {
        expect(v623[0].arr[i]).toBe(1440 + 200); // 次日 03:20
        found = true;
      }
    }
    expect(found).toBe(true);

    // 保存到临时目录，避免测试改动仓库内的数据母版
    const tmpDir = path.join(os.tmpdir(), 'train-transfer-manual-' + Date.now());
    fs.mkdirSync(tmpDir, { recursive: true });
    fs.copyFileSync(path.join(dataDir, '手动停靠站.txt'), path.join(tmpDir, '手动停靠站.txt'));
    const saved = await ManualStopStore.load(bridge, tmpDir);
    expect(saved.some((s) => s.code === 'V623' && s.station === '博克图' && s.day === 1)).toBe(true);
    await ManualStopStore.save(bridge, tmpDir, saved);
    const reloaded = await ManualStopStore.load(bridge, tmpDir);
    expect(reloaded.some((s) => s.code === 'V623' && s.station === '博克图' && s.day === 1)).toBe(true);
  });
});

describe('真实数据加载统计', () => {
  it('车次数 / 站数 / 版本与原版一致', async () => {
    const bridge = new NodeBridge();
    const data = await TimetableLoader.loadAll(bridge, dataDir);
    // 原版 v3.2 载入统计：15769 趟车、约 3490 站
    console.log('[数据核对] 车次数=' + data.trains.length + ' 站数=' + data.stations.length +
      ' 版本=' + data.dataVersion + ' 开行日期=' + data.serviceDate +
      ' 站台条目=' + data.platforms.size + ' 同城边站=' +
      data.stations.filter((s) => s.links.length > 0).length);
    expect(data.trains.length).toBeGreaterThanOrEqual(15000);
    expect(data.trains.length).toBeLessThanOrEqual(16500);
    expect(data.stations.length).toBeGreaterThanOrEqual(3400);
    expect(data.stations.length).toBeLessThanOrEqual(3600);
    expect(data.dataVersion).toBe('20261127');
    expect(data.serviceDate).toBe('2026-11-26');
    expect(data.platforms.size).toBeGreaterThan(100000);

    const guangzhou = data.findStation('广州南');
    const gz = data.findStation('广州');
    const link = data.stations[guangzhou].links.filter((l) => l.to === gz)[0];
    expect(link).toBeTruthy();
    expect(link.minutes).toBe(43); // 同城车站.txt 显式 43 分钟
  });
});

describe('站台二进制解析', () => {
  it('按 4+9+len 字节布局解析并展开双编号', () => {
    const platform = Buffer.from('12', 'utf8');
    const be32 = (value: number): Buffer => {
      const b = Buffer.alloc(4);
      b.writeUInt32BE(value, 0);
      return b;
    };
    const row = Buffer.concat([be32(0), be32(0), Buffer.from([platform.length]), platform]);
    const buf = Buffer.concat([be32(2), row, row]);
    const lines = PlatformStore.parseBinary(new Uint8Array(buf), ['G1/G2'], ['北京南']);
    expect(lines).toContain('G1\t北京南\t12');
    expect(lines).toContain('G2\t北京南\t12');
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
    const dir = path.join(os.tmpdir(), 'train-transfer-test-settings-' + Date.now());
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
      'types.ts', 'text.ts', 'timetable.ts', 'cityLink.ts', 'seatRules.ts',
      'manualStops.ts', 'platform.ts', 'planner.ts', 'multiTransfer.ts',
      'segmentSplit.ts', 'searchModes.ts', 'searchEngine.ts',
      'serviceCalendar.ts', 'luLuTong.ts',
    ];
    const forbidden = /\b(window|wx|electron)\b|require\s*\(\s*['"]fs['"]\s*\)|from\s+['"](?:node:)?fs['"]/;
    for (const file of algorithmFiles) {
      const text = fs.readFileSync(path.join(srcDir, file), 'utf8');
      expect(forbidden.test(text), file + ' 含平台全局引用').toBe(false);
    }
    expect(CityLinkBuilder).toBeTruthy();
  });
});
