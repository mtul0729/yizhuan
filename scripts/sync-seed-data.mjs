#!/usr/bin/env bun
/**
 * 把仓库 `data/base` 里的静态参考文件同步到可写数据目录。
 *
 * 只同步 `SEED_SYNC_DATA_FILES`：同城关系等人工维护数据必须随仓库更新，
 * 但生成物、用户可编辑文件和清单由更新器负责，不能在这里覆盖。
 */
import { copyFileSync, existsSync, mkdirSync } from 'node:fs';
import path from 'node:path';
import { SEED_SYNC_DATA_FILES } from '../packages/core/src/dataFiles.ts';
import { stateDataDir } from '../packages/cli/src/data.ts';

function parseArgs(argv) {
  let dataDir = '';
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === '--data-dir') dataDir = argv[++i] || '';
    else if (arg.startsWith('--data-dir=')) dataDir = arg.slice('--data-dir='.length);
    else if (arg === '--help' || arg === '-h') {
      console.log('用法：bun scripts/sync-seed-data.mjs [--data-dir <目录>]');
      process.exit(0);
    } else {
      throw new Error('未知参数：' + arg);
    }
  }
  return { dataDir };
}

const options = parseArgs(process.argv.slice(2));
const target = path.resolve(
  options.dataDir || (process.env.TRAIN_DATA_DIR || '').trim() || stateDataDir(),
);
const seed = path.resolve(import.meta.dir, '../data/base');
mkdirSync(target, { recursive: true });

let copied = 0;
for (const name of SEED_SYNC_DATA_FILES) {
  const source = path.join(seed, name);
  if (!existsSync(source)) continue;
  const destination = path.join(target, name);
  copyFileSync(source, destination);
  copied++;
  console.log('同步 ' + name);
}
console.log('种子参考文件同步完成：' + copied + ' 个，目标 ' + target);
