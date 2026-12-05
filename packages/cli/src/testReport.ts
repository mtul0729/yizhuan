#!/usr/bin/env bun
/**
 * 测试报告生成器：运行核心/CLI/Web 测试和类型检查，读取 Bun 的 JUnit 输出，
 * 生成可直接阅读和提交的 Markdown 报告。
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { readTimetableHeader } from '@train-transfer/core';

const REPO_ROOT = path.resolve(import.meta.dir, '../../..');
const DEFAULT_OUTPUT = path.join(REPO_ROOT, 'docs/test-report.md');
const TEST_PATHS = [
  'packages/core/test',
  'packages/data-manifest/test',
  'packages/cli/test',
  'packages/ui-web/test',
];
const TEST_COMMAND = 'bun test ' + TEST_PATHS.join(' ');

type XmlNode = Record<string, unknown>;
type TestStatus = 'passed' | 'failed' | 'skipped';

export interface TestCaseResult {
  name: string;
  className: string;
  file: string;
  timeMs: number;
  assertions: number;
  status: TestStatus;
  failure?: string;
}

export interface TestFileResult {
  name: string;
  file: string;
  timeMs: number;
  tests: number;
  assertions: number;
  failures: number;
  skipped: number;
  cases: TestCaseResult[];
}

export interface TestRunResult {
  tests: number;
  assertions: number;
  failures: number;
  skipped: number;
  timeMs: number;
  files: TestFileResult[];
}

export interface TypecheckResult {
  status: 'passed' | 'failed' | 'skipped';
  timeMs: number;
  exitCode: number | null;
  output?: string;
}

export interface ReportMetadata {
  generatedAt: Date;
  branch: string;
  commit: string;
  dirty: boolean;
  bunVersion: string;
  platform: string;
  timezone: string;
  dataVersion: string;
  serviceDate: string;
}

const FILE_PURPOSES: Record<string, string> = {
  'packages/core/test/arrivalFilter.test.ts': '到达时间窗、次日与最晚到达过滤',
  'packages/core/test/multiTransfer.test.ts': '多换乘次数上限与结果返回',
  'packages/core/test/regionPriority.test.ts': '区域重点站识别与排序',
  'packages/core/test/sameCity.test.ts': '同城站关系、坐标有效性与换乘时间',
  'packages/core/test/unit.test.ts': '文本时间、屏蔽席别、补站、数据加载与设置',
  'packages/core/test/updateSafety.test.ts': '更新校验、坏包保护和备份上限',
  'packages/core/test/userRoutePriority.test.ts': '用户常用站配对、提取与排序',
  'packages/core/test/journeyConstraints.test.ts': '三种模式的行程级约束与到达日上限',
  'packages/core/test/stationIndex.test.ts': '站级发车索引的结构与查询等价性',
  'packages/core/test/multiSameCity.test.ts': '多换乘同城接驳、回头路与到达窗剪枝',
  'packages/core/test/plannerProfile.test.ts': '性能档位的每站标签上限',
  'packages/core/test/queryIsolation.test.ts': '跨目的地复用、调用方选项只读与并发紧凑标记',
  'packages/cli/test/args.test.ts': 'CLI 参数解析、校验和错误处理',
  'packages/cli/test/search.test.ts': 'CLI search/info/stops 与 JSON 输出',
  'packages/cli/test/update.test.ts': '更新日期解析与校验',
  'packages/data-manifest/test/manifest.test.ts': '数据清单生成、原子写入、SHA-256 校验与构建期兜底',
  'packages/cli/test/dataCheck.test.ts': 'data-check 缺失、严格、生成和篡改场景',
  'packages/cli/test/searchMatrix.test.ts': '真实数据上的查询筛选矩阵',
  'packages/cli/test/testReport.test.ts': '测试报告解析、渲染和文件写入',
  'packages/ui-web/test/build.test.ts': '生产构建、清单校验与失败保护',
  'packages/ui-web/test/protocol.test.ts': 'Worker 协议、路由与桥接适配',
  'packages/ui-web/test/searchRequest.test.ts': '页面状态到 Worker 查询请求的转换',
  'packages/ui-web/test/server.test.ts': '静态服务、缓存头、反代与在线接口',
  'packages/ui-web/test/onlineEnhancement.test.ts': '余票 / 票价 / 批量查询 / 正晚点解析、降级与限流',
  'packages/ui-web/test/onlineContract.test.ts': '12306 样本契约比较与离线回放',
};

function asNode(value: unknown): XmlNode | undefined {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return undefined;
  return value as XmlNode;
}

function nodes(parent: XmlNode, key: string): XmlNode[] {
  const value = parent[key];
  if (Array.isArray(value)) {
    return value.map(asNode).filter((item): item is XmlNode => item !== undefined);
  }
  const one = asNode(value);
  return one ? [one] : [];
}

function attr(node: XmlNode, name: string): string {
  const value = node['@' + name];
  return typeof value === 'string' || typeof value === 'number' ? String(value) : '';
}

function numberAttr(node: XmlNode, name: string, fallback = 0): number {
  const value = Number(attr(node, name));
  return Number.isFinite(value) ? value : fallback;
}

function nodeText(node: XmlNode): string {
  const text = node['#text'];
  return typeof text === 'string' ? text : '';
}

function collectCases(node: XmlNode): XmlNode[] {
  const direct = nodes(node, 'testcase');
  const nested = nodes(node, 'testsuite').flatMap(collectCases);
  return [...direct, ...nested];
}

function parseCase(node: XmlNode, fileFallback: string): TestCaseResult {
  const failureNode = nodes(node, 'failure')[0] || nodes(node, 'error')[0];
  const skipped = node.skipped !== undefined;
  const status: TestStatus = failureNode ? 'failed' : skipped ? 'skipped' : 'passed';
  const message = failureNode ? attr(failureNode, 'message') : '';
  const stack = failureNode ? nodeText(failureNode) : '';
  const failure = failureNode
    ? [message, stack].filter((part) => part.length > 0).join('\n')
    : undefined;
  return {
    name: attr(node, 'name') || '未命名用例',
    className: attr(node, 'classname'),
    file: attr(node, 'file') || fileFallback,
    timeMs: numberAttr(node, 'time') * 1000,
    assertions: numberAttr(node, 'assertions'),
    status,
    failure,
  };
}

/** 解析 Bun 的 JUnit 输出；同时兼容单元素对象和数组两种 XML 结构。 */
export function parseJunitReport(xml: string): TestRunResult {
  const parsed = asNode(Bun.XML.parse(xml));
  const root = asNode(parsed?.testsuites) || parsed;
  if (!root) throw new Error('JUnit 报告为空或格式不正确');

  const files = nodes(root, 'testsuite').map((suite): TestFileResult => {
    const file = attr(suite, 'file') || attr(suite, 'name');
    const cases = collectCases(suite).map((item) => parseCase(item, file));
    return {
      name: attr(suite, 'name') || file,
      file,
      timeMs: numberAttr(suite, 'time') * 1000,
      tests: cases.length,
      assertions: cases.reduce((sum, item) => sum + item.assertions, 0),
      failures: cases.filter((item) => item.status === 'failed').length,
      skipped: cases.filter((item) => item.status === 'skipped').length,
      cases,
    };
  });
  if (files.length === 0) throw new Error('JUnit 报告中没有测试套件');

  const cases = files.flatMap((file) => file.cases);
  return {
    tests: cases.length,
    assertions: cases.reduce((sum, item) => sum + item.assertions, 0),
    failures: cases.filter((item) => item.status === 'failed').length,
    skipped: cases.filter((item) => item.status === 'skipped').length,
    timeMs: files.reduce((sum, file) => sum + file.timeMs, 0),
    files,
  };
}

