import { describe, expect, it } from 'bun:test';
import {
  UsageError,
  assertKnown,
  assertPositionals,
  has,
  list,
  num,
  parseArgv,
  str,
} from '../src/args';

describe('parseArgv', () => {
  it('支持 --key value 与 --key=value', () => {
    const args = parseArgv(['search', '北京', '上海', '--depart', '07:00', '--top=5']);
    expect(args.command).toBe('search');
    expect(args.positionals).toEqual(['北京', '上海']);
    expect(str(args, 'depart')).toBe('07:00');
    expect(str(args, 'top')).toBe('5');
  });

  it('布尔开关不吞掉后面的裸词', () => {
    const args = parseArgv(['search', '--verify', '北京', '上海']);
    expect(has(args, 'verify')).toBe(true);
    expect(args.positionals).toEqual(['北京', '上海']);
  });

  it('-- 之后全部按位置参数处理', () => {
    const args = parseArgv(['search', '--', '--verify', '-h']);
    expect(args.positionals).toEqual(['--verify', '-h']);
    expect(has(args, 'verify')).toBe(false);
    expect(has(args, 'help')).toBe(false);
  });

  it('缺少值的选项在读取时报 UsageError', () => {
    const args = parseArgv(['search', '--depart']);
    expect(() => str(args, 'depart')).toThrow(UsageError);
  });
});

describe('参数校验', () => {
  it('未知参数不会被静默忽略', () => {
    const args = parseArgv(['search', '北京', '上海', '--max-transfer', '2']);
    expect(() => assertKnown(args, ['max-transfers'])).toThrow('未知参数：--max-transfer');
  });

  it('整数范围校验', () => {
    expect(num(parseArgv(['--top=5']), 'top', 18, 1, 200)).toBe(5);
    expect(() => num(parseArgv(['--top=0']), 'top', 18, 1, 200)).toThrow('1–200');
    expect(() => num(parseArgv(['--top=2.5']), 'top', 18, 1, 200)).toThrow('需要整数');
  });

  it('位置参数个数校验', () => {
    const args = parseArgv(['search', '北京']);
    expect(() => assertPositionals(args, 2, 2, '用法')).toThrow('参数个数不对');
  });

  it('列表支持逗号、中文逗号和空白分隔', () => {
    const args = parseArgv(['--ban=G1-99，K2;Z3 Z4']);
    expect(list(args, 'ban')).toEqual(['G1-99', 'K2', 'Z3', 'Z4']);
  });
});
