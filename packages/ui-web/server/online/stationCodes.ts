import { ONLINE_ENDPOINTS } from './endpoints';
import { fetchWithRetry } from './http';
import {
  OnlineUpstreamError,
  type FetchLike,
} from './types';

export interface StationCodeResolver {
  codeFor(name: string): Promise<string>;
}

export interface StationCodeDeps {
  fetchImpl: FetchLike;
  timeoutMs: number;
  now: () => number;
}

const STATION_CACHE_TTL_MS = 12 * 60 * 60 * 1000;

/** 站名可能有「站」后缀差异；查不到时返回 undefined。 */
export function findStationCode(
  table: ReadonlyMap<string, string>,
  name: string,
): string | undefined {
  const trimmed = name.trim();
  return (
    table.get(trimmed) ||
    table.get(trimmed.replace(/站$/, '')) ||
    table.get(trimmed + '站')
  );
}

/** 解析 `station_name.js`：@缩写|站名|电报码|拼音|... */
export function parseStationNameScript(text: string): Map<string, string> {
  const table = new Map<string, string>();
  for (const chunk of text.split('@')) {
    const fields = chunk.split('|');
    if (fields.length < 3) continue;
    const name = fields[1]?.trim();
    const code = fields[2]?.trim().toUpperCase();
    if (!name || !/^[A-Z]{3}$/.test(code)) continue;
    if (!table.has(name)) table.set(name, code);
  }
  return table;
}

export function createStationCodeResolver(deps: StationCodeDeps): StationCodeResolver {
  let cache: { table: Map<string, string>; expiresAt: number } | null = null;

  async function load(): Promise<Map<string, string>> {
    if (cache && cache.expiresAt > deps.now()) return cache.table;
    const response = await fetchWithRetry(
      deps.fetchImpl,
      ONLINE_ENDPOINTS.stationNames,
      { headers: { accept: '*/*' } },
      deps.timeoutMs,
    );
    if (!response.ok) {
      throw new OnlineUpstreamError(
        '12306 站名表返回 HTTP ' + response.status,
      );
    }
    const table = parseStationNameScript(await response.text());
    if (table.size === 0) {
      throw new OnlineUpstreamError('12306 站名表格式无法识别');
    }
    cache = { table, expiresAt: deps.now() + STATION_CACHE_TTL_MS };
    return table;
  }

  return {
    async codeFor(name: string): Promise<string> {
      const table = await load();
      const trimmed = name.trim();
      const code = findStationCode(table, trimmed);
      if (!code) throw new OnlineUpstreamError('12306 站名表里没有「' + trimmed + '」');
      return code;
    },
  };
}