export function formatDuration(ms: number): string {
  if (ms >= 1000) return (ms / 1000).toFixed(2) + ' s';
  if (ms >= 10) return ms.toFixed(0) + ' ms';
  if (ms >= 1) return ms.toFixed(1) + ' ms';
  return ms.toFixed(3) + ' ms';
}

function escapeCell(text: string): string {
  return text.replace(/\|/g, '\\|').replace(/\r?\n/g, '<br>');
}

function localDateTime(date: Date): string {
  return new Intl.DateTimeFormat('sv-SE', {
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  }).format(date);
}

function resultLabel(passed: boolean): string {
  return passed ? '通过' : '失败';
}

export function renderMarkdownReport(
  run: TestRunResult,
  metadata: ReportMetadata,
  typecheck: TypecheckResult,
): string {
  const passed = run.tests > 0 && run.failures === 0 && typecheck.status !== 'failed';
  const core = run.files.filter((file) => file.file.startsWith('packages/core/'));
  const cli = run.files.filter((file) => file.file.startsWith('packages/cli/'));
  const web = run.files.filter((file) => file.file.startsWith('packages/ui-web/'));
  const hasQueryMatrix = run.files.some(
    (file) => file.file === 'packages/cli/test/searchMatrix.test.ts',
  );
  const typecheckText = typecheck.status === 'skipped'
    ? '未执行'
    : resultLabel(typecheck.status === 'passed') + '（' + formatDuration(typecheck.timeMs) + '）';
  const passedTests = run.tests - run.failures - run.skipped;
  const lines: string[] = [
    '# 测试报告',
    '',
    '> 此文件由 `bun run test:report` 自动生成，请勿手工修改。',
    '',
    '## 结论',
    '',
    '**' + resultLabel(passed) + '**：' +
      run.tests + ' 个用例，' + run.failures + ' 失败，' + run.skipped + ' 跳过，' +
      run.assertions + ' 次断言。',
    '',
    '| 项目 | 结果 |',
    '| --- | --- |',
    '| 执行时间 | ' + localDateTime(metadata.generatedAt) + '（' + metadata.timezone + '） |',
    '| 分支 / 提交 | `' + escapeCell(metadata.branch) + '` / `' + metadata.commit + '` |',
    '| 工作区 | ' + (metadata.dirty ? '有未提交改动' : '干净') + ' |',
    '| 运行环境 | ' + escapeCell(metadata.platform) + '，Bun ' + metadata.bunVersion + ' |',
    '| 测试结果 | ' + passedTests + ' 通过 / ' + run.failures + ' 失败 / ' + run.skipped + ' 跳过 |',
    '| 断言次数 | ' + run.assertions + ' |',
    '| 测试耗时 | ' + formatDuration(run.timeMs) + ' |',
    '| 类型检查 | ' + typecheckText + ' |',
    '| 数据版本 | ' + (metadata.dataVersion || '—') + ' |',
    '| 开行日期 | ' + (metadata.serviceDate || '—') + ' |',
    '',
    '## 测试范围',
    '',
    '本轮包含核心测试 ' + core.reduce((sum, file) => sum + file.tests, 0) +
      ' 个、CLI 测试 ' + cli.reduce((sum, file) => sum + file.tests, 0) +
      ' 个、Web 测试 ' + web.reduce((sum, file) => sum + file.tests, 0) + ' 个。' +
      (hasQueryMatrix
        ? '真实查询用例使用仓库内 `data/base` 的时刻表数据。'
        : '本次 JUnit 报告未包含真实查询矩阵。'),
    '',
    '浏览器测试不在本命令范围内：`smoke:web` / `smoke:mobile` 需要 Chromium 和' +
      '正在运行的服务；`accept:web` 会自起隔离服务并负责截图与断言。',
    '',
    '## 分模块结果',
    '',
    '| 测试文件 | 覆盖内容 | 用例 | 断言 | 耗时 | 结果 |',
    '| --- | --- | ---: | ---: | ---: | --- |',
  ];

  for (const file of run.files) {
    lines.push(
      '| `' + file.file + '` | ' + escapeCell(FILE_PURPOSES[file.file] || '—') +
      ' | ' + file.tests + ' | ' + file.assertions +
      ' | ' + formatDuration(file.timeMs) +
      ' | ' + resultLabel(file.failures === 0) + ' |',
    );
  }
  lines.push(
    '| **合计** | | **' + run.tests + '** | **' + run.assertions + '** | **' +
      formatDuration(run.timeMs) + '** | **' + resultLabel(passed) + '** |',
    '',
    '## 测试明细',
    '',
  );

  for (const file of run.files) {
    lines.push('### `' + file.file + '`', '');
    const purpose = FILE_PURPOSES[file.file];
    if (purpose) lines.push('覆盖：' + purpose + '。', '');
    lines.push(
      '| 用例 | 断言 | 耗时 | 结果 |',
      '| --- | ---: | ---: | --- |',
    );
    for (const item of file.cases) {
      const name = item.className ? item.className + ' > ' + item.name : item.name;
      lines.push(
        '| ' + escapeCell(name) + ' | ' + item.assertions +
        ' | ' + formatDuration(item.timeMs) +
        ' | ' + (item.status === 'passed' ? '通过' : item.status === 'skipped' ? '跳过' : '失败') + ' |',
      );
    }
    lines.push('');
  }

  const failed = run.files.flatMap((file) =>
    file.cases.filter((item) => item.status === 'failed').map((item) => ({ file, item })),
  );
  lines.push('## 失败详情', '');
  if (failed.length === 0) {
    lines.push('无。', '');
  } else {
    for (const { file, item } of failed) {
      lines.push(
        '### `' + file.file + '` > ' + (item.className ? item.className + ' > ' : '') + item.name,
        '',
        '````text',
        item.failure || '测试失败，未提供错误信息。',
        '````',
        '',
      );
    }
  }

  if (typecheck.status === 'failed' && typecheck.output) {
    lines.push(
      '## 类型检查失败详情',
      '',
      '````text',
      typecheck.output,
      '````',
      '',
    );
  }

  lines.push(
    '## 复现方式',
    '',
    '```bash',
    TEST_COMMAND,
    'bun run typecheck',
    '```',
    '',
    '重新生成这份报告：',
    '',
    '```bash',
    'bun run test:report',
    '```',
    '',
    '从已有 JUnit 报告渲染，不重复运行测试：',
    '',
    '```bash',
    'bun run test:report -- --from-junit /tmp/train-transfer-junit.xml',
    '```',
    '',
    '## 说明',
    '',
    '- 模块耗时来自单次运行，主要用于发现慢测试，不作为性能基准。',
    '- 真实数据测试依赖 `data/base` 的当前版本；数据更新后，固定站点或时间窗断言可能需要同步调整。',
    '- `tests/golden/` 和 C# 黄金回归已移除，不再计入测试结果。',
    '',
  );
  return lines.join('\n');
}

