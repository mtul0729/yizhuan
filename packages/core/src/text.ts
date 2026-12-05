/** 纯文本与时刻工具，逐行对应原版 C# TextUtil。无任何平台依赖。 */

/** 把文本按行切开，兼容 UTF-8 BOM / CRLF / LF / CR。 */
export function splitLines(text: string): string[] {
  if (!text) return [];
  let s = text;
  if (s.charCodeAt(0) === 0xfeff) s = s.slice(1);
  s = s.replace(/\r\n/g, '\n').replace(/\r/g, '\n');
  return s.split('\n');
}

/** 去掉行首 BOM。 */
export function stripBom(text: string): string {
  return text && text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
}

/** 把若干行写成 CRLF 结尾的文本（与原版 TextUtil.WriteLines 一致）。 */
export function joinLines(lines: string[]): string {
  let out = '';
  for (let i = 0; i < lines.length; i++) out += lines[i] + '\r\n';
  return out;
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

/** 只接受可选负号 + 十进制数字，避免 parseInt 的宽松前缀解析。 */
export function parseIntStrict(value: string): number {
  if (value === null || value === undefined) return Number.NaN;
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

/** 带跨天标注：day 差 1 → 次日，≥2 → 第 N 天。 */
export function formatHmWithDay(minutes: number, baseDay: number): string {
  const day = Math.floor(minutes / 1440) - baseDay;
  const hm = formatHm(minutes);
  if (day <= 0) return hm;
  if (day === 1) return '次日' + hm;
  return '第' + (day + 1) + '天' + hm;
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

/** 球面距离（公里）。 */
export function haversine(lon1: number, lat1: number, lon2: number, lat2: number): number {
  const r = 6371.0;
  const dLat = (lat2 - lat1) * Math.PI / 180.0;
  const dLon = (lon2 - lon1) * Math.PI / 180.0;
  const a = Math.sin(dLat / 2) * Math.sin(dLat / 2) +
    Math.cos(lat1 * Math.PI / 180.0) * Math.cos(lat2 * Math.PI / 180.0) *
    Math.sin(dLon / 2) * Math.sin(dLon / 2);
  return 2 * r * Math.asin(Math.min(1.0, Math.sqrt(a)));
}

/** 安全取 Tab 分隔列并 trim。 */
export function pickString(parts: string[], index: number): string {
  if (!parts || index < 0 || index >= parts.length) return '';
  return parts[index] === null || parts[index] === undefined ? '' : parts[index].trim();
}

/**
 * 车次规范化：大写、去 `/` 后缀与 `[...]`、无字母加 N。
 * 注意：时刻表原始 Code 保持原样（纯数字车次仍显示为数字），
 * 此函数用于 12306/屏蔽/对外比较（见 ServiceCalendar.BaseCode）。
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

/** 拼接数据目录与文件名；核心不引用 node:path。 */
export function joinPath(dir: string, name: string): string {
  const d = (dir || '').replace(/\\/g, '/').replace(/\/+$/, '');
  const n = (name || '').replace(/\\/g, '/');
  if (/^[A-Za-z]:\//.test(n) || n.charAt(0) === '/') return n;
  return d ? d + '/' + n : n;
}

/** 日期 → yyyyMMdd。 */
export function dateKey(year: number, month: number, day: number): string {
  const m = month < 10 ? '0' + month : '' + month;
  const d = day < 10 ? '0' + day : '' + day;
  return '' + year + m + d;
}

/** Date → yyyy-MM-dd。 */
export function isoDate(date: Date): string {
  const m = date.getMonth() + 1;
  const d = date.getDate();
  return date.getFullYear() + '-' + (m < 10 ? '0' + m : '' + m) + '-' + (d < 10 ? '0' + d : '' + d);
}

/** Date → yyyy/MM/dd。 */
export function slashDate(date: Date): string {
  return isoDate(date).replace(/-/g, '/');
}

/**
 * 本地时区的当天日期 yyyy-MM-dd。
 * 不使用 Date.toISOString()：那是 UTC，东八区凌晨 00:00-08:00 会算成前一天。
 * 三端的「开行日期 / 乘车日期」默认值统一走本函数，保证是用户看到的当天。
 */
export function todayLocalIso(now: Date = new Date()): string {
  return isoDate(now);
}
