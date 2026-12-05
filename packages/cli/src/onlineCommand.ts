/** `online` 命令：调用本机服务端的只读在线增强接口。 */
import { normalizeTrainCode, todayLocalIso } from '@train-transfer/core';
import {
  UsageError,
  assertKnown,
  assertPositionals,
  has,
  str,
  type ParsedArgs,
} from './args';
import { ONLINE_OPTIONS, writeJson } from './cliSupport';
import { parseDate } from './update';

interface OnlineCliResult {
  train?: string;
  date?: string;
  availability?: {
    status?: string;
    from?: string;
    to?: string;
    exchange?: boolean;
    items?: Array<{
      seat?: string;
      count?: string;
      price?: number;
      discount?: number;
    }>;
    message?: string;
  };
  punctuality?: {
    status?: string;
    delayMinutes?: number;
    expectedTime?: string;
    expectedKind?: 'depart' | 'arrive';
    estimated?: boolean;
    message?: string;
  };
  warnings?: string[];
  error?: string;
}

interface SeatChangeCliSegment {
  train?: string;
  date?: string;
  from?: string;
  to?: string;
  availability?: OnlineCliResult['availability'];
}

interface SeatChangeCliOption {
  changeStation?: string;
  segments?: SeatChangeCliSegment[];
  totalPrice?: number;
  warnings?: string[];
}

interface SeatChangeCliResult {
  train?: string;
  date?: string;
  from?: string;
  to?: string;
  status?: string;
  message?: string;
  options?: SeatChangeCliOption[];
  warnings?: string[];
  error?: string;
}

function printOnline(result: OnlineCliResult): void {
  process.stdout.write(
    (result.train || '—') + ' · ' + (result.date || '—') + '\n',
  );
  const availability = result.availability;
  if (availability?.status === 'ok') {
    const items = (availability.items || [])
      .map(
        (item) =>
          (item.seat || '') + ' ' + (item.count || '') +
          (item.price === undefined ? '' : ' ¥' + item.price) +
          (item.discount === undefined ? '' : ' ' + item.discount + '折'),
      )
      .filter((text) => text.trim())
      .join(' · ');
    process.stdout.write(
      '余票：' + (items || availability.message || '暂无可售席别') +
        (availability.exchange ? ' · 可积分兑换' : '') + '\n',
    );
  } else {
    process.stdout.write(
      '余票：' + (availability?.message || '暂不可用') + '\n',
    );
  }

  const punctuality = result.punctuality;
  if (punctuality?.status === 'ok') {
    let text = '暂不可用';
    if (punctuality.delayMinutes !== undefined) {
      text = punctuality.delayMinutes > 0
        ? '晚点 ' + punctuality.delayMinutes + ' 分钟'
        : '正点';
    } else if (punctuality.expectedTime) {
      text =
        (punctuality.estimated ? '预计 ' : '时刻表 ') +
        punctuality.expectedTime +
        (punctuality.expectedKind === 'arrive' ? ' 到达' : ' 出发');
    } else if (punctuality.message) {
      text = punctuality.message;
    }
    process.stdout.write('正晚点：' + text + '\n');
  } else {
    process.stdout.write(
      '正晚点：' + (punctuality?.message || '暂不可用') + '\n',
    );
  }
  for (const warning of result.warnings || []) {
    process.stderr.write('提示：' + warning + '\n');
  }
}

function seatHasStock(item: { count?: string }): boolean {
  const count = (item.count || '').trim();
  if (!count || count === '无' || count === '--') return false;
  if (/^\d+$/.test(count)) return Number(count) > 0;
  return count === '有' || count === '充足';
}

