/**
 * 12306 在线增强接口清单：所有主机、路径和稳定字段集中在这里。
 * 接口改版时同步本文件、test/fixtures/12306 与 Rust 接口字段基线。
 */

export const KYFW_ORIGIN = 'https://kyfw.12306.cn';

export const ONLINE_ENDPOINTS = {
  leftTicketInit: KYFW_ORIGIN + '/otn/leftTicket/init?linktypeid=dc',
  defaultLeftTicketPath: 'leftTicket/queryG',
  stationNames: KYFW_ORIGIN + '/otn/resources/js/framework/station_name.js',
  trainStatus: KYFW_ORIGIN + '/otn/zwdch/query',
} as const;

export const ONLINE_USER_AGENT =
  'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 ' +
  '(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36';

export const LEFT_TICKET_REFERER = KYFW_ORIGIN + '/otn/leftTicket/init?linktypeid=dc';

export const ONLINE_TIMEOUT_MS = 12_000;
export const ONLINE_CACHE_TTL_MS = 60_000;
/** 整条在线结果落库后的 TTL；比进程内缓存长，但仍是短生命周期数据。 */
export const ONLINE_PERSIST_TTL_MS = 5 * 60_000;
/** 票价相对稳定，单独缓存一天；余票仍按短 TTL 重新查。 */
export const ONLINE_PRICE_TTL_MS = 6 * 60 * 60_000;
export const ONLINE_MIN_INTERVAL_MS = 500;

/** 余票结果串的席别列。下标来自 12306 当前 `data.result` 契约。 */
export const SEAT_COLUMNS: ReadonlyArray<readonly [number, string]> = [
  [20, '优选一等座'],
  [21, '高级软卧'],
  [23, '软卧'],
  [24, '软座'],
  [25, '特等座'],
  [26, '无座'],
  [27, '一等卧'],
  [28, '硬卧'],
  [29, '硬座'],
  [30, '二等座'],
  [31, '一等座'],
  [32, '商务座'],
  [33, '动卧'],
];

/** 12306 用相对路径返回余票接口，只接受 `leftTicket/queryX` 形态。 */
export function normalizeLeftTicketPath(value: string | undefined): string {
  const path = (value || '').trim().replace(/^\/+/, '');
  return /^leftTicket\/[A-Za-z0-9]+$/.test(path)
    ? path
    : ONLINE_ENDPOINTS.defaultLeftTicketPath;
}
