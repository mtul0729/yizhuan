#!/usr/bin/env bun
/**
 * 时刻表维护兼容入口。
 *
 * 安全逻辑（dry-run、快照、校验、回滚）在 packages/cli/src/update.ts，
 * 这里只保留原来的参数约定，供 systemd unit 和既有脚本直接调用。
 */
import path from 'node:path';
import { runUpdate, parseDate } from '../packages/cli/src/update.ts';
import {
  resolveWritableDataDir,
  updateCacheDir,
} from '../packages/cli/src/data.ts';

function parseArgs(argv) {
  const options = {
    apply: false,
    date: '',
    dataDir: '',
    cacheDir: '',
    includeTemp: true,
    addStations: true,
  };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === '--') continue;
    else if (arg === '--apply') options.apply = true;
    else if (arg === '--dry-run') options.apply = false;
    else if (arg === '--no-temp') options.includeTemp = false;
    else if (arg === '--with-temp') options.includeTemp = true;
    else if (arg === '--no-new-stations') options.addStations = false;
    else if (arg === '--date') options.date = argv[++i] || '';
    else if (arg.startsWith('--date=')) options.date = arg.slice('--date='.length);
    else if (arg === '--data-dir') options.dataDir = argv[++i] || '';
    else if (arg.startsWith('--data-dir=')) options.dataDir = arg.slice('--data-dir='.length);
    else if (arg === '--cache-dir') options.cacheDir = argv[++i] || '';
    else if (arg.startsWith('--cache-dir=')) options.cacheDir = arg.slice('--cache-dir='.length);
    else if (arg === '--help' || arg === '-h') {
      printHelp();
      process.exit(0);
    } else {
      throw new Error('未知参数：' + arg);
    }
  }
  return options;
}

function printHelp() {
  console.log(`用法：bun scripts/update-data.mjs [选项]

  --data-dir <目录>   数据目录；默认本机 state，不更新仓库 data/base
  --cache-dir <目录>  路路通离线包缓存，默认 ~/.cache/train-transfer/lulutong
  --date <YYYY-MM-DD> 开行日期，默认本地今天
  --no-temp           不向 12306 补录临客（更快，但可能缺临客）
  --no-new-stations   不自动新建车站
  --apply             真正写入；默认 dry-run
`);
}

async function main() {
  const options = parseArgs(process.argv.slice(2));
  const location = resolveWritableDataDir(options.dataDir);
  const result = await runUpdate({
    dataDir: location.dir,
    cacheDir: options.cacheDir ? path.resolve(options.cacheDir) : updateCacheDir(),
    date: options.date ? parseDate(options.date) : new Date(),
    apply: options.apply,
    includeTemp: options.includeTemp,
    addStations: options.addStations,
    dbPath: process.env.TRAIN_SNAPSHOT_DB || undefined,
    log: (line) => console.log('[update] ' + line),
  });

  console.log('[update] 数据目录：' + location.dir + '（' + location.source + '）');
  const before = result.before;
  if (before) {
    console.log('[update] 结果：' + JSON.stringify({
      版本: before.version + ' → ' + result.after.version,
      开行日期: before.serviceDate + ' → ' + result.after.serviceDate,
      车次: before.trainCount + ' → ' + result.after.trainCount,
      时刻表大小: before.size + ' → ' + result.after.size,
    }, null, 2));
  } else {
    console.log('[update] 结果：' + JSON.stringify({ after: result.after }, null, 2));
  }
  console.log('[update] 补录临客：' + result.outcome.tempTrains + ' 趟；新增车站：' +
    result.outcome.newStations + ' 个');
  console.log('[update] ' + (result.applied
    ? '已写入 ' + result.dataDir
    : 'dry-run 完成，未写入 ' + result.dataDir));
}

main().catch((error) => {
  console.error('[update] 失败：' + (error instanceof Error ? error.message : String(error)));
  process.exit(1);
});
