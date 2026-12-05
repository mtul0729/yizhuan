/** 极简参数解析：只支持本 CLI 用到的 `--key value` / `--key=value` / `-h` / `-V` / `--`。 */

export class UsageError extends Error {}

export interface ParsedArgs {
  /** 子命令名；空串表示没有给命令。 */
  command: string;
  positionals: string[];
  options: Map<string, string | true>;
}

/** 布尔开关：即使后面跟着裸词也不把它当成值。 */
const BOOLEAN_OPTIONS = new Set([
  'help', 'version', 'json', 'verbose',
  'any-time', 'same-day', 'next-day', 'same-city', 'verify', 'no-verify',
  'exclude-no-hard-seat', 'exclude-soft-sleeper',
  'apply', 'dry-run', 'no-temp', 'with-temp', 'no-new-stations', 'no-add-stations',
  'write-manifest', 'strict', 'sync', 'all',
  'seat-change',
]);

export const GLOBAL_OPTIONS = ['help', 'version', 'json', 'verbose', 'data-dir'];

export function parseArgv(argv: string[]): ParsedArgs {
  const positionals: string[] = [];
  const options = new Map<string, string | true>();

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === '--') {
      positionals.push(...argv.slice(i + 1));
      break;
    }
    if (arg === '-h') {
      options.set('help', true);
      continue;
    }
    if (arg === '-V') {
      options.set('version', true);
      continue;
    }
    if (arg.startsWith('--')) {
      const body = arg.slice(2);
      const eq = body.indexOf('=');
      const name = eq >= 0 ? body.slice(0, eq) : body;
      if (!name) throw new UsageError('无效参数：' + arg);
      if (eq >= 0) {
        options.set(name, body.slice(eq + 1));
        continue;
      }
      const next = argv[i + 1];
      if (!BOOLEAN_OPTIONS.has(name) && next !== undefined && !next.startsWith('-')) {
        options.set(name, next);
        i++;
      } else {
        options.set(name, true);
      }
      continue;
    }
    positionals.push(arg);
  }

  const command = positionals.length > 0 ? positionals[0] : '';
  return { command, positionals: positionals.slice(1), options };
}

export function has(args: ParsedArgs, name: string): boolean {
  return args.options.has(name);
}

export function str(args: ParsedArgs, name: string): string | undefined {
  const value = args.options.get(name);
  if (value === undefined) return undefined;
  if (value === true) throw new UsageError('--' + name + ' 需要一个值');
  return value;
}

export function num(
  args: ParsedArgs,
  name: string,
  fallback: number,
  min: number,
  max: number,
): number {
  const raw = str(args, name);
  if (raw === undefined) return fallback;
  const value = Number(raw.trim());
  if (!raw.trim() || !Number.isFinite(value) || !Number.isInteger(value)) {
    throw new UsageError('--' + name + ' 需要整数，收到 ' + raw);
  }
  if (value < min || value > max) {
    throw new UsageError('--' + name + ' 需要在 ' + min + '–' + max + ' 之间，收到 ' + value);
  }
  return value;
}

/** 可选的整数参数：未提供时返回 undefined，给了值则按 min–max 校验。 */
export function optionalNum(
  args: ParsedArgs,
  name: string,
  min: number,
  max: number,
): number | undefined {
  if (str(args, name) === undefined) return undefined;
  return num(args, name, min, min, max);
}

/** 逗号 / 空格分隔的列表。 */
export function list(args: ParsedArgs, name: string): string[] {
  const raw = str(args, name);
  if (raw === undefined) return [];
  return raw.split(/[,，;；\s]+/).map((item) => item.trim()).filter((item) => item.length > 0);
}

/** 拒绝拼错的参数，避免 `--max-transfer` 被静默忽略。 */
export function assertKnown(args: ParsedArgs, allowed: string[]): void {
  const known = new Set([...GLOBAL_OPTIONS, ...allowed]);
  for (const name of args.options.keys()) {
    if (!known.has(name)) throw new UsageError('未知参数：--' + name);
  }
}

export function assertPositionals(
  args: ParsedArgs,
  min: number,
  max: number,
  usage: string,
): void {
  if (args.positionals.length < min || args.positionals.length > max) {
    throw new UsageError('参数个数不对。用法：' + usage);
  }
}
