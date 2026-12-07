#!/usr/bin/env bun
/**
 * 生成完整的「同城车站.txt」换乘时间表。
 *
 * 规则：
 *  1. 已核实的原表数值（广州/北京/深圳/天津/徐州）原样保留；
 *  2. 有地铁的城市优先取地铁门到门时间（核实值 + 按真实站间距推算）；
 *  3. 无地铁城市：公路距离（球面距离×1.25）/ 城市有效车速 30km/h ×60 + 进出站 9 分钟；
 *  4. 有有效坐标时，距离超过 40 公里的自动站对不生成；缺少坐标或坐标复用
 *     （距离≈0）时沿用保守默认时间，由 假同城车站.txt 人工排除误判；
 *  5. 覆盖 isPrefixPair 枚举出的有效同城站对，排除 假同城车站.txt 中的误判站对。
 *
 * 输出：data/base/同城车站.txt（UTF-8 BOM + CRLF + Tab 三列）。
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { readStationUniverse } from './station-set.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '..');
const dataDir = path.join(root, 'data/base');
const SENTINEL = '97.3911088501482,37.3211276774614';

function readLines(file) {
  return fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, '').split(/\r?\n/);
}

function key(a, b) {
  return a <= b ? a + '\t' + b : b + '\t' + a;
}

/** 已核实保留值（原表 30 个唯一站对，97 分钟广州北等长距离也保留）。 */
const PRESERVED = new Map();
function preserve(a, b, min) { PRESERVED.set(key(a, b), min); }
preserve('广州南', '广州', 43);
preserve('广州南', '广州东', 51);
preserve('广州南', '广州北', 97);
preserve('广州南', '新塘', 72);
preserve('广州', '广州东', 30);
preserve('广州', '广州北', 65);
preserve('广州东', '广州北', 61);
preserve('北京', '北京西', 55);
preserve('北京', '北京南', 33);
preserve('北京', '北京东', 51);
preserve('北京', '北京北', 47);
preserve('北京西', '北京南', 35);
preserve('北京西', '北京东', 70);
preserve('北京西', '北京北', 43);
preserve('北京南', '北京东', 69);
preserve('北京南', '北京北', 44);
preserve('北京东', '北京北', 84);
preserve('深圳', '深圳北', 37);
preserve('深圳', '深圳东', 30);
preserve('深圳', '福田', 33);
preserve('深圳东', '深圳北', 25);
preserve('深圳东', '福田', 22);
preserve('深圳北', '福田', 33);
preserve('天津', '天津西', 42);
preserve('天津', '天津南', 53);
preserve('天津', '天津北', 28);
preserve('天津西', '天津南', 56);
preserve('天津西', '天津北', 28);
preserve('天津南', '天津北', 60);
preserve('徐州', '徐州东', 20);

/** 地铁城市：站对之间优先使用地铁门到门时间。 */
const METRO = new Set([
  '广州', '北京', '深圳', '天津', '徐州', '上海', '南京', '杭州', '武汉', '成都',
  '西安', '重庆', '郑州', '长沙', '青岛', '沈阳', '大连', '合肥', '济南', '昆明',
  '无锡', '苏州', '宁波', '福州', '厦门', '南昌', '贵阳', '南宁', '太原', '石家',
  '哈尔', '长春', '兰州', '东莞', '佛山', '常州', '温州', '南通', '洛阳', '乌鲁木齐',
  '呼和浩特', '石家庄', '哈尔滨', '无锡', '郑州', '青岛',
]);

