/**
 * 数据清单：把一组需要同步更新的数据文件绑定到同一个数据版本。
 *
 * 清单本身不负责计算哈希，平台层可以在生成/校验时补充 SHA-256；
 * 核心只校验版本、文件存在性和清单结构，浏览器端无需重复下载全部文件。
 */
import type { PlatformBridge } from './bridge';
import { DATA_MANIFEST_FILE } from './dataFiles';
import { normalizeServiceDate } from './datedSnapshots';
import { joinPath, splitLines } from './text';

export const DATA_MANIFEST_SCHEMA_VERSION = 1;

export interface DataManifestFile {
  name: string;
  size: number;
  sha256: string;
}

export interface DataManifest {
  schemaVersion: number;
  dataVersion: string;
  serviceDate: string;
  generatedAt: string;
  files: DataManifestFile[];
}

export interface ManifestValidation {
  manifest: DataManifest | null;
  warnings: string[];
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function stringField(object: Record<string, unknown>, name: string): string {
  const value = object[name];
  return typeof value === 'string' ? value : '';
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
    files.push({ name, size, sha256: sha256.toLowerCase() });
  }

  return {
    schemaVersion: DATA_MANIFEST_SCHEMA_VERSION,
    dataVersion,
    serviceDate,
    generatedAt: stringField(raw, 'generatedAt'),
    files,
  };
}

export async function loadDataManifest(
  bridge: PlatformBridge,
  dataDir: string,
): Promise<ManifestValidation> {
  const path = joinPath(dataDir, DATA_MANIFEST_FILE);
  if (!(await bridge.exists(path))) {
    return {
      manifest: null,
      warnings: ['未找到 ' + DATA_MANIFEST_FILE + '，已跳过数据一致性校验。'],
    };
  }
  const text = await bridge.readText(path);
  const manifest = parseDataManifest(text);
  const missing: string[] = [];
  for (let i = 0; i < manifest.files.length; i++) {
    const name = manifest.files[i].name;
    if (!(await bridge.exists(joinPath(dataDir, name)))) missing.push(name);
  }
  if (missing.length > 0) {
    throw new Error('数据清单引用的文件不存在：' + missing.join('、'));
  }
  return { manifest, warnings: [] };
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
  const lines = splitLines(text);
  let dataVersion = '';
  let serviceDate = '';
  for (let i = 0; i < lines.length && i < 20; i++) {
    const line = lines[i].trim();
    if (line.indexOf('离线数据版本：') === 0) dataVersion = line.slice('离线数据版本：'.length).trim();
    else if (line.indexOf('开行日期：') === 0) serviceDate = line.slice('开行日期：'.length).trim();
  }
  return { dataVersion, serviceDate };
}
