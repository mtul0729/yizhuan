/**
 * 浏览器冒烟的小工具：启动 headless Chrome、连 CDP、等待条件。
 * 不依赖 Playwright，也不下载额外浏览器；只用系统 Chrome 的最小 CDP 封装。
 */
import { existsSync } from 'node:fs';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

export const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

export class Cdp {
  private pending = new Map<number, (value: any) => void>();
  private nextId = 0;
  readonly problems: string[] = [];

  constructor(private readonly ws: WebSocket) {
    ws.addEventListener('message', (event) => {
      const message = JSON.parse(String(event.data));
      if (message.id) {
        this.pending.get(message.id)?.(message);
        this.pending.delete(message.id);
        return;
      }
      if (message.method === 'Runtime.exceptionThrown') {
        this.problems.push(
          message.params.exceptionDetails?.exception?.description ??
            message.params.exceptionDetails?.text ??
            'exception',
        );
      }
      if (
        message.method === 'Runtime.consoleAPICalled' &&
        message.params.type === 'error'
      ) {
        this.problems.push(
          message.params.args
            .map((item: any) => item.value ?? item.description)
            .join(' '),
        );
      }
    });
  }

  open(): Promise<void> {
    return new Promise((resolve) => this.ws.addEventListener('open', () => resolve()));
  }