/** 重点站对的地铁/公交核实时间或合理估算（Map key = 站名按字典序 + Tab）。 */
const CURATED = new Map();
function curate(a, b, min) { CURATED.set(key(a, b), min); }
// 上海（已核实：上海站—虹桥约 50 分钟、上海站—上海南约 30 分钟、上海站—上海西约 20 分钟）
curate('上海', '上海南', 30);
curate('上海', '上海西', 20);
// 南京（南站—南京站地铁 1/3 号线直达约 35~40 分钟，已核实）
curate('南京', '南京南', 38);
// 杭州（东站—城站 1 号线直达约 25 分钟，已核实）
curate('杭州', '杭州东', 25);
curate('杭州', '杭州西', 45);
curate('杭州', '杭州南', 40);
// 武汉（武汉站—汉口站地铁约 50~60 分钟，武汉东站光谷约 35 分钟）
curate('武汉', '武汉东', 35);
// 成都（东站—火车北站 7 号线约 30 分钟，已核实）
curate('成都', '成都东', 30);
curate('成都', '成都西', 35);
curate('成都', '成都南', 25);
curate('成都东', '成都南', 30);
curate('成都东', '成都西', 55);
curate('成都南', '成都西', 35);
// 西安（北站—西安站 4 号线约 35~45 分钟，已核实）
curate('西安', '西安北', 40);
curate('西安', '西安西', 50);
curate('西安', '西安东', 30);
// 重庆（北站—西站环线约 50~55 分钟，已核实）
curate('重庆', '重庆北', 35);
curate('重庆', '重庆西', 45);
curate('重庆北', '重庆西', 55);
// 郑州（东站—郑州站 1 号线约 35 分钟，已核实）
curate('郑州', '郑州东', 35);
curate('郑州', '郑州西', 30);
curate('郑州东', '郑州西', 50);
// 长沙
curate('长沙', '长沙南', 30);
curate('长沙', '长沙西', 45);
// 青岛
curate('青岛', '青岛北', 35);
curate('青岛', '青岛西', 100);
curate('青岛', '青岛机场', 55);
curate('青岛北', '青岛机场', 55);
// 沈阳 / 大连
curate('沈阳', '沈阳北', 25);
curate('沈阳', '沈阳南', 45);
curate('大连', '大连北', 40);
// 合肥
curate('合肥', '合肥南', 30);
curate('合肥', '合肥西', 35);
curate('合肥南', '合肥西', 50);
// 济南
curate('济南', '济南西', 40);
curate('济南', '济南东', 45);
curate('济南西', '济南东', 55);
// 昆明
curate('昆明', '昆明南', 50);
curate('昆明', '昆明西', 35);
// 无锡 / 苏州
curate('无锡', '无锡东', 30);
curate('无锡', '无锡新区', 30);
curate('无锡东', '无锡新区', 40);
curate('苏州', '苏州北', 35);
curate('苏州', '苏州新区', 35);
curate('苏州', '苏州南', 45);
curate('苏州北', '苏州新区', 50);
curate('苏州北', '苏州南', 55);
curate('苏州新区', '苏州南', 45);
// 宁波 / 福州 / 厦门
curate('宁波', '宁波东', 25);
curate('福州', '福州南', 40);
curate('厦门', '厦门北', 45);
// 南昌
curate('南昌', '南昌西', 30);
curate('南昌', '南昌东', 40);
curate('南昌', '南昌南', 35);
curate('南昌西', '南昌东', 55);
curate('南昌西', '南昌南', 50);
curate('南昌东', '南昌南', 40);
// 贵阳
curate('贵阳', '贵阳北', 25);
curate('贵阳', '贵阳东', 35);
curate('贵阳北', '贵阳东', 45);
// 南宁
curate('南宁', '南宁东', 30);
curate('南宁', '南宁北', 50);
curate('南宁', '南宁西', 40);
curate('南宁东', '南宁北', 60);
curate('南宁东', '南宁西', 55);
curate('南宁北', '南宁西', 50);
// 太原 / 石家庄
curate('太原', '太原南', 25);
curate('石家庄', '石家庄北', 25);
curate('石家庄', '石家庄东', 40);
curate('石家庄北', '石家庄东', 50);
// 哈尔滨 / 长春
curate('哈尔滨', '哈尔滨西', 35);
curate('哈尔滨', '哈尔滨东', 25);
curate('哈尔滨', '哈尔滨北', 40);
curate('哈尔滨西', '哈尔滨东', 50);
curate('哈尔滨西', '哈尔滨北', 55);
curate('哈尔滨东', '哈尔滨北', 45);
curate('长春', '长春西', 35);
// 兰州
curate('兰州', '兰州西', 25);
curate('兰州', '兰州新区', 90);
curate('兰州西', '兰州新区', 100);
// 东莞 / 佛山
curate('东莞', '东莞西', 45);
curate('东莞', '东莞南', 40);
curate('东莞', '东莞东', 45);
curate('东莞', '东莞港', 60);
curate('东莞西', '东莞南', 60);
curate('东莞西', '东莞东', 65);
curate('东莞西', '东莞港', 75);
curate('东莞南', '东莞东', 55);
curate('东莞南', '东莞港', 65);
curate('东莞东', '东莞港', 70);
curate('佛山', '佛山西', 30);
// 常州 / 温州 / 珠海
curate('常州', '常州北', 35);
curate('温州', '温州南', 25);
curate('温州', '温州北', 35);
curate('温州南', '温州北', 45);
curate('珠海', '珠海机场', 65);
curate('珠海', '珠海北', 35);
// 深圳机场（地铁 11 号线 + 步行）
curate('深圳', '深圳机场', 45);
curate('深圳机场北', '深圳机场', 25);
curate('深圳北', '深圳机场', 40);
// 大站补充：站名后缀不在前缀白名单，或两站都是方位变体。
curate('广州', '广州白云', 25);
curate('广州东', '广州白云', 35);
curate('广州南', '广州白云', 45);
curate('广州北', '广州白云', 30);
curate('北京', '北京丰台', 25);
curate('北京南', '北京丰台', 20);
curate('北京西', '北京丰台', 20);
curate('北京北', '北京丰台', 40);
curate('北京东', '北京丰台', 35);
curate('北京朝阳', '北京丰台', 45);
curate('北京', '北京朝阳', 25);
curate('北京南', '北京朝阳', 40);
curate('北京西', '北京朝阳', 45);
curate('北京北', '北京朝阳', 35);
curate('北京东', '北京朝阳', 30);
curate('洛阳', '洛阳龙门', 30);
curate('秦皇岛', '山海关', 20);
curate('海口', '美兰', 20);
curate('海口东', '美兰', 15);
curate('深圳', '深圳坪山', 50);
curate('深圳北', '深圳坪山', 45);
curate('福田', '深圳坪山', 50);
curate('深圳东', '深圳坪山', 40);
curate('郑州', '郑州航空港', 45);
curate('郑州东', '郑州航空港', 35);
curate('杭州东', '杭州西', 45);
curate('杭州东', '杭州南', 30);
curate('杭州西', '杭州南', 55);
curate('济南东', '济南西', 55);
curate('重庆北', '重庆西', 55);
curate('石家庄北', '石家庄东', 50);
curate('沈阳南', '沈阳北', 50);

