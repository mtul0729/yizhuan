/** 站名与 12306 电报码：station_name.js 是唯一来源，站名保持展示用原名。 */

export function normalizeStationName(raw: string): string {
  if (!raw) return '';
  return raw.replace(/\s+/g, '').replace(/\[/g, '').replace(/\]/g, '').trim();
}

/**
 * 解析路路通 `station_name.js`：`@拼音|中文名|电报码|...`。
 * 同一站名只保留第一条，电报码必须是 3 位大写字母。
 */
export function parseStationNameIndex(text: string): Map<string, string> {
  const map = new Map<string, string>();
  const entries = text.split('@');
  for (let i = 1; i < entries.length; i++) {
    const parts = entries[i].split('|');
    if (parts.length < 3) continue;
    const name = normalizeStationName(parts[1]);
    const code = parts[2].trim().toUpperCase();
    if (!name || !/^[A-Z]{3}$/.test(code)) continue;
    if (!map.has(name)) map.set(name, code);
  }
  return map;
}
