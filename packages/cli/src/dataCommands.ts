/** `update`、`provenance`、`data-check` 等数据维护命令。 */
import { DATA_MANIFEST_FILE } from '@train-transfer/core';
import { verifyDataManifest, writeDataManifest } from '@train-transfer/data-manifest';
import { SqliteProvenanceStore } from '@train-transfer/core/server';
import fs from 'node:fs';
import path from 'node:path';
import {
  assertKnown,
  assertPositionals,
  has,
  num,
  str,
  type ParsedArgs,
} from './args';
import {
  DATA_CHECK_OPTIONS,
  PROVENANCE_OPTIONS,
  UPDATE_OPTIONS,
  verbose,
  writeJson,
} from './cliSupport';
import {
  resolveDataDir,
  resolveWritableDataDir,
  snapshotDbPath,
  updateCacheDir,
} from './data';
import { loadData } from './loadData';
import { parseDate, runUpdate } from './update';

export async function runUpdateCommand(args: ParsedArgs): Promise<void> {
  assertKnown(args, UPDATE_OPTIONS);
  assertPositionals(args, 0, 0, 'train-transfer update [--apply] [选项]');
  const location = resolveWritableDataDir(str(args, 'data-dir'));
  const date = str(args, 'date') ? parseDate(str(args, 'date') as string) : new Date();
  const apply = has(args, 'apply') && !has(args, 'dry-run');
  const includeTemp = has(args, 'with-temp') || !has(args, 'no-temp');
  const addStations = !has(args, 'no-new-stations') && !has(args, 'no-add-stations');
  const cacheDir = str(args, 'cache-dir') || updateCacheDir();
  const dbPath = str(args, 'db');
  const json = has(args, 'json');
  const log = (line: string): void => {
    const target = json ? process.stderr : process.stdout;
    target.write('[update] ' + line + '\n');
  };

  verbose(args, '数据目录：' + location.dir + '（' + location.source + '）');
  const result = await runUpdate({
    dataDir: location.dir,
    cacheDir,
    dbPath,
    date,
    apply,
    includeTemp,
    addStations,
    log,
  });

  if (json) {
    writeJson({
      applied: result.applied,
      dataDir: result.dataDir,
      snapshot: result.snapshot,
      before: result.before,
      after: result.after,
      outcome: result.outcome,
    });
    return;
  }

  const before = result.before;
  process.stdout.write('\n' + (result.applied ? '已写入' : 'dry-run 完成，未写入') +
    '：' + result.dataDir + '\n');
  if (before) {
    process.stdout.write(
      '数据版本：' + before.version + ' → ' + result.after.version + '\n' +
      '开行日期：' + before.serviceDate + ' → ' + result.after.serviceDate + '\n' +
      '车次：' + before.trainCount + ' → ' + result.after.trainCount + '\n' +
      '时刻表大小：' + before.size + ' → ' + result.after.size + ' 字节\n',
    );
  }
  if (result.snapshot) process.stdout.write('快照：' + result.snapshot + '\n');
}

