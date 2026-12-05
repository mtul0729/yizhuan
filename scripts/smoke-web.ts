/**
 * 浏览器冒烟：加载页面 → 等待内置数据解析完成 → 点“示例” → 断言出方案。
 * 用系统 Chrome + CDP，不下载额外浏览器。
 */
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import {
  APP_URL,
  WAIT_DATA,
  closeChrome,
  launchChrome,
  openPage,
} from './lib/cdp';

const chrome = await launchChrome();
let exitCode = 0;
try {
  const startedAt = Date.now();
  const page = await openPage(chrome, APP_URL);
  await page.waitFor(WAIT_DATA, 90_000);
  const readyMs = Date.now() - startedAt;

  const clickAt = Date.now();
  await page.clickText('示例');
  await page.waitFor("document.querySelectorAll('.result-card').length > 0");
  const searchMs = Date.now() - clickAt;

  const plans = await page.evaluate("document.querySelectorAll('.result-card').length");
  const stats = await page.evaluate(
    "document.querySelector('.result-head span')?.textContent || ''",
  );
  await page.screenshot(join(tmpdir(), 'train-smoke.png'));

  console.log(
    JSON.stringify(
      { readyMs, searchMs, plans, stats, pageErrors: page.problems },
      null,
      2,
    ),
  );
  if (plans === 0 || page.problems.length > 0) exitCode = 1;
} catch (error) {
  console.error(error);
  exitCode = 1;
} finally {
  await closeChrome(chrome);
}
process.exit(exitCode);
