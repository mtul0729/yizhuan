/** CLI 选项清单与各命令共用的解析、输出工具。 */
import {
  PRODUCT_SEARCH_DEFAULTS,
  parseHm,
  type SearchMode,
} from '@train-transfer/core';
import { UsageError, has, str, type ParsedArgs } from './args';
import { parseDate } from './update';

export const VERSION = '0.1.0';
export const DEFAULT_TYPES = PRODUCT_SEARCH_DEFAULTS.allowedTypes.join('');

export const SEARCH_OPTIONS = [
  'depart', 'depart-before', 'arrive-after', 'arrive-before',
  'next-day', 'any-time', 'max-transfers', 'min-transfer', 'top',
  'types', 'ban', 'transfer-station', 'must-pass', 'same-city',
  'overnight',
  'mode', 'slack', 'date', 'dates', 'verify', 'no-verify', 'profile',
  'exclude-no-hard-seat', 'exclude-soft-sleeper',
  'sync', 'sync-budget',
  'no-discover', 'discover-budget',
];
export const STATIONS_OPTIONS = ['limit'];
export const STOPS_OPTIONS: string[] = [];
export const HUBS_OPTIONS = ['limit', 'types', 'same-city'];
export const UPDATE_OPTIONS = [
  'apply', 'dry-run', 'date', 'no-temp', 'with-temp',
  'no-new-stations', 'no-add-stations', 'cache-dir', 'db',
];
export const DATA_CHECK_OPTIONS = ['write-manifest', 'strict'];
export const ONLINE_OPTIONS = ['date', 'from', 'to', 'api-base', 'seat-change'];
export const PROVENANCE_OPTIONS = ['kind', 'source', 'key', 'limit', 'all', 'db'];

export function writeJson(value: unknown): void {
  process.stdout.write(JSON.stringify(value, null, 2) + '\n');
}

export function verbose(args: ParsedArgs, text: string): void {
  if (has(args, 'verbose')) process.stderr.write('[cli] ' + text + '\n');
}

export function parseTime(args: ParsedArgs, name: string, fallback: number): number {
  const raw = str(args, name);
  if (raw === undefined) return fallback;
  if (!/^([01]?\d|2[0-3]):[0-5]\d$/.test(raw.trim())) {
    throw new UsageError('--' + name + ' 需要 HH:MM（00:00–23:59），收到 ' + raw);
  }
  const value = parseHm(raw);
  if (value < 0 || value > 1439) throw new UsageError('--' + name + ' 时间不合法：' + raw);
  return value;
}

export function parseMode(args: ParsedArgs): SearchMode {
  const value = str(args, 'mode') || 'normal';
  if (value !== 'normal' && value !== 'multi' && value !== 'split') {
    throw new UsageError('--mode 只能是 normal、multi 或 split');
  }
  return value;
}

export function parseTypes(args: ParsedArgs): string[] {
  const raw = str(args, 'types');
  if (raw === undefined) return PRODUCT_SEARCH_DEFAULTS.allowedTypes.slice();
  if (raw.trim().toLowerCase() === 'all') return [];
  const types = raw.toUpperCase().replace(/[^A-Z]/g, '');
  if (!types) throw new UsageError('--types 需要车型字母，例如 G,D 或 all');
  return types.split('');
}

export function parseTravelDates(args: ParsedArgs): Date[] {
  const many = str(args, 'dates');
  const one = str(args, 'date');
  if (many !== undefined && one !== undefined) {
    throw new UsageError('--date 与 --dates 只能指定一个');
  }
  if (many === undefined) return [one ? parseDate(one) : new Date()];
  const texts = many.split(/[,，;；\s]+/).map((item) => item.trim()).filter(Boolean);
  if (texts.length === 0) throw new UsageError('--dates 至少需要一个 YYYY-MM-DD');
  if (texts.length > 31) throw new UsageError('--dates 一次最多比较 31 天');
  const seen = new Set<string>();
  const dates: Date[] = [];
  for (let i = 0; i < texts.length; i++) {
    const text = texts[i];
    if (seen.has(text)) continue;
    seen.add(text);
    dates.push(parseDate(text));
  }
  return dates;
}
