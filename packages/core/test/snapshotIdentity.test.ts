/** 快照正文携带稳定身份：幂等补齐、内容哈希不受身份影响、解析回 Train。 */
import { describe, expect, it } from 'bun:test';
import {
  enrichSnapshotIdentity,
  snapshotTrainNo,
  stripSnapshotIdentityMetadata,
} from '../src/snapshotIdentity';
import { hashSnapshotText } from '../src/server/snapshotsDb';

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

});
