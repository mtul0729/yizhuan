/** 手机视口冒烟：确认窄屏无横向溢出，示例查询能出结果。 */
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import {
  APP_URL,
  WAIT_DATA,
  closeChrome,
  launchChrome,
  openPage,
} from './lib/cdp';

const chrome = await launchChrome({ windowSize: '390,844' });
let exitCode = 0;
try {
  const page = await openPage(chrome, APP_URL);
  await page.send('Emulation.setDeviceMetricsOverride', {
    width: 390,
    height: 844,
    deviceScaleFactor: 2,
    mobile: true,
  });
  await page.send('Emulation.setTouchEmulationEnabled', { enabled: true });
  await page.send('Page.reload');
  await page.waitFor(WAIT_DATA, 90_000);

  const layout = await page.evaluate(`({
    viewport: window.innerWidth,
    scrollWidth: document.documentElement.scrollWidth,
  })`);

  await page.clickText('示例');
  await page.waitFor("document.querySelectorAll('.result-card').length > 0");
  const plans = await page.evaluate("document.querySelectorAll('.result-card').length");
  await page.screenshot(join(tmpdir(), 'train-mobile.png'));

  const overflow = layout.scrollWidth > layout.viewport + 1;
  console.log(
    JSON.stringify({ layout, overflow, plans, pageErrors: page.problems }, null, 2),
  );
  if (overflow || plans === 0 || page.problems.length > 0) exitCode = 1;
} catch (error) {
  console.error(error);
  exitCode = 1;
} finally {
  await closeChrome(chrome);
}
process.exit(exitCode);
