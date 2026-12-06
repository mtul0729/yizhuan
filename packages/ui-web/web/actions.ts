/** 搜索用例：参数组装 → 服务端搜索 → 结果/错误写入状态，并持久化设置与历史。 */
import { AppSettings } from '../shared/settings';
import { todayLocalIso } from '../shared/text';
import { api } from './api/client';
import type { DataInfo, SearchResultPayload, UpdatePayload } from './api/types';
import {
  addLog,
  patch,
  pushHistory,
  state,
  type AppState,
  type DateOutcome,
} from './state';
import { currentSearchProfile } from './searchProfile';
import { searchDates } from './searchDates';
import { buildSearchRequest } from './searchRequest';
import { candidatePayload } from './candidateNames';

let initPromise: Promise<void> | null = null;

async function saveSettings(): Promise<void> {
  const settings = new AppSettings();
  settings.dataDir = state.dataInfo?.paths.dataDir || '';
  settings.fromStation = state.from;
  settings.fromCity = state.fromCity;
  settings.toStation = state.to;
  settings.toCity = state.toCity;
  settings.departDate = state.departDate;
  settings.departTime = state.departTime;
  settings.departTimeLatest = state.departTimeLatest;
  settings.arriveBefore = state.arriveBefore;
  settings.arriveSameDay = state.arriveSameDay;
  settings.arriveNextDay = state.arriveNextDay;
  settings.allowOvernightTransfer = state.allowOvernightTransfer;
  settings.adjacentDates = state.adjacentDates;
  settings.transferText = state.transferText;
  settings.restrictTransfers = state.restrictTransfers;
  settings.mustPassTransfer = state.mustPass;
  settings.maxTransfers = state.maxTransfers;
  settings.minTransfer = state.minTransfer;
  settings.topK = state.topK;
  settings.types = state.types;
  settings.banned = state.banned.replace(/\n/g, '\\n');
  settings.includeTemp = state.includeTemp;
  settings.addShiGang = state.addStations;
  settings.excludeNoHardSeat = state.excludeNoHardSeat;
  settings.excludeSoftOnly = state.excludeSoftOnly;
  settings.anyTime = state.anyTime;
  settings.fromHistory = state.fromHistory.slice(0, 15);
  settings.toHistory = state.toHistory.slice(0, 15);
  await api.saveSettings(settings.toText());
}

export function initializeApp(): Promise<void> {
  if (!initPromise) initPromise = doInitialize();
  return initPromise;
}

async function doInitialize(): Promise<void> {
  try {
    const boot = await api.bootstrap();
    const settings = AppSettings.fromText(boot.settings);
    if (!settings.dataDir) settings.dataDir = boot.data.paths.dataDir;
    patch({
      from: settings.fromStation,
      fromCity: settings.fromCity || '',
      to: settings.toStation,
      toCity: settings.toCity || '',
      departDate: todayLocalIso(),
      departTime: settings.departTime || '07:00',
      departTimeLatest: settings.departTimeLatest || '23:59',
      arriveBefore: settings.arriveBefore || '',
      arriveSameDay: settings.arriveSameDay,
      arriveNextDay: settings.arriveNextDay,
      allowOvernightTransfer: settings.allowOvernightTransfer,
      adjacentDates: settings.adjacentDates,
      anyTime: settings.anyTime,
      includeSameCityAtStart: Boolean(settings.fromCity),
      includeSameCityAtDestination: Boolean(settings.toCity),
      maxTransfers: settings.maxTransfers,
      minTransfer: settings.minTransfer,
      topK: settings.topK,
      types: settings.types || 'GDCSTKZNVY',
      banned: settings.banned,
      restrictTransfers: settings.restrictTransfers,
      transferText: settings.transferText,
      mustPass: settings.mustPassTransfer,
      excludeNoHardSeat: settings.excludeNoHardSeat,
      excludeSoftOnly: settings.excludeSoftOnly,
      includeTemp: settings.includeTemp,
      addStations: settings.addShiGang,
      fromHistory: settings.fromHistory.slice(0, 15),
      toHistory: settings.toHistory.slice(0, 15),
      notice:
        boot.dataError ||
        (boot.capabilities.canNetwork
          ? ''
          : '当前环境未联网，停运核验与一键更新不可用，离线查询照常可用'),
      dataInfo: boot.data,
      capabilities: boot.capabilities,
      stations: boot.data.stationNames || [],
      cities: boot.data.cities || [],
    });
    patch({ initialized: true, error: '' });
  } catch (error) {
    patch({
      initialized: true,
      error: '初始化失败：' + (error instanceof Error ? error.message : String(error)),
    });
  }
}

