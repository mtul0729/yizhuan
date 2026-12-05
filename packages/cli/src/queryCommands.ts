/** `hubs`、`stations`、`info`、`stops` 等只读查询命令。 */
import {
  formatHmWithDay,
  hubRecommendationText,
  normalizeTrainCode,
  type TimetableData,
  type Train,
} from '@train-transfer/core';
import {
  UsageError,
  assertKnown,
  assertPositionals,
  has,
  num,
  type ParsedArgs,
} from './args';
import {
  HUBS_OPTIONS,
  STATIONS_OPTIONS,
  STOPS_OPTIONS,
  parseTypes,
  writeJson,
} from './cliSupport';
import { loadData } from './loadData';

export async function runHubs(args: ParsedArgs): Promise<void> {
  assertKnown(args, HUBS_OPTIONS);
  assertPositionals(args, 2, 2, 'train-transfer hubs <出发站> <目的站> [选项]');
  const from = args.positionals[0].trim();
  const to = args.positionals[1].trim();
  if (!from || !to) throw new UsageError('出发站和目的站不能为空');

  const { engine, data, location } = await loadData(args, false);
  const fromId = engine.resolveStation(from);
  const toId = engine.resolveStation(to);
  if (fromId < 0) throw new UsageError('没有找到出发站“' + from + '”。');
  if (toId < 0) throw new UsageError('没有找到目的站“' + to + '”。');
  if (fromId === toId) throw new UsageError('出发站与目的站相同。');

  const limit = num(args, 'limit', 10, 1, 40);
  const hubs = engine.recommendHubs(from, to, {
    allowedTypes: new Set(parseTypes(args)),
    includeSameCityAtOrigin: has(args, 'same-city'),
    limit,
  });
  const fromName = data.stations[fromId].name;
  const toName = data.stations[toId].name;

  if (has(args, 'json')) {
    writeJson({
      from: fromName,
      to: toName,
      dataVersion: data.dataVersion,
      dataDate: data.serviceDate,
      dataDir: location.dir,
      count: hubs.length,
      hubs,
    });
    return;
  }

  if (hubs.length === 0) {
    process.stdout.write('没有找到可用的中转枢纽（两端没有共同直达站）。\n');
    return;
  }
  process.stdout.write('【' + fromName + ' → ' + toName + '】中转枢纽推荐\n\n');
  process.stdout.write(hubRecommendationText(hubs, { limit }) + '\n');
}

export async function runStations(args: ParsedArgs): Promise<void> {
  assertKnown(args, STATIONS_OPTIONS);
  assertPositionals(args, 0, 1, 'train-transfer stations [关键字] [--limit N]');
  const keyword = (args.positionals[0] || '').trim();
  const limit = num(args, 'limit', 30, 1, 5000);
  const { data, location } = await loadData(args, false);
  const needle = keyword.toLowerCase();
  const matches = data.displayOrder
    .map((id) => data.stations[id])
    .filter((station) => !needle || station.name.toLowerCase().includes(needle));
  const selected = matches.slice(0, limit);

  if (has(args, 'json')) {
    writeJson({
      keyword,
      dataVersion: data.dataVersion,
      dataDate: data.serviceDate,
      dataDir: location.dir,
      count: matches.length,
      stations: selected.map((station) => ({ id: station.id, name: station.name })),
    });
    return;
  }

  if (matches.length === 0) {
    process.stdout.write('没有找到匹配的车站。\n');
    return;
  }
  process.stdout.write(selected.map((station) => station.name).join('\n') + '\n');
  if (matches.length > selected.length) {
    process.stderr.write('（共 ' + matches.length + ' 个，已显示前 ' + selected.length +
      ' 个；用 --limit 调整）\n');
  }
}

export async function runInfo(args: ParsedArgs): Promise<void> {
  assertKnown(args, []);
  assertPositionals(args, 0, 0, 'train-transfer info');
  const { data, location } = await loadData(args, false);
  if (has(args, 'json')) {
    writeJson({
      dataDir: location.dir,
      source: location.source,
      version: data.dataVersion,
      serviceDate: data.serviceDate,
      stationCount: data.stations.length,
      trainCount: data.trains.length,
    });
    return;
  }
  process.stdout.write(
    '数据目录：' + location.dir + '\n' +
    '数据来源：' + location.source + '\n' +
    '数据版本：' + (data.dataVersion || '—') + '\n' +
    '开行日期：' + (data.serviceDate || '—') + '\n' +
    '车站：' + data.stations.length + ' 个\n' +
    '车次：' + data.trains.length + ' 趟\n',
  );
}

function findTrains(data: TimetableData, query: string): Train[] {
  const code = query.trim().toUpperCase();
  const exact = data.trains.filter((train) => train.code.toUpperCase() === code);
  if (exact.length > 0) return exact;
  const normalized = normalizeTrainCode(code);
  return data.trains.filter((train) => normalizeTrainCode(train.code) === normalized);
}

interface StopJson {
  station: string;
  arrive: string;
  depart: string;
  arriveMinutes: number;
  departMinutes: number;
  platform: string;
}

function trainStopsJson(data: TimetableData, train: Train): StopJson[] {
  const stops: StopJson[] = [];
  for (let i = 0; i < train.stopCount(); i++) {
    const stationId = train.stopStation[i];
    stops.push({
      station: data.stations[stationId].name,
      arrive: formatHmWithDay(train.arr[i], 0),
      depart: formatHmWithDay(train.dep[i], 0),
      arriveMinutes: train.arr[i],
      departMinutes: train.dep[i],
      platform: data.getPlatform(train.code, stationId),
    });
  }
  return stops;
}

export async function runStops(args: ParsedArgs): Promise<void> {
  assertKnown(args, STOPS_OPTIONS);
  assertPositionals(args, 1, 1, 'train-transfer stops <车次>');
  const query = args.positionals[0].trim();
  if (!query) throw new UsageError('车次不能为空');
  const { data, location } = await loadData(args, true);
  const matches = findTrains(data, query);

  if (has(args, 'json')) {
    writeJson({
      query,
      dataVersion: data.dataVersion,
      dataDate: data.serviceDate,
      dataDir: location.dir,
      count: matches.length,
      trains: matches.map((train) => ({
        code: train.code,
        type: train.typeChar,
        stops: trainStopsJson(data, train),
      })),
    });
    return;
  }

  if (matches.length === 0) {
    process.stdout.write('没有找到车次 ' + query + '。\n');
    return;
  }
  for (const train of matches) {
    const stops = trainStopsJson(data, train);
    process.stdout.write(train.code + '  ' + stops[0].station + ' → ' +
      stops[stops.length - 1].station + '  ' + stops.length + ' 站\n');
    for (const stop of stops) {
      process.stdout.write(
        '  ' + stop.station + '\t' + stop.arrive + '\t' + stop.depart +
        (stop.platform ? '\t' + stop.platform + '站台' : '') + '\n',
      );
    }
    process.stdout.write('\n');
  }
}