export async function runProvenance(args: ParsedArgs): Promise<void> {
  assertKnown(args, PROVENANCE_OPTIONS);
  assertPositionals(args, 0, 0, 'train-transfer provenance [选项]');
  const { location } = await loadData(args, true);
  const dbPath = snapshotDbPath(location.dir, str(args, 'db'));
  const store = new SqliteProvenanceStore(dbPath);
  let summary: ReturnType<SqliteProvenanceStore['summary']>;
  let rows: ReturnType<SqliteProvenanceStore['list']>;
  try {
    summary = store.summary();
    rows = store.list({
      kind: str(args, 'kind'),
      source: str(args, 'source'),
      key: str(args, 'key'),
    });
  } finally {
    store.close();
  }
  const limit = has(args, 'all') ? 0 : num(args, 'limit', 50, 0, 10000);
  const returned = limit > 0 ? rows.slice(0, limit) : rows;
  if (has(args, 'json')) {
    writeJson({
      dataDir: location.dir,
      db: dbPath,
      total: rows.length,
      returned: returned.length,
      summary,
      rows: returned,
    });
    return;
  }
  process.stdout.write('数据目录：' + location.dir + '\n');
  process.stdout.write('来源汇总：\n');
  for (let i = 0; i < summary.length; i++) {
    const row = summary[i];
    process.stdout.write(
      '  ' + row.kind + '\t' + row.source + '\t优先级 ' + row.sourcePriority +
      '\t' + row.rows + ' 条\t' + (row.latestCheckedAt || '—') + '\n',
    );
  }
  process.stdout.write(
    '明细：' + rows.length + ' 条' +
    (returned.length < rows.length
      ? '（显示前 ' + returned.length + ' 条，--all 显示全部）'
      : '') + '\n',
  );
  for (let i = 0; i < returned.length; i++) {
    const row = returned[i];
    process.stdout.write(
      '  ' + row.kind + '\t' + row.key + '\t' + row.source + '\t' +
      row.checkedAt + '\t' + row.detail + '\n',
    );
  }
}

export async function runDataCheck(args: ParsedArgs): Promise<void> {
  assertKnown(args, DATA_CHECK_OPTIONS);
  assertPositionals(args, 0, 0, 'train-transfer data-check [选项]');

  const location = resolveDataDir(str(args, 'data-dir'));
  const { data } = await loadData(args, true);
  const problems: string[] = [];
  const warnings = data.warnings.filter((line) => line.indexOf(DATA_MANIFEST_FILE) < 0);
  const manifestPath = path.join(location.dir, DATA_MANIFEST_FILE);
  let manifest: 'ok' | 'missing' | 'invalid' = 'missing';

  if (fs.existsSync(manifestPath)) {
    const found = verifyDataManifest(location.dir);
    if (found.length > 0) {
      manifest = 'invalid';
      problems.push(...found);
    } else {
      manifest = 'ok';
    }
  } else if (has(args, 'write-manifest')) {
    try {
      writeDataManifest(location.dir);
      const found = verifyDataManifest(location.dir);
      if (found.length > 0) {
        manifest = 'invalid';
        problems.push(...found);
      } else {
        manifest = 'ok';
      }
    } catch (error) {
      manifest = 'invalid';
      problems.push(error instanceof Error ? error.message : String(error));
    }
  } else {
    warnings.push(
      '未找到 ' + DATA_MANIFEST_FILE +
      '；运行 data-check --write-manifest 生成，或执行 update --apply。',
    );
  }

  const strict = has(args, 'strict');
  const failed = problems.length > 0 || (strict && warnings.length > 0);
  const manifestLabel = {
    ok: '正常',
    missing: '缺失',
    invalid: '校验失败',
  }[manifest];

  if (has(args, 'json')) {
    writeJson({
      ok: !failed,
      dataDir: location.dir,
      source: location.source,
      dataVersion: data.dataVersion,
      serviceDate: data.serviceDate,
      stationCount: data.stations.length,
      trainCount: data.trains.length,
      manifest,
      problems,
      warnings,
    });
  } else {
    process.stdout.write(
      '数据目录：' + location.dir + '\n' +
      '数据来源：' + location.source + '\n' +
      '数据版本：' + (data.dataVersion || '—') + '\n' +
      '开行日期：' + (data.serviceDate || '—') + '\n' +
      '车站：' + data.stations.length + ' 个\n' +
      '车次：' + data.trains.length + ' 趟\n' +
      '数据清单：' + manifestLabel + '\n',
    );
    for (const warning of warnings) process.stderr.write('警告：' + warning + '\n');
    for (const problem of problems) process.stderr.write('错误：' + problem + '\n');
    if (!failed) process.stdout.write('校验通过。\n');
  }
  if (failed) process.exitCode = 1;
}