export function writeReportFile(file: string, content: string): void {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const temp = file + '.tmp-' + process.pid + '-' + Date.now();
  try {
    fs.writeFileSync(temp, content.endsWith('\n') ? content : content + '\n', 'utf8');
    fs.renameSync(temp, file);
  } finally {
    if (fs.existsSync(temp)) fs.rmSync(temp, { force: true });
  }
}

async function capture(command: string[]): Promise<string> {
  const child = Bun.spawn(command, {
    cwd: REPO_ROOT,
    stdout: 'pipe',
    stderr: 'pipe',
  });
  const [stdout, stderr, code] = await Promise.all([
    new Response(child.stdout).text(),
    new Response(child.stderr).text(),
    child.exited,
  ]);
  if (code !== 0) throw new Error(command.join(' ') + ' 失败：' + stderr.trim());
  return stdout.trim();
}

async function collectMetadata(): Promise<ReportMetadata> {
  const timetable = path.join(REPO_ROOT, 'data/base/列车时刻表.txt');
  let dataVersion = '';
  let serviceDate = '';
  if (fs.existsSync(timetable)) {
    const header = readTimetableHeader(fs.readFileSync(timetable, 'utf8'));
    dataVersion = header.dataVersion;
    serviceDate = header.serviceDate;
  }
  return {
    generatedAt: new Date(),
    branch: await capture(['git', 'rev-parse', '--abbrev-ref', 'HEAD']),
    commit: await capture(['git', 'rev-parse', '--short', 'HEAD']),
    dirty: (await capture(['git', 'status', '--porcelain', '--untracked-files=normal'])).length > 0,
    bunVersion: Bun.version,
    platform: process.platform + ' ' + process.arch + ' / ' + os.release(),
    timezone: Intl.DateTimeFormat().resolvedOptions().timeZone || 'local',
    dataVersion,
    serviceDate,
  };
}

