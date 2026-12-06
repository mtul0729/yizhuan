/** 仅供测试/脚本使用的 Node PlatformBridge 适配器（不属于核心源码）。 */
import fs from 'node:fs';
import path from 'node:path';
import type { PlatformBridge } from '../src/bridge';

export class NodeBridge implements PlatformBridge {
  async readText(filePath: string): Promise<string> {
    const buf = fs.readFileSync(filePath);
    if (buf.length >= 3 && buf[0] === 0xef && buf[1] === 0xbb && buf[2] === 0xbf) {
      return buf.toString('utf8', 3);
    }
    if (buf.length >= 2 && buf[0] === 0xff && buf[1] === 0xfe) return buf.toString('utf16le', 2);
    if (buf.length >= 2 && buf[0] === 0xfe && buf[1] === 0xff) {
      const swapped = Buffer.from(buf);
      for (let i = 0; i < swapped.length - 1; i += 2) {
        const b = swapped[i];
        swapped[i] = swapped[i + 1];
        swapped[i + 1] = b;
      }
      return swapped.toString('utf16le', 2);
    }
    // 严格 UTF-8 校验，失败按 GBK 解码
    if (isValidUtf8(buf)) return buf.toString('utf8');
    try {
      return new TextDecoder('gbk').decode(buf);
    } catch (_error) {
      return buf.toString('utf8');
    }
  }

  async writeText(filePath: string, text: string, bom: boolean = false): Promise<void> {
    fs.mkdirSync(path.dirname(filePath), { recursive: true });
    fs.writeFileSync(filePath, (bom ? '\uFEFF' : '') + text, 'utf8');
  }

  async exists(filePath: string): Promise<boolean> {
    return fs.existsSync(filePath);
  }
}

function isValidUtf8(buf: Buffer): boolean {
  let i = 0;
  while (i < buf.length) {
    const b = buf[i];
    if (b < 0x80) {
      i++;
      continue;
    }
    let need = 0;
    let min = 0;
    if ((b & 0xe0) === 0xc0) {
      need = 1;
      min = 0x80;
    } else if ((b & 0xf0) === 0xe0) {
      need = 2;
      min = 0x800;
    } else if ((b & 0xf8) === 0xf0) {
      need = 3;
      min = 0x10000;
    } else {
      return false;
    }
    if (i + need >= buf.length) return false;
    let cp = b & (0x7f >> (need + 1));
    for (let k = 1; k <= need; k++) {
      const c = buf[i + k];
      if ((c & 0xc0) !== 0x80) return false;
      cp = (cp << 6) | (c & 0x3f);
    }
    if (cp < min || cp > 0x10ffff || (cp >= 0xd800 && cp <= 0xdfff)) return false;
    i += need + 1;
  }
  return true;
}
