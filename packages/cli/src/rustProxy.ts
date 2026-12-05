import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';

/** 由 Rust 二进制直接执行的子命令。 */
export const RUST_COMMANDS = new Set(['search', 'stations', 'info', 'stops']);

const binaryName = process.platform === 'win32' ? 'yizhuan-rs.exe' : 'yizhuan-rs';

function repoRoot(): string {
  return path.resolve(import.meta.dir, '../../..');
}

function findOnPath(name: string): string | undefined {
  for (const dir of (process.env.PATH ?? '').split(path.delimiter)) {
    if (!dir) continue;
    const candidate = path.join(dir, name);
    if (existsSync(candidate)) return candidate;
  }
  return undefined;
}

function localBinary(name: string): string | undefined {
  for (const profile of ['release', 'debug']) {
    const candidate = path.join(repoRoot(), 'target', profile, name);
    if (existsSync(candidate)) return candidate;
  }
  return undefined;
}

function buildBinary(): void {
  const attempts: Array<[string, string[]]> = [
    ['cargo', ['build', '--quiet', '-p', 'train-cli']],
    ['nix', ['develop', '--command', 'cargo', 'build', '--quiet', '-p', 'train-cli']],
  ];
  for (const [command, args] of attempts) {
    const result = spawnSync(command, args, {
      cwd: repoRoot(),
      stdio: 'inherit',
    });
    if (!result.error && result.status === 0) return;
    if (result.error && (result.error as NodeJS.ErrnoException).code !== 'ENOENT') {
      throw result.error;
    }
  }
  throw new Error(
    '找不到 ' + binaryName + '，自动构建也失败了。请先运行 cargo build -p train-cli，或设置 YIZHUAN_RS_BIN。',
  );
}

export function resolveRustBinary(): string {
  const fromEnv = process.env.YIZHUAN_RS_BIN;
  if (fromEnv) {
    if (!existsSync(fromEnv)) throw new Error('YIZHUAN_RS_BIN 指向的文件不存在：' + fromEnv);
    return fromEnv;
  }
  const found = localBinary(binaryName) ?? findOnPath(binaryName);
  if (found) return found;
  buildBinary();
  const built = localBinary(binaryName);
  if (!built) throw new Error('构建完成但找不到 ' + binaryName + '。');
  return built;
}

/** 把参数原样交给 Rust CLI，返回其退出码。 */
export function runRust(argv: string[]): number {
  const binary = resolveRustBinary();
  const result = spawnSync(binary, argv, {
    cwd: process.cwd(),
    env: process.env,
    stdio: 'inherit',
  });
  if (result.error) throw result.error;
  return result.status ?? 1;
}