export async function reloadCoreData(): Promise<DataInfo> {
  const info = await api.reload();
  patch({
    dataInfo: info,
    stations: info.stationNames || [],
    cities: info.cities || [],
    error: '',
  });
  return info;
}

export async function runSearch(
  overrides: Partial<AppState> = {},
): Promise<SearchResultPayload | null> {
  const current: AppState = { ...state, ...overrides };
  if (!current.from.trim() || !current.to.trim()) {
    patch({ error: '请填写出发站与目的站' });
    return null;
  }
  patch({
    loading: true,
    error: '',
    notice: current.departDate
      ? '正在读取 ' + current.departDate + ' 的时刻表；本机缺少该日期快照时会先自动补全。'
      : '',
  });
  try {
    const baseDate = current.departDate || todayLocalIso();
    const options = buildSearchRequest({
      ...current,
      includeSameCityAtStart:
        current.includeSameCityAtStart || Boolean(current.fromCity),
      includeSameCityAtDestination:
        current.includeSameCityAtDestination || Boolean(current.toCity),
    });
    const queries = searchDates(baseDate, current.adjacentDates);
    const originCandidates = candidatePayload(
      current.from,
      current.fromCity,
      current.fromCandidates,
      current.cities,
    );
    const destinationCandidates = candidatePayload(
      current.to,
      current.toCity,
      current.toCandidates,
      current.cities,
    );
    const results: DateOutcome[] = await Promise.all(
      queries.map(async (query): Promise<DateOutcome> => {
        try {
          const outcome = await api.search({
            from: current.from.trim(),
            to: current.to.trim(),
            originCandidates,
            destinationCandidates,
            options,
            mode: current.mode,
            slack: current.slack,
            travelDate: query.date,
            profile: currentSearchProfile(),
          });
          return { ...query, outcome, error: '' };
        } catch (error) {
          return {
            ...query,
            outcome: null,
            error: error instanceof Error ? error.message : String(error),
          };
        }
      }),
    );
    const anchor = results.find((item) => item.date === baseDate) || results[0];
    const shown =
      (anchor.outcome ? anchor : results.find((item) => item.outcome)) || anchor;
    const notices: string[] = [];
    for (const item of results) {
      for (const text of [
        item.outcome?.staleNotice,
        item.outcome?.discoveryNotice,
        item.outcome?.networkNotice,
      ]) {
        if (text && notices.indexOf(text) < 0) notices.push(text);
      }
      if (item.error) notices.push(item.label + ' ' + item.date + ' 查询失败：' + item.error);
    }
    if (queries.length > 1 && anchor !== shown) {
      notices.push('当天查询未成功，先显示' + shown.label + '的结果。');
    }
    const others = results
      .filter((item) => item !== anchor)
      .reduce((sum, item) => sum + (item.outcome?.journeys.length || 0), 0);
    if (queries.length > 1 && anchor.outcome?.journeys.length === 0 && others > 0) {
      notices.push('当天没有方案；前一天/后一天共有 ' + others + ' 条，可切换日期查看。');
    }
    const allEmpty = results.every((item) => (item.outcome?.journeys.length || 0) === 0);
    patch({
      outcome: shown.outcome,
      dateOutcomes: queries.length > 1 ? results : [],
      loading: false,
      notice: notices.join(' '),
      error: allEmpty ? shown.outcome?.text || '没有找到符合条件的方案' : '',
    });
    pushHistory('from', current.fromCity || current.from);
    pushHistory('to', current.toCity || current.to);
    void saveSettings();
    return shown.outcome;
  } catch (error) {
    patch({
      loading: false,
      dateOutcomes: [],
      error: '搜索失败：' + (error instanceof Error ? error.message : String(error)),
    });
    return null;
  }
}

export async function copyResult(): Promise<boolean> {
  const outcome = state.outcome;
  if (!outcome) return false;
  try {
    await navigator.clipboard.writeText(outcome.text);
    return true;
  } catch (error) {
    patch({ error: '复制失败：' + (error instanceof Error ? error.message : String(error)) });
    return false;
  }
}

export async function runUpdate(payload: UpdatePayload): Promise<void> {
  state.logs = [];
  patch({ error: '' });
  addLog('开始检查远端数据版本……');
  try {
    const result = await api.update(payload);
    result.logs.forEach((line) => addLog(line));
    addLog(result.message || '更新完成');
    if (result.success) {
      await reloadCoreData();
      addLog('数据已重新载入。');
    }
  } catch (error) {
    addLog('更新失败：' + (error instanceof Error ? error.message : String(error)));
    patch({ error: '一键更新失败，旧数据保持不变' });
  }
}
