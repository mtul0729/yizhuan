#!/usr/bin/env bun
/**
 * 生产构建：Bun.build 打页面主线程，复制静态壳、图标与基础数据。
 * 搜索由本机服务端执行，构建产物不再包含 Worker 或离线快照。
 *
 * 不引入 Vite/webpack；类型检查单独跑 `tsc --noEmit`。
 */
import { brotliCompressSync, constants as zlibConstants } from 'node:zlib';
import {
  copyFile,
  mkdir,
  readFile,
  readdir,
  rm,
  stat,
  writeFile,
} from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  BUNDLED_DATA_FILES,
  DATA_MANIFEST_FILE,
  OPTIONAL_DATA_FILES,
  ensureDataManifest,
} from '@yizhuan/data-manifest';

const here = path.dirname(fileURLToPath(import.meta.url));
export const packageRoot = path.resolve(here, '..');
export const repoRoot = path.resolve(packageRoot, '../..');
export const defaultDataDir = path.join(repoRoot, 'data/base');
const OPTIONAL_FILES = new Set(OPTIONAL_DATA_FILES);

const COMPRESSIBLE = new Set([
  '.js',
  '.css',
  '.html',
  '.json',
  '.svg',
  '.txt',
]);

export interface BuildOptions {
  outDir?: string;
  dataDir?: string;
  minify?: boolean;
  copyData?: boolean;
  compress?: boolean;
}

export interface BuildResult {
  outDir: string;
  dataDir: string;
  dataVersion: string;
  dataManifest: string;
  dataManifestGenerated: boolean;
  bytes: number;
}

/** 数据版本来自时刻表头，用于页面与清单展示。 */
export async function readDataVersion(dataDir: string): Promise<string> {
  try {
    const text = await readFile(path.join(dataDir, '列车时刻表.txt'), 'utf8');
    const match = text.slice(0, 4096).match(/离线数据版本[：:]\s*(\d+)/);
    return match ? match[1]! : 'dev';
  } catch {
    return 'dev';
  }
}

async function copyTree(source: string, target: string): Promise<void> {
  const info = await stat(source).catch(() => null);
  if (!info) return;
  if (info.isFile()) {
    await mkdir(path.dirname(target), { recursive: true });
    await copyFile(source, target);
    return;
  }
  await mkdir(target, { recursive: true });
  for (const entry of await readdir(source, { withFileTypes: true })) {
    await copyTree(path.join(source, entry.name), path.join(target, entry.name));
  }
}

async function requireBundledSources(dataDir: string): Promise<void> {
  for (const name of BUNDLED_DATA_FILES) {
    if (name === DATA_MANIFEST_FILE) continue;
    if (OPTIONAL_FILES.has(name)) continue;
    const source = path.join(dataDir, name);
    const info = await stat(source).catch(() => null);
    if (!info?.isFile()) {
      throw new Error(
        '缺少内置数据文件：' + name + '（' + source + '）。' +
          '请先用 yizhuan data import --from <数据包目录> 导入数据，或让 TRAIN_DATA_DIR 指向完整数据目录。',
      );
    }
  }
}

async function copyPublic(target: string): Promise<void> {
  const source = path.join(packageRoot, 'public');
  const info = await stat(source).catch(() => null);
  if (!info?.isDirectory()) return;
  for (const entry of await readdir(source, { withFileTypes: true })) {
    // public/data 是旧 Vite 开发副本；构建统一从 TRAIN_DATA_DIR 取数据。
    if (entry.name === 'data') continue;
    await copyTree(path.join(source, entry.name), path.join(target, entry.name));
  }
}

async function compressTree(dir: string): Promise<void> {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const file = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      await compressTree(file);
      continue;
    }
    if (entry.name.endsWith('.br') || entry.name.endsWith('.map')) continue;
    if (!COMPRESSIBLE.has(path.extname(entry.name))) continue;
    const info = await stat(file);
    if (info.size < 1024) continue;
    const compressed = brotliCompressSync(await readFile(file), {
      params: {
        [zlibConstants.BROTLI_PARAM_QUALITY]: 9,
        [zlibConstants.BROTLI_PARAM_SIZE_HINT]: info.size,
      },
    });
    if (compressed.byteLength < info.size) {
      await writeFile(file + '.br', compressed);
    }
  }
}

async function directoryBytes(dir: string): Promise<number> {
  let total = 0;
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const file = path.join(dir, entry.name);
    if (entry.isDirectory()) total += await directoryBytes(file);
    else total += (await stat(file)).size;
  }
  return total;
}

export async function buildWeb(options: BuildOptions = {}): Promise<BuildResult> {
  const dataDir = path.resolve(
    options.dataDir ?? process.env.TRAIN_DATA_DIR ?? defaultDataDir,
  );
  const outDir = path.resolve(
    options.outDir ?? process.env.TRAIN_OUT_DIR ?? path.join(packageRoot, 'dist'),
  );
  const dataVersion = await readDataVersion(dataDir);
  const dataManifest = ensureDataManifest(dataDir);
  await requireBundledSources(dataDir);

  await rm(outDir, { recursive: true, force: true });
  await mkdir(outDir, { recursive: true });
  await copyPublic(outDir);
  await copyFile(path.join(packageRoot, 'web/index.html'), path.join(outDir, 'index.html'));
  await copyFile(path.join(packageRoot, 'web/style.css'), path.join(outDir, 'style.css'));
  if (options.copyData !== false) {
    const target = path.join(outDir, 'data');
    await mkdir(target, { recursive: true });
    const files = new Set<string>();
    for (const name of BUNDLED_DATA_FILES) {
      if (name !== DATA_MANIFEST_FILE) files.add(name);
    }
    for (const name of files) {
      const source = path.join(dataDir, name);
      const info = await stat(source).catch(() => null);
      if (!info?.isFile()) {
        if (OPTIONAL_FILES.has(name)) continue;
        throw new Error(
          '缺少内置数据文件：' + name + '（' + source + '）。' +
            '请先用 yizhuan data import --from <数据包目录> 导入数据，或让 TRAIN_DATA_DIR 指向完整数据目录。',
        );
      }
      await copyTree(source, path.join(target, name));
    }
    await writeFile(path.join(target, DATA_MANIFEST_FILE), dataManifest.text, 'utf8');
  }

  const result = await Bun.build({
    entrypoints: [path.join(packageRoot, 'web/main.ts')],
    outdir: outDir,
    root: path.join(packageRoot, 'web'),
    target: 'browser',
    format: 'esm',
    minify: options.minify ?? true,
    sourcemap: 'linked',
    naming: '[name].[ext]',
  });
  if (!result.success) {
    for (const log of result.logs) console.error(log);
    throw new Error('Bun.build 失败');
  }

  if (options.compress !== false) await compressTree(outDir);

  return {
    outDir,
    dataDir,
    dataVersion,
    dataManifest: dataManifest.text,
    dataManifestGenerated: dataManifest.generated,
    bytes: await directoryBytes(outDir),
  };
}

if (import.meta.main) {
  const result = await buildWeb();
  if (result.dataManifestGenerated) {
    console.log(`数据清单缺失，已按当前数据生成到 ${path.relative(repoRoot, path.join(result.outDir, 'data', DATA_MANIFEST_FILE))}`);
  }
  console.log(
    `构建完成：${path.relative(repoRoot, result.outDir)}  ` +
      `数据 ${result.dataVersion}  ` +
      `${(result.bytes / 1024 / 1024).toFixed(1)} MB`,
  );
}
