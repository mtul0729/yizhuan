import { describe, expect, it } from 'bun:test';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { HubRecommender, TimetableLoader } from '../src/index';
import { NodeBridge } from './nodeBridge';

const here = path.dirname(fileURLToPath(import.meta.url));
const dataDir = path.resolve(here, '../../../data/base');

describe('中转枢纽推荐', () => {
  it('北京南 → 上海虹桥：给出两端直达的枢纽并按车程排序', async () => {
    const data = await TimetableLoader.loadAll(new NodeBridge(), dataDir);
    const from = data.findStation('北京南');
    const to = data.findStation('上海虹桥');
    expect(from).toBeGreaterThanOrEqual(0);
    expect(to).toBeGreaterThanOrEqual(0);

    const hubs = new HubRecommender(data).recommend(from, to, { limit: 20 });
    expect(hubs.length).toBeGreaterThan(0);
    expect(hubs.some((hub) => hub.station === '南京南')).toBe(true);
    expect(hubs.some((hub) => hub.station === '济南西')).toBe(true);

    for (let i = 0; i < hubs.length; i++) {
      const hub = hubs[i];
      expect(hub.prevMinutes).toBeGreaterThan(0);
      expect(hub.nextMinutes).toBeGreaterThan(0);
      expect(hub.prevTrains).toBeGreaterThan(0);
      expect(hub.nextTrains).toBeGreaterThan(0);
      expect(hub.totalMinutes).toBe(hub.prevMinutes + hub.nextMinutes);
      expect(hub.stationId).not.toBe(from);
      expect(hub.stationId).not.toBe(to);
      if (i > 0) expect(hub.totalMinutes).toBeGreaterThanOrEqual(hubs[i - 1].totalMinutes);
    }
  });

  it('limit 生效，且不把起终点的同城站当作枢纽', async () => {
    const data = await TimetableLoader.loadAll(new NodeBridge(), dataDir);
    const from = data.findStation('北京南');
    const to = data.findStation('上海虹桥');
    const hubs = new HubRecommender(data).recommend(from, to, { limit: 3 });
    expect(hubs.length).toBe(3);
    expect(hubs.some((hub) => hub.station === '北京南' || hub.station === '北京')).toBe(false);
    expect(hubs.some((hub) => hub.station === '上海虹桥' || hub.station === '上海')).toBe(false);
  });

  it('车站不存在或起终点相同返回空列表', async () => {
    const data = await TimetableLoader.loadAll(new NodeBridge(), dataDir);
    const from = data.findStation('北京南');
    expect(new HubRecommender(data).recommend(-1, from)).toEqual([]);
    expect(new HubRecommender(data).recommend(from, from)).toEqual([]);
  });
});
