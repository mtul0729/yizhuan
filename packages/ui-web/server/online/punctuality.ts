import { KYFW_ORIGIN, ONLINE_ENDPOINTS, ONLINE_USER_AGENT } from './endpoints';
import { fetchWithTimeout } from './http';
import {
  OnlineUpstreamError,
  type FetchLike,
  type OnlinePunctuality,
} from './types';

export interface PunctualityInput {
  train: string;
  station: string;
  direction?: 'depart' | 'arrive';
}

export interface PunctualityDeps {
  fetchImpl: FetchLike;
  timeoutMs: number;
}

interface TrainStatusPayload {
  status?: boolean;
  httpstatus?: number;
  data?: {
    result?: unknown;
    flag?: unknown;
    message?: unknown;
    data?: unknown;
  };
  messages?: unknown;
}

function unavailable(message: string): OnlinePunctuality {
  return { status: 'unavailable', message };
}

function delayFromText(text: string): OnlinePunctuality | null {
  const trimmed = text.trim();
  if (!trimmed) return null;
  const late = /晚点\s*(\d+)\s*分/.exec(trimmed);
  if (late) return { status: 'ok', delayMinutes: Number(late[1]) };
  if (/(正点|准点)/.test(trimmed)) return { status: 'ok', delayMinutes: 0 };
  const time = /(出发|到达)时间为\s*(\d{1,2}:\d{2})/.exec(trimmed);
  if (time) {
    return {
      status: 'ok',
      expectedTime: time[2],
      expectedKind: time[1] === '到达' ? 'arrive' : 'depart',
      estimated: /预计/.test(trimmed),
    };
  }
  return null;
}

/** 官方正晚点返回可能是文本、对象或数组；识别正晚点与当前时刻，其余降级。 */
export function parsePunctualityValue(value: unknown): OnlinePunctuality {
  if (typeof value === 'string') {
    const parsed = delayFromText(value);
    if (parsed) return parsed;
    if (/查询失败/.test(value)) {
      return unavailable('12306 未查询到该车次的运行信息');
    }
    if (/未查询到|无此车次|没有查询到/.test(value)) return unavailable(value.trim());
    return unavailable('12306 未返回可识别的正晚点信息');
  }
  if (Array.isArray(value)) {
    for (const item of value) {
      const parsed = parsePunctualityValue(item);
      if (parsed.status === 'ok') return parsed;
    }
    return unavailable('12306 未返回可识别的正晚点信息');
  }
  if (value && typeof value === 'object') {
    const record = value as Record<string, unknown>;
    for (const key of ['delayMinutes', 'lateMinutes', 'delay']) {
      const raw = record[key];
      const minutes = typeof raw === 'number' ? raw : Number(raw);
      if (Number.isFinite(minutes) && minutes >= 0) {
        return { status: 'ok', delayMinutes: minutes };
      }
    }
    for (const key of ['message', 'text', 'data', 'status', 'state', 'result']) {
      const raw = record[key];
      if (typeof raw === 'string') {
        const parsed = delayFromText(raw);
        if (parsed) return parsed;
      }
    }
  }
  return unavailable('12306 未返回可识别的正晚点信息');
}

export async function queryPunctuality(
  deps: PunctualityDeps,
  input: PunctualityInput,
): Promise<OnlinePunctuality> {
  return parseTrainStatusPayload(await fetchTrainStatus(deps, input));
}

/** 请求正晚点接口并返回原始 JSON，供契约检查比较字段形态。 */
export async function fetchTrainStatus(
  deps: PunctualityDeps,
  input: PunctualityInput,
): Promise<unknown> {
  const station = input.station.trim();
  const body = new URLSearchParams({
    cxlx: input.direction === 'arrive' ? '0' : '1',
    cz: station,
    cc: input.train,
    czEn: encodeURI(station).replace(/%/g, '-'),
    randCode: '',
  });
  const headers: Record<string, string> = {
    accept: 'application/json, text/javascript, */*; q=0.01',
    'content-type': 'application/x-www-form-urlencoded; charset=UTF-8',
    referer: KYFW_ORIGIN + '/otn/view/onTimeOrLate.html',
    'user-agent': ONLINE_USER_AGENT,
    'x-requested-with': 'XMLHttpRequest',
  };

  const response = await fetchWithTimeout(
    deps.fetchImpl,
    ONLINE_ENDPOINTS.trainStatus,
    { method: 'POST', headers, body: body.toString() },
    Math.min(deps.timeoutMs, 8_000),
  );
  if (!response.ok) {
    throw new OnlineUpstreamError('12306 正晚点接口返回 HTTP ' + response.status);
  }
  const text = await response.text();
  let payload: TrainStatusPayload;
  try {
    payload = JSON.parse(text) as TrainStatusPayload;
  } catch {
    throw new OnlineUpstreamError('12306 正晚点接口返回了非 JSON 数据');
  }
  return payload;
}

export function parseTrainStatusPayload(payload: unknown): OnlinePunctuality {
  const body = payload as TrainStatusPayload | null;
  if (body?.status === false) {
    return unavailable('12306 正晚点接口拒绝了本次查询');
  }
  return parsePunctualityValue(body?.data?.message ?? body?.data?.data);
}
