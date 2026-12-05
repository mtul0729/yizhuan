/** 服务端默认路径；可用环境变量覆盖，便于容器部署。 */
import { existsSync, renameSync } from 'node:fs';
import { homedir } from 'node:os';
import path from 'node:path';

const APP_DIR = 'yizhuan';
const LEGACY_APP_DIR = 'train-transfer';

function envPath(name: string): string | null {
  const value = (process.env[name] || '').trim();
  return value || null;
}

/** 状态根目录：Linux 沿用 XDG，Windows 落到 LOCALAPPDATA。 */
function stateHome(): string {
  const explicit = envPath('TRAIN_STATE_HOME') || envPath('XDG_STATE_HOME');
  if (explicit) return explicit;
  if (process.platform === 'win32') {
    const local = envPath('LOCALAPPDATA');
    if (local) return local;
    const profile = envPath('USERPROFILE');
    if (profile) return path.join(profile, 'AppData/Local');
  }
  return path.join(homedir(), '.local/state');
}

function cacheHome(): string {
  const explicit = envPath('XDG_CACHE_HOME');
  if (explicit) return explicit;
  if (process.platform === 'win32') {
    const local = envPath('LOCALAPPDATA');
    if (local) return local;
    const profile = envPath('USERPROFILE');
    if (profile) return path.join(profile, 'AppData/Local');
  }
  return path.join(homedir(), '.cache');
}

/**
 * 在同一个父目录内把旧产品目录改名为新目录。
 *
 * 新目录已存在时以新目录为准，保留旧目录供用户自行清理；改名失败时
 * 继续使用旧目录，避免创建空的新目录让用户误以为数据丢失。
 */
function migrateAppDir(home: string): string {
  const current = path.join(home, APP_DIR);
  const legacy = path.join(home, LEGACY_APP_DIR);
  if (existsSync(current) || !existsSync(legacy)) return current;
  try {
    renameSync(legacy, current);
    console.error(`已将本机目录迁移到 ${current}`);
    return current;
  } catch (error) {
    if (existsSync(current)) return current;
    console.error(
      `无法迁移 ${legacy} 到 ${current}：${String(error)}；继续使用旧目录。`,
    );
    return legacy;
  }
}

export function stateDataDir(): string {
  return path.join(migrateAppDir(stateHome()), 'data');
}

export function updateCacheDir(): string {
  const base = migrateAppDir(cacheHome());
  if (process.platform === 'win32') {
    return path.join(base, 'cache/lulutong');
  }
  return path.join(base, 'lulutong');
}

/** 默认与数据目录放在一起，避免服务端、CLI 与构建脚本指向不同数据库。 */
export function defaultSnapshotDbPath(dataDir?: string): string {
  const explicit = (process.env.TRAIN_SNAPSHOT_DB || '').trim();
  if (explicit) return path.resolve(explicit);
  if (dataDir && dataDir.trim()) return path.resolve(dataDir, 'snapshots.db');
  return path.join(stateDataDir(), 'snapshots.db');
}

export function defaultUpdateCacheDir(): string {
  const explicit = (process.env.TRAIN_UPDATE_CACHE || '').trim();
  if (explicit) return path.resolve(explicit);
  return updateCacheDir();
}

/** 规划缓存独立放在用户缓存目录，不写入 snapshots.db 或其他状态文件。 */
export function defaultPlannerCacheDbPath(): string {
  const explicit = (process.env.TRAIN_PLANNER_CACHE_DB || '').trim();
  if (explicit) return path.resolve(explicit);
  const base = migrateAppDir(cacheHome());
  if (process.platform === 'win32') {
    return path.join(base, 'cache/planner/planner-cache.db');
  }
  return path.join(base, 'planner/planner-cache.db');
}
