/**
 * 12306 在线接口契约检查。样本在 test/fixtures/12306，只有显式运行脚本时联网；
 * 普通单测用假 fetch 回放样本，不访问网络。
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import {
  ONLINE_ENDPOINTS,
  ONLINE_TIMEOUT_MS,
} from './endpoints';
import { fetchWithRetry } from './http';
import {
  fetchLeftTicketPayload,
  openTicketSession,
  parseTicketPayload,
  type LeftTicketInput,
  type TicketSession,
} from './leftTicket';
import {
  fetchTicketPricePayload,
  parseTicketPricePayload,
} from './price';
import {
  fetchTrainStatus,
  parseTrainStatusPayload,
} from './punctuality';
import {
  findStationCode,
  parseStationNameScript,
} from './stationCodes';
import type { FetchLike } from './types';

const FIXTURE_DIR = path.join(import.meta.dir, '..', '..', 'test', 'fixtures', '12306');
const FIXTURE_TICKET = 'left_ticket_query.json';
const FIXTURE_PRICE = 'left_ticket_price.json';
const FIXTURE_STATUS = 'train_status.json';

export type ShapeType = 'string' | 'number' | 'bool' | 'null' | 'array' | 'object';

export interface ShapeField {
  path: string;
  type: ShapeType;
}

export interface ShapeDrift {
  path: string;
  want: ShapeType;
  got: ShapeType[];
}

export interface ContractCheck {
  name: string;
  ok: boolean;
  detail: string;
  error?: string;
  drifts: ShapeDrift[];
}

export interface ContractReport {
  ok: boolean;
  checks: ContractCheck[];
}

export interface ContractOptions {
  fetchImpl?: FetchLike;
  timeoutMs?: number;
  now?: () => number;
  train?: string;
  date?: string;
  from?: string;
  to?: string;
}

function joinPath(base: string, key: string): string {
  return base ? base + '.' + key : key;
}

function typeOf(value: unknown): ShapeType {
  if (value === null) return 'null';
  if (Array.isArray(value)) return 'array';
  if (typeof value === 'object') return 'object';
  if (typeof value === 'number') return 'number';
  if (typeof value === 'boolean') return 'bool';
  return 'string';
}

/** 列出 JSON 的叶子路径与类型；数组元素统一记为 `path[]`。 */
export function shapeOf(value: unknown): ShapeField[] {
  const seen = new Set<string>();
  const fields: ShapeField[] = [];
  const walk = (current: unknown, at: string): void => {
    const type = typeOf(current);
    if (type === 'array') {
      const items = current as unknown[];
      if (items.length === 0) {
        const key = at + '\tarray';
        if (!seen.has(key)) {
          seen.add(key);
          fields.push({ path: at, type });
        }
      }
      for (const item of items) walk(item, at + '[]');
      return;
    }
    if (type === 'object') {
      const record = current as Record<string, unknown>;
      const keys = Object.keys(record);
      if (keys.length === 0) {
        const key = at + '\tobject';
        if (!seen.has(key)) {
          seen.add(key);
          fields.push({ path: at, type });
        }
      }
      for (const key of keys) walk(record[key], joinPath(at, key));
      return;
    }
    const key = at + '\t' + type;
    if (!seen.has(key)) {
      seen.add(key);
      fields.push({ path: at, type });
    }
  };
  walk(value, '');
  return fields.sort((left, right) =>
    left.path === right.path
      ? left.type.localeCompare(right.type)
      : left.path.localeCompare(right.path),
  );
}

function isScalar(type: ShapeType): boolean {
  return type === 'string' || type === 'number' || type === 'bool';
}

function hasPathPrefix(fields: ShapeField[], target: string): boolean {
  return fields.some(
    (field) =>
      field.path.startsWith(target + '.') ||
      field.path.startsWith(target + '[]'),
  );
}

/**
 * 只报样本里缺失或改型的字段。真实响应多出的字段忽略；null 可满足标量；
 * 样本为空数组 / 空对象时，只要真实响应在该路径下还有内容就算满足。
 */
