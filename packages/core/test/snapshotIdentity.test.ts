/** 快照正文携带稳定身份：幂等补齐、内容哈希不受身份影响、解析回 Train。 */
import { afterEach, describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  enrichSnapshotIdentity,
  snapshotTrainNo,
  stripSnapshotIdentityMetadata,
} from '../src/snapshotIdentity';
import { hashSnapshotText } from '../src/server/snapshotsDb';
import { TimetableLoader } from '../src/timetable';
import { NodeBridge } from './nodeBridge';

const dirs: string[] = [];

function tempDir(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'train-transfer-identity-text-'));
  dirs.push(dir);
  return dir;
}

function timetable(): string {
  return [
    '离线数据版本：test',
    '开行日期：2026/12/07',
    '共计1趟',
    '',
    'G1',
    '北京南\t08:00\t08:00',
    '上海虹桥\t12:00\t12:00',
    '',
  ].join('\n');
}

const trainNos = new Map([['G1', '24000000G10L']]);
const stationCodes = new Map([['北京南', 'VNP'], ['上海虹桥', 'AOH']]);

afterEach(() => {
  while (dirs.length > 0) fs.rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('快照正文身份', () => {
  it('在车次行前写 @train_no，在停靠站后写电报码', () => {
    const text = enrichSnapshotIdentity(timetable(), trainNos, stationCodes);
    expect(text).toContain('@train_no 24000000G10L\nG1');
    expect(text).toContain('北京南\t08:00\t08:00\tVNP');
    expect(text).toContain('上海虹桥\t12:00\t12:00\tAOH');
    expect(snapshotTrainNo('@train_no 24000000G10L')).toBe('24000000G10L');
    expect(snapshotTrainNo('@train_no nope')).toBe('');
  });

  it('重复补齐不会叠加元数据，内容哈希只看排班正文', () => {
    const once = enrichSnapshotIdentity(timetable(), trainNos, stationCodes);
    const twice = enrichSnapshotIdentity(once, trainNos, stationCodes);
    expect(twice).toBe(once);
    expect(stripSnapshotIdentityMetadata(once)).toBe(timetable());
    expect(hashSnapshotText(once)).toBe(hashSnapshotText(timetable()));
  });

  it('解析器把 @train_no 挂到对应车次，不影响 @cancelled', async () => {
    const dir = tempDir();
    const text = enrichSnapshotIdentity(
      timetable().replace('\nG1\n', '\n@cancelled\nG1\n'),
      trainNos,
      stationCodes,
    );
    fs.writeFileSync(path.join(dir, '列车时刻表.txt'), text, 'utf8');
    const data = await TimetableLoader.loadAll(new NodeBridge(), dir, { platforms: false });
    expect(data.trains.length).toBe(1);
    expect(data.trains[0].trainNo).toBe('24000000G10L');
    expect(data.trains[0].cancelled).toBe(true);
  });
});
