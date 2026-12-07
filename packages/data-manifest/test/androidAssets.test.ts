import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import {
  DATA_MANIFEST_FILE,
  PUBLIC_DATA_FILES,
  SOURCE_REQUIRED_DATA_FILES,
} from '../src/dataFiles';

const gradleFile = path.join(
  import.meta.dir,
  '..',
  '..',
  'android',
  'app',
  'build.gradle.kts',
);

describe('Android assets 白名单', () => {
  test('公开构建只暂存 public 文件，上游派生文件单独列出', () => {
    const source = readFileSync(gradleFile, 'utf8');
    const publicBlock = source.match(/val publicDataFiles = listOf\(([\s\S]*?)\)/);
    expect(publicBlock).not.toBeNull();
    const publicNames = [...(publicBlock?.[1] ?? '').matchAll(/"([^"]+)"/g)].map(
      (row) => row[1],
    );
    expect(publicNames).toEqual(
      PUBLIC_DATA_FILES.filter((name) => name !== DATA_MANIFEST_FILE),
    );

    const sourceBlock = source.match(
      /val sourceRequiredDataFiles = listOf\(([\s\S]*?)\)/,
    );
    expect(sourceBlock).not.toBeNull();
    const sourceNames = [...(sourceBlock?.[1] ?? '').matchAll(/"([^"]+)"/g)].map(
      (row) => row[1],
    );
    expect(sourceNames).toEqual([...SOURCE_REQUIRED_DATA_FILES]);
  });

  test('数据清单可选，运行态数据库默认排除', () => {
    const source = readFileSync(gradleFile, 'utf8');
    expect(source).toContain(
      `optionalDataFiles = listOf("${DATA_MANIFEST_FILE}", "车站补充.txt", "车站排除.txt")`,
    );
    expect(source).toContain('if (includeRuntimeDb.get())');
    expect(source).toContain('include("snapshots.db")');
    expect(source).toContain('if (includeSourceRequiredData.get())');
  });
});