/**
 * 前缀规则无法覆盖、但确实同城且已核实地铁用时的重点站对。
 * 这些站名后缀不在 isPrefixPair 白名单内，必须显式列出。
 */
const EXTRA_PAIRS = [
  ['上海', '上海虹桥', 50],
  ['上海南', '上海虹桥', 45],
  ['武汉', '汉口', 50],
  ['武汉', '武昌', 35],
  ['武昌', '汉口', 35],
  ['成都东', '成都南', 30],
  ['成都东', '成都西', 55],
  ['成都南', '成都西', 35],
];

/** 与 CityLinkBuilder.isPrefixPair 完全一致。 */
function isPrefixPair(a, b) {
  const short = a.length <= b.length ? a : b;
  const long = a.length <= b.length ? b : a;
  if (long.indexOf(short) !== 0) return false;
  const diff = long.length - short.length;
  if (diff <= 0 || diff > 3) return false;
  const suffix = long.slice(short.length);
  const ok = ['东', '西', '南', '北', '东站', '西站', '南站', '北站', '机场', '新区', '港', '城', '东广场', '西广场', '北站', '南站'];
  return ok.indexOf(suffix) >= 0;
}

function haversine(lon1, lat1, lon2, lat2) {
  const r = 6371.0;
  const dLat = (lat2 - lat1) * Math.PI / 180.0;
  const dLon = (lon2 - lon1) * Math.PI / 180.0;
  const a = Math.sin(dLat / 2) ** 2 +
    Math.cos(lat1 * Math.PI / 180.0) * Math.cos(lat2 * Math.PI / 180.0) * Math.sin(dLon / 2) ** 2;
  return 2 * r * Math.asin(Math.min(1.0, Math.sqrt(a)));
}

function clamp(value, low, high) {
  return Math.max(low, Math.min(high, Math.round(value)));
}

// ---- 站点与坐标 ----
const names = readStationUniverse(dataDir);
const coords = new Map();
for (const line of readLines(path.join(dataDir, '火车站经纬度.txt'))) {
  const parts = line.split('\t');
  if (parts.length < 2) continue;
  const nm = parts[0].trim();
  const raw = parts[1].trim();
  if (!nm || nm === '火车站名' || raw === SENTINEL) continue;
  const comma = raw.indexOf(',');
  if (comma <= 0) continue;
  const lon = Number(raw.slice(0, comma));
  const lat = Number(raw.slice(comma + 1));
  if (!Number.isFinite(lon) || !Number.isFinite(lat)) continue;
  if (lon < 73 || lon > 135 || lat < 18 || lat > 54) continue;
  coords.set(nm, { lon, lat });
}

const excluded = new Set();
for (const line of readLines(path.join(dataDir, '假同城车站.txt'))) {
  const parts = line.split('\t');
  if (parts.length < 2) continue;
  const a = parts[0].trim();
  const b = parts[1].trim();
  if (a && b) excluded.add(key(a, b));
}

