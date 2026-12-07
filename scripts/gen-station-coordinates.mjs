#!/usr/bin/env bun
/**
 * 从 OpenStreetMap extract 和 Wikidata 快照离线生成「火车站经纬度.txt」。
 *
 * 站点全集来自时刻表 + 车站补充 - 车站排除；坐标只给已知站补属性。
 * 匹配顺序：OSM 铁路站 > Wikidata（优先电报码 P296，其次精确站名）。
 * 同名多候选按 1 km 聚类，仍有多簇时拒绝匹配并写入报告，不猜。
 *
 * 前置数据（不提交进仓库）：
 *
 *   # Geofabrik 中国 extract，记录下载日期与 sequence
 *   osmium tags-filter china-latest.osm.pbf n/railway=station,halt \
 *     -o china-rail.osm.pbf
 *   osmium export china-rail.osm.pbf -f geojsonseq -o china-rail.geojsonseq
 *
 *   # Wikidata SPARQL（CC0），保存为 JSON：
 *   SELECT ?item ?itemLabel ?coord ?code WHERE {
 *     ?item wdt:P31/wdt:P279* wd:Q55488 .
 *     ?item wdt:P17 wd:Q148 .
 *     ?item wdt:P625 ?coord .
 *     OPTIONAL { ?item wdt:P296 ?code . }
 *     SERVICE wikibase:label {
 *       bd:serviceParam wikibase:language "zh,zh-hans,zh-cn,en".
 *     }
 *   }
 *
 * 用法：
 *
 *   bun scripts/gen-station-coordinates.mjs \
 *     --osm /tmp/china-rail.geojsonseq \
 *     --wikidata /tmp/wd-stations.json \
 *     --data-dir data/base \
 *     --db ~/.local/state/yizhuan/data/snapshots.db \
 *     --overrides data/base/火车站坐标补充.txt \
 *     --out data/base/火车站经纬度.txt \
 *     --report /tmp/station-coords-report.tsv
 *
 * 输出沿用旧格式：UTF-8 BOM + CRLF，每行 `站名\t经度,纬度`。
 * 未匹配、歧义和 OSM/Wikidata 分歧全部进报告；覆盖率低于阈值时退出码非 0。
 */
import fs from 'node:fs';
import path from 'node:path';
import { Database } from 'bun:sqlite';

const METRO_STATIONS = new Set([
  'subway',
  'light_rail',
  'tram',
  'monorail',
  'funicular',
  'trolleybus',
]);
const CHINA_BOUNDS = { minLon: 73, maxLon: 135, minLat: 18, maxLat: 54 };
const NAME_KEYS = [
  'name',
  'name:zh',
  'name:zh-Hans',
  'name:zh-Hant',
  'official_name',
  'alt_name',
  'old_name',
  'short_name',
];

function parseArgs(argv) {
  const args = {
    dataDir: 'data/base',
    db: path.join(
      process.env.HOME ?? '',
      '.local/state/yizhuan/data/snapshots.db',
    ),
    out: null,
    report: null,
    minCoverage: 0.95,
    osm: [],
    wikidata: [],
    overrides: null,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const flag = argv[i];
    const value = () => {
      const next = argv[i + 1];
      if (next === undefined) throw new Error(`${flag} 缺少参数`);
      i += 1;
      return next;
    };
    if (flag === '--osm') args.osm.push(value());
    else if (flag === '--wikidata') args.wikidata.push(value());
    else if (flag === '--data-dir') args.dataDir = value();
    else if (flag === '--db') args.db = value();
    else if (flag === '--out') args.out = value();
    else if (flag === '--report') args.report = value();
    else if (flag === '--overrides') args.overrides = value();
    else if (flag === '--min-coverage') args.minCoverage = Number(value());
    else if (flag === '--help' || flag === '-h') args.help = true;
    else throw new Error(`未知参数：${flag}`);
  }
  args.out ??= path.join(args.dataDir, '火车站经纬度.txt');
  if (args.help) return args;
  if (args.osm.length === 0) throw new Error('至少需要一个 --osm');
  if (args.wikidata.length === 0) throw new Error('至少需要一个 --wikidata');
  return args;
}

