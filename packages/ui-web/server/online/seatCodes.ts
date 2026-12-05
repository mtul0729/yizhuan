import type { TicketSeat } from './types';

/**
 * 12306 席别码。票价接口用 `WZ` 表示无座，折扣串用 `W`；两者都映射到无座。
 * 同一席别可能同时出现 `9` / `A9` 两种键。
 */
export const SEAT_CODE_NAMES: Readonly<Record<string, string>> = {
  '9': '商务座',
  A9: '商务座',
  P: '特等座',
  M: '一等座',
  O: '二等座',
  '6': '高级软卧',
  A6: '高级软卧',
  '4': '软卧',
  A4: '软卧',
  '3': '硬卧',
  A3: '硬卧',
  '2': '硬座',
  A2: '硬座',
  '1': '硬座',
  A1: '硬座',
  F: '动卧',
  D: '动卧',
  WZ: '无座',
  W: '无座',
};

export interface SeatDiscount {
  seat: string;
  /** 折扣，例如 6.3 表示 6.3 折；10 折不保留。 */
  discount: number;
}

/**
 * 解析余票行字段 `54`：每 5 个字符一组，席别码 + 四位百分比。
 * 例如 `90063M0066O0063W0063` → 商务 6.3 折、一等 6.6 折、二等 6.3 折、无座 6.3 折。
 */
export function parseSeatDiscounts(value: string): SeatDiscount[] {
  const discounts = new Map<string, number>();
  for (let index = 0; index + 5 <= value.length; index += 5) {
    const seat = SEAT_CODE_NAMES[value[index] || ''];
    const ratio = Number(value.slice(index + 1, index + 5));
    if (!seat || !Number.isFinite(ratio) || ratio <= 0) continue;
    const discount = Math.round(ratio) / 10;
    if (discount >= 10) continue;
    if (!discounts.has(seat)) discounts.set(seat, discount);
  }
  return [...discounts].map(([seat, discount]) => ({ seat, discount }));
}

/** 把折扣合并进席别；未标注折扣的席别保持原样。 */
export function attachDiscounts(
  items: TicketSeat[],
  discounts: SeatDiscount[],
): TicketSeat[] {
  if (discounts.length === 0) return items;
  const bySeat = new Map(discounts.map((item) => [item.seat, item.discount]));
  return items.map((item) => {
    const discount = bySeat.get(item.seat);
    return discount === undefined ? item : { ...item, discount };
  });
}
