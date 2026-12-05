/**
 * 时刻表更新：默认 dry-run，--apply 时先整目录快照，失败或校验不通过自动回滚。
 * 这段安全逻辑从原维护脚本搬到 CLI 包里，网页、脚本和命令行共用同一个 NodeBridge。
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  LuLuTongUpdater,
  UPDATE_REQUIRED_DATA_FILES,
  type UpdateOutcome,
} from '@train-transfer/core';
import {
  SqliteIdentityStore,
  SqliteServiceStatusStore,
  SqliteSnapshotStore,
  StagedSnapshotCommit,
  importStationCodesFromRuntime,
  openSnapshotsDb,
} from '@train-transfer/core/server';
import { verifyDataManifest, writeDataManifest } from '@train-transfer/data-manifest';
import { NodeBridge } from './bridge';
import { snapshotDbPath } from './data';

const KEEP_SNAPSHOTS = 10;
export interface UpdateOptions {
  dataDir: string;
  cacheDir: string;
  date: Date;
  apply: boolean;
  includeTemp: boolean;
  addStations: boolean;
  /** 快照数据库；省略时放在本次实际写入的数据目录。 */
  dbPath?: string;
  log?: (line: string) => void;
}

export interface TimetableSummary {
  version: string;
  serviceDate: string;
  trainCount: number;
  size: number;
}

export interface UpdateResult {
  applied: boolean;
  dataDir: string;
  snapshot: string;
  before: TimetableSummary | null;
  after: TimetableSummary;
  outcome: UpdateOutcome;
}

export function localIso(date: Date): string {
  const pad = (value: number): string => (value < 10 ? '0' + value : String(value));
  return date.getFullYear() + '-' + pad(date.getMonth() + 1) + '-' + pad(date.getDate());
}

export function parseDate(text: string): Date {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text);
  if (!match) throw new Error('日期格式应为 YYYY-MM-DD：' + text);
  const date = new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3]));
  if (localIso(date) !== text) throw new Error('日期不合法：' + text);
  return date;
}

function stamp(): string {
  return localIso(new Date()).replace(/-/g, '') + '-' + Date.now();
}

/**
 * 复制数据目录。`备份/` 是更新器自己的回滚记录，不进入快照和 dry-run 副本：
 * 快照只需要可恢复的数据文件，带上备份目录会让快照体积随更新次数翻倍。
 */
function copyDir(src: string, dest: string): void {
  fs.mkdirSync(dest, { recursive: true });
  fs.cpSync(src, dest, {
    recursive: true,
    filter: (entry) => path.basename(entry) !== '备份',
  });
}

function summarize(dir: string): TimetableSummary | null {
  const timetable = path.join(dir, '列车时刻表.txt');
  if (!fs.existsSync(timetable)) return null;
  const text = fs.readFileSync(timetable, 'utf8');
  const head = text.slice(0, 2048);
  const version = /离线数据版本[：:]\s*(\d+)/.exec(head)?.[1] || '';
  const serviceDate = /开行日期[：:]\s*([0-9/]+)/.exec(head)?.[1] || '';
  const trainCount = Number(/共计(\d+)趟/.exec(head)?.[1] || 0);
  return { version, serviceDate, trainCount, size: fs.statSync(timetable).size };
}

function verify(dir: string, before: TimetableSummary | null): { problems: string[]; after: TimetableSummary | null } {
  const problems: string[] = [];
  for (const name of UPDATE_REQUIRED_DATA_FILES) {
    const file = path.join(dir, name);
    if (!fs.existsSync(file) || fs.statSync(file).size === 0) problems.push('缺少或为空：' + name);
  }
  const after = summarize(dir);
  if (!after) return { problems: [...problems, '没有生成列车时刻表.txt'], after };
  if (!after.version) problems.push('时刻表缺少数据版本');
  if (!after.serviceDate) problems.push('时刻表缺少开行日期');
  if (after.trainCount <= 1000) problems.push('车次数异常：' + after.trainCount);
  if (before && before.trainCount > 1000 && after.trainCount < before.trainCount * 0.5) {
    problems.push('车次数骤降：' + before.trainCount + ' → ' + after.trainCount);
  }
  return { problems, after };
}

function pruneSnapshots(root: string): void {
  if (!fs.existsSync(root)) return;
  const entries = fs.readdirSync(root).sort();
  while (entries.length > KEEP_SNAPSHOTS) {
    fs.rmSync(path.join(root, entries.shift() as string), { recursive: true, force: true });
  }
}

