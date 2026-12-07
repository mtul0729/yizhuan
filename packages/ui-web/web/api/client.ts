/** 浏览器只通过本文件访问服务端；不加载时刻表，也不运行搜索核心。 */
import type { ManualStop } from '@yizhuan/core';
import type {
  AccountQrPayload,
  AccountQrPollPayload,
  AccountStatusPayload,
  AccountTripsPayload,
  AppBootstrap,
  DataInfo,
  DataSourceStatus,
  ManualStopsLoadResult,
  ManualStopsSaveResult,
  OnlineConsentStatus,
  SearchPayload,
  SearchResultPayload,
  SeatRulesLoadResult,
  SeatRulesSaveResult,
  TrainStopsPayload,
  UpdatePayload,
  UpdateResult,
} from './types';

const API_BASE = '/api';

async function json<T>(path: string, init: RequestInit = {}): Promise<T> {
  const response = await fetch(API_BASE + path, {
    ...init,
    headers: {
      ...(init.body ? { 'content-type': 'application/json' } : {}),
      ...(init.headers || {}),
    },
  });
  if (!response.ok) {
    const text = await response.text().catch(() => '');
    throw new Error(text.trim() || 'HTTP ' + response.status);
  }
  return await response.json() as T;
}

function post<T>(path: string, body: unknown): Promise<T> {
  return json<T>(path, { method: 'POST', body: JSON.stringify(body) });
}

function put<T>(path: string, body: unknown): Promise<T> {
  return json<T>(path, { method: 'PUT', body: JSON.stringify(body) });
}

export const api = {
  bootstrap(): Promise<AppBootstrap> {
    return json<AppBootstrap>('/meta');
  },

  search(payload: SearchPayload): Promise<SearchResultPayload> {
    return post<SearchResultPayload>('/search', payload);
  },

  trainStops(code: string): Promise<TrainStopsPayload> {
    return json<TrainStopsPayload>('/train/stops?code=' + encodeURIComponent(code));
  },

  loadManualStops(): Promise<ManualStopsLoadResult> {
    return json<ManualStopsLoadResult>('/manual-stops');
  },

  saveManualStops(stops: ManualStop[]): Promise<ManualStopsSaveResult> {
    return put<ManualStopsSaveResult>('/manual-stops', { stops });
  },

  loadSeatRules(): Promise<SeatRulesLoadResult> {
    return json<SeatRulesLoadResult>('/seat-rules');
  },

  saveSeatRules(text: string): Promise<SeatRulesSaveResult> {
    return put<SeatRulesSaveResult>('/seat-rules', { text });
  },

  reload(): Promise<DataInfo> {
    return post<DataInfo>('/reload', {});
  },

  update(payload: UpdatePayload): Promise<UpdateResult> {
    return post<UpdateResult>('/update', payload);
  },

  loadDataSource(): Promise<DataSourceStatus> {
    return json<DataSourceStatus>('/data-source');
  },

  saveDataSource(url: string): Promise<DataSourceStatus> {
    return put<DataSourceStatus>('/data-source', { url });
  },

  clearDataSource(): Promise<{ saved: boolean }> {
    return json<{ saved: boolean }>('/data-source', { method: 'DELETE' });
  },

  loadOnlineConsent(): Promise<OnlineConsentStatus> {
    return json<OnlineConsentStatus>('/online-consent');
  },

  setOnlineConsent(enabled: boolean): Promise<OnlineConsentStatus> {
    return put<OnlineConsentStatus>('/online-consent', { enabled });
  },

  async loadSettings(): Promise<string> {
    const response = await fetch(API_BASE + '/settings');
    if (!response.ok) throw new Error('HTTP ' + response.status);
    return response.text();
  },

  async saveSettings(text: string): Promise<void> {
    const response = await fetch(API_BASE + '/settings', {
      method: 'PUT',
      headers: { 'content-type': 'text/plain; charset=utf-8' },
      body: text,
    });
    if (!response.ok) {
      const message = await response.text().catch(() => '');
      throw new Error(message.trim() || 'HTTP ' + response.status);
    }
  },

  async importDataFile(name: string, bytes: Uint8Array): Promise<void> {
    const body = bytes.buffer.slice(
      bytes.byteOffset,
      bytes.byteOffset + bytes.byteLength,
    ) as ArrayBuffer;
    const response = await fetch(
      API_BASE + '/data/import?name=' + encodeURIComponent(name),
      { method: 'POST', body },
    );
    if (!response.ok) {
      const message = await response.text().catch(() => '');
      throw new Error(message.trim() || 'HTTP ' + response.status);
    }
  },

  accountStatus(): Promise<AccountStatusPayload> {
    return json<AccountStatusPayload>('/account/status');
  },

  startAccountQr(): Promise<AccountQrPayload> {
    return post<AccountQrPayload>('/account/qr', {});
  },

  pollAccountQr(id: string): Promise<AccountQrPollPayload> {
    return post<AccountQrPollPayload>('/account/qr/poll', { id });
  },

  logoutAccount(): Promise<AccountStatusPayload> {
    return post<AccountStatusPayload>('/account/logout', {});
  },

  accountTrips(): Promise<AccountTripsPayload> {
    return json<AccountTripsPayload>('/account/trips');
  },
};
