import { parseIntStrict } from './text';

export interface ManualClock {
  ok: boolean;
  clock: number;
  day: number;
}

/**
 * "HH:MM" / "次日HH:MM" / "第2天HH:MM" / "+1 HH:MM" → 时钟分钟与天数。
 * day=-1 表示未指定，由程序按前后站推断。
 */
export function parseManualClock(text: string): ManualClock {
  let clock = -1;
  let day = -1;
  if (!text) return { ok: false, clock, day };
  let s = text.trim();
  if (s.indexOf('次日') === 0) {
    day = 1;
    s = s.slice(2).trim();
  } else if (s.indexOf('第') === 0) {
    const close = s.indexOf('天');
    if (close > 1) {
      const d = parseIntStrict(s.slice(1, close));
      if (!Number.isNaN(d) && d >= 0 && d <= 9) {
        day = d;
        s = s.slice(close + 1).trim();
      }
    }
  } else if (s.charAt(0) === '+') {
    const space = s.indexOf(' ');
    if (space > 1) {
      const d = parseIntStrict(s.slice(1, space));
      if (!Number.isNaN(d) && d >= 0 && d <= 9) {
        day = d;
        s = s.slice(space + 1).trim();
      }
    }
  }
  const colon = s.indexOf(':');
  if (colon <= 0) return { ok: false, clock, day };
  const h = parseIntStrict(s.slice(0, colon));
  const m = parseIntStrict(s.slice(colon + 1));
  if (Number.isNaN(h) || Number.isNaN(m) || h < 0 || h > 23 || m < 0 || m > 59) {
    return { ok: false, clock, day };
  }
  clock = h * 60 + m;
  return { ok: true, clock, day };
}
