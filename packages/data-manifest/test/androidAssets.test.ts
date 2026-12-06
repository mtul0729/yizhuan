import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { BUNDLED_DATA_FILES, DATA_MANIFEST_FILE } from '../src/dataFiles';

const gradleFile = path.join(
  import.meta.dir,
  '..',
  '..',
  'android',
  'app',
  'build.gradle.kts',
);

describe('Android assets 白名单', () => {
  test('只暂存 bundled 角色中的真实数据文件', () => {
    const source = readFileSync(gradleFile, 'utf8');
    const block = source.match(/val requiredDataFiles = listOf\(([\s\S]*?)\)/);
    expect(block).not.toBeNull();
    const names = [...(block?.[1] ?? '').matchAll(/"([^"]+)"/g)].map(
      (row) => row[1],
    );
    expect(names).toEqual(
      BUNDLED_DATA_FILES.filter((name) => name !== DATA_MANIFEST_FILE),
    );
  });

  test('数据清单可选，运行态数据库默认排除', () => {
    const source = readFileSync(gradleFile, 'utf8');
    expect(source).toContain(
      `optionalDataFiles = listOf("${DATA_MANIFEST_FILE}")`,
    );
    expect(source).toContain('if (includeRuntimeDb.get())');
    expect(source).toContain('include("snapshots.db")');
  });
});
