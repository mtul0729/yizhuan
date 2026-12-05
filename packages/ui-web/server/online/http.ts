import type { FetchLike } from './types';

export function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/** 带超时的请求；超时由 AbortSignal 统一处理，调用方只看到普通异常。 */
export async function fetchWithTimeout(
  fetchImpl: FetchLike,
  input: string | URL,
  init: RequestInit,
  timeoutMs: number,
): Promise<Response> {
  return fetchImpl(input, { ...init, signal: AbortSignal.timeout(timeoutMs) });
}

/** 只对幂等 GET 做有限重试；4xx 不重试，避免放大风控。 */
export async function fetchWithRetry(
  fetchImpl: FetchLike,
  input: string | URL,
  init: RequestInit,
  timeoutMs: number,
  attempts = 2,
): Promise<Response> {
  let lastError: unknown;
  for (let attempt = 0; attempt < attempts; attempt++) {
    try {
      const response = await fetchWithTimeout(fetchImpl, input, init, timeoutMs);
      if (response.status >= 500 && attempt + 1 < attempts) {
        await sleep(250 * (attempt + 1));
        continue;
      }
      return response;
    } catch (error) {
      lastError = error;
      if (attempt + 1 < attempts) await sleep(250 * (attempt + 1));
    }
  }
  throw lastError instanceof Error ? lastError : new Error(String(lastError));
}

export function setCookieHeader(response: Response): string {
  const headers = response.headers as Headers & { getSetCookie?: () => string[] };
  const values = typeof headers.getSetCookie === 'function'
    ? headers.getSetCookie()
    : [headers.get('set-cookie') || ''];
  const pairs: string[] = [];
  for (const value of values) {
    const pair = value.split(';', 1)[0]?.trim();
    if (pair && pair.includes('=')) pairs.push(pair);
  }
  return pairs.join('; ');
}