  send(method: string, params: Record<string, unknown> = {}): Promise<any> {
    return new Promise((resolve) => {
      const id = ++this.nextId;
      this.pending.set(id, resolve);
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }

  async evaluate(expression: string): Promise<any> {
    const result = await this.send('Runtime.evaluate', {
      expression,
      returnByValue: true,
      awaitPromise: true,
    });
    if (result.result?.exceptionDetails) {
      throw new Error(JSON.stringify(result.result.exceptionDetails));
    }
    return result.result?.result?.value;
  }

  async navigate(url: string): Promise<void> {
    await this.send('Page.navigate', { url });
  }

  async waitFor(expression: string, timeoutMs = 120_000): Promise<void> {
    const started = Date.now();
    while (Date.now() - started < timeoutMs) {
      try {
        if (await this.evaluate(expression)) return;
      } catch {
        // 页面正在导航时执行上下文会短暂消失，下一轮再试。
      }
      await sleep(200);
    }
    throw new Error(`等待超时：${expression}`);
  }

  async waitForSelector(selector: string, timeoutMs = 120_000): Promise<void> {
    await this.waitFor(`!!document.querySelector(${JSON.stringify(selector)})`, timeoutMs);
  }

  async text(selector: string): Promise<string> {
    return this.evaluate(
      `document.querySelector(${JSON.stringify(selector)})?.textContent ?? ''`,
    );
  }

  async count(selector: string): Promise<number> {
    return this.evaluate(`document.querySelectorAll(${JSON.stringify(selector)}).length`);
  }

  async value(selector: string): Promise<string> {
    return this.evaluate(
      `document.querySelector(${JSON.stringify(selector)})?.value ?? ''`,
    );
  }

  async click(selector: string): Promise<void> {
    const clicked = await this.evaluate(`(() => {
      const node = document.querySelector(${JSON.stringify(selector)});
      if (!node) return false;
      node.click();
      return true;
    })()`);
    if (!clicked) throw new Error(`找不到元素：${selector}`);
  }

  async fill(selector: string, value: string): Promise<void> {
    const filled = await this.evaluate(`(() => {
      const node = document.querySelector(${JSON.stringify(selector)});
      if (!node) return false;
      node.focus();
      node.value = ${JSON.stringify(value)};
      node.dispatchEvent(new Event('input', { bubbles: true }));
      return true;
    })()`);
    if (!filled) throw new Error(`找不到输入框：${selector}`);
  }

  async clickText(text: string): Promise<void> {
    await this.evaluate(`(() => {
      const button = [...document.querySelectorAll('button')].find(
        (item) => item.textContent.trim() === ${JSON.stringify(text)},
      );
      if (!button) throw new Error('找不到按钮：' + ${JSON.stringify(text)});
      button.click();
      return true;
    })()`);
  }

  async screenshot(file: string): Promise<void> {
    const result = await this.send('Page.captureScreenshot', { format: 'png' });
    if (result.result?.data) {
      await Bun.write(file, Uint8Array.fromBase64(result.result.data));
    }
  }

  async setViewport(width: number, height: number): Promise<void> {
    await this.send('Emulation.setDeviceMetricsOverride', {
      width,
      height,
      deviceScaleFactor: 2,
      mobile: width < 600,
    });
  }
}

export interface ChromeHandle {
  process: ReturnType<typeof Bun.spawn>;
  wsUrl: string;
  profile: string;
}

export function chromeBinary(): string {
  const explicit = (process.env.CHROME_PATH || '').trim();
  if (explicit) return explicit;

  const candidates: string[] = [];
  if (process.platform === 'win32') {
    const roots = [
      process.env.PROGRAMFILES,
      process.env['PROGRAMFILES(X86)'],
      process.env.LOCALAPPDATA,
    ];
    for (const root of roots) {
      if (!root) continue;
      candidates.push(join(root, 'Google/Chrome/Application/chrome.exe'));
      candidates.push(join(root, 'Microsoft/Edge/Application/msedge.exe'));
    }
  } else if (process.platform === 'darwin') {
    candidates.push('/Applications/Google Chrome.app/Contents/MacOS/Google Chrome');
    candidates.push('/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge');
  } else {
    candidates.push('/run/current-system/sw/bin/google-chrome');
    for (const name of ['google-chrome', 'chromium', 'microsoft-edge']) {
      const found = Bun.which(name);
      if (found) candidates.push(found);
    }
  }

  const found = candidates.find((candidate) => existsSync(candidate));
  if (found) return found;
  if (process.platform === 'win32') {
    throw new Error(
      '未找到 Chrome 或 Edge。请安装 Chrome / Edge，或设置 CHROME_PATH 指向浏览器可执行文件。',
    );
  }
  return candidates[0];
}

export async function launchChrome(options: { windowSize?: string } = {}): Promise<ChromeHandle> {
  const windowSize = options.windowSize ?? '1440,1100';
  const profile = await mkdtemp(join(tmpdir(), 'train-transfer-chrome-'));
  const child = Bun.spawn(
    [
      chromeBinary(),
      '--headless=new',
      '--no-sandbox',
      '--disable-gpu',
      '--disable-dev-shm-usage',
      `--window-size=${windowSize}`,
      '--remote-debugging-port=0',
      `--user-data-dir=${profile}`,
      'about:blank',
    ],
    { stdout: 'pipe', stderr: 'pipe' },
  );

  const reader = child.stderr.getReader();
  const decoder = new TextDecoder();
  let buffer = '';
  const started = Date.now();
  while (Date.now() - started < 15_000) {
    const { value, done } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    const match = /DevTools listening on (ws:\/\/\S+)/.exec(buffer);
    if (match) {
      void (async () => {
        while (!(await reader.read()).done) {
          // 继续排空 stderr，避免 Chrome 写满管道。
        }
      })();
      return { process: child, wsUrl: match[1]!, profile };
    }
  }
  child.kill();
  throw new Error(`Chrome 没有给出 DevTools 地址：${buffer.trim()}`);
}

export async function pageTarget(wsUrl: string, url: string): Promise<string> {
  const parsed = new URL(wsUrl);
  const endpoint = `http://${parsed.hostname}:${parsed.port}`;
  const response = await fetch(`${endpoint}/json/new?${encodeURIComponent(url)}`, {
    method: 'PUT',
  });
  if (!response.ok) throw new Error(`创建页面失败：${response.status}`);
  const target = (await response.json()) as { webSocketDebuggerUrl?: string };
  if (!target.webSocketDebuggerUrl) throw new Error('页面没有 WebSocket 地址');
  return target.webSocketDebuggerUrl;
}

export async function openPage(
  chrome: ChromeHandle,
  url: string,
): Promise<Cdp> {
  const ws = new WebSocket(await pageTarget(chrome.wsUrl, url));
  const page = new Cdp(ws);
  await page.open();
  await page.send('Page.enable');
  await page.send('Runtime.enable');
  return page;
}

export async function closeChrome(chrome: ChromeHandle | null): Promise<void> {
  chrome?.process.kill();
  if (chrome) await rm(chrome.profile, { recursive: true, force: true });
}

export const APP_URL = process.env.APP_URL || 'http://127.0.0.1:8766/';

export const WAIT_DATA =
  "document.body.innerText.includes('数据版本') && /数据版本 \\d{8}/.test(document.body.innerText)";
