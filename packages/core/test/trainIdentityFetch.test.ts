/** 只按本次候选车次补 train_no：前缀合并、预算上限、不枚举全国。 */
import { describe, expect, it } from 'bun:test';
import type { HttpRequest, HttpResponse } from '../src/bridge';
import { ServiceCalendar } from '../src/serviceCalendar';
import { NodeBridge } from './nodeBridge';

class SearchBridge extends NodeBridge {
  calls: string[] = [];
  responses: Record<string, Array<{ station_train_code: string; train_no: string }>> = {};

  override async http(request: HttpRequest): Promise<HttpResponse> {
    const keyword = new URL(request.url).searchParams.get('keyword') || '';
    this.calls.push(keyword);
    return {
      ok: true,
      status: 200,
      text: JSON.stringify({ data: this.responses[keyword] || [] }),
    };
  }

  override async sleep(_ms: number): Promise<void> {
    // 测试不等待限流间隔
  }
}

function bridge(): SearchBridge {
  const value = new SearchBridge();
  value.capabilities = { ...value.capabilities, canNetwork: true };
  value.responses = {
    G1: [
      { station_train_code: 'G1', train_no: '24000000G10L' },
      { station_train_code: 'G10', train_no: '5l00000G1010' },
    ],
    G2: [{ station_train_code: 'G2', train_no: '24000000G20K' }],
  };
  return value;
}

describe('ServiceCalendar.fetchTrainNumbers', () => {
  it('按前缀合并请求，返回候选车次的 train_no', async () => {
    const fake = bridge();
    const found = await ServiceCalendar.fetchTrainNumbers(
      ['G1', 'G2', 'G10', 'G99'],
      new Date(2026, 11, 7),
      fake,
      { budget: 4 },
    );
    expect(Array.from(found.entries()).sort()).toEqual([
      ['G1', '24000000G10L'],
      ['G10', '5l00000G1010'],
      ['G2', '24000000G20K'],
    ]);
    // G9 / G99 没在短前缀结果里出现，会再用更长前缀补一次。
    expect(fake.calls.sort()).toEqual(['G1', 'G2', 'G9', 'G99']);
  });

  it('预算限制前缀请求数，未覆盖的留给下次', async () => {
    const fake = bridge();
    const found = await ServiceCalendar.fetchTrainNumbers(
      ['G1', 'G2', 'G10'],
      new Date(2026, 11, 7),
      fake,
      { budget: 1 },
    );
    expect(Array.from(found.keys()).sort()).toEqual(['G1', 'G10']);
    expect(fake.calls).toEqual(['G1']);
  });
});
