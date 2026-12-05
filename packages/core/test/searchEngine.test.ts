import { describe, expect, it } from 'bun:test';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { SearchEngine } from '../src/index';
import { NodeBridge } from './nodeBridge';

const here = path.dirname(fileURLToPath(import.meta.url));
const dataDir = path.resolve(here, '../../../data/base');

class CountingBridge extends NodeBridge {
  timetableReads = 0;
  manualStopReads = 0;

  async readText(filePath: string): Promise<string> {
    if (filePath.endsWith('列车时刻表.txt')) this.timetableReads++;
    if (filePath.endsWith('手动停靠站.txt')) this.manualStopReads++;
    return super.readText(filePath);
  }
}

describe('搜索会话独占时刻表', () => {
  it('初始化与刷新各只加载一次，并同步换代派生对象', async () => {
    const bridge = new CountingBridge();
    const engine = new SearchEngine();

    await engine.init(bridge, dataDir);
    expect(bridge.timetableReads).toBe(1);
    expect(bridge.manualStopReads).toBe(1);

    const data = engine.getData();
    expect(engine.getStationNames().length).toBe(data.stations.length);
    expect(engine.getManualStops().length).toBeGreaterThan(0);

    await engine.reload();
    expect(bridge.timetableReads).toBe(2);
    expect(bridge.manualStopReads).toBe(2);
    expect(engine.getData()).not.toBe(data);
  });
});
