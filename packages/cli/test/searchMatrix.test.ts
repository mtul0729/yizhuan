/** 真实数据上的 CLI 查询矩阵：不锁死车次，只校验结果语义与筛选约束。 */
import { afterAll, describe, expect, it } from 'bun:test';
import { randomUUID } from 'node:crypto';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

const repoRoot = path.resolve(import.meta.dir, '../../..');
const dataDir = path.join(repoRoot, 'data/base');
const tempRoot = mkdtempSync(path.join(tmpdir(), 'train-transfer-matrix-'));

afterAll(() => rmSync(tempRoot, { recursive: true, force: true }));

interface CliResult {
  code: number;
  stdout: string;
  stderr: string;
}

interface LegJson {
  train: string;
  from: string;
  to: string;
  departMinutes: number;
  arriveMinutes: number;
  durationMinutes: number;
}

interface CityLegJson {
  from: string;
  to: string;
  minutes: number;
}

interface PlanJson {
  depart: string;
  arrive: string;
  transfers: number;
  legs: LegJson[];
  cityLegs: CityLegJson[];
  sequence: Array<{ kind: 'train' | 'city'; index: number }>;
}

interface SearchPayload {
  from: string;
  to: string;
  mode: string;
  dataVersion: string;
  count: number;
  stats: string;
  plans: PlanJson[];
}

async function cli(args: string[]): Promise<CliResult> {
  const child = Bun.spawn(['bun', 'packages/cli/src/main.ts', ...args], {
    cwd: repoRoot,
    env: {
      ...process.env,
      TRAIN_SNAPSHOT_DB: path.join(tempRoot, randomUUID() + '.db'),
    },
    stdout: 'pipe',
    stderr: 'pipe',
  });
  const [stdout, stderr, code] = await Promise.all([
    new Response(child.stdout).text(),
    new Response(child.stderr).text(),
    child.exited,
  ]);
  return { code, stdout, stderr };
}

async function search(args: string[]): Promise<SearchPayload> {
  const result = await cli([
    'search', ...args, '--no-verify', '--json', '--data-dir', dataDir,
  ]);
  expect(result.code, result.stderr).toBe(0);
  return JSON.parse(result.stdout) as SearchPayload;
}

function clockMinutes(value: string): number {
  const match = /(\d{2}):(\d{2})$/.exec(value);
  if (!match) throw new Error('时间格式不正确：' + value);
  return Number(match[1]) * 60 + Number(match[2]);
}

describe('CLI 真实查询矩阵', () => {
  it('时间窗查询返回结构自洽的方案', async () => {
    const payload = await search([
      '北京', '上海', '--depart', '07:00', '--arrive-before', '22:00', '--top', '5',
    ]);

    expect(payload.from).toBe('北京');
    expect(payload.to).toBe('上海');
    expect(payload.mode).toBe('normal');
    expect(payload.dataVersion).not.toBe('');
    expect(payload.count).toBeGreaterThan(0);
    expect(payload.plans.length).toBe(payload.count);

    for (const plan of payload.plans) {
      expect(plan.legs.length).toBeGreaterThan(0);
      expect(plan.sequence.length).toBe(plan.legs.length + plan.cityLegs.length);
      expect(plan.legs[0].departMinutes).toBeGreaterThanOrEqual(7 * 60);
      expect(clockMinutes(plan.arrive)).toBeLessThanOrEqual(22 * 60);
      for (const leg of plan.legs) {
        expect(leg.train).not.toBe('');
        expect(leg.durationMinutes).toBeGreaterThan(0);
        expect(leg.arriveMinutes).toBeGreaterThan(leg.departMinutes);
      }
    }
  }, 120000);

  it('最多 0 次中转时只返回直达方案', async () => {
    const payload = await search(['北京', '上海', '--max-transfers', '0', '--top', '5']);

    expect(payload.count).toBeGreaterThan(0);
    for (const plan of payload.plans) {
      expect(plan.transfers).toBe(0);
      expect(plan.legs.length).toBe(1);
    }
  }, 120000);

  it('多换乘模式遵守最多 2 次中转', async () => {
    const payload = await search([
      '北京南', '上海虹桥', '--mode', 'multi', '--max-transfers', '2', '--top', '5',
    ]);

    expect(payload.mode).toBe('multi');
    expect(payload.count).toBeGreaterThan(0);
    for (const plan of payload.plans) {
      expect(plan.transfers).toBeLessThanOrEqual(2);
      expect(plan.legs.length).toBeLessThanOrEqual(3);
    }
  }, 120000);

  it('次日到达筛选只保留次日 08:00 前到达', async () => {
    const payload = await search([
      '博克图', '石家庄', '--next-day', '--arrive-before', '08:00', '--any-time', '--top', '5',
    ]);

    expect(payload.count).toBeGreaterThan(0);
    for (const plan of payload.plans) {
      expect(plan.arrive.startsWith('次日')).toBe(true);
      expect(clockMinutes(plan.arrive)).toBeLessThanOrEqual(8 * 60);
    }
  }, 120000);

  it('车型与禁用车次筛选同时生效', async () => {
    const payload = await search([
      '北京', '上海', '--types', 'G', '--ban', 'G1-99', '--top', '10',
    ]);

    expect(payload.count).toBeGreaterThan(0);
    for (const plan of payload.plans) {
      for (const leg of plan.legs) {
        const match = /^G(\d+)$/.exec(leg.train);
        expect(match, leg.train + ' 应为 G 字头车次').not.toBeNull();
        expect(Number(match![1])).toBeGreaterThan(99);
      }
    }
  }, 120000);

  it('同城出发会纳入北京南等车站', async () => {
    const payload = await search(['北京', '上海', '--same-city', '--top', '10']);

    expect(payload.count).toBeGreaterThan(0);
    const starts = new Set(payload.plans.map((plan) => plan.legs[0].from));
    expect(starts.has('北京')).toBe(true);
    expect(starts.has('北京南')).toBe(true);
  }, 120000);
});
