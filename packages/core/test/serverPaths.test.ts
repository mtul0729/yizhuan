import { afterEach, beforeEach, describe, expect, it } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

import {
  defaultPlannerCacheDbPath,
  stateDataDir,
  updateCacheDir,
} from '../src/server/paths';

describe('本机状态路径', () => {
  let base = '';
  let stateHome = '';
  let cacheHome = '';
  const previous = {
    state: process.env.XDG_STATE_HOME,
    cache: process.env.XDG_CACHE_HOME,
    trainState: process.env.TRAIN_STATE_HOME,
    planner: process.env.TRAIN_PLANNER_CACHE_DB,
  };

  beforeEach(() => {
    base = mkdtempSync(path.join(tmpdir(), 'yizhuan-paths-'));
    stateHome = path.join(base, 'state');
    cacheHome = path.join(base, 'cache');
    mkdirSync(stateHome, { recursive: true });
    mkdirSync(cacheHome, { recursive: true });
    process.env.XDG_STATE_HOME = stateHome;
    process.env.XDG_CACHE_HOME = cacheHome;
    delete process.env.TRAIN_STATE_HOME;
    delete process.env.TRAIN_PLANNER_CACHE_DB;
  });

  afterEach(() => {
    if (previous.state === undefined) delete process.env.XDG_STATE_HOME;
    else process.env.XDG_STATE_HOME = previous.state;
    if (previous.cache === undefined) delete process.env.XDG_CACHE_HOME;
    else process.env.XDG_CACHE_HOME = previous.cache;
    if (previous.trainState === undefined) delete process.env.TRAIN_STATE_HOME;
    else process.env.TRAIN_STATE_HOME = previous.trainState;
    if (previous.planner === undefined) delete process.env.TRAIN_PLANNER_CACHE_DB;
    else process.env.TRAIN_PLANNER_CACHE_DB = previous.planner;
    rmSync(base, { recursive: true, force: true });
  });

  it('默认使用 yizhuan，并把旧状态目录迁移过去', () => {
    const legacy = path.join(stateHome, 'train-transfer');
    mkdirSync(path.join(legacy, 'data'), { recursive: true });
    writeFileSync(path.join(legacy, 'data', 'snapshots.db'), 'x');

    expect(stateDataDir()).toBe(path.join(stateHome, 'yizhuan', 'data'));
    expect(existsSync(path.join(stateHome, 'yizhuan', 'data', 'snapshots.db'))).toBe(true);
    expect(existsSync(legacy)).toBe(false);
  });

  it('新目录已存在时保留旧目录不动', () => {
    const legacy = path.join(stateHome, 'train-transfer');
    mkdirSync(legacy, { recursive: true });
    mkdirSync(path.join(stateHome, 'yizhuan'), { recursive: true });

    expect(stateDataDir()).toBe(path.join(stateHome, 'yizhuan', 'data'));
    expect(existsSync(legacy)).toBe(true);
  });

  it('缓存与规划缓存使用 yizhuan', () => {
    const leaf = process.platform === 'win32' ? 'cache/lulutong' : 'lulutong';
    expect(updateCacheDir()).toBe(path.join(cacheHome, 'yizhuan', leaf));
    const planner =
      process.platform === 'win32'
        ? 'cache/planner/planner-cache.db'
        : 'planner/planner-cache.db';
    expect(defaultPlannerCacheDbPath()).toBe(path.join(cacheHome, 'yizhuan', planner));
  });

  it('旧缓存目录会迁移到 yizhuan', () => {
    const legacy = path.join(cacheHome, 'train-transfer');
    mkdirSync(path.join(legacy, 'lulutong'), { recursive: true });
    writeFileSync(path.join(legacy, 'lulutong', 'android.ver'), 'x');

    updateCacheDir();

    expect(existsSync(path.join(cacheHome, 'yizhuan', 'lulutong', 'android.ver'))).toBe(true);
    expect(existsSync(legacy)).toBe(false);
  });
});
