import { describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { NodeBridge } from './nodeBridge';
import { TimetableLoader, isValidCoordinate } from '../src/index';

const here = path.dirname(fileURLToPath(import.meta.url));
const dataDir = path.resolve(here, '../../../data/base');

function readLines(name: string): string[] {
  return fs.readFileSync(path.join(dataDir, name), 'utf8')
    .replace(/^\uFEFF/, '').split(/\r?\n/);
}

function pairKey(a: string, b: string): string {
  return a <= b ? a + '\u0001' + b : b + '\u0001' + a;
}

/** 与 CityLinkBuilder.isPrefixPair 保持一致。 */
function isPrefixPair(a: string, b: string): boolean {
  const short = a.length <= b.length ? a : b;
  const long = a.length <= b.length ? b : a;
  if (long.indexOf(short) !== 0) return false;
  const diff = long.length - short.length;
  if (diff <= 0 || diff > 3) return false;
  const suffix = long.slice(short.length);
  return ['东', '西', '南', '北', '东站', '西站', '南站', '北站', '机场', '新区', '港', '城', '东广场', '西广场']
    .indexOf(suffix) >= 0;
}

function enumerateExpectedPairs(): Array<[string, string]> {
  const names = readLines('全国火车站列表.txt').map((s) => s.trim()).filter(Boolean);
  const excluded = new Set<string>();
  for (const line of readLines('假同城车站.txt')) {
    const parts = line.split('\t');
    if (parts.length >= 2) excluded.add(pairKey(parts[0].trim(), parts[1].trim()));
  }
  const groups = new Map<string, string[]>();
  for (const name of names) {
    if (name.length < 2) continue;
    const prefix = name.slice(0, 2);
    if (!groups.has(prefix)) groups.set(prefix, []);
    groups.get(prefix)!.push(name);
  }
  const pairs: Array<[string, string]> = [];
  for (const list of groups.values()) {
    for (let i = 0; i < list.length; i++) {
      for (let j = i + 1; j < list.length; j++) {
        const a = list[i];
        const b = list[j];
        if (!isPrefixPair(a, b)) continue;
        if (excluded.has(pairKey(a, b))) continue;
        pairs.push([a, b]);
      }
    }
  }
  return pairs;
}

/** 已核实的原表数值：新表必须逐条保留。 */
const PRESERVED: Array<[string, string, number]> = [
  ['广州南', '广州', 43], ['广州南', '广州东', 51], ['广州南', '广州北', 97],
  ['广州南', '新塘', 72], ['广州', '广州东', 30], ['广州', '广州北', 65],
  ['广州东', '广州北', 61],
  ['北京', '北京西', 55], ['北京', '北京南', 33], ['北京', '北京东', 51],
  ['北京', '北京北', 47], ['北京西', '北京南', 35], ['北京西', '北京东', 70],
  ['北京西', '北京北', 43], ['北京南', '北京东', 69], ['北京南', '北京北', 44],
  ['北京东', '北京北', 84],
  ['深圳', '深圳北', 37], ['深圳', '深圳东', 30], ['深圳', '福田', 33],
  ['深圳东', '深圳北', 25], ['深圳东', '福田', 22], ['深圳北', '福田', 33],
  ['天津', '天津西', 42], ['天津', '天津南', 53], ['天津', '天津北', 28],
  ['天津西', '天津南', 56], ['天津西', '天津北', 28], ['天津南', '天津北', 60],
  ['徐州', '徐州东', 20],
];

describe('同城车站换乘时间（完整表）', () => {
  it('占位经纬度与越界坐标被判定为无效', () => {
    expect(isValidCoordinate(97.3911088501482, 37.3211276774614)).toBe(false);
    expect(isValidCoordinate(0, 0)).toBe(false);
    expect(isValidCoordinate(140, 40)).toBe(false);
    expect(isValidCoordinate(116.4, 39.9)).toBe(true);
  });

  it('载入后占位坐标站点没有 hasCoord', async () => {
    const data = await TimetableLoader.loadAll(new NodeBridge(), dataDir);
    const beijingxi = data.findStation('北京西');
    const hefeinan = data.findStation('合肥南');
    const shenzhenAirport = data.findStation('深圳机场');
    expect(beijingxi).toBeGreaterThanOrEqual(0);
    expect(data.stations[beijingxi].hasCoord).toBe(false);
    expect(data.stations[hefeinan].hasCoord).toBe(false);
    expect(data.stations[shenzhenAirport].hasCoord).toBe(false);
  });

  it('全部合法同城站对均有链接且分钟数合理', async () => {
    const data = await TimetableLoader.loadAll(new NodeBridge(), dataDir);
    const expected = enumerateExpectedPairs();
    expect(expected.length).toBeGreaterThanOrEqual(620);

    const missing: string[] = [];
    const invalid: string[] = [];
    for (const [a, b] of expected) {
      const ia = data.findStation(a);
      const ib = data.findStation(b);
      if (ia < 0 || ib < 0) { missing.push(a + '→' + b + '(站不存在)'); continue; }
      const link = data.stations[ia].links.find((l) => l.to === ib);
      if (!link) { missing.push(a + '→' + b); continue; }
      const maxMinutes = link.source === 'official' ? 240 : 110;
      if (!Number.isFinite(link.minutes) || link.minutes < 15 || link.minutes > maxMinutes) {
        invalid.push(a + '→' + b + '=' + link.minutes);
      }
      const reverse = data.stations[ib].links.find((l) => l.to === ia);
      expect(reverse, a + '→' + b + ' 反向链接').toBeTruthy();
      expect(reverse!.minutes).toBe(link.minutes);
    }
    expect(missing.slice(0, 20).join(', ')).toBe('');
    expect(invalid.slice(0, 20).join(', ')).toBe('');
    expect(missing.length).toBe(0);
    expect(invalid.length).toBe(0);

    const linkCount = data.stations.reduce((sum, s) => sum + s.links.length, 0) / 2;
    expect(linkCount).toBeGreaterThanOrEqual(expected.length);
  });

  it('30 个已核实换乘时间原样保留', async () => {
    const data = await TimetableLoader.loadAll(new NodeBridge(), dataDir);
    for (const [a, b, minutes] of PRESERVED) {
      const ia = data.findStation(a);
      const ib = data.findStation(b);
      expect(ia, a + ' 站存在').toBeGreaterThanOrEqual(0);
      expect(ib, b + ' 站存在').toBeGreaterThanOrEqual(0);
      const link = data.stations[ia].links.find((l) => l.to === ib);
      expect(link, a + '→' + b + ' 链接存在').toBeTruthy();
      expect(link!.minutes, a + '→' + b).toBe(minutes);
    }
  });

  it('重点大站即使后缀不在白名单也有同城链接', async () => {
    const data = await TimetableLoader.loadAll(new NodeBridge(), dataDir);
    const pairs: Array<[string, string]> = [
      ['广州', '广州白云'],
      ['广州南', '广州白云'],
      ['北京', '北京丰台'],
      ['北京', '北京朝阳'],
      ['洛阳', '洛阳龙门'],
      ['秦皇岛', '山海关'],
      ['海口', '美兰'],
      ['深圳', '深圳坪山'],
      ['郑州', '郑州航空港'],
      ['杭州东', '杭州西'],
      ['济南东', '济南西'],
      ['重庆北', '重庆西'],
    ];
    for (const [a, b] of pairs) {
      const ia = data.findStation(a);
      const ib = data.findStation(b);
      expect(ia, a + ' 站存在').toBeGreaterThanOrEqual(0);
      expect(ib, b + ' 站存在').toBeGreaterThanOrEqual(0);
      expect(data.stations[ia].links.find((l) => l.to === ib), a + '→' + b).toBeTruthy();
      expect(data.stations[ib].links.find((l) => l.to === ia), b + '→' + a).toBeTruthy();
    }
  });

  it('12306 表只补本地缺失站对，本地表与人工排除优先', async () => {
    const data = await TimetableLoader.loadAll(new NodeBridge(), dataDir);

    const shanghaiSouth = data.findStation('上海南');
    const shanghaiWest = data.findStation('上海西');
    expect(shanghaiSouth).toBeGreaterThanOrEqual(0);
    expect(shanghaiWest).toBeGreaterThanOrEqual(0);
    const official = data.stations[shanghaiSouth].links.find((l) => l.to === shanghaiWest);
    expect(official).toBeTruthy();
    expect(official!.minutes).toBe(90);
    expect(official!.source).toBe('official');

    const zhengzhouEast = data.findStation('郑州东');
    const zhengzhou = data.findStation('郑州');
    const local = data.stations[zhengzhouEast].links.find((l) => l.to === zhengzhou);
    expect(local).toBeTruthy();
    expect(local!.minutes).toBe(35);
    expect(local!.source).toBe('local');

    const fuhai = data.findStation('福海');
    const fuhaiWest = data.findStation('福海西');
    expect(data.stations[fuhai].links.find((l) => l.to === fuhaiWest)).toBeUndefined();
  });

  it('显式表为 3 列 Tab 分隔且带 BOM', () => {
    const raw = fs.readFileSync(path.join(dataDir, '同城车站.txt'));
    expect(raw[0]).toBe(0xef);
    expect(raw[1]).toBe(0xbb);
    expect(raw[2]).toBe(0xbf);
    const rows = readLines('同城车站.txt')
      .filter((line) => line.split('\t').length === 3 && line.split('\t')[2].trim() !== '间隔分钟');
    expect(rows.length).toBeGreaterThanOrEqual(620);
    for (const row of rows) {
      const parts = row.split('\t');
      expect(parts.length).toBe(3);
      expect(/^\d+$/.test(parts[2].trim())).toBe(true);
      const minutes = Number(parts[2].trim());
      expect(minutes).toBeGreaterThanOrEqual(15);
      expect(minutes).toBeLessThanOrEqual(110);
    }
  });

  it('12306 表为 5 列 Tab 分隔，分钟数为正整数', () => {
    const raw = fs.readFileSync(path.join(dataDir, '同城换乘时间.txt'));
    expect(raw[0]).toBe(0xef);
    expect(raw[1]).toBe(0xbb);
    expect(raw[2]).toBe(0xbf);
    const rows = readLines('同城换乘时间.txt')
      .filter((line) => line && !line.startsWith('#'));
    expect(rows.length).toBeGreaterThanOrEqual(700);
    for (const row of rows) {
      const parts = row.split('\t');
      expect(parts.length).toBe(5);
      expect(/^\d+$/.test(parts[2].trim())).toBe(true);
      expect(Number(parts[2].trim())).toBeGreaterThan(0);
    }
  });
});