export function compareShapes(
  fixture: ShapeField[],
  live: ShapeField[],
): ShapeDrift[] {
  const liveTypes = new Map<string, Set<ShapeType>>();
  for (const field of live) {
    const types = liveTypes.get(field.path) || new Set<ShapeType>();
    types.add(field.type);
    liveTypes.set(field.path, types);
  }
  const drifts: ShapeDrift[] = [];
  for (const field of fixture) {
    const got = liveTypes.get(field.path);
    if (got?.has(field.type)) continue;
    if (isScalar(field.type) && got?.has('null')) continue;
    if (
      (field.type === 'array' || field.type === 'object') &&
      hasPathPrefix(live, field.path)
    ) {
      continue;
    }
    drifts.push({
      path: field.path,
      want: field.type,
      got: [...(got || [])].sort(),
    });
  }
  return drifts;
}

export function formatDrift(drift: ShapeDrift): string {
  const want = drift.want;
  if (drift.got.length === 0) {
    return drift.path + ': missing (fixture has ' + want + ')';
  }
  return (
    drift.path +
    ': type ' +
    drift.got.join('|') +
    ', fixture has ' +
    want
  );
}

function loadFixture(name: string): unknown {
  return JSON.parse(readFileSync(path.join(FIXTURE_DIR, name), 'utf8')) as unknown;
}

function localIsoAfter(now: number, days: number): string {
  const date = new Date(now);
  date.setDate(date.getDate() + days);
  const month = String(date.getMonth() + 1).padStart(2, '0');
  const day = String(date.getDate()).padStart(2, '0');
  return date.getFullYear() + '-' + month + '-' + day;
}

function check(
  name: string,
  detail: string,
  drifts: ShapeDrift[] = [],
): ContractCheck {
  return { name, ok: drifts.length === 0, detail, drifts };
}

function failed(name: string, error: unknown): ContractCheck {
  return {
    name,
    ok: false,
    detail: '',
    error: error instanceof Error ? error.message : String(error),
    drifts: [],
  };
}

async function expectOk(response: Response, what: string): Promise<Response> {
  if (!response.ok) throw new Error(what + '返回 HTTP ' + response.status);
  return response;
}