// ---- 枚举全部合法同城站对 ----
const groups = new Map();
for (const nm of names) {
  if (nm.length < 2) continue;
  const prefix = nm.slice(0, 2);
  if (!groups.has(prefix)) groups.set(prefix, []);
  groups.get(prefix).push(nm);
}
const pairs = new Map();
for (const list of groups.values()) {
  if (list.length < 2) continue;
  for (let i = 0; i < list.length; i++) {
    for (let j = i + 1; j < list.length; j++) {
      const a = list[i];
      const b = list[j];
      if (!isPrefixPair(a, b)) continue;
      if (excluded.has(key(a, b))) continue;
      pairs.set(key(a, b), { a, b });
    }
  }
}
// 原表中不属于前缀枚举的跨后缀站对（如 广州南-广州东）必须保留。
for (const [k] of PRESERVED) {
  if (!pairs.has(k) && !excluded.has(k)) {
    const [a, b] = k.split('\t');
    pairs.set(k, { a, b });
  }
}
// 已核实但前缀规则覆盖不到的重点同城市站对。
for (const [a, b, minutes] of EXTRA_PAIRS) {
  if (excluded.has(key(a, b))) continue;
  if (!names.includes(a) || !names.includes(b)) continue;
  const k = key(a, b);
  pairs.set(k, { a, b });
  CURATED.set(k, minutes);
}
// CURATED 中的等长方位变体（如 杭州东↔杭州西）不会被前缀规则枚举。
for (const k of CURATED.keys()) {
  if (pairs.has(k) || excluded.has(k)) continue;
  const [a, b] = k.split('\t');
  if (names.includes(a) && names.includes(b)) pairs.set(k, { a, b });
}

const leaked = [...excluded].filter((k) => pairs.has(k));
if (leaked.length > 0) {
  const list = leaked.map((k) => k.split('\t').join(' / ')).join('、');
  throw new Error(`假同城车站排除未生效：${list}`);
}

// ---- 计算时间 ----
const result = [];
for (const [k, pair] of pairs) {
  const a = pair.a;
  const b = pair.b;
  let minutes = PRESERVED.get(k);
  if (minutes === undefined) minutes = CURATED.get(k);
  if (minutes === undefined) {
    const ca = coords.get(a);
    const cb = coords.get(b);
    let km = -1;
    if (ca && cb) {
      const d = haversine(ca.lon, ca.lat, cb.lon, cb.lat);
      // 0 距离说明经纬度被错误复用，视为无效坐标。
      if (d >= 0.3) km = d;
    }
    // 有坐标时拒绝远距离站对；缺坐标仍沿用保守默认值，避免丢掉县级市站对。
    if (km > 40) continue;
    const prefix = a.slice(0, 2);
    const isMetro = METRO.has(prefix) || METRO.has(a.slice(0, 3)) || METRO.has(b.slice(0, 3));
    if (isMetro) {
      // 地铁：站间约 25km/h 门到门 + 10 分钟进出站/候车。
      minutes = km >= 0 ? clamp(10 + (km / 25) * 60, 15, 110) : 35;
    } else {
      // 汽车：公路距离=球面距离×1.25，城市有效车速 30km/h，+9 分钟进出站。
      minutes = km >= 0 ? clamp((km * 1.25 / 30) * 60 + 9, 15, 110) : 30;
    }
  }
  result.push({ a, b, minutes, prefix: a.slice(0, 2) });
}

// ---- 按城市分组排序输出 ----
result.sort((x, y) => {
  const c = x.prefix.localeCompare(y.prefix, 'zh-Hans-CN');
  if (c !== 0) return c;
  const a = x.a.localeCompare(y.a, 'zh-Hans-CN');
  if (a !== 0) return a;
  return x.b.localeCompare(y.b, 'zh-Hans-CN');
});

const header = [
  '本表列出全部同名前缀的跨站换乘时间（已排除假同城车站），每站对1行、3列、Tab分隔。',
  '有地铁的城市优先按地铁门到门用时（含进出站与候车）；广州/北京/深圳/天津/徐州等已核实值原样保留。',
  '无地铁的城市按汽车用时估算：球面距离×1.25 为公路距离，按城市有效车速30km/h计算，再加9分钟进出站。',
  '有坐标时距离超过40公里的自动站对不生成；缺少坐标或坐标复用时沿用保守默认时间，误判由假同城车站排除。',
  '软件前后趟车次之间还会叠加 minGap 换乘时间，例如 minGap=15、广州南→广州=43，实际预留 58 分钟。',
  '车站1\t车站2\t间隔分钟',
];
const lines = header.concat(result.map((p) => p.a + '\t' + p.b + '\t' + p.minutes));
const out = '\uFEFF' + lines.join('\r\n') + '\r\n';
fs.writeFileSync(path.join(dataDir, '同城车站.txt'), out, 'utf8');

const preservedCount = result.filter((p) => PRESERVED.has(key(p.a, p.b))).length;
const curatedCount = result.filter((p) => CURATED.has(key(p.a, p.b)) && !PRESERVED.has(key(p.a, p.b))).length;
console.log(JSON.stringify({
  total: result.length,
  preserved: preservedCount,
  curated: curatedCount,
  formula: result.length - preservedCount - curatedCount,
  metro: result.filter((p) => METRO.has(p.prefix)).length,
  nonMetro: result.filter((p) => !METRO.has(p.prefix)).length,
  min: Math.min(...result.map((p) => p.minutes)),
  max: Math.max(...result.map((p) => p.minutes)),
}, null, 2));