function readLines(file) {
  return fs
    .readFileSync(file, 'utf8')
    .replace(/^\uFEFF/, '')
    .split(/\r?\n/);
}

function readOptionalLines(file) {
  try {
    return readLines(file);
  } catch (error) {
    if (error.code === 'ENOENT') return [];
    throw error;
  }
}

/** 去掉括号注记与结尾的「站 / 火车站」，用于跨源比对。 */
export function normalizeStationName(raw) {
  let name = (raw ?? '').trim().replace(/[（(].*?[）)]/g, '').trim();
  if (name.endsWith('火车站') && name.length > 3) name = name.slice(0, -3);
  else if (name.endsWith('站') && name.length > 1) name = name.slice(0, -1);
  return name.replace(/\s+/g, '');
}

/** 站全集：时刻表顺序优先，再补 车站补充.txt，最后剔除 车站排除.txt。 */
export function readStationUniverse(dataDir) {
  const names = [];
  const seen = new Set();
  const add = (name) => {
    if (!name || seen.has(name)) return;
    seen.add(name);
    names.push(name);
  };
  for (const line of readLines(path.join(dataDir, '列车时刻表.txt'))) {
    const parts = line.split('\t');
    if (parts.length < 3) continue;
    add(parts[0].trim());
  }
  for (const line of readOptionalLines(path.join(dataDir, '车站补充.txt'))) {
    const name = line.split('\t')[0].trim();
    if (name) add(name);
  }
  const excluded = new Set(
    readOptionalLines(path.join(dataDir, '车站排除.txt'))
      .map((line) => line.split('\t')[0].trim())
      .filter(Boolean),
  );
  return names.filter((name) => !excluded.has(name));
}

export function readTelecodes(dbPath) {
  if (!fs.existsSync(dbPath)) {
    console.error(`警告：找不到 ${dbPath}，只能按站名匹配，无法用电报码校验`);
    return new Map();
  }
  const db = new Database(dbPath, { readonly: true });
  try {
    return new Map(
      db
        .query('select station_name, telecode from station_identity')
        .all()
        .map((row) => [row.station_name, (row.telecode ?? '').trim().toUpperCase()]),
    );
  } finally {
    db.close();
  }
}

/** 人工覆盖：`站名<Tab>经度,纬度`，用于 OSM/Wikidata 都还没有的新站。 */
export function readOverrides(file) {
  const overrides = new Map();
  if (!file) return overrides;
  for (const line of readLines(file)) {
    if (!line.trim() || line.startsWith('#')) continue;
    const [name, coord] = line.split('\t');
    const [lon, lat] = (coord ?? '').split(',').map(Number);
    if (!name?.trim() || !Number.isFinite(lon) || !Number.isFinite(lat)) {
      throw new Error(`${file} 里的覆盖行格式不对：${line}`);
    }
    overrides.set(name.trim(), { lon, lat });
  }
  return overrides;
}

function haversineKm(a, b) {
  const rad = Math.PI / 180;
  const dLon = (b.lon - a.lon) * rad * Math.cos(((a.lat + b.lat) * rad) / 2);
  const dLat = (b.lat - a.lat) * rad;
  return Math.hypot(dLon, dLat) * 6371;
}

function inChina(coord) {
  return (
    coord.lon >= CHINA_BOUNDS.minLon &&
    coord.lon <= CHINA_BOUNDS.maxLon &&
    coord.lat >= CHINA_BOUNDS.minLat &&
    coord.lat <= CHINA_BOUNDS.maxLat
  );
}

