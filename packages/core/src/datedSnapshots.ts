/** 日期化时刻表快照的日期运算与表头解析。 */

const ISO_DATE_RE = /^(\d{4})-(\d{2})-(\d{2})$/;

export function isIsoDate(text: string): boolean {
  const match = ISO_DATE_RE.exec(text);
  if (!match) return false;
  const date = new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3]));
  return date.getFullYear() === Number(match[1]) &&
    date.getMonth() === Number(match[2]) - 1 &&
    date.getDate() === Number(match[3]);
}

/** 时刻表头里的 `2026/11/26` 或 `2026-11-26` 统一成 ISO。 */
export function normalizeServiceDate(text: string): string {
  const value = text.trim();
  const slash = /^(\d{4})\/(\d{1,2})\/(\d{1,2})$/.exec(value);
  if (slash) {
    const month = slash[2].padStart(2, '0');
    const day = slash[3].padStart(2, '0');
    const iso = slash[1] + '-' + month + '-' + day;
    return isIsoDate(iso) ? iso : '';
  }
  return isIsoDate(value) ? value : '';
}

export function addDaysIso(serviceDate: string, days: number): string {
  const match = ISO_DATE_RE.exec(serviceDate);
  if (!match) return '';
  const date = new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3]) + days);
  return date.getFullYear() + '-' +
    String(date.getMonth() + 1).padStart(2, '0') + '-' +
    String(date.getDate()).padStart(2, '0');
}

/** to - from 的日历日差；入参必须是合法 ISO 日期。 */
export function daysBetweenIso(from: string, to: string): number {
  const parse = (value: string): number => {
    const match = ISO_DATE_RE.exec(value);
    if (!match) return Number.NaN;
    return Date.UTC(Number(match[1]), Number(match[2]) - 1, Number(match[3]));
  };
  const a = parse(from);
  const b = parse(to);
  if (!Number.isFinite(a) || !Number.isFinite(b)) return 0;
  return Math.round((b - a) / 86400000);
}

/** 从时刻表头读取车次数；快照仓库用它拒绝空快照。 */
export function countTimetableTrains(text: string): number {
  const match = /共计(\d+)趟/.exec(text.slice(0, 4096));
  return match ? Number(match[1]) : 0;
}

