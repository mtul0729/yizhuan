/** UI 与在线增强共用的纯文本工具；不依赖 DOM、文件或网络。 */

/** 把文本按行切开，兼容 UTF-8 BOM / CRLF / LF / CR。 */
export function splitLines(text: string): string[] {
  if (!text) return [];
  let s = text;
  if (s.charCodeAt(0) === 0xfeff) s = s.slice(1);
  s = s.replace(/\r\n/g, '\n').replace(/\r/g, '\n');
  return s.split('\n');
}

/** 把若干行写成 CRLF 结尾的文本。 */
export function joinLines(lines: string[]): string {
  let out = '';
  for (let i = 0; i < lines.length; i++) out += lines[i] + '\r\n';
  return out;
}

/** 拼接数据目录与文件名；不引用 node:path。 */
export function joinPath(dir: string, name: string): string {
  const d = (dir || '').replace(/\\/g, '/').replace(/\/+$/, '');
  const n = (name || '').replace(/\\/g, '/');
  if (/^[A-Za-z]:\//.test(n) || n.charAt(0) === '/') return n;
  return d ? d + '/' + n : n;
}

/** "HH:mm" → 当日分钟数；非法返回 -1。 */
export function parseHm(value: string): number {
  if (!value) return -1;
  const s = value.trim();
  const colon = s.indexOf(':');
  if (colon <= 0) return -1;
  const h = parseIntStrict(s.slice(0, colon));
  const m = parseIntStrict(s.slice(colon + 1));
  if (Number.isNaN(h) || Number.isNaN(m) || h < 0 || m < 0) return -1;
  return h * 60 + m;
}

export function parseIntStrict(value: string): number {
  const s = value.trim();
  if (!/^-?\d+$/.test(s)) return Number.NaN;
  const n = Number(s);
  return Number.isFinite(n) ? n : Number.NaN;
}

/** 绝对分钟 → "HH:mm"（对 1440 取模）。 */
export function formatHm(minutes: number): string {
  let m = minutes % 1440;
  if (m < 0) m += 1440;
  const h = Math.floor(m / 60);
  const mm = m % 60;
  return (h < 10 ? '0' + h : '' + h) + ':' + (mm < 10 ? '0' + mm : '' + mm);
}

/** 历时文本："X小时Y分钟" / "Y分钟"。 */
export function formatDuration(minutes: number): string {
  let m = minutes;
  if (m < 0) m = 0;
  const h = Math.floor(m / 60);
  const rem = m % 60;
  if (h <= 0) return rem + '分钟';
  return h + '小时' + rem + '分钟';
}

/** Date → yyyy-MM-dd（本地时区）。 */
export function isoDate(date: Date): string {
  const m = date.getMonth() + 1;
  const d = date.getDate();
  return date.getFullYear() + '-' + (m < 10 ? '0' + m : '' + m) + '-' + (d < 10 ? '0' + d : '' + d);
}

/**
 * 本地时区的当天日期 yyyy-MM-dd。
 * 不使用 Date.toISOString()：那是 UTC，东八区凌晨 00:00-08:00 会算成前一天。
 */
export function todayLocalIso(now: Date = new Date()): string {
  return isoDate(now);
}

/**
 * 车次规范化：大写、去 `/` 后缀与 `[...]`、无字母加 N。
 * 时刻表原始 Code 保持原样，此函数用于 12306/屏蔽/对外比较。
 */
export function normalizeTrainCode(code: string): string {
  if (!code) return '';
  let s = code.trim().toUpperCase();
  const slash = s.indexOf('/');
  if (slash >= 0) s = s.slice(0, slash);
  const bracket = s.indexOf('[');
  if (bracket >= 0) s = s.slice(0, bracket);
  if (!/[A-Z]/.test(s)) s = 'N' + s;
  return s;
}