function printSeatChange(result: SeatChangeCliResult): void {
  process.stdout.write((result.train || '—') + ' · ' + (result.date || '—') + '\n');
  if (result.status !== 'ok') {
    process.stdout.write('车内换座：' + (result.message || '暂不可用') + '\n');
    for (const warning of result.warnings || []) {
      process.stderr.write('提示：' + warning + '\n');
    }
    return;
  }
  const options = result.options || [];
  if (options.length === 0) {
    process.stdout.write('车内换座：' + (result.message || '没有找到可用方案') + '\n');
    return;
  }
  for (const option of options) {
    const price = option.totalPrice === undefined ? '' : ' · 合计 ¥' + option.totalPrice;
    process.stdout.write('车内换座：' + (option.changeStation || '—') + price + '\n');
    const segmentDates = new Set(
      (option.segments || [])
        .map((segment) => segment.date)
        .filter((date): date is string => !!date),
    );
    const showSegmentDate = segmentDates.size > 1;
    for (const segment of option.segments || []) {
      const availability = segment.availability;
      const seats = availability?.status === 'ok'
        ? (availability.items || [])
            .filter(seatHasStock)
            .map((item) =>
              (item.seat || '') + ' ' + (item.count || '') +
              (item.price === undefined ? '' : ' ¥' + item.price))
            .filter((text) => text.trim())
            .join(' · ') || '有票'
        : availability?.message || '暂不可用';
      process.stdout.write(
        '  ' + (showSegmentDate && segment.date ? segment.date + ' ' : '') +
          (segment.from || '') + '→' + (segment.to || '') + ' ' +
          (segment.train || '') + ' ' + seats + '\n',
      );
    }
    for (const warning of option.warnings || []) {
      process.stderr.write('提示：' + warning + '\n');
    }
  }
  process.stdout.write('说明：同一列车分段购票，中途不下车；重联列车前后组可能不连通。\n');
}

export async function runOnline(args: ParsedArgs): Promise<void> {
  assertKnown(args, ONLINE_OPTIONS);
  assertPositionals(args, 1, 1, 'train-transfer online <车次> [选项]');

  const train = normalizeTrainCode(args.positionals[0]);
  if (!/^[A-Z]\d{1,5}$/.test(train)) {
    throw new UsageError('车次需要形如 G1，收到：' + args.positionals[0]);
  }
  const date = str(args, 'date') || todayLocalIso();
  try {
    parseDate(date);
  } catch (error) {
    throw new UsageError(error instanceof Error ? error.message : String(error));
  }
  const from = (str(args, 'from') || '').trim();
  const to = (str(args, 'to') || '').trim();
  if (!from || !to) throw new UsageError('online 需要 --from 与 --to');

  const base = (
    str(args, 'api-base') ||
    process.env.TRAIN_API_BASE ||
    'http://127.0.0.1:8766/api'
  ).replace(/\/+$/, '');
  const seatChange = has(args, 'seat-change');
  let endpoint: URL;
  try {
    endpoint = new URL(base + (seatChange ? '/online/seat-change' : '/online/train'));
  } catch {
    throw new UsageError(
      '--api-base 需要完整 URL，例如 http://127.0.0.1:8766/api',
    );
  }
  endpoint.searchParams.set('train', train);
  endpoint.searchParams.set('date', date);
  endpoint.searchParams.set('from', from);
  endpoint.searchParams.set('to', to);

  const response = await fetch(endpoint, {
    headers: { accept: 'application/json' },
    signal: AbortSignal.timeout(seatChange ? 60_000 : 20_000),
  });
  const text = await response.text();
  let result: OnlineCliResult | SeatChangeCliResult;
  try {
    result = JSON.parse(text) as OnlineCliResult | SeatChangeCliResult;
  } catch {
    throw new Error('在线增强接口返回非 JSON（HTTP ' + response.status + '）');
  }
  if (!response.ok) {
    throw new Error(result.error || '在线增强接口返回 HTTP ' + response.status);
  }
  if (has(args, 'json')) writeJson(result);
  else if (seatChange) printSeatChange(result as SeatChangeCliResult);
  else printOnline(result as OnlineCliResult);
}