interface CliOptions {
  output: string;
  fromJunit: string;
  typecheck: boolean;
  help: boolean;
}

function parseOptions(argv: string[]): CliOptions {
  const options: CliOptions = {
    output: DEFAULT_OUTPUT,
    fromJunit: '',
    typecheck: true,
    help: false,
  };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === '--help' || arg === '-h') {
      options.help = true;
    } else if (arg === '--no-typecheck') {
      options.typecheck = false;
    } else if (arg === '--out' || arg === '--from-junit') {
      const value = argv[++i];
      if (!value) throw new Error(arg + ' 需要路径');
      if (arg === '--out') options.output = path.resolve(process.cwd(), value);
      else options.fromJunit = path.resolve(process.cwd(), value);
    } else {
      throw new Error('未知参数：' + arg);
    }
  }
  return options;
}

function usage(): string {
  return [
    '用法：bun run test:report [选项]',
    '',
    '运行核心/CLI/Web 测试和类型检查，生成 Markdown 测试报告。',
    '',
    '  --out <文件>          输出路径，默认 docs/test-report.md',
    '  --from-junit <文件>   读取已有 JUnit 报告，不重复运行测试',
    '  --no-typecheck        不运行 TypeScript 类型检查',
    '  -h, --help            显示帮助',
  ].join('\n');
}

