import { PRODUCT_SEARCH_DEFAULTS } from '../shared/searchRequest';

export interface EmptyDiagnosisInput {
  from: string;
  to: string;
  fromCity: string;
  toCity: string;
  includeSameCityAtStart: boolean;
  includeSameCityAtDestination: boolean;
  cities: ReadonlyArray<{ name: string; stations: ReadonlyArray<string> }>;
  maxTransfers: number;
  departTime: string;
  departTimeLatest: string;
  anyTime: boolean;
  types: string;
  banned: string;
  excludeNoHardSeat: boolean;
  excludeSoftOnly: boolean;
  adjacentDates: boolean;
}

const DEFAULT_TYPES = PRODUCT_SEARCH_DEFAULTS.allowedTypes.join('');

function minutes(hhmm: string): number {
  const [hour, minute] = hhmm.split(':').map((part) => Number(part));
  if (!Number.isFinite(hour) || !Number.isFinite(minute)) return 0;
  return hour * 60 + minute;
}

function cityOf(
  cities: EmptyDiagnosisInput['cities'],
  station: string,
): { name: string; others: string[] } | null {
  for (const city of cities) {
    if (!city.stations.includes(station)) continue;
    return {
      name: city.name,
      others: city.stations.filter((item) => item !== station),
    };
  }
  return null;
}

/** 0 结果时按查询条件给出可执行的排查建议，最多四条。 */
export function emptyDiagnoses(input: EmptyDiagnosisInput): string[] {
  const hints: string[] = [];

  const fromStation = input.fromCity ? '' : cityOf(input.cities, input.from);
  const toStation = input.toCity ? '' : cityOf(input.cities, input.to);
  if (fromStation && !input.includeSameCityAtStart) {
    const others = fromStation.others.slice(0, 3).join('、');
    hints.push(
      '「' + input.from + '」只是' + fromStation.name + '的一个车站；把出发地改成城市「' +
        fromStation.name + '」，可同时查询' + (others || '同城其他车站') + '。',
    );
  }
  if (toStation && !input.includeSameCityAtDestination) {
    const others = toStation.others.slice(0, 3).join('、');
    hints.push(
      '「' + input.to + '」只是' + toStation.name + '的一个车站；把目的地改成城市「' +
        toStation.name + '」，可同时查询' + (others || '同城其他车站') + '。',
    );
  }

  if (input.maxTransfers === 0) {
    hints.push('当前限制为 0 次换乘（只看直达）；把「最多中转」调到 1 次可能就有方案。');
  }

  if (!input.anyTime) {
    const window = minutes(input.departTimeLatest) - minutes(input.departTime);
    if (window > 0 && window < 240) {
      const span =
        window < 60
          ? window + ' 分钟'
          : Math.round((window / 60) * 10) / 10 + ' 小时';
      hints.push(
        '出发时间窗口只有 ' + span + '；放宽「最早 / 最晚出发」可能就有车。',
      );
    }
  }

  const filtered =
    input.types !== DEFAULT_TYPES ||
    Boolean(input.banned.trim()) ||
    input.excludeNoHardSeat ||
    input.excludeSoftOnly;
  if (filtered) {
    hints.push('当前有车型、屏蔽或卧铺筛选；先清除筛选再试一次。');
  }

  if (hints.length < 4) {
    hints.push(
      input.adjacentDates
        ? '前一天、当天、后一天都没有方案；再核对车站和日期，必要时更新时刻表数据。'
        : '可以勾选「同时比较前后一天」，看看邻近日期有没有方案。',
    );
  }
  return hints.slice(0, 4);
}
