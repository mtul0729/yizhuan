/**
 * 12306 车站大屏补录的区域优先策略。
 *
 * 大屏查询次数有上限（160 次），因此把京津冀与东北（含内蒙东部临近东北的盟市）
 * 的车站排在查询队列前面，其他高频车站按原频率顺序兜底。
 * 本模块只做纯字符串判断与数组重排，不依赖平台能力，便于单元测试。
 */

/** 大屏补录候选车站总数上限。 */
export const BIG_SCREEN_STATION_LIMIT = 200;

/**
 * 重点区域城市的站名前缀。
 * 站名只要以其中任一前缀开头即视为重点区域车站（如「北京南」匹配「北京」）。
 * 顺序不影响判定结果；这里按长度降序排列，便于阅读与日志核对。
 */
export const REGION_PRIORITY_PREFIXES: readonly string[] = Array.from(new Set([
  // 京津冀：北京 / 天津 / 河北
  '北京', '天津', '石家庄', '唐山', '秦皇岛', '邯郸', '邢台', '保定', '张家口', '承德',
  '沧州', '廊坊', '衡水', '定州', '辛集', '燕郊', '霸州', '三河', '涿州', '高碑店',
  '迁安', '遵化', '任丘', '黄骅', '唐山北', '北戴河', '石家庄北', '石家庄东',
  '天津西', '天津南', '天津北', '塘沽',
  // 东北：辽宁 / 吉林 / 黑龙江，以及内蒙东部靠近东北的盟市
  '沈阳', '大连', '鞍山', '抚顺', '本溪', '丹东', '锦州', '营口', '阜新', '辽阳',
  '盘锦', '铁岭', '朝阳', '葫芦岛', '瓦房店', '庄河', '海城', '开原', '长春', '吉林',
  '四平', '辽源', '通化', '梅河口', '白城', '松原', '延吉', '珲春', '图们', '敦化', '龙井',
  '公主岭',
  '哈尔滨', '齐齐哈尔', '牡丹江', '佳木斯', '大庆', '绥化', '鸡西', '双鸭山', '伊春',
  '七台河', '鹤岗', '黑河', '绥芬河', '阿城', '双城', '尚志', '五常', '宁安',
  '海拉尔', '满洲里', '扎兰屯', '通辽', '赤峰', '乌兰浩特', '加格达奇',
])).sort((a, b) => b.length - a.length);

/**
 * 判断车站是否属于大屏查询重点区域。
 *
 * @param name 站名，允许带前后空白；空站名不视为重点区域。
 * @returns 命中任一重点区域前缀时返回 true，每个车站最多计一次。
 */
export function isRegionPriorityStation(name: string): boolean {
  const trimmed = typeof name === 'string' ? name.trim() : '';
  if (!trimmed) return false;
  for (let i = 0; i < REGION_PRIORITY_PREFIXES.length; i++) {
    if (trimmed.startsWith(REGION_PRIORITY_PREFIXES[i])) return true;
  }
  return false;
}

/**
 * 按「重点区域优先、其余保持原频率顺序」重排车站列表，并限制候选总数。
 *
 * @param names 已按出现频率降序排列的站名列表。
 * @param limit 候选车站总数上限，默认 200。
 * @returns 重排后的站名列表：先重点区域车站，后其余车站；各组内保持输入顺序。
 */
export function orderStationsByRegion(names: string[], limit: number = BIG_SCREEN_STATION_LIMIT): string[] {
  const capped = limit < 0 ? 0 : Math.min(Math.floor(limit), BIG_SCREEN_STATION_LIMIT);
  const priority: string[] = [];
  const others: string[] = [];
  for (let i = 0; i < names.length; i++) {
    const name = names[i];
    if (isRegionPriorityStation(name)) priority.push(name);
    else others.push(name);
  }
  return priority.concat(others).slice(0, capped);
}
