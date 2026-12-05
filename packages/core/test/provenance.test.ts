/** 派生数据来源：接驳、手动补站、站台与站点文件的审计元组。 */
import { afterEach, describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  buildDerivedProvenance,
  PROVENANCE_PRIORITY_AUTO,
  PROVENANCE_PRIORITY_LOCAL,
  PROVENANCE_PRIORITY_MANUAL,
  PROVENANCE_PRIORITY_OFFICIAL,
  type TimetableLike,
} from '../src/provenance';
import { SqliteProvenanceStore } from '../src/server/provenanceStore';

const dirs: string[] = [];

function tempDir(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'yizhuan-provenance-'));
  dirs.push(dir);
  return dir;
}

afterEach(() => {
  while (dirs.length > 0) fs.rmSync(dirs.pop() as string, { recursive: true, force: true });
});

function sampleData(): TimetableLike {
  const data: TimetableLike = {
    dataVersion: '20261130',
    serviceDate: '2026-12-01',
    manifest: {
      dataVersion: '20261130',
      generatedAt: '2026-11-30T01:00:00.000Z',
      files: [{ name: '站台信息.txt', size: 42, sha256: 'abc123' }],
    },
    stations: [
      { name: '北京南', hasCoord: false, links: [] },
      { name: '北京', hasCoord: false, links: [] },
      { name: '上海', hasCoord: false, links: [] },
    ],
    platforms: new Map<string, string>(),
  };
  const a = 0;
  const b = 1;
  const c = 2;
  data.stations[a].links.push({
    to: b,
    minutes: 30,
    source: 'local',
    sourcePriority: PROVENANCE_PRIORITY_LOCAL,
    checkedAt: '2026-11-30T02:00:00.000Z',
    dataVersion: '20261130',
  });
  data.stations[b].links.push({
    to: a,
    minutes: 30,
    source: 'local',
    sourcePriority: PROVENANCE_PRIORITY_LOCAL,
    checkedAt: '2026-11-30T02:00:00.000Z',
    dataVersion: '20261130',
  });
  data.stations[a].links.push({ to: c, minutes: 90, source: 'official' });
  data.stations[c].links.push({ to: a, minutes: 90, source: 'official' });
  data.stations[b].links.push({ to: c, minutes: 35, source: 'auto' });
  data.stations[c].links.push({ to: b, minutes: 35, source: 'auto' });
  data.platforms.set('G1\t北京南', '13');
  return data;
}

describe('派生数据来源', () => {
  it('接驳按站对、自动接驳按规则、手动补站按行记录', () => {
    const build = buildDerivedProvenance(sampleData(), [{
      code: 'G1',
      station: '南京南',
      arr: 600,
      dep: 605,
      day: 0,
      sourceLine: 7,
      source: '手动停靠站.txt',
      checkedAt: '2026-11-30T03:00:00.000Z',
    }], { checkedAt: '2026-11-30T04:00:00.000Z' });

    const local = build.records.find((row) => row.kind === 'city-link' && row.source === '同城车站.txt');
    expect(local).toMatchObject({
      sourcePriority: PROVENANCE_PRIORITY_LOCAL,
      checkedAt: '2026-11-30T02:00:00.000Z',
      dataVersion: '20261130',
      detail: 'minutes=30',
    });
    const official = build.records.find((row) => row.kind === 'city-link' && row.source.includes('12306'));
    expect(official?.sourcePriority).toBe(PROVENANCE_PRIORITY_OFFICIAL);
    const auto = build.records.find((row) => row.kind === 'city-link-source' && row.key === 'auto');
    expect(auto).toMatchObject({
      sourcePriority: PROVENANCE_PRIORITY_AUTO,
      detail: 'pairs=1',
    });
    const manual = build.records.find((row) => row.kind === 'manual-stop');
    expect(manual).toMatchObject({
      key: 'G1|南京南',
      sourcePriority: PROVENANCE_PRIORITY_MANUAL,
      checkedAt: '2026-11-30T03:00:00.000Z',
      detail: 'line=7;arr=10:00;dep=10:05;day=0',
    });
    const platform = build.records.find((row) => row.kind === 'platform');
    expect(platform).toMatchObject({
      source: '路路通 plat.dat',
      checkedAt: '2026-11-30T01:00:00.000Z',
      detail: 'entries=1;sha256=abc123;size=42',
    });
    expect(build.records.some((row) => row.kind === 'station')).toBe(true);
  });

  it('来源记录按指纹去重，并在内容变化时清理旧行', () => {
    const file = path.join(tempDir(), 'snapshots.db');
    const store = new SqliteProvenanceStore(file);
    try {
      const build = buildDerivedProvenance(sampleData(), [], {
        checkedAt: '2026-11-30T04:00:00.000Z',
      });
      const first = store.record(build);
      expect(first.skipped).toBe(false);
      expect(store.count()).toBe(build.records.length);

      const again = store.record(build);
      expect(again.skipped).toBe(true);
      expect(store.count()).toBe(build.records.length);

      const changed = {
        fingerprint: build.fingerprint + '-changed',
        records: build.records.map((row) => row.kind === 'city-link'
          ? { ...row, detail: 'minutes=99', checkedAt: '2026-12-01T00:00:00.000Z' }
          : row).filter((row) => row.kind !== 'platform'),
      };
      const third = store.record(changed);
      expect(third.skipped).toBe(false);
      expect(store.list({ kind: 'platform' })).toEqual([]);
      const city = store.list({ kind: 'city-link' })[0];
      expect(city.detail).toBe('minutes=99');
      expect(city.checkedAt).toBe('2026-12-01T00:00:00.000Z');
      expect(store.summary().some((row) => row.kind === 'city-link')).toBe(true);
    } finally {
      store.close();
    }
  });
});
