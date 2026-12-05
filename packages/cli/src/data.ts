/** 定位时刻表数据目录：显式参数 → 环境变量 → 本机部署数据 → 仓库种子数据。 */
import { existsSync } from 'node:fs';
import path from 'node:path';
import {
  defaultSnapshotDbPath,
  defaultUpdateCacheDir,
  stateDataDir as coreStateDataDir,
} from '@train-transfer/core/server';

export const TIMETABLE_FILE = '列车时刻表.txt';

export interface DataLocation {
  dir: string;
  source: string;
}

export function stateDataDir(): string {
  return coreStateDataDir();
}

export function updateCacheDir(): string {
  return defaultUpdateCacheDir();
}

export function repoDataDir(): string {
  return path.resolve(import.meta.dir, '../../../data/base');
}

/**
 * 快照库位置：显式 `--db` 优先；默认跟数据目录走。
 *
 * 仓库种子只读，即使用它读时刻表，运行时数据库也落到本机 state，
 * 避免搜索、同步把 `snapshots.db` 写回 `data/base`。
 */
export function snapshotDbPath(dataDir: string, explicit?: string): string {
  if (explicit && explicit.trim()) return explicit;
  if (path.resolve(dataDir) === repoDataDir()) return defaultSnapshotDbPath();
  return defaultSnapshotDbPath(dataDir);
}

function usable(dir: string): boolean {
  return existsSync(path.join(dir, TIMETABLE_FILE));
}

export function resolveDataDir(explicit?: string): DataLocation {
  if (explicit) {
    const dir = path.resolve(explicit);
    if (!usable(dir)) throw new Error('数据目录 ' + dir + ' 缺少 ' + TIMETABLE_FILE);
    return { dir, source: '--data-dir' };
  }

  const env = (process.env.TRAIN_DATA_DIR || '').trim();
  if (env) {
    const dir = path.resolve(env);
    if (!usable(dir)) throw new Error('TRAIN_DATA_DIR=' + dir + ' 缺少 ' + TIMETABLE_FILE);
    return { dir, source: 'TRAIN_DATA_DIR' };
  }

  const stateDir = stateDataDir();
  if (usable(stateDir)) return { dir: stateDir, source: '本机部署数据' };

  const repoDir = repoDataDir();
  if (usable(repoDir)) {
    return {
      dir: repoDir,
      source: '仓库种子数据（可能不是最新；运行 bun run update:data 更新）',
    };
  }

  throw new Error(
    '找不到时刻表数据。用 --data-dir 指定目录，或先在仓库根目录运行 bun run update:data。',
  );
}

/**
 * 可写数据目录：只接受显式参数、环境变量或本机 state。
 *
 * 更新和同步不能默认落到仓库 `data/base`：那会把运行时数据写进 Git，
 * 也会让种子文件随着每次同步产生巨大 diff。首次部署需要先把种子复制到
 * state，或显式指定 `--data-dir data/base`。
 */
export function resolveWritableDataDir(explicit?: string): DataLocation {
  if (explicit) {
    const dir = path.resolve(explicit);
    if (!usable(dir)) throw new Error('数据目录 ' + dir + ' 缺少 ' + TIMETABLE_FILE);
    return { dir, source: '--data-dir' };
  }

  const env = (process.env.TRAIN_DATA_DIR || '').trim();
  if (env) {
    const dir = path.resolve(env);
    if (!usable(dir)) throw new Error('TRAIN_DATA_DIR=' + dir + ' 缺少 ' + TIMETABLE_FILE);
    return { dir, source: 'TRAIN_DATA_DIR' };
  }

  const stateDir = stateDataDir();
  if (usable(stateDir)) return { dir: stateDir, source: '本机部署数据' };

  throw new Error(
    '本机数据目录还没有时刻表：' + stateDir + '\n' +
    '首次部署请先把种子复制到该目录：\n' +
    '  mkdir -p ' + stateDir + ' && cp -a ' + repoDataDir() + '/. ' + stateDir + '/\n' +
    '如果确实要刷新仓库种子，请显式传 --data-dir data/base。',
  );
}
