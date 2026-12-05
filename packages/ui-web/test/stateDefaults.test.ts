import { describe, expect, it } from 'bun:test';
import { DEFAULT_SLACK, state } from '../web/state';

describe('Web 搜索默认值', () => {
  it('默认不启用紧凑换乘，严格按最小换乘过滤', () => {
    expect(DEFAULT_SLACK).toBe(0);
    expect(state.slack).toBe(0);
  });
});
