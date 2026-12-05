/** 日历日运算；入参与返回值均为 yyyy-MM-dd。 */

const ISO_DATE_RE = /^(\d{4})-(\d{2})-(\d{2})$/;

export function addDaysIso(serviceDate: string, days: number): string {
  const match = ISO_DATE_RE.exec(serviceDate);
  if (!match) return '';
  const date = new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3]) + days);
  return date.getFullYear() + '-' +
    String(date.getMonth() + 1).padStart(2, '0') + '-' +
    String(date.getDate()).padStart(2, '0');
}
