import type { PlatformBridge } from './bridge';
import { joinLines, joinPath } from './text';

/**
 * 路路通 plat.dat → 站台信息.txt。
 * 格式：4 字节条数；每条 = 4 字节车次索引 + 4 字节车站索引 + 1 字节长度 + UTF-8 站台号。
 */
export class PlatformStore {
  static filePath(dataDir: string): string {
    return joinPath(dataDir, '站台信息.txt');
  }

  private static readBe32(b: Uint8Array, offset: number): number {
    return ((b[offset] << 24) | (b[offset + 1] << 16) | (b[offset + 2] << 8) | b[offset + 3]) | 0;
  }

  /** 纯函数解析，便于单测与三端复用。返回可直接写入的文本行（含两行注释）。 */
  static parseBinary(b: Uint8Array, trainNames: string[], stationNames: string[]): string[] {
    const lines = [
      '# 站台信息由路路通 plat.dat 自动生成，一键更新会重建本文件。',
      '# 格式：车次<Tab>站名<Tab>站台号（同一趟车的双编号会分别写入）',
    ];
    if (!b || b.length < 4 || !trainNames || !stationNames) return lines;
    const count = PlatformStore.readBe32(b, 0);
    let offset = 4;
    for (let i = 0; i < count; i++) {
      if (offset + 9 > b.length) break;
      const trainIdx = PlatformStore.readBe32(b, offset);
      const stationIdx = PlatformStore.readBe32(b, offset + 4);
      const len = b[offset + 8];
      if (offset + 9 + len > b.length) break;
      // 站台号为 ASCII 数字/字母（极少含中文）；避免依赖宿主 TextDecoder。
      let platform = '';
      for (let p = offset + 9; p < offset + 9 + len; p++) platform += String.fromCharCode(b[p]);
      platform = platform.trim();
      offset += 9 + len;
      if (trainIdx < 0 || trainIdx >= trainNames.length) continue;
      if (stationIdx < 0 || stationIdx >= stationNames.length) continue;
      if (!platform || platform.length > 20) continue;
      const parts = trainNames[trainIdx].split('/');
      for (let k = 0; k < parts.length; k++) {
        const code = parts[k].trim().toUpperCase();
        if (!code) continue;
        lines.push(code + '\t' + stationNames[stationIdx] + '\t' + platform);
      }
    }
    return lines;
  }

  /** 从路路通 runtime 目录导出站台信息；返回写入的数据行数。 */
  static async exportFromRuntime(
    bridge: PlatformBridge,
    runtimeDir: string,
    dataDir: string,
    trainNames: string[],
    stationNames: string[],
  ): Promise<number> {
    const path = joinPath(runtimeDir, 'plat.dat');
    let bytes: Uint8Array;
    try {
      if (!(await bridge.exists(path))) return 0;
      bytes = await bridge.readBytes(path);
    } catch (_error) {
      return 0;
    }
    const lines = PlatformStore.parseBinary(bytes, trainNames, stationNames);
    if (lines.length <= 2) return 0;
    try {
      await bridge.writeText(PlatformStore.filePath(dataDir), joinLines(lines), false);
    } catch (_error) {
      return 0;
    }
    return lines.length - 2;
  }
}
