import { afterEach, beforeEach, describe, expect, it } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

import { stateDataDir } from '../src/server/paths';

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
    mkdirSync(stateHome, { recursive: true });
    process.env.XDG_STATE_HOME = stateHome;
    delete process.env.TRAIN_STATE_HOME;
  });

  afterEach(() => {
    if (previous.state === undefined) delete process.env.XDG_STATE_HOME;
    else process.env.XDG_STATE_HOME = previous.state;
    if (previous.trainState === undefined) delete process.env.TRAIN_STATE_HOME;
    else process.env.TRAIN_STATE_HOME = previous.trainState;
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

});