/** osmium export 的 GeoJSONSeq：每行一个 Feature，行首可能有 RS 分隔符。 */
function readOsmStations(files) {
  const stations = [];
  for (const file of files) {
    for (const raw of fs.readFileSync(file, 'utf8').split('\n')) {
      const line = raw.trim().replace(/^\x1e/, '');
      if (!line) continue;
      const feature = JSON.parse(line);
      const [lon, lat] = feature.geometry?.coordinates ?? [];
      if (typeof lon !== 'number' || typeof lat !== 'number') continue;
      const coord = { lon, lat };
      if (!inChina(coord)) continue;
      const props = feature.properties ?? {};
      stations.push({ ...props, coord, id: props['@id'] });
    }
  }
  return stations;
}

function readWikidata(files) {
  const byName = new Map();
  const byCode = new Map();
  const itemCodes = new Map();
  const itemLabels = new Map();
  const push = (map, key, value) => {
    if (!map.has(key)) map.set(key, []);
    map.get(key).push(value);
  };
  for (const file of files) {
    const payload = JSON.parse(fs.readFileSync(file, 'utf8'));
    for (const row of payload.results?.bindings ?? []) {
      const match = /^Point\(([-\d.]+) ([-\d.]+)\)$/.exec(
        row.coord?.value ?? '',
      );
      if (!match) continue;
      const coord = { lon: Number(match[1]), lat: Number(match[2]) };
      if (!inChina(coord)) continue;
      const item = row.item.value.replace(/^.*\//, '');
      const label = row.itemLabel.value;
      const name = normalizeStationName(label);
      if (!name) continue;
      itemLabels.set(item, label);
      push(byName, name, { coord, item });
      const code = (row.code?.value ?? '').trim().toUpperCase();
      if (code) {
        push(byCode, code, { name, coord, item });
        if (!itemCodes.has(item)) itemCodes.set(item, new Set());
        itemCodes.get(item).add(code);
      }
    }
  }
  return { byName, byCode, itemCodes, itemLabels };
}

function nationalRailScore(props) {
  if (METRO_STATIONS.has(props.station)) return -1000;
  for (const key of ['subway', 'light_rail', 'tram', 'monorail', 'funicular']) {
    if (props[key] === 'yes') return -1000;
  }
  if (props.railway === 'abandoned' || props.railway === 'disused') return -1000;
  if (props['disused:railway'] || props['abandoned:railway']) return -1000;
  let score = 0;
  if (props.train === 'yes') score += 100;
  if ((props.operator ?? '').includes('中国铁路')) score += 60;
  if (props.railway === 'halt') score += 30;
  if (props.railway === 'station') score += 10;
  if (props.public_transport === 'station') score += 5;
  if (props.wikidata) score += 5;
  if (props.end_date) score -= 100;
  return score;
}

function clusterWithinKm(points, limitKm) {
  const clusters = [];
  for (const point of points) {
    const cluster = clusters.find(
      (candidate) => haversineKm(candidate[0].coord, point.coord) <= limitKm,
    );
    if (cluster) cluster.push(point);
    else clusters.push([point]);
  }
  return clusters;
}

function centroid(cluster) {
  return {
    lon: cluster.reduce((sum, p) => sum + p.coord.lon, 0) / cluster.length,
    lat: cluster.reduce((sum, p) => sum + p.coord.lat, 0) / cluster.length,
  };
}

function pickOsm(candidates, name, telecode, wikidata) {
  const good = candidates.filter((p) => p.score > 0);
  if (good.length === 0) {
    return { method: candidates.length ? 'osm-nonrail' : 'missing-osm' };
  }
  const rank = (p) => {
    let value = p.score;
    const codes = p.wikidata ? wikidata.itemCodes.get(p.wikidata) : null;
    if (telecode && codes?.has(telecode)) value += 1000;
    if (normalizeStationName(p.name) === name) value += 50;
    return value;
  };
  const ranked = good.map((p) => ({ ...p, rank: rank(p) }));
  ranked.sort((a, b) => b.rank - a.rank);
  const tied = ranked.filter((p) => p.rank >= ranked[0].rank - 60);
  const clusters = clusterWithinKm(tied, 1);
  if (clusters.length !== 1) {
    return { method: `osm-ambiguous:${clusters.length}`, candidates: tied.length };
  }
  const codes = new Set(
    clusters[0].flatMap((p) =>
      p.wikidata ? [...(wikidata.itemCodes.get(p.wikidata) ?? [])] : [],
    ),
  );
  return {
    coord: centroid(clusters[0]),
    method: telecode && codes.has(telecode) ? 'osm-code' : 'osm',
    candidates: clusters[0].length,
  };
}

function pickWikidata(name, telecode, wikidata) {
  const byCode = (wikidata.byCode.get(telecode) ?? []).filter(
    (entry) => entry.name === name,
  );
  const candidates = byCode.length
    ? byCode.map((entry) => ({ ...entry, method: 'wikidata-code+name' }))
    : (wikidata.byName.get(name) ?? []).map((entry) => ({
        ...entry,
        method: 'wikidata-name',
      }));
  if (candidates.length === 0) {
    const unique = new Set(
      (wikidata.byCode.get(telecode) ?? []).map((entry) =>
        `${entry.coord.lon},${entry.coord.lat}`,
      ),
    );
    if (unique.size === 1) {
      return {
        coord: wikidata.byCode.get(telecode)[0].coord,
        method: 'wikidata-code-only',
      };
    }
    return { method: 'missing-wikidata' };
  }
  const clusters = clusterWithinKm(candidates, 1);
  if (clusters.length !== 1) {
    return {
      method: `wikidata-ambiguous:${clusters.length}`,
      candidates: candidates.length,
    };
  }
  return { coord: centroid(clusters[0]), method: clusters[0][0].method };
}

export function buildCoordinates({
  stations,
  telecodes,
  osm,
  wikidata,
  overrides = new Map(),
}) {
  const osmByName = new Map();
  for (const station of osm) {
    const score = nationalRailScore(station);
    for (const key of NAME_KEYS) {
      for (const part of String(station[key] ?? '').split(/[;；]/)) {
        const name = normalizeStationName(part);
        if (!name) continue;
        if (!osmByName.has(name)) osmByName.set(name, []);
        osmByName.get(name).push({ ...station, score, normalized: name });
      }
    }
  }

  const rows = [];
  const unusable = new Map();
  for (const name of stations) {
    const telecode = telecodes.get(name) ?? '';
    const override = overrides.get(name);
    if (override) {
      rows.push({ name, telecode, coord: override, method: 'override' });
      continue;
    }
    const osmPick = pickOsm(osmByName.get(name) ?? [], name, telecode, wikidata);
    const wdPick = pickWikidata(name, telecode, wikidata);
    const pick = osmPick.coord ? osmPick : wdPick;
    if (!pick.coord) {
      const reason = osmPick.method.startsWith('osm-')
        ? osmPick.method
        : wdPick.method;
      unusable.set(name, reason);
      rows.push({ name, telecode, reason });
      continue;
    }
    if (!inChina(pick.coord)) {
      unusable.set(name, 'out-of-bounds');
      rows.push({ name, telecode, reason: 'out-of-bounds' });
      continue;
    }
    const spread =
      osmPick.coord && wdPick.coord
        ? haversineKm(osmPick.coord, wdPick.coord)
        : null;
    rows.push({
      name,
      telecode,
      coord: pick.coord,
      method: pick.method,
      spread,
      osmMethod: osmPick.method,
      wikidataMethod: wdPick.method,
    });
  }
  return { rows, unusable };
}

function formatCoordinate({ lon, lat }) {
  return `${lon.toFixed(6)},${lat.toFixed(6)}`;
}

function writeCoordinateFile(file, rows) {
  const lines = rows
    .filter((row) => row.coord)
    .map((row) => `${row.name}\t${formatCoordinate(row.coord)}`);
  fs.writeFileSync(file, `\uFEFF${lines.join('\r\n')}\r\n`);
}

function writeReport(file, rows, meta) {
  const header = [
    'station',
    'telecode',
    'coord',
    'method',
    'osm_wikidata_km',
    'osm_method',
    'wikidata_method',
    'problem',
  ];
  const lines = [header.join('\t')];
  for (const row of rows) {
    lines.push(
      [
        row.name,
        row.telecode,
        row.coord ? formatCoordinate(row.coord) : '',
        row.method ?? '',
        row.spread === null || row.spread === undefined
          ? ''
          : row.spread.toFixed(1),
        row.osmMethod ?? '',
        row.wikidataMethod ?? '',
        row.reason ?? '',
      ].join('\t'),
    );
  }
  lines.push('');
  for (const [key, value] of Object.entries(meta)) {
    lines.push(`# ${key}: ${value}`);
  }
  fs.writeFileSync(file, `${lines.join('\n')}\n`);
}

function summarize(rows, stations) {
  const resolved = rows.filter((row) => row.coord);
  const byMethod = new Map();
  for (const row of resolved) {
    byMethod.set(row.method, (byMethod.get(row.method) ?? 0) + 1);
  }
  const conflicts = resolved.filter((row) => row.spread !== null && row.spread > 2);
  const duplicateCoords = new Map();
  for (const row of resolved) {
    const key = `${row.coord.lon.toFixed(4)},${row.coord.lat.toFixed(4)}`;
    if (!duplicateCoords.has(key)) duplicateCoords.set(key, []);
    duplicateCoords.get(key).push(row.name);
  }
  const shared = [...duplicateCoords.values()].filter((names) => names.length > 1);
  return { resolved: resolved.length, total: stations.length, byMethod, conflicts, shared };
}

function main() {
  const args = parseArgs(process.argv.slice(2));
  if (args.help) {
    console.log(
      '用法：bun scripts/gen-station-coordinates.mjs ' +
        '--osm <geojsonseq> --wikidata <json> [--wikidata <json>] ' +
        '[--data-dir data/base] [--db <snapshots.db>] ' +
        '[--overrides <tsv>] [--out <txt>] [--report <tsv>] ' +
        '[--min-coverage 0.95]\n详见文件头注释。',
    );
    return;
  }
  const stations = readStationUniverse(args.dataDir);
  const telecodes = readTelecodes(args.db);
  const osm = readOsmStations(args.osm);
  const wikidata = readWikidata(args.wikidata);
  const overrides = readOverrides(args.overrides);
  const { rows } = buildCoordinates({
    stations,
    telecodes,
    osm,
    wikidata,
    overrides,
  });
  writeCoordinateFile(args.out, rows);
  const stats = summarize(rows, stations);

  if (args.report) {
    writeReport(args.report, rows, {
      generatedAt: new Date().toISOString(),
      osm: args.osm.join(','),
      wikidata: args.wikidata.join(','),
      overrides: args.overrides ?? '',
      stations: stats.total,
      resolved: stats.resolved,
    });
  }
  console.log(
    `已解析 ${stats.resolved} / ${stats.total}（${(
      (stats.resolved / stats.total) * 100
    ).toFixed(1)}%），未解析 ${stats.total - stats.resolved} 个`,
  );
  console.log(
    `来源：${[...stats.byMethod.entries()]
      .sort((a, b) => b[1] - a[1])
      .map(([method, count]) => `${method}=${count}`)
      .join(' ')}`,
  );
  if (stats.conflicts.length) {
    console.error(
      `警告：${stats.conflicts.length} 个站 OSM 与 Wikidata 相差超过 2 km`,
    );
  }
  if (stats.shared.length) {
    console.error(
      `警告：${stats.shared.length} 组不同站共用同一坐标（前 3 组：${stats.shared
        .slice(0, 3)
        .map((names) => names.join('/'))
        .join('、')}）`,
    );
  }
  const coverage = stats.resolved / stats.total;
  if (coverage < args.minCoverage) {
    console.error(
      `覆盖率 ${(coverage * 100).toFixed(1)}% 低于阈值 ${(
        args.minCoverage * 100
      ).toFixed(1)}%`,
    );
    process.exitCode = 1;
  }
}

if (import.meta.main) main();
