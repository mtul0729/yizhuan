/** 服务端默认路径；可用环境变量覆盖，便于容器部署。 */
import { homedir } from 'node:os';
import path from 'node:path';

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

export function stateDataDir(): string {
  return path.join(stateHome(), 'train-transfer/data');
}

export function updateCacheDir(): string {
  if (process.platform === 'win32') {
    return path.join(cacheHome(), 'train-transfer/cache/lulutong');
  }
  return path.join(cacheHome(), 'train-transfer/lulutong');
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
  if (process.platform === 'win32') {
    return path.join(cacheHome(), 'train-transfer/cache/planner/planner-cache.db');
  }
  return path.join(cacheHome(), 'train-transfer/planner/planner-cache.db');
}
