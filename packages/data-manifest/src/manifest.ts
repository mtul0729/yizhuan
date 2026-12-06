/** 数据清单的纯校验逻辑：不依赖文件系统或平台桥。 */
import {
  DATA_MANIFEST_FILE,
  type DataFileDistribution,
  type DataFileSource,
} from './dataFiles';

export const DATA_MANIFEST_SCHEMA_VERSION = 2;

export interface DataManifestFile {
  name: string;
  size: number;
  sha256: string;
  source: DataFileSource;
  distribution: DataFileDistribution;
}

export interface DataManifest {
  schemaVersion: number;
  dataVersion: string;
  serviceDate: string;
  generatedAt: string;
  files: DataManifestFile[];
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function stringField(object: Record<string, unknown>, name: string): string {
  const value = object[name];
  return typeof value === 'string' ? value : '';
}

const DATA_FILE_SOURCES: readonly DataFileSource[] = [
  'manual',
  'public-knowledge',
  'computed',
  '12306',
  'lulutong',
];

const DATA_FILE_DISTRIBUTIONS: readonly DataFileDistribution[] = [
  'public',
  'source-required',
];

function dataFileSource(
  object: Record<string, unknown>,
  field: string,
): DataFileSource {
  const value = stringField(object, field);
  if (DATA_FILE_SOURCES.indexOf(value as DataFileSource) < 0) {
    throw new Error('数据清单 files[].' + field + ' 不合法：' + JSON.stringify(value));
  }
  return value as DataFileSource;
}

function dataFileDistribution(
  object: Record<string, unknown>,
  field: string,
): DataFileDistribution {
  const value = stringField(object, field);
  if (DATA_FILE_DISTRIBUTIONS.indexOf(value as DataFileDistribution) < 0) {
    throw new Error('数据清单 files[].' + field + ' 不合法：' + JSON.stringify(value));
  }
  return value as DataFileDistribution;
}

export function parseDataManifest(text: string): DataManifest {
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch (error) {
    throw new Error('数据清单不是合法 JSON：' + (error instanceof Error ? error.message : String(error)));
  }
  if (!isRecord(raw)) throw new Error('数据清单格式错误：根节点必须是对象');
  if (raw.schemaVersion !== DATA_MANIFEST_SCHEMA_VERSION) {
    throw new Error(
      '数据清单 schemaVersion 不受支持：' + String(raw.schemaVersion) +
      '（当前支持 ' + DATA_MANIFEST_SCHEMA_VERSION + '）',
    );
  }
  const dataVersion = stringField(raw, 'dataVersion').trim();
  const serviceDate = stringField(raw, 'serviceDate').trim();
  if (!dataVersion) throw new Error('数据清单缺少 dataVersion');
  if (!Array.isArray(raw.files)) throw new Error('数据清单缺少 files 数组');

  const files: DataManifestFile[] = [];
  for (let i = 0; i < raw.files.length; i++) {
    const item = raw.files[i];
    if (!isRecord(item)) throw new Error('数据清单 files[' + i + '] 不是对象');
    const name = stringField(item, 'name').trim();
    const size = item.size;
    const sha256 = stringField(item, 'sha256').trim();
    if (!name) throw new Error('数据清单 files[' + i + '] 缺少 name');
    if (typeof size !== 'number' || !Number.isInteger(size) || size < 0) {
      throw new Error('数据清单 files[' + i + '] size 不合法');
    }
    if (!/^[0-9a-f]{64}$/i.test(sha256)) {
      throw new Error('数据清单 files[' + i + '] sha256 不合法');
    }
    files.push({
      name,
      size,
      sha256: sha256.toLowerCase(),
      source: dataFileSource(item, 'source'),
      distribution: dataFileDistribution(item, 'distribution'),
    });
  }

  return {
    schemaVersion: DATA_MANIFEST_SCHEMA_VERSION,
    dataVersion,
    serviceDate,
    generatedAt: stringField(raw, 'generatedAt'),
    files,
  };
}

const ISO_DATE_RE = /^(\d{4})-(\d{2})-(\d{2})$/;

function isIsoDate(text: string): boolean {
  const match = ISO_DATE_RE.exec(text);
  if (!match) return false;
  const date = new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3]));
  return date.getFullYear() === Number(match[1]) &&
    date.getMonth() === Number(match[2]) - 1 &&
    date.getDate() === Number(match[3]);
}

/** 时刻表头里的 `2026/11/26` 或 `2026-11-26` 统一成 ISO。 */
export function normalizeServiceDate(text: string): string {
  const value = text.trim();
  const slash = /^(\d{4})\/(\d{1,2})\/(\d{1,2})$/.exec(value);
  if (slash) {
    const month = slash[2].padStart(2, '0');
    const day = slash[3].padStart(2, '0');
    const iso = slash[1] + '-' + month + '-' + day;
    return isIsoDate(iso) ? iso : '';
  }
  return isIsoDate(value) ? value : '';
}

/** 数据清单与时刻表头必须指向同一版本。 */
export function checkManifestVersion(
  manifest: DataManifest,
  dataVersion: string,
  serviceDate: string,
): string[] {
  const problems: string[] = [];
  if (dataVersion && manifest.dataVersion !== dataVersion) {
    problems.push('数据清单版本 ' + manifest.dataVersion + ' 与时刻表版本 ' + dataVersion + ' 不一致');
  }
  // 清单可能沿用旧的斜杠日期，比较前统一成 ISO。
  const manifestDate = normalizeServiceDate(manifest.serviceDate) || manifest.serviceDate;
  const actualDate = normalizeServiceDate(serviceDate) || serviceDate;
  if (actualDate && manifestDate && manifestDate !== actualDate) {
    problems.push(
      '数据清单开行日期 ' + manifestDate + ' 与时刻表开行日期 ' + actualDate + ' 不一致',
    );
  }
  return problems;
}

/** 从时刻表头部读取数据版本和开行日期，供清单生成器复用。 */
export function readTimetableHeader(text: string): { dataVersion: string; serviceDate: string } {
  const lines = text.replace(/^\uFEFF/, '').replace(/\r\n/g, '\n').replace(/\r/g, '\n').split('\n');
  let dataVersion = '';
  let serviceDate = '';
  for (let i = 0; i < lines.length && i < 20; i++) {
    const line = lines[i].trim();
    if (line.indexOf('离线数据版本：') === 0) dataVersion = line.slice('离线数据版本：'.length).trim();
    else if (line.indexOf('开行日期：') === 0) serviceDate = line.slice('开行日期：'.length).trim();
  }
  return { dataVersion, serviceDate };
}
