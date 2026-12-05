/**
 * Web 浏览器验收：临时数据目录 + 临时缓存 + 自起服务 + headless Chrome。
 *
 *   bun run accept:web [--out DIR] [--port 8793] [--keep]
 *   bun run accept:web --url http://127.0.0.1:5173/
 *
 * 默认不碰正式数据、设置和缓存；截图与通过项落在 --out。
 * 覆盖城市出发候选、同城勾选、搜索、设置回读、刷新持久化和手机视口。
 */
import { cp, mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

import { buildWeb, defaultDataDir, repoRoot } from '../packages/ui-web/scripts/build';
import {
  Cdp,
  closeChrome,
  launchChrome,
  pageTarget,
  sleep,
  type ChromeHandle,
} from './lib/cdp';

const args = Bun.argv.slice(2);
function arg(name: string, fallback = ''): string {
  const index = args.indexOf(name);
  return index >= 0 && args[index + 1] ? args[index + 1]! : fallback;
}

const port = Number(arg('--port', process.env.TRAIN_ACCEPT_PORT || '8793'));
const explicitUrl = arg('--url').replace(/\/$/, '');
const base = explicitUrl || `http://127.0.0.1:${port}`;
const stamp = new Date().toISOString().replace(/[:.]/g, '-').slice(0, 19);
const outDir = resolve(
  arg('--out', join(tmpdir(), 'train-transfer-acceptance', stamp)),
);
const keep = args.includes('--keep');
const failures: string[] = [];
const passed: string[] = [];

function check(ok: boolean, label: string, detail = ''): void {
  if (ok) passed.push(label);
  else failures.push(`${label}${detail ? ` :: ${detail}` : ''}`);
}

async function runCommand(command: string[], cwd: string): Promise<void> {
  const child = Bun.spawn(command, {
    cwd,
    stdout: 'inherit',
    stderr: 'inherit',
  });
  const code = await child.exited;
  if (code !== 0) throw new Error(`${command.join(' ')} 退出码 ${code}`);
}

async function waitForHealth(): Promise<void> {
  const started = Date.now();
  while (Date.now() - started < 20_000) {
    try {
      const response = await fetch(`${base}/api/meta`);
      if (response.ok) return;
    } catch {
      // 服务还没起来
    }
    await sleep(150);
  }
  throw new Error(`服务 ${base} 没有在 20 秒内就绪`);
}

let chrome: ChromeHandle | null = null;
let cdp: Cdp;
let shotNo = 0;
let workDir = '';
let server: ReturnType<typeof Bun.spawn> | null = null;

async function shot(name: string): Promise<string> {
  const file = join(outDir, `${String(++shotNo).padStart(2, '0')}-${name}.png`);
  await cdp.screenshot(file);
  return file;
}

async function selectStationCandidate(label: string): Promise<boolean> {
  return cdp.evaluate(`(() => {
    const node = [...document.querySelectorAll('.station-pop .station-item')]
      .find((item) => item.textContent === ${JSON.stringify(label)});
    if (!node) return false;
    node.click();
    return true;
  })()`);
}

async function waitForReady(): Promise<void> {
  await cdp.waitFor(
    "window.__trainSmoke && document.body.innerText.includes('数据版本')",
    90_000,
  );
}

async function audit(): Promise<void> {
  await cdp.navigate(`${base}/`);
  await waitForReady();
  await shot('loaded');

  const info = await cdp.evaluate('window.__trainSmoke.info()');
  check(Boolean(info?.dataInfo), '数据加载完成', JSON.stringify(info?.error ?? ''));
  const cities: Array<{ name: string; stations: string[] }> =
    info?.dataInfo?.cities ?? [];
  const shanghai = cities.find((city) => city.name === '上海');
  check(
    Boolean(shanghai) && shanghai!.stations.includes('上海虹桥'),
    '城市索引包含上海与上海虹桥',
    JSON.stringify(shanghai ?? null),
  );

  await cdp.fill('#station-from', '上海');
  await cdp.waitForSelector('.station-pop:not([hidden])', 10_000);
  const fromCandidates = await cdp.evaluate(`[
    ...document.querySelectorAll('.station-pop .station-item')
  ].map((node) => node.textContent)`);
  check(
    Array.isArray(fromCandidates) && fromCandidates.includes('上海（城市）'),
    '出发地候选出现城市',
    JSON.stringify(fromCandidates),
  );
  check(
    fromCandidates.includes('上海（车站）'),
    '同名车站与城市可区分',
    JSON.stringify(fromCandidates),
  );
  await shot('city-candidates');

  check(await selectStationCandidate('上海（城市）'), '选择上海城市候选');
  await cdp.waitFor(`document.querySelector('#station-from').value === '上海'`);
  const citySelected = await cdp.evaluate(`({
    value: document.querySelector('#station-from').value,
    sameCity: document.querySelector('.same-city-label input').checked,
  })`);
  check(citySelected.value === '上海', '输入框保留城市名', JSON.stringify(citySelected));
  check(citySelected.sameCity, '选择城市自动勾选同城站', JSON.stringify(citySelected));
  await shot('city-selected');

  await cdp.fill('#station-to', '北京');
  await cdp.waitForSelector('.station-pop:not([hidden])', 10_000);
  check(await selectStationCandidate('北京（车站）'), '选择北京目的站');
  await cdp.waitFor(`document.querySelector('#station-to').value === '北京'`);

  const changed = await cdp.evaluate(`(() => {
    const cell = [...document.querySelectorAll('.field-cell')].find(
      (node) => node.querySelector('.field-label')?.textContent === '最多中转',
    );
    const input = cell?.querySelector('input');
    if (!input) return false;
    input.value = '0';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    return true;
  })()`);
  check(changed, '设置直达查询');

  await cdp.clickText('搜索中转方案');
  await cdp.waitFor(
    `document.querySelectorAll('.result-card').length > 0 ||
      Boolean(document.querySelector('.notice-bar.is-error'))`,
    120_000,
  );
  await cdp.waitFor(
    `![...document.querySelectorAll('button')]
      .some((node) => node.textContent.includes('正在搜索'))`,
    120_000,
  );
  const result = await cdp.evaluate(`({
    cards: document.querySelectorAll('.result-card').length,
    error: document.querySelector('.notice-bar.is-error')?.textContent ?? '',
    first: document.querySelector('.result-card')?.innerText.slice(0, 240) ?? '',
  })`);
  check(result.cards > 0, '城市出发搜索返回方案', JSON.stringify(result));
  check(result.error === '', '搜索无错误提示', result.error);
  check(result.first.includes('上海'), '结果首条从上海出发', result.first);
  await shot('search-results');

  await cdp.fill('#station-from', '北京');
  await cdp.waitForSelector('.station-pop:not([hidden])', 10_000);
  check(await selectStationCandidate('北京（车站）'), '选择北京出发站');
  await cdp.fill('#station-to', '上海');
  await cdp.waitForSelector('.station-pop:not([hidden])', 10_000);
  check(await selectStationCandidate('上海（城市）'), '选择上海目的城市');
  await cdp.fill('input[aria-label="备选出发站或城市"]', '天津');
  await cdp.fill('input[aria-label="备选目的站或城市"]', '杭州');
  await cdp.clickText('搜索中转方案');
  await cdp.waitFor(
    `document.querySelectorAll('.result-card').length > 0 ||
      Boolean(document.querySelector('.notice-bar.is-error'))`,
    120_000,
  );
  await cdp.waitFor(
    `![...document.querySelectorAll('button')]
      .some((node) => node.textContent.includes('正在搜索'))`,
    120_000,
  );
  const candidateResult = await cdp.evaluate(`({
    cards: document.querySelectorAll('.result-card').length,
    error: document.querySelector('.notice-bar.is-error')?.textContent ?? '',
    first: document.querySelector('.result-card')?.innerText.slice(0, 240) ?? '',
  })`);
  check(candidateResult.cards > 0, '候选集合搜索返回方案', JSON.stringify(candidateResult));
  check(candidateResult.error === '', '候选集合搜索无错误提示', candidateResult.error);
  check(
    /北京|天津/.test(candidateResult.first) && /上海|杭州/.test(candidateResult.first),
    '候选集合结果标出实际上下车站',
    candidateResult.first,
  );
  await shot('candidate-results');

  await cdp.fill('#station-from', '上海');
  await cdp.waitForSelector('.station-pop:not([hidden])', 10_000);
  check(await selectStationCandidate('上海（城市）'), '恢复上海出发城市');
  await cdp.fill('#station-to', '北京');
  await cdp.waitForSelector('.station-pop:not([hidden])', 10_000);
  check(await selectStationCandidate('北京（车站）'), '恢复北京目的站');
  await cdp.fill('input[aria-label="备选出发站或城市"]', '');
  await cdp.fill('input[aria-label="备选目的站或城市"]', '');

  const compareToggle = await cdp.evaluate(`(() => {
    const label = [...document.querySelectorAll('.field-label.check')]
      .find((node) => node.textContent.includes('同时比较前后一天'));
    const box = label?.querySelector('input');
    if (!box) return false;
    box.click();
    return box.checked;
  })()`);
  check(compareToggle, '开启前后一天比较');
  await cdp.clickText('搜索中转方案');
  await cdp.waitFor(
    "document.querySelectorAll('.date-compare-tab').length === 3",
    180_000,
  );
  const dateTabs = await cdp.evaluate(`({
    count: document.querySelectorAll('.date-compare-tab').length,
    hasToday: [...document.querySelectorAll('.date-compare-tab')]
      .some((node) => node.textContent.includes('当天')),
  })`);
  check(dateTabs.count === 3, '显示三天日期切换条', JSON.stringify(dateTabs));
  check(dateTabs.hasToday, '日期切换条包含当天');
  await shot('date-compare');

  const narrowed = await cdp.evaluate(`(() => {
    const setField = (title, value) => {
      const cell = [...document.querySelectorAll('.field-cell')].find(
        (node) => node.querySelector('.field-label')?.textContent === title,
      );
      const input = cell?.querySelector('input');
      if (!input) return false;
      input.value = value;
      input.dispatchEvent(new Event('input', { bubbles: true }));
      return true;
    };
    return setField('最早出发', '03:00') && setField('最晚出发', '03:01');
  })()`);
  check(narrowed, '收窄出发时间窗口');
  await cdp.clickText('搜索中转方案');
  await cdp.waitFor("document.querySelectorAll('.empty-diagnosis li').length > 0", 180_000);
  const diagnoses = await cdp.evaluate(`({
    count: document.querySelectorAll('.empty-diagnosis li').length,
    text: document.querySelector('.empty-diagnosis')?.innerText ?? '',
  })`);
  check(diagnoses.count > 0, '0 结果时给出排查建议', JSON.stringify(diagnoses));
  check(diagnoses.text.includes('时间窗口'), '排查建议指出时间窗口过窄');
  await shot('empty-diagnosis');

  await sleep(600);
  const settings = await cdp.evaluate(
    "fetch('/api/settings').then((response) => response.text())",
  );
  check(String(settings).includes('FromCity=上海'), '设置写入 FromCity', String(settings));

  await cdp.navigate(`${base}/`);
  await waitForReady();
  const reloaded = await cdp.evaluate(`({
    value: document.querySelector('#station-from').value,
    sameCity: document.querySelector('.same-city-label input').checked,
    to: document.querySelector('#station-to').value,
  })`);
  check(reloaded.value === '上海', '刷新后仍显示城市', JSON.stringify(reloaded));
  check(reloaded.sameCity, '刷新后仍勾选同城站', JSON.stringify(reloaded));
  check(reloaded.to === '北京', '刷新后保留目的站', JSON.stringify(reloaded));
  await shot('reloaded');

  await cdp.setViewport(390, 844);
  await cdp.navigate(`${base}/`);
  await waitForReady();
  const layout = await cdp.evaluate(`({
    viewport: window.innerWidth,
    scrollWidth: document.documentElement.scrollWidth,
  })`);
  check(
    layout.scrollWidth <= layout.viewport + 1,
    '手机视口无横向溢出',
    JSON.stringify(layout),
  );
  await shot('mobile');

  for (const problem of cdp.problems) {
    failures.push(`console: ${problem.slice(0, 200)}`);
  }
}

try {
  await mkdir(outDir, { recursive: true });
  if (!explicitUrl) {
    workDir = await mkdtemp(join(tmpdir(), 'train-transfer-accept-'));
    const dataDir = join(workDir, 'data');
    const wwwDir = join(workDir, 'www');
    const cacheHome = join(workDir, 'cache');
    await cp(defaultDataDir, dataDir, { recursive: true });
    const runtimeDir = join(cacheHome, 'train-transfer/lulutong/runtime');
    await mkdir(runtimeDir, { recursive: true });
    await writeFile(
      join(runtimeDir, 'station_name.js'),
      "var station_names ='@bji|北京|BJP|beijing|bj|2|0357|北京|||" +
        '@bjn|北京南|VNP|beijingnan|bjn|3|0357|北京|||' +
        '@shh|上海|SHH|shanghai|sh|4|0712|上海|||' +
        '@aoh|上海虹桥|AOH|shanghaihongqiao|shhq|5|0712|上海|||' +
        "@shn|上海南|SNH|shanghainan|shn|6|0712|上海|||';",
    );
    await buildWeb({
      outDir: wwwDir,
      dataDir,
      minify: false,
      copyData: false,
      compress: false,
    });
    await runCommand(['cargo', 'build', '-p', 'train-service'], repoRoot);

    server = Bun.spawn(
      [
        join(
          repoRoot,
          'target/debug',
          process.platform === 'win32'
            ? 'train-transfer-server.exe'
            : 'train-transfer-server',
        ),
      ],
      {
        cwd: repoRoot,
        env: {
          ...process.env,
          TRAIN_WWW_DIR: wwwDir,
          TRAIN_DATA_DIR: dataDir,
          TRAIN_WEB_HOST: '127.0.0.1',
          TRAIN_WEB_PORT: String(port),
          XDG_CACHE_HOME: cacheHome,
          TRAIN_UPDATE_CACHE: join(cacheHome, 'train-transfer/lulutong'),
          TRAIN_DISCOVERY: '0',
          TRAIN_SNAPSHOT_WRITE: '0',
        },
        stdout: 'ignore',
        stderr: 'inherit',
      },
    );
    await waitForHealth();
  }

  chrome = await launchChrome({ windowSize: '1440,1000' });
  const target = await pageTarget(chrome.wsUrl, `${base}/`);
  cdp = new Cdp(new WebSocket(target));
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await audit();
} catch (error) {
  failures.push(`脚本失败：${(error as Error).message}`);
} finally {
  await closeChrome(chrome);
  server?.kill();
  if (keep) console.log(`临时目录：${workDir || '—'}`);
  else if (workDir) await rm(workDir, { recursive: true, force: true });
}

console.log(`通过 ${passed.length} 项；失败 ${failures.length} 项`);
console.log(`截图：${outDir}`);
for (const failure of failures) console.log(`- ${failure}`);
if (failures.length > 0) process.exitCode = 1;
