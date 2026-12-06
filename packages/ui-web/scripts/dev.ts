#!/usr/bin/env bun
/**
 * 开发服务器：Bun 只负责构建与文件监听，API / 静态站点由 Rust 服务提供。
 * 数据写进 .dev-data，避免开发时的设置、账号与快照污染 data/base。
 */
import { spawn, type ChildProcess } from 'node:child_process';
import { cpSync, existsSync, watch } from 'node:fs';
import path from 'node:path';
import { buildWeb, defaultDataDir, packageRoot, repoRoot } from './build';

const outDir = path.join(packageRoot, '.dev');
const explicitDataDir = (process.env.TRAIN_DATA_DIR || '').trim();
const seedDataDir = path.resolve(explicitDataDir || defaultDataDir);
const devDataDir = explicitDataDir
  ? seedDataDir
  : path.join(packageRoot, '.dev-data');
const hostname = process.env.TRAIN_DEV_HOST || '127.0.0.1';
const port = Number(process.env.TRAIN_DEV_PORT || 5173);
const serverBinary = path.join(
  repoRoot,
  'target/debug',
  process.platform === 'win32' ? 'yizhuan-server.exe' : 'yizhuan-server',
);

if (!existsSync(devDataDir)) {
  if (!existsSync(path.join(seedDataDir, '列车时刻表.txt'))) {
    throw new Error(
      `没有找到时刻表数据：${seedDataDir}\n` +
        '请先用 yizhuan data import --from <数据包目录> 导入，或用 TRAIN_DATA_DIR 指定数据目录。',
    );
  }
  cpSync(seedDataDir, devDataDir, { recursive: true });
  console.log(`已创建开发数据目录 ${devDataDir}（来自 ${seedDataDir}）`);
}

async function rebuild(label: string): Promise<void> {
  const started = Date.now();
  try {
    const result = await buildWeb({
      outDir,
      dataDir: devDataDir,
      minify: false,
      copyData: false,
      compress: false,
    });
    console.log(
      `[${label}] 构建完成 ${Date.now() - started}ms 数据 ${result.dataVersion}`,
    );
  } catch (error) {
    console.error(`[${label}] 构建失败：`, error);
  }
}

function buildServer(): Promise<boolean> {
  return new Promise((resolve) => {
    const build = spawn('cargo', ['build', '-p', 'train-service'], {
      cwd: repoRoot,
      stdio: 'inherit',
    });
    build.on('exit', (code) => resolve(code === 0));
    build.on('error', (error) => {
      console.error('无法启动 cargo：', error.message);
      resolve(false);
    });
  });
}

let child: ChildProcess | null = null;
let stopping = false;

async function startServer(): Promise<void> {
  if (!(await buildServer())) {
    console.error('Rust 服务构建失败，等待源码变化后重试');
    return;
  }
  child = spawn(serverBinary, [], {
    cwd: repoRoot,
    stdio: 'inherit',
    env: {
      ...process.env,
      TRAIN_WWW_DIR: outDir,
      TRAIN_DATA_DIR: devDataDir,
      TRAIN_WEB_HOST: hostname,
      TRAIN_WEB_PORT: String(port),
    },
  });
  child.on('exit', (code, signal) => {
    if (!stopping && code !== 0) {
      console.error(`Rust 服务退出：${code ?? signal}`);
    }
    child = null;
  });
}

async function restartServer(): Promise<void> {
  if (child) {
    stopping = true;
    const current = child;
    const stopped = new Promise<void>((resolve) => {
      current.once('exit', () => resolve());
    });
    if (process.platform === 'win32') current.kill();
    else current.kill('SIGTERM');
    await stopped;
    stopping = false;
  }
  await startServer();
}

await rebuild('dev');
await startServer();
console.log(`yizhuan dev: http://${hostname}:${port}/`);

let buildTimer: ReturnType<typeof setTimeout> | undefined;
let serverTimer: ReturnType<typeof setTimeout> | undefined;
let building = false;
let pending = false;

function scheduleBuild(file: string | null): void {
  const normalized = file?.replaceAll('\\', '/');
  if (normalized && /(^|\/)(\.dev|\.dev-data|dist|node_modules)(\/|$)/.test(normalized)) return;
  if (buildTimer) clearTimeout(buildTimer);
  buildTimer = setTimeout(() => void runBuild(), 150);
}

function scheduleServer(file: string | null): void {
  const normalized = file?.replaceAll('\\', '/');
  if (normalized && /(^|\/)(target|node_modules)(\/|$)/.test(normalized)) return;
  if (serverTimer) clearTimeout(serverTimer);
  serverTimer = setTimeout(() => void restartServer(), 300);
}

async function runBuild(): Promise<void> {
  if (building) {
    pending = true;
    return;
  }
  building = true;
  await rebuild('watch');
  building = false;
  if (pending) {
    pending = false;
    scheduleBuild(null);
  }
}

function watchTree(dir: string, handler: (file: string | null) => void): void {
  try {
    watch(dir, { recursive: true }, (_event, file) => handler(file));
  } catch (error) {
    console.warn(`无法递归监听 ${dir}：${(error as Error).message}`);
  }
}

watchTree(path.join(packageRoot, 'web'), scheduleBuild);
watchTree(path.join(repoRoot, 'packages/core/src'), scheduleBuild);
watchTree(path.join(repoRoot, 'crates'), scheduleServer);
