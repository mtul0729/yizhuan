/** 派生数据来源：同城接驳、手动补站、站台与站点文件的可追溯元组。 */
import { formatHm } from './text';
import type { CityLink, CityLinkSource, ManualStop } from './types';

interface ProvenanceStation {
  name: string;
  hasCoord: boolean;
  links: CityLink[];
}

interface ProvenanceManifestFile {
  name: string;
  size: number;
  sha256: string;
}

interface ProvenanceManifest {
  dataVersion: string;
  generatedAt: string;
  files: ProvenanceManifestFile[];
}

/** `buildDerivedProvenance` 实际读取的时刻表字段，避免依赖具体加载器类型。 */
export interface TimetableLike {
  dataVersion: string;
  serviceDate: string;
  stations: ProvenanceStation[];
  platforms: { size: number };
  manifest?: ProvenanceManifest | null;
}

export type DerivedProvenanceKind =
  | 'city-link'
  | 'city-link-source'
  | 'manual-stop'
  | 'platform'
  | 'station';

export interface DerivedProvenanceRecord {
  kind: DerivedProvenanceKind;
  key: string;
  source: string;
  sourcePriority: number;
  checkedAt: string;
  dataVersion: string;
  detail: string;
}

export interface DerivedProvenanceBuild {
  /** 内容指纹；相同时跳过重复落库，避免每次查询重写上千行。 */
  fingerprint: string;
  records: DerivedProvenanceRecord[];
}

export const PROVENANCE_PRIORITY_MANUAL = 400;
export const PROVENANCE_PRIORITY_LOCAL = 300;
export const PROVENANCE_PRIORITY_LOCAL_PUBLIC = 250;
export const PROVENANCE_PRIORITY_OFFICIAL = 80;
export const PROVENANCE_PRIORITY_LULUTONG = 20;
export const PROVENANCE_PRIORITY_AUTO = 10;
export const PROVENANCE_PRIORITY_UNKNOWN = 0;

export function cityLinkSourcePriority(source: CityLinkSource | undefined): number {
  if (source === 'local') return PROVENANCE_PRIORITY_LOCAL;
  if (source === 'local-public') return PROVENANCE_PRIORITY_LOCAL_PUBLIC;
  if (source === 'official') return PROVENANCE_PRIORITY_OFFICIAL;
  if (source === 'auto') return PROVENANCE_PRIORITY_AUTO;
  return PROVENANCE_PRIORITY_UNKNOWN;
}

export function cityLinkSourceLabel(source: CityLinkSource | undefined): string {
  if (source === 'local') return '同城车站.txt';
  if (source === 'local-public') return '同城车站-公开知识.txt';
  if (source === 'official') return '同城换乘时间.txt（12306 relay_time）';
  if (source === 'auto') return '站名前缀+距离估算';
  return 'unknown';
}

function pairKey(a: string, b: string): string {
  return a <= b ? a + '|' + b : b + '|' + a;
}

/**
 * 从已加载的时刻表生成来源记录。
 *
 * 本地 / 官方接驳按站对落库；自动接驳是规则推导，按来源聚合一条，
 * 避免为几千条估算边放大数据库。
 */
