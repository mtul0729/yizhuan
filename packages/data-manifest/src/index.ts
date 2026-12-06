/**
 * 数据清单的 Node 实现：计算 SHA-256、原子写入并校验。
 * 构建、开发服务器与 CLI 更新器共用这一份实现。
 */
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {
  DATA_MANIFEST_SCHEMA_VERSION,
  normalizeServiceDate,
  parseDataManifest,
  readTimetableHeader,
  type DataManifest,
} from './manifest';
import {
  DATA_MANIFEST_FILE,
  MANIFEST_DATA_FILES,
  dataFileSpec,
} from './pure';

export * from './pure';

function sha256File(file: string): string {
  return createHash('sha256').update(fs.readFileSync(file)).digest('hex');
}

export function generateDataManifest(dataDir: string): DataManifest {
  const timetable = path.join(dataDir, '列车时刻表.txt');
  if (!fs.existsSync(timetable)) {
    throw new Error('无法生成数据清单：缺少 ' + timetable);
  }
  const header = readTimetableHeader(fs.readFileSync(timetable, 'utf8'));
  if (!header.dataVersion) throw new Error('无法生成数据清单：时刻表缺少离线数据版本');
  if (!header.serviceDate) throw new Error('无法生成数据清单：时刻表缺少开行日期');

  const files = MANIFEST_DATA_FILES.map((name) => {
    const file = path.join(dataDir, name);
    if (!fs.existsSync(file)) throw new Error('无法生成数据清单：缺少 ' + name);
    const size = fs.statSync(file).size;
    if (size === 0) throw new Error('无法生成数据清单：文件为空 ' + name);
    const spec = dataFileSpec(name);
    if (!spec) throw new Error('无法生成数据清单：文件没有来源定义 ' + name);
    return {
      name,
      size,
      sha256: sha256File(file),
      source: spec.source,
      distribution: spec.distribution,
    };
  });

  return {
    schemaVersion: DATA_MANIFEST_SCHEMA_VERSION,
    dataVersion: header.dataVersion,
    serviceDate: header.serviceDate,
    generatedAt: new Date().toISOString(),
    files,
  };
}

/** 写入时先写临时文件再 rename，避免读者看到半截 JSON。 */
export function writeDataManifest(dataDir: string): DataManifest {
  fs.mkdirSync(dataDir, { recursive: true });
  const manifest = generateDataManifest(dataDir);
  const target = path.join(dataDir, DATA_MANIFEST_FILE);
  const temp = target + '.tmp-' + process.pid + '-' + Date.now();
  try {
    fs.writeFileSync(temp, formatDataManifest(manifest), 'utf8');
    fs.renameSync(temp, target);
  } finally {
    if (fs.existsSync(temp)) fs.rmSync(temp, { force: true });
  }
  return manifest;
}

export function formatDataManifest(manifest: DataManifest): string {
  return JSON.stringify(manifest, null, 2) + '\n';
}

export function readDataManifest(dataDir: string): DataManifest {
  const file = path.join(dataDir, DATA_MANIFEST_FILE);
  if (!fs.existsSync(file)) throw new Error('缺少 ' + DATA_MANIFEST_FILE + '：' + dataDir);
  return parseDataManifest(fs.readFileSync(file, 'utf8'));
}

export interface EnsuredDataManifest {
  manifest: DataManifest;
  /** 可直接发布或从内存提供的清单文本。 */
  text: string;
  generated: boolean;
}

/**
 * 构建与开发服务器共用的入口：已有清单必须与当前数据一致；
 * 缺少清单时按当前数据生成，但不写回数据目录。
 */
export function ensureDataManifest(dataDir: string): EnsuredDataManifest {
  const file = path.join(dataDir, DATA_MANIFEST_FILE);
  if (!fs.existsSync(file)) {
    const manifest = generateDataManifest(dataDir);
    return { manifest, text: formatDataManifest(manifest), generated: true };
  }

  const text = fs.readFileSync(file, 'utf8');
  const manifest = parseDataManifest(text);
  const problems = verifyDataManifest(dataDir, manifest);
  if (problems.length > 0) {
    throw new Error('数据清单与数据不一致：' + problems.join('；'));
  }
  return { manifest, text, generated: false };
}

/** 重新计算文件大小和 SHA-256，报告清单与实际数据的所有差异。 */
export function verifyDataManifest(dataDir: string, expected?: DataManifest): string[] {
  const problems: string[] = [];
  let manifest: DataManifest;
  try {
    manifest = expected || readDataManifest(dataDir);
  } catch (error) {
    return [error instanceof Error ? error.message : String(error)];
  }

  const actual = generateDataManifest(dataDir);
  if (manifest.schemaVersion !== actual.schemaVersion) {
    problems.push('schemaVersion 不一致：' + manifest.schemaVersion + ' → ' + actual.schemaVersion);
  }
  if (manifest.dataVersion !== actual.dataVersion) {
    problems.push('dataVersion 不一致：' + manifest.dataVersion + ' → ' + actual.dataVersion);
  }
  const manifestDate = normalizeServiceDate(manifest.serviceDate) || manifest.serviceDate;
  const actualDate = normalizeServiceDate(actual.serviceDate) || actual.serviceDate;
  if (manifestDate !== actualDate) {
    problems.push('serviceDate 不一致：' + manifestDate + ' → ' + actualDate);
  }

  const expectedByName = new Map(manifest.files.map((file) => [file.name, file]));
  const actualByName = new Map(actual.files.map((file) => [file.name, file]));
  for (const file of actual.files) {
    const item = expectedByName.get(file.name);
    if (!item) {
      problems.push('清单缺少文件记录：' + file.name);
      continue;
    }
    if (item.size !== file.size) {
      problems.push(file.name + ' 大小不一致：' + item.size + ' → ' + file.size);
    }
    if (item.sha256 !== file.sha256) {
      problems.push(file.name + ' SHA-256 不一致');
    }
    if (item.source !== file.source) {
      problems.push(file.name + ' 来源不一致：' + item.source + ' → ' + file.source);
    }
    if (item.distribution !== file.distribution) {
      problems.push(
        file.name + ' 分发边界不一致：' + item.distribution + ' → ' + file.distribution,
      );
    }
  }
  for (const file of manifest.files) {
    if (!actualByName.has(file.name)) problems.push('清单记录了不存在的文件：' + file.name);
  }
  return problems;
}
