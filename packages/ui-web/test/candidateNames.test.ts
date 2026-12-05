import { describe, expect, test } from 'bun:test';
import { candidatePayload, splitCandidateNames } from '../web/candidateNames';

describe('候选站文本', () => {
  test('逗号、空格和分号都能拆分并去空', () => {
    expect(splitCandidateNames(' 天津南, 唐山；北京南  上海虹桥 ')).toEqual([
      '天津南',
      '唐山',
      '北京南',
      '上海虹桥',
    ]);
  });

  test('没有备选且未选城市时不发候选数组', () => {
    expect(candidatePayload('北京南', '', '', [])).toBeUndefined();
  });

  test('选中的城市已载入时以城市名作为候选，去重后保留主站', () => {
    expect(
      candidatePayload('北京南', '北京', '天津南，北京南', [{ name: '北京' }]),
    ).toEqual(['北京', '天津南', '北京南']);
  });

  test('城市索引缺失时回退到主站，不发送无法解析的城市名', () => {
    expect(candidatePayload('北京南', '北京', '', [])).toBeUndefined();
  });
});
