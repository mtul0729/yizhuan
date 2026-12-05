/**
 * 数据清单的平台读取入口；纯解析与文件清单由 data-manifest 包提供。
 */
import {
  DATA_MANIFEST_FILE,
  parseDataManifest,
  type DataManifest,
} from '@yizhuan/data-manifest/pure';
import type { PlatformBridge } from './bridge';
import { joinPath } from './text';

export * from '@yizhuan/data-manifest/pure';

export interface ManifestValidation {
  manifest: DataManifest | null;
  warnings: string[];
}

export async function loadDataManifest(
  bridge: PlatformBridge,
  dataDir: string,
): Promise<ManifestValidation> {
  const path = joinPath(dataDir, DATA_MANIFEST_FILE);
  if (!(await bridge.exists(path))) {
    return {
      manifest: null,
      warnings: ['未找到 ' + DATA_MANIFEST_FILE + '，已跳过数据一致性校验。'],
    };
  }
  const text = await bridge.readText(path);
  const manifest = parseDataManifest(text);
  const missing: string[] = [];
  for (let i = 0; i < manifest.files.length; i++) {
    const name = manifest.files[i].name;
    if (!(await bridge.exists(joinPath(dataDir, name)))) missing.push(name);
  }
  if (missing.length > 0) {
    throw new Error('数据清单引用的文件不存在：' + missing.join('、'));
  }
  return { manifest, warnings: [] };
}
