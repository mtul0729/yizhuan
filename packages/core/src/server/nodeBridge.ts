/**
 * 服务端 PlatformBridge：CLI 与 Web 服务端共用的 Node/Bun 适配器。
 * 只允许从 `@yizhuan/core/server` 引入，不进入浏览器产物。
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { isUtf8 } from 'node:buffer';
import type {
  Capabilities,
  HttpRequest,
  HttpResponse,
  LuLuTongSource,
  PlatformBridge,
} from '../bridge';

export interface NodeBridgePaths {
  root?: string;
  dataDir?: string;
  cacheDir?: string;
  backupDir?: string;
}

export class NodeBridge implements PlatformBridge {
  capabilities: Capabilities = {
    canNetwork: true,
    canOpenFolder: false,
    canImportFile: false,
    platform: 'node',
  };
  lulutongSource?: LuLuTongSource;

  private readonly paths: {
    root: string;
    dataDir: string;
    cacheDir: string;
    backupDir: string;
  };

  private readonly store = new Map<string, string>();

  constructor(paths: NodeBridgePaths = {}) {
    this.paths = {
      root: paths.root || process.cwd(),
      dataDir: paths.dataDir || process.cwd(),
      cacheDir: paths.cacheDir || path.join(process.cwd(), '.cache'),
      backupDir: paths.backupDir || path.join(process.cwd(), '备份'),
    };
    const versionUrl = process.env.YIZHUAN_LULUTONG_VERSION_URL?.trim() || '';
    const dataUrls = (process.env.YIZHUAN_LULUTONG_DATA_URLS || '')
      .split(',')
      .map((url) => url.trim())
      .filter((url) => url.length > 0);
    if (versionUrl) this.lulutongSource = { versionUrl, dataUrls };
  }

  async getPaths(): Promise<typeof this.paths> {
    return { ...this.paths };
  }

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
    if (isUtf8(buf)) return buf.toString('utf8');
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

  async readBytes(filePath: string): Promise<Uint8Array> {
    return new Uint8Array(fs.readFileSync(filePath));
  }

  async writeBytes(filePath: string, bytes: Uint8Array): Promise<void> {
    fs.mkdirSync(path.dirname(filePath), { recursive: true });
    fs.writeFileSync(filePath, Buffer.from(bytes));
  }

  async listDir(dirPath: string): Promise<string[]> {
    if (!fs.existsSync(dirPath)) return [];
    return fs.readdirSync(dirPath).map((name) => path.basename(name));
  }

  async exists(filePath: string): Promise<boolean> {
    return fs.existsSync(filePath);
  }

  async makeDir(dirPath: string): Promise<void> {
    fs.mkdirSync(dirPath, { recursive: true });
  }

  async copyFile(src: string, dest: string): Promise<void> {
    fs.mkdirSync(path.dirname(dest), { recursive: true });
    fs.copyFileSync(src, dest);
  }

  async removePath(target: string): Promise<void> {
    fs.rmSync(target, { recursive: true, force: true });
  }

  async http(req: HttpRequest): Promise<HttpResponse> {
    try {
      const response = await fetch(req.url, {
        method: req.method || 'GET',
        headers: req.headers || {},
        body: req.method && req.method.toUpperCase() !== 'GET' ? req.body : undefined,
        signal: AbortSignal.timeout(req.timeoutMs > 0 ? req.timeoutMs : 9000),
      });
      return { ok: response.ok, status: response.status, text: await response.text() };
    } catch (error) {
      return { ok: false, status: 0, text: error instanceof Error ? error.message : String(error) };
    }
  }

  async download(url: string, dest: string): Promise<void> {
    const response = await fetch(url, { redirect: 'follow' });
    if (!response.ok) throw new Error('下载失败：HTTP ' + response.status);
    await this.writeBytes(dest, new Uint8Array(await response.arrayBuffer()));
  }

  async unzip(zip: string, dest: string): Promise<void> {
    fs.mkdirSync(dest, { recursive: true });
    const result = spawnSync('unzip', ['-o', '-q', zip, '-d', dest], { encoding: 'utf8' });
    if (result.error) throw new Error('解压失败，需要 PATH 中有 unzip：' + result.error.message);
    if (result.status !== 0) {
      throw new Error('解压失败：' + (result.stderr || 'unzip 退出码 ' + result.status));
    }
  }

  async openFolder(): Promise<void> {
    throw new Error('命令行不支持打开文件夹');
  }

  async clipboard(): Promise<void> {
    throw new Error('命令行不支持剪贴板');
  }

  async storeGet(key: string): Promise<string> {
    return this.store.get(key) || '';
  }

  async storeSet(key: string, value: string): Promise<void> {
    this.store.set(key, value);
  }

  async sleep(ms: number): Promise<void> {
    await new Promise((resolve) => setTimeout(resolve, ms));
  }
}
