/** UI 状态到产品搜索请求的适配层：只做字段映射，不触碰 DOM 或网络。 */
import { createSearchRequest } from '@yizhuan/core';
import type { SearchRequest } from '@yizhuan/core';
import { ALL_TRAIN_TYPES, type AppState } from './state';
import { parseHm } from '../shared/text';

function splitWords(text: string): string[] {
  return (text || '')
    .split(/[,，;；\s]+/)
    .map((item) => item.trim())
    .filter((item) => item.length > 0);
}

export function buildSearchRequest(current: AppState): SearchRequest {
  const selectedTypes = ALL_TRAIN_TYPES.filter((type) => current.types.indexOf(type) >= 0);
  const earliest = parseHm(current.departTime);
  const latest = parseHm(current.departTimeLatest);
  const arriveBefore = parseHm(current.arriveBefore);
  return createSearchRequest({
    maxTransfers: current.maxTransfers,
    minTransferMinutes: current.minTransfer,
    resultLimit: current.topK,
    allowedTypes: selectedTypes,
    bannedTrainNumbers: splitWords(current.banned),
    earliestDeparture: current.anyTime ? 0 : earliest >= 0 ? earliest : 0,
    latestDeparture: current.anyTime ? 1439 : latest >= 0 ? latest : 1439,
    latestArrival: arriveBefore >= 0 ? arriveBefore : 1439,
    arrivalMustBeSameDay: current.arriveSameDay,
    arrivalMustBeNextDay: current.arriveNextDay,
    anyDepartureTime: current.anyTime,
    includeSameCityAtOrigin: current.includeSameCityAtStart,
    includeSameCityAtDestination: current.includeSameCityAtDestination,
    allowOvernightTransfer: current.allowOvernightTransfer,
    restrictTransfersToStations: current.restrictTransfers,
    transferStations: splitWords(current.transferText),
    mustPassStations: current.mustPass ? splitWords(current.transferText) : [],
    excludeNoHardSeat: current.excludeNoHardSeat,
    excludeAllSoftSleeper: current.excludeSoftOnly,
  });
}