export function buildDerivedProvenance(
  data: TimetableLike,
  manualStops: ManualStop[],
  options: { checkedAt?: string; includePlatforms?: boolean } = {},
): DerivedProvenanceBuild {
  const checkedAt = options.checkedAt || new Date().toISOString();
  const dataVersion = data.dataVersion || '';
  const records: DerivedProvenanceRecord[] = [];
  const counts = { local: 0, 'local-public': 0, official: 0, auto: 0, unknown: 0 };
  const pairDetails: string[] = [];
  let autoMinutes = 0;

  for (let i = 0; i < data.stations.length; i++) {
    const station = data.stations[i];
    for (let k = 0; k < station.links.length; k++) {
      const link = station.links[k];
      const target = data.stations[link.to];
      if (!target || station.name === target.name) continue;
      // 接驳边双向各存一份，只按站名排序后的第一次计数与落库。
      if (station.name > target.name) continue;
      const source = link.source;
      if (source === 'auto') {
        counts.auto++;
        autoMinutes += link.minutes;
        continue;
      }
      if (source === 'local') counts.local++;
      else if (source === 'local-public') counts['local-public']++;
      else if (source === 'official') counts.official++;
      else counts.unknown++;
      const key = pairKey(station.name, target.name);
      pairDetails.push(key + '|' + link.minutes + '|' + (source || 'unknown'));
      records.push({
        kind: 'city-link',
        key,
        source: cityLinkSourceLabel(source),
        sourcePriority: cityLinkSourcePriority(source),
        checkedAt: link.checkedAt || checkedAt,
        dataVersion: link.dataVersion || dataVersion,
        detail: 'minutes=' + link.minutes,
      });
    }
  }

  const sources: Array<[keyof typeof counts, CityLinkSource | undefined]> = [
    ['local', 'local'],
    ['local-public', 'local-public'],
    ['official', 'official'],
    ['auto', 'auto'],
    ['unknown', undefined],
  ];
  for (let i = 0; i < sources.length; i++) {
    const [key, source] = sources[i];
    if (counts[key] === 0) continue;
    records.push({
      kind: 'city-link-source',
      key,
      source: cityLinkSourceLabel(source),
      sourcePriority: cityLinkSourcePriority(source),
      checkedAt,
      dataVersion,
      detail: 'pairs=' + counts[key],
    });
  }

  for (let i = 0; i < manualStops.length; i++) {
    const stop = manualStops[i];
    records.push({
      kind: 'manual-stop',
      key: stop.code.trim().toUpperCase() + '|' + stop.station,
      source: stop.source || '手动停靠站.txt',
      sourcePriority: PROVENANCE_PRIORITY_MANUAL,
      checkedAt: stop.checkedAt || checkedAt,
      dataVersion,
      detail: 'line=' + (stop.sourceLine || 0) +
        ';arr=' + formatHm(stop.arr) +
        ';dep=' + formatHm(stop.dep) +
        ';day=' + stop.day,
    });
  }

  const generatedAt = data.manifest?.generatedAt || checkedAt;
  let coordinates = 0;
  for (let i = 0; i < data.stations.length; i++) {
    if (data.stations[i].hasCoord) coordinates++;
  }
  const stationFiles: Array<[string, string]> = [
    ['全国火车站列表.txt', 'stations=' + data.stations.length],
    ['火车站经纬度.txt', 'coordinates=' + coordinates],
  ];
  for (let i = 0; i < stationFiles.length; i++) {
    const [name, detail] = stationFiles[i];
    const entry = data.manifest?.files.find((file) => file.name === name);
    records.push({
      kind: 'station',
      key: name,
      source: '路路通离线包',
      sourcePriority: PROVENANCE_PRIORITY_LULUTONG,
      checkedAt: entry ? generatedAt : checkedAt,
      dataVersion: entry ? data.manifest?.dataVersion || dataVersion : dataVersion,
      detail: detail + (entry
        ? ';sha256=' + entry.sha256 + ';size=' + entry.size
        : ';missing-manifest'),
    });
  }

  if (options.includePlatforms !== false) {
    const entry = data.manifest?.files.find((file) => file.name === '站台信息.txt');
    const hasPlatforms = data.platforms.size > 0;
    records.push({
      kind: 'platform',
      key: '站台信息.txt',
      source: entry ? '路路通 plat.dat' : (hasPlatforms ? '路路通 plat.dat（无清单）' : 'unknown'),
      sourcePriority: entry || hasPlatforms
        ? PROVENANCE_PRIORITY_LULUTONG
        : PROVENANCE_PRIORITY_UNKNOWN,
      checkedAt: entry ? generatedAt : checkedAt,
      dataVersion: entry ? data.manifest?.dataVersion || dataVersion : dataVersion,
      detail: 'entries=' + data.platforms.size +
        (entry ? ';sha256=' + entry.sha256 + ';size=' + entry.size : ';missing-manifest'),
    });
  }

  const manualFingerprint = manualStops.map((stop) =>
    [
      stop.code, stop.station, stop.arr, stop.dep, stop.day,
      stop.sourceLine || 0, stop.source || '',
    ].join(':'),
  ).join(';');
  const fingerprint = [
    dataVersion,
    data.serviceDate,
    data.manifest?.generatedAt || '',
    'local=' + counts.local,
    'official=' + counts.official,
    'auto=' + counts.auto + ':' + autoMinutes,
    'manual=' + manualFingerprint,
    'platform=' + data.platforms.size,
    'stations=' + data.stations.length,
    'coordinates=' + coordinates,
    pairDetails.join(';'),
  ].join('|');

  return { fingerprint, records };
}
