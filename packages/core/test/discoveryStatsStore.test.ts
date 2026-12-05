/** 按查询补全的观测聚合：同键累加、最后状态与日期过滤。 */
import { afterEach, describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  SqliteDiscoveryStatsStore,
  classifyDiscoverySkipReason,
} from '../src/server/discoveryStatsStore';

const dirs: string[] = [];

function tempDb(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'train-transfer-discovery-stats-'));
  dirs.push(dir);
  return path.join(dir, 'snapshots.db');
}

afterEach(() => {
  while (dirs.length > 0) fs.rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('SqliteDiscoveryStatsStore', () => {
  it('同一服务日、站对与来源累加计数，保留最后一次状态', () => {
    const store = new SqliteDiscoveryStatsStore(tempDb());
    try {
      expect(store.record({
        serviceDate: '2026-12-07',
        fromStation: '深圳',
        toStation: '乌鲁木齐',
        source: '12306-station-board',
        cached: false,
        queried: 2,
        candidates: 26,
        missing: 15,
        attempted: 4,
        created: 3,
        updated: 0,
        unchanged: 0,
        skipped: 1,
        skipNoTrainNo: 1,
        failed: 0,
        requestFailed: false,
        budgetSkipped: 11,
        remaining: 11,
        at: '2026-12-01T10:00:00.000Z',
      })).toBe(true);
      expect(store.record({
        serviceDate: '2026-12-07',
        fromStation: '深圳',
        toStation: '乌鲁木齐',
        source: '12306-station-board',
        cached: true,
        queried: 0,
        candidates: 26,
        missing: 11,
        attempted: 4,
        created: 0,
        updated: 1,
        unchanged: 2,
        skipped: 1,
        skipOther: 1,
        failed: 1,
        requestFailed: false,
        budgetSkipped: 7,
        remaining: 7,
        at: '2026-12-01T10:05:00.000Z',
      })).toBe(true);

      const rows = store.list();
      expect(rows).toHaveLength(1);
      expect(rows[0]).toMatchObject({
        serviceDate: '2026-12-07',
        fromStation: '深圳',
        toStation: '乌鲁木齐',
        source: '12306-station-board',
        runs: 2,
        cachedRuns: 1,
        queried: 2,
        candidates: 52,
        missing: 26,
        attempted: 8,
        created: 3,
        updated: 1,
        unchanged: 2,
        skipped: 2,
        skipNoTrainNo: 1,
        skipNotInSequence: 0,
        skipSparseStops: 0,
        skipOther: 1,
        failed: 1,
        requestFailures: 0,
        budgetSkipped: 18,
        lastRemaining: 7,
        lastAt: '2026-12-01T10:05:00.000Z',
      });
    } finally {
      store.close();
    }
  });

  it('把跳过原因收敛为稳定桶', () => {
    expect(classifyDiscoverySkipReason('车站大屏没有返回 train_no')).toBe('noTrainNo');
    expect(classifyDiscoverySkipReason('停站不经过查询区间')).toBe('notInSequence');
    expect(classifyDiscoverySkipReason('12306 返回停站明显少于本地（2/8），保留本地'))
      .toBe('sparseStops');
    expect(classifyDiscoverySkipReason('新的未知原因')).toBe('other');
  });

  it('按服务日区间与车站过滤', () => {
    const store = new SqliteDiscoveryStatsStore(tempDb());
    try {
      for (const [date, from, to] of [
        ['2026-12-06', '深圳', '广州'],
        ['2026-12-07', '深圳', '乌鲁木齐'],
        ['2026-12-08', '广州', '乌鲁木齐'],
      ]) {
        store.record({
          serviceDate: date,
          fromStation: from,
          toStation: to,
          source: '12306-station-board',
          cached: false,
          queried: 2,
          candidates: 1,
          missing: 1,
          attempted: 1,
          created: 1,
          updated: 0,
          unchanged: 0,
          skipped: 0,
          failed: 0,
          requestFailed: false,
          budgetSkipped: 0,
          remaining: 0,
        });
      }
      expect(store.list({ from: '2026-12-07', to: '2026-12-07' }))
        .toHaveLength(1);
      expect(store.list({ station: '广州' }).map((row) => row.serviceDate))
        .toEqual(['2026-12-06', '2026-12-08']);
      expect(store.list({ from: '2026-12-08', to: '2026-12-07' })).toEqual([]);
    } finally {
      store.close();
    }
  });

  it('聚合换乘段重查前后的方案数', () => {
    const store = new SqliteDiscoveryStatsStore(tempDb());
    try {
      store.recordPlanEffect({
        serviceDate: '2026-12-07',
        fromStation: '深圳',
        toStation: '乌鲁木齐',
        plansBefore: 26,
        plansAfter: 27,
        at: '2026-12-01T10:00:00.000Z',
      });
      store.recordPlanEffect({
        serviceDate: '2026-12-07',
        fromStation: '深圳',
        toStation: '乌鲁木齐',
        plansBefore: 30,
        plansAfter: 30,
        at: '2026-12-01T10:05:00.000Z',
      });

      const rows = store.listPlanEffects();
      expect(rows).toHaveLength(1);
      expect(rows[0]).toMatchObject({
        runs: 2,
        plansBefore: 56,
        plansAfter: 57,
        plansAdded: 1,
        improvedRuns: 1,
        unchangedRuns: 1,
        lastAt: '2026-12-01T10:05:00.000Z',
      });
    } finally {
      store.close();
    }
  });
});
