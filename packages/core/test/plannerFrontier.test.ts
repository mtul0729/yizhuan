/** 轮次前沿编码：被支配剪枝隐藏的前驱也要恢复，坏环直接拒绝。 */
import { describe, expect, it } from 'bun:test';
import { decodeFrontier, decodeFrontierState, encodeFrontier } from '../src/plannerFrontier';
import { Label, type Rounds } from '../src/plannerLabel';

function visibleWithHiddenPred(): Rounds {
  const hidden = new Label();
  hidden.arr = 480;
  hidden.firstDep = 480;
  hidden.trips = 0;
  hidden.fromStart = true;

  const visible = new Label();
  visible.arr = 540;
  visible.firstDep = 480;
  visible.trips = 1;
  visible.trainId = 0;
  visible.boardIdx = 0;
  visible.alightIdx = 1;
  visible.pred = hidden;

  return [[[visible]]];
}

describe('轮次前沿编码', () => {
  it('隐藏前驱随可见标签一起写入，并能在恢复后回溯', () => {
    const text = encodeFrontier(visibleWithHiddenPred());
    expect(text).not.toBeNull();
    const payload = JSON.parse(text as string) as { labels: unknown[] };
    expect(payload.labels).toHaveLength(2);

    const restored = decodeFrontier(text as string, 1, 1);
    expect(restored).not.toBeNull();
    const visible = restored?.[0][0]?.[0];
    expect(visible?.arr).toBe(540);
    expect(visible?.pred?.arr).toBe(480);
    expect(visible?.pred?.fromStart).toBe(true);
  });

  it('前驱成环的坏数据被拒绝', () => {
    const text = encodeFrontier(visibleWithHiddenPred()) as string;
    const payload = JSON.parse(text) as {
      labels: Array<Array<number | null>>;
    };
    payload.labels[0][13] = 0;
    expect(decodeFrontier(JSON.stringify(payload), 1, 1)).toBeNull();
  });

  it('同时恢复中间前沿与终点候选', () => {
    const rounds = visibleWithHiddenPred();
    const terminal = new Label();
    terminal.arr = 600;
    terminal.firstDep = 480;
    terminal.trips = 1;
    terminal.trainId = 0;
    terminal.boardIdx = 0;
    terminal.alightIdx = 1;
    terminal.pred = rounds[0][0]?.[0] ?? null;
    const terminalRounds: Rounds = [[[terminal]]];

    const text = encodeFrontier(rounds, terminalRounds);
    expect(text).not.toBeNull();
    const restored = decodeFrontierState(text as string, 1, 1);
    expect(restored).not.toBeNull();
    expect(restored?.rounds[0][0]?.[0]?.arr).toBe(540);
    expect(restored?.terminal[0][0]?.[0]?.arr).toBe(600);
    expect(restored?.terminal[0][0]?.[0]?.pred?.arr).toBe(540);
  });

  it('旧载荷没有终点候选时回退到中间前沿', () => {
    const text = encodeFrontier(visibleWithHiddenPred()) as string;
    const restored = decodeFrontierState(text, 1, 1);
    expect(restored?.terminal[0][0]?.[0]?.arr).toBe(540);
  });
});
