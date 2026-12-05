/**
 * 查询补全的共用常量与提示文案。
 *
 * 这里不依赖 SQLite 或 Node，其他宿主也能直接复用 `SearchRunner`。
 */

/** 结果条数不超过这个值时才为换乘段补数据。 */
export const DEFAULT_TRANSFER_MAX_JOURNEYS = 8;
/** 一次查询最多补几个换乘站。 */
export const DEFAULT_TRANSFER_MAX_HUBS = 2;

/** 还有未补全车次时的提示；没有缺口返回空串，CLI 与 Web 共用。 */
export function discoveryNotice(remaining: number): string {
  const count = Math.max(0, Math.floor(remaining));
  if (count === 0) return '';
  return '还有 ' + count + ' 趟车次未补全，再查一次可继续补全（每次受预算限制）。';
}