export async function runOnlineContract(
  options: ContractOptions = {},
): Promise<ContractReport> {
  const fetchImpl = options.fetchImpl ?? fetch;
  const timeoutMs = options.timeoutMs ?? ONLINE_TIMEOUT_MS;
  const now = options.now ?? Date.now;
  const train = options.train ?? 'G531';
  const from = options.from ?? '北京南';
  const to = options.to ?? '上海虹桥';
  const date = options.date ?? localIsoAfter(now(), 5);
  const checks: ContractCheck[] = [];

  let stationTable: Map<string, string> | null = null;
  let fromCode = '';
  let toCode = '';
  try {
    const response = await expectOk(
      await fetchWithRetry(
        fetchImpl,
        ONLINE_ENDPOINTS.stationNames,
        { headers: { accept: '*/*' } },
        timeoutMs,
      ),
      '12306 站名表',
    );
    stationTable = parseStationNameScript(await response.text());
    if (stationTable.size === 0) throw new Error('12306 站名表格式无法识别');
    fromCode = findStationCode(stationTable, from) || '';
    toCode = findStationCode(stationTable, to) || '';
    if (!fromCode) throw new Error('站名表里没有「' + from + '」');
    if (!toCode) throw new Error('站名表里没有「' + to + '」');
    checks.push(
      check(
        '站名表',
        stationTable.size + ' 站；' + from + '=' + fromCode + '，' + to + '=' + toCode,
      ),
    );
  } catch (error) {
    checks.push(failed('站名表', error));
  }

  let session: TicketSession | null = null;
  try {
    session = await openTicketSession({ fetchImpl, timeoutMs });
    const declared = (session.declaredPath || '').replace(/^\/+/, '');
    if (!/^leftTicket\/[A-Za-z0-9]+$/.test(declared)) {
      throw new Error('初始化页没有可识别的 CLeftTicketUrl');
    }
    checks.push(
      check(
        '余票初始化',
        declared + (session.cookie ? '；已下发会话 Cookie' : '；未下发 Cookie'),
      ),
    );
  } catch (error) {
    checks.push(failed('余票初始化', error));
  }

  let trainNo = '';
  let fromStationNo = '';
  let toStationNo = '';
  let seatTypes = '';
  if (!session || !stationTable || !fromCode || !toCode) {
    checks.push(check('余票查询', '跳过：前置检查未通过'));
  } else {
    try {
      const input: LeftTicketInput = { train, date, fromCode, toCode };
      const { payload } = await fetchLeftTicketPayload(
        { fetchImpl, timeoutMs },
        session,
        input,
      );
      const drifts = compareShapes(shapeOf(loadFixture(FIXTURE_TICKET)), shapeOf(payload));
      const row = parseTicketPayload(payload, train);
      if (!row) {
        checks.push({
          name: '余票查询',
          ok: false,
          detail: '',
          error: '未找到 ' + train + ' 的余票行（可能停运，或 ' + date + ' 不在预售期）',
          drifts,
        });
      } else {
        trainNo = row.trainNo;
        fromStationNo = row.fromStationNo;
        toStationNo = row.toStationNo;
        seatTypes = row.seatTypes;
        checks.push(
          check(
            '余票查询',
            row.trainNo + '；' + row.fromCode + '→' + row.toCode + '；' +
              row.seats.length + ' 个席别；席别编码 ' + row.seatTypes +
              (row.discounts.length > 0 ? '；折扣 ' + row.discounts.length + ' 个' : '') +
              (row.exchange ? '；可积分兑换' : ''),
            drifts,
          ),
        );
      }
    } catch (error) {
      checks.push(failed('余票查询', error));
    }
  }

  if (!session || !trainNo || !fromStationNo || !toStationNo || !seatTypes) {
    checks.push(check('票价查询', '跳过：余票行缺少车次内部编号、站序或席别编码'));
  } else {
    try {
      const payload = await fetchTicketPricePayload(
        { fetchImpl, timeoutMs },
        {
          trainNo,
          date,
          fromStationNo,
          toStationNo,
          seatTypes,
          cookie: session.cookie,
        },
      );
      const drifts = compareShapes(shapeOf(loadFixture(FIXTURE_PRICE)), shapeOf(payload));
      const prices = parseTicketPricePayload(payload);
      checks.push(
        check(
          '票价查询',
          prices.length + ' 个席别有报价；' +
            prices.map((item) => item.seat + ' ¥' + item.price).join('、'),
          drifts,
        ),
      );
    } catch (error) {
      checks.push(failed('票价查询', error));
    }
  }

  if (!from) {
    checks.push(check('正晚点', '跳过：没有发站'));
  } else {
    try {
      const payload = await fetchTrainStatus(
        { fetchImpl, timeoutMs },
        { train, station: from, direction: 'depart' },
      );
      const drifts = compareShapes(shapeOf(loadFixture(FIXTURE_STATUS)), shapeOf(payload));
      const parsed = parseTrainStatusPayload(payload);
      checks.push(
        check(
          '正晚点',
          parsed.status === 'ok'
            ? parsed.delayMinutes !== undefined
              ? '晚点 ' + parsed.delayMinutes + ' 分钟'
              : parsed.expectedTime
                ? (parsed.estimated ? '预计 ' : '时刻表 ') +
                  parsed.expectedTime +
                  (parsed.expectedKind === 'arrive' ? ' 到达' : ' 出发')
                : '返回可识别结果'
            : parsed.message || '暂不可用',
          drifts,
        ),
      );
    } catch (error) {
      checks.push(failed('正晚点', error));
    }
  }

  return { ok: checks.every((item) => item.ok), checks };
}

export function formatContractReport(report: ContractReport): string {
  const lines = ['12306 在线接口契约检查'];
  for (const item of report.checks) {
    lines.push((item.ok ? '✓ ' : '✗ ') + item.name + (item.detail ? '  ' + item.detail : ''));
    if (item.error) lines.push('    错误：' + item.error);
    for (const drift of item.drifts) {
      lines.push('    漂移：' + formatDrift(drift));
    }
  }
  lines.push(report.ok ? '结果：通过' : '结果：发现漂移或错误');
  return lines.join('\n') + '\n';
}