async function main(): Promise<void> {
  const options = parseOptions(process.argv.slice(2));
  if (options.help) {
    process.stdout.write(usage() + '\n');
    return;
  }

  let tempDir = '';
  let junitPath = options.fromJunit;
  let testExitCode: number | null = null;
  try {
    if (!junitPath) {
      tempDir = fs.mkdtempSync(path.join(os.tmpdir(), 'train-transfer-report-'));
      junitPath = path.join(tempDir, 'junit.xml');
      const child = Bun.spawn(
        [
          process.execPath,
          'test',
          ...TEST_PATHS,
          '--reporter=junit',
          '--reporter-outfile=' + junitPath,
        ],
        { cwd: REPO_ROOT, stdout: 'inherit', stderr: 'inherit' },
      );
      testExitCode = await child.exited;
    }
    if (!fs.existsSync(junitPath)) throw new Error('找不到 JUnit 报告：' + junitPath);

    const run = parseJunitReport(fs.readFileSync(junitPath, 'utf8'));
    let typecheck: TypecheckResult = {
      status: 'skipped',
      timeMs: 0,
      exitCode: null,
    };
    if (options.typecheck) {
      const startedAt = Date.now();
      const child = Bun.spawn([process.execPath, 'run', 'typecheck'], {
        cwd: REPO_ROOT,
        stdout: 'pipe',
        stderr: 'pipe',
      });
      const [stdout, stderr, exitCode] = await Promise.all([
        new Response(child.stdout).text(),
        new Response(child.stderr).text(),
        child.exited,
      ]);
      if (stdout) process.stdout.write(stdout);
      if (stderr) process.stderr.write(stderr);
      typecheck = {
        status: exitCode === 0 ? 'passed' : 'failed',
        timeMs: Date.now() - startedAt,
        exitCode,
        output: [stdout.trim(), stderr.trim()].filter((text) => text.length > 0).join('\n'),
      };
    }

    const metadata = await collectMetadata();
    const markdown = renderMarkdownReport(run, metadata, typecheck);
    writeReportFile(options.output, markdown);

    const passed = run.failures === 0 && typecheck.status !== 'failed' && (testExitCode ?? 0) === 0;
    process.stdout.write(
      '\n测试报告：' + options.output + '\n' +
      '结果：' + resultLabel(passed) + '（' +
      (run.tests - run.failures - run.skipped) + ' 通过 / ' +
      run.failures + ' 失败 / ' + run.skipped + ' 跳过）\n',
    );
    if (!passed) process.exitCode = 1;
  } finally {
    if (tempDir) fs.rmSync(tempDir, { recursive: true, force: true });
  }
}

if (import.meta.main) {
  main().catch((error: unknown) => {
    process.stderr.write('错误：' + (error instanceof Error ? error.message : String(error)) + '\n');
    process.exitCode = 1;
  });
}