export async function runUpdate(options: UpdateOptions): Promise<UpdateResult> {
  const log = options.log || (() => undefined);
  const dataDir = path.resolve(options.dataDir);
  const cacheDir = path.resolve(options.cacheDir);
  const before = summarize(dataDir);

  if (!fs.existsSync(path.join(dataDir, '列车时刻表.txt'))) {
    throw new Error('数据目录没有列车时刻表.txt，拒绝在空目录上更新：' + dataDir);
  }

  log('目标数据目录：' + dataDir);
  log('开行日期：' + localIso(options.date) +
    '，临客补录：' + (options.includeTemp ? '开' : '关') +
    '，模式：' + (options.apply ? 'apply' : 'dry-run'));

  let workDir = dataDir;
  let tempRoot = '';
  let snapshot = '';
  let restored = false;
  const signalHandlers: Array<[NodeJS.Signals, () => void]> = [];

  const rollback = (reason: string): void => {
    if (!snapshot || restored) return;
    restored = true;
    log(reason + '，回滚到快照 ' + snapshot);
    fs.rmSync(dataDir, { recursive: true, force: true });
    copyDir(snapshot, dataDir);
  };

  if (!options.apply) {
    tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'train-transfer-data-'));
    workDir = path.join(tempRoot, 'data');
    copyDir(dataDir, workDir);
  } else {
    const snapshotRoot = path.join(path.dirname(dataDir), 'snapshots');
    snapshot = path.join(snapshotRoot, stamp());
    copyDir(dataDir, snapshot);
    log('已快照到 ' + snapshot);
    pruneSnapshots(snapshotRoot);
    for (const [signal, code] of [['SIGINT', 130], ['SIGTERM', 143], ['SIGHUP', 129]] as const) {
      const handler = (): void => {
        rollback('收到中断信号');
        process.exit(code);
      };
      signalHandlers.push([signal, handler]);
      process.on(signal, handler);
    }
    workDir = dataDir;
  }

  try {
    const bridge = new NodeBridge({ root: dataDir, dataDir, cacheDir });
    const snapshotDb = !options.apply
      ? path.join(workDir, 'snapshots.db')
      : path.resolve(options.dbPath || snapshotDbPath(workDir));
    // 快照正文、逐车状态与车次身份共用一个连接，更新成功后一次事务提交。
    const db = openSnapshotsDb(snapshotDb);
    const snapshotStore = new SqliteSnapshotStore(db);
    const identityStore = new SqliteIdentityStore(db);
    const serviceStatusStore = new SqliteServiceStatusStore(db);
    const staged = new StagedSnapshotCommit({
      db,
      serviceDate: localIso(options.date),
      store: snapshotStore,
      status: serviceStatusStore,
      identity: identityStore,
    });
    let outcome: UpdateOutcome | undefined;
    try {
      const updater = new LuLuTongUpdater(
        bridge,
        workDir,
        cacheDir,
        log,
        {
          writer: staged.writer,
          source: snapshotStore,
          identityWriter: staged.identityWriter,
          statusWriter: staged.statusWriter,
        },
      );
      outcome = await updater.update(
        options.date,
        options.includeTemp,
        options.addStations,
        log,
      );
      if (outcome.success) staged.commitSnapshot();
    } finally {
      try {
        if (outcome?.success) {
          try {
            const imported = await importStationCodesFromRuntime(bridge, cacheDir, identityStore);
            if (imported > 0) log('已记录 ' + imported + ' 个站名电报码');
          } catch (error) {
            log('站码导入失败（不影响更新）：' + String(error));
          }
        }
      } finally {
        db.close();
      }
    }
    if (!outcome || !outcome.success) {
      rollback('更新失败');
      throw new Error('更新失败：' + outcome.message);
    }

    writeDataManifest(workDir);
    log('已生成数据清单：' + path.join(workDir, '数据清单.json'));
    const manifestProblems = verifyDataManifest(workDir);
    if (manifestProblems.length > 0) {
      rollback('数据清单校验失败');
      throw new Error('数据清单校验失败：' + manifestProblems.join('；'));
    }

    const { problems, after } = verify(workDir, before);
    if (problems.length > 0 || !after) {
      rollback('校验失败');
      throw new Error('更新结果校验失败：' + problems.join('；'));
    }

    log('补录临客：' + outcome.tempTrains + ' 趟；新增车站：' + outcome.newStations + ' 个');
    log(options.apply ? '已写入 ' + dataDir : 'dry-run 完成，未写入 ' + dataDir);
    return { applied: options.apply, dataDir, snapshot, before, after, outcome };
  } catch (error) {
    rollback('更新异常');
    throw error;
  } finally {
    for (const [signal, handler] of signalHandlers) process.off(signal, handler);
    if (tempRoot) fs.rmSync(tempRoot, { recursive: true, force: true });
  }
}
