import { afterEach, describe, expect, it } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import {
  formatDuration,
  parseJunitReport,
  renderMarkdownReport,
  writeReportFile,
  type ReportMetadata,
  type TypecheckResult,
} from '../src/testReport';

const sample = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites tests="3" assertions="12" failures="1" skipped="1" time="0.6">
  <testsuite name="packages/core/test/arrivalFilter.test.ts" file="packages/core/test/arrivalFilter.test.ts" tests="1" assertions="8" failures="0" skipped="0" time="0.1">
    <testcase name="筛选时间窗" classname="到达时间上限筛选" time="0.1" assertions="8" />
  </testsuite>
  <testsuite name="packages/cli/test/dataCheck.test.ts" file="packages/cli/test/dataCheck.test.ts" tests="2" assertions="4" failures="1" skipped="1" time="0.5">
    <testsuite name="data-check" tests="2" assertions="4" failures="1" skipped="1" time="0.5">
      <testcase name="拒绝坏 | 文件" classname="data-check" time="0.4" assertions="3">
        <failure message="boom">stack line</failure>
      </testcase>
      <testcase name="跳过可选检查" classname="data-check" time="0.1" assertions="1">
        <skipped />
      </testcase>
    </testsuite>
  </testsuite>
</testsuites>`;

const dirs: string[] = [];

afterEach(() => {
  while (dirs.length > 0) rmSync(dirs.pop() as string, { recursive: true, force: true });
});

const metadata: ReportMetadata = {
  generatedAt: new Date('2026-11-29T14:16:50Z'),
  branch: 'main',
  commit: '5997fbe',
  dirty: false,
  bunVersion: '1.4.4',
  platform: 'linux x64',
  timezone: 'Asia/Shanghai',
  dataVersion: '20261127',
  serviceDate: '2026/11/26',
};

describe('测试报告生成器', () => {
  it('解析 JUnit 的单元素和多元素结构', () => {
    const run = parseJunitReport(sample);
    expect(run.tests).toBe(3);
    expect(run.assertions).toBe(12);
    expect(run.failures).toBe(1);
    expect(run.skipped).toBe(1);
    expect(run.files.map((file) => file.file)).toEqual([
      'packages/core/test/arrivalFilter.test.ts',
      'packages/cli/test/dataCheck.test.ts',
    ]);
    expect(run.files[1].cases[0].failure).toContain('boom');
    expect(run.files[1].cases[0].failure).toContain('stack line');
    expect(run.files[1].cases[1].status).toBe('skipped');
  });

  it('渲染人类可读的 Markdown 和失败详情', () => {
    const run = parseJunitReport(sample);
    const typecheck: TypecheckResult = { status: 'skipped', timeMs: 0, exitCode: null };
    const markdown = renderMarkdownReport(run, metadata, typecheck);

    expect(markdown).toContain('# 测试报告');
    expect(markdown).toContain('**失败**');
    expect(markdown).toContain('3 个用例');
    expect(markdown).toContain('数据版本 | 20261127');
    expect(markdown).toContain('工作区 | 干净');
    expect(markdown).toContain('拒绝坏 \\| 文件');
    expect(markdown).toContain('类型检查 | 未执行');
    expect(markdown).toContain('本次 JUnit 报告未包含真实查询矩阵');
    expect(markdown).toContain('## 失败详情');
    expect(markdown).toContain('boom');

    const withMatrix = {
      ...run,
      files: [
        ...run.files,
        { ...run.files[0], file: 'packages/cli/test/searchMatrix.test.ts' },
      ],
    };
    expect(renderMarkdownReport(withMatrix, metadata, typecheck))
      .toContain('真实查询用例使用仓库内 `data/base` 的时刻表数据');
  });

  it('按秒和毫秒格式化耗时', () => {
    expect(formatDuration(0.5)).toBe('0.500 ms');
    expect(formatDuration(25.4)).toBe('25 ms');
    expect(formatDuration(1500)).toBe('1.50 s');
  });

  it('把类型检查失败输出写入报告', () => {
    const run = parseJunitReport(sample);
    const markdown = renderMarkdownReport(run, metadata, {
      status: 'failed',
      timeMs: 30,
      exitCode: 1,
      output: 'TS2322: type mismatch',
    });
    expect(markdown).toContain('## 类型检查失败详情');
    expect(markdown).toContain('TS2322: type mismatch');
  });

  it('原子写入报告文件并保证结尾换行', () => {
    const dir = mkdtempSync(path.join(tmpdir(), 'train-transfer-report-test-'));
    dirs.push(dir);
    const output = path.join(dir, 'nested/report.md');
    writeReportFile(output, '# report');
    expect(readFileSync(output, 'utf8')).toBe('# report\n');
  });
});
