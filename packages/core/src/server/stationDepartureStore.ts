/**
 * 按站按日发车索引：从整日快照正文派生，不替代快照本身。
 *
 * 索引只回答“某站某天有哪些车、几点发”，用于跨日期与按站查询；
 * 具体换乘是否接得上仍由搜索器在实际停站上判断。
 */
import { Database } from 'bun:sqlite';
import { isIsoDate } from '../datedSnapshots';
import { ServiceCalendar } from '../serviceCalendar';
import { normalizeStationName } from '../stationCodes';
import { parseHm } from '../text';
import { openSnapshotsDb } from './snapshotsDb';
import { SqliteTrainOverrideStore } from './trainOverrideStore';
import { applyTrainOverrides } from '../trainOverride';
import {
  replaceSchedulesFromText,
  scheduleTablesReady,
} from './scheduleStore';

const TRAIN_CODE_RE = /^[A-Za-z][A-Za-z0-9]*(?:\/[A-Za-z0-9]+)*$/;
const NUMBER_ONLY_RE = /^\d{1,5}$/;
const STATION_SUFFIXES = ['火车站', '车站', '站'];

export interface StationDepartureRecord {
  serviceDate: string;
  stationName: string;
  stationCode: string;
  trainCode: string;
  trainNo: string;
  /** 相对服务日 00:00 的绝对分钟，跨日车会大于 1440。 */
  depMin: number;
  stopSeq: number;
  cancelled: boolean;
}

export interface StationDepartureQuery {
  rows: StationDepartureRecord[];
  /** 查询区间内实际存在的服务日。 */
  dates: string[];
}

interface ParsedStop {
  name: string;
  arrAbs: number;
  depAbs: number;
}

interface ParsedTrain {
  code: string;
  cancelled: boolean;
  stops: ParsedStop[];
}

function isTrainCode(line: string): boolean {
  const text = line.trim();
  if (!text || text.length > 24) return false;
  if (text.indexOf('：') >= 0 || text.indexOf('，') >= 0 || text.indexOf('。') >= 0) {
    return false;
  }
  return NUMBER_ONLY_RE.test(text) || TRAIN_CODE_RE.test(text);
}

/** 索引与查询共用同一个站名键，避免“甲”和“甲站”被当成两个站。 */
function indexStationName(raw: string): string {
  const name = normalizeStationName(raw);
  if (!name) return '';
  for (let i = 0; i < STATION_SUFFIXES.length; i++) {
    const suffix = STATION_SUFFIXES[i];
    if (name.length > suffix.length && name.endsWith(suffix)) {
      return name.slice(0, name.length - suffix.length).trim();
    }
  }
  return name;
}

/**
 * 解析一份整日快照，产出该服务日的按站发车行。
 *
 * 终点站没有“发车”，因此不进入索引；停运车仍保留，`cancelled` 交给查询方
 * 决定是否展示或排除。解析失败的行直接跳过，不影响其他车次。
 */
export function parseStationDepartures(
  serviceDate: string,
  text: string,
  stationCodes: Map<string, string> = new Map(),
): Omit<StationDepartureRecord, 'trainNo'>[] {
  if (!isIsoDate(serviceDate)) return [];
  const lines = text.split(/\r?\n/);
  const result: Omit<StationDepartureRecord, 'trainNo'>[] = [];
  let current: ParsedTrain | null = null;
  let nextCancelled = false;

  const flush = (): void => {
    if (!current || current.stops.length < 2) {
      current = null;
      return;
    }
    const code = ServiceCalendar.baseCode(current.code);
    for (let i = 0; i < current.stops.length - 1; i++) {
      const stop = current.stops[i];
      if (!stop.name || stop.depAbs < 0) continue;
      const name = indexStationName(stop.name);
      if (!name) continue;
      result.push({
        serviceDate,
        stationName: name,
        stationCode: stationCodes.get(name) || '',
        trainCode: code,
        depMin: stop.depAbs,
        stopSeq: i,
        cancelled: current.cancelled,
      });
    }
    current = null;
  };

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (!line) continue;
    if (line.trim() === '@cancelled') {
      nextCancelled = true;
      continue;
    }
    if (line.indexOf('\t') >= 0) {
      if (!current) continue;
      const parts = line.split('\t');
      if (parts.length < 3) continue;
      const name = parts[0].trim();
      const arr = parseHm(parts[1]);
      const dep = parseHm(parts[2]);
      if (!name || arr < 0 || dep < 0) continue;
      const stops = current.stops;
      if (stops.length === 0) {
        const dwell = (dep - arr + 1440) % 1440;
        stops.push({ name, arrAbs: arr, depAbs: arr + dwell });
      } else {
        const prev = stops[stops.length - 1];
        const travel = (arr - (prev.depAbs % 1440) + 1440) % 1440;
        const arrAbs = prev.depAbs + travel;
        const dwell = (dep - arr + 1440) % 1440;
        stops.push({ name, arrAbs, depAbs: arrAbs + dwell });
      }
      continue;
    }
    if (!isTrainCode(line)) continue;
    flush();
    current = {
      code: line.trim().toUpperCase(),
      cancelled: nextCancelled,
      stops: [],
    };
    nextCancelled = false;
  }
  flush();
  return result;
}

/**
 * 解析每趟车的终到站名，键为基本车次。
 *
 * 按站发车索引不含终点站（终点没有发车），补全判断需要单独知道“终点是不是
 * 查询终点”，否则会把缺站误判成正常终到。只做一遍行扫描，不做时刻换算。
 */
export function parseTrainTerminals(text: string): Map<string, string> {
  const result = new Map<string, string>();
  const lines = text.split(/\r?\n/);
  let code = '';
  let last = '';
  const flush = (): void => {
    if (!code || !last) return;
    const name = indexStationName(last);
    if (name) result.set(code, name);
  };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (!line) continue;
    if (line.indexOf('\t') >= 0) {
      const name = line.split('\t')[0].trim();
      if (code && name) last = name;
      continue;
    }
    const textLine = line.trim();
    if (textLine === '@cancelled' || textLine.startsWith('@')) continue;
    if (!isTrainCode(textLine)) continue;
    flush();
    code = ServiceCalendar.baseCode(textLine.toUpperCase());
    last = '';
  }
  flush();
  return result;
}

function readStationCodes(db: Database): Map<string, string> {
  const rows = db
    .query('SELECT station_name, telecode FROM station_identity')
    .all() as Array<{ station_name: string; telecode: string }>;
  const codes = new Map<string, string>();
  for (let i = 0; i < rows.length; i++) {
    const name = indexStationName(rows[i].station_name);
    const code = String(rows[i].telecode || '');
    if (name && code) codes.set(name, code);
  }
  return codes;
}

/**
 * 重建某服务日的索引。调用方保证与快照正文写入使用同一连接；
 * `station_index_revision` 让旧快照只在首次查询时补索引。
 */
export function replaceStationDepartures(
  db: Database,
  serviceDate: string,
  revision: number,
  text: string,
): number {
  const stationCodes = readStationCodes(db);
  const rows = parseStationDepartures(serviceDate, text, stationCodes);
  const remove = db.query('DELETE FROM station_departure WHERE service_date = ?');
  const insert = db.query(`
    INSERT OR REPLACE INTO station_departure (
      service_date, station_name, station_code, train_code,
      dep_min, stop_seq, cancelled
    ) VALUES (?, ?, ?, ?, ?, ?, ?)
  `);
  const mark = db.query(`
    UPDATE dated_snapshot SET station_index_revision = ?
    WHERE service_date = ?
  `);
  const tx = db.transaction(() => {
    remove.run(serviceDate);
    for (let i = 0; i < rows.length; i++) {
      const row = rows[i];
      insert.run(
        row.serviceDate,
        row.stationName,
        row.stationCode,
        row.trainCode,
        row.depMin,
        row.stopSeq,
        row.cancelled ? 1 : 0,
      );
    }
    mark.run(revision, serviceDate);
  });
  tx();
  return rows.length;
}

/**
 * 从 `train_schedule` / `train_stop` 重建按站索引。
 *
 * 结构化表是事实源；终点站没有发车，不写入索引；车次使用基本车次，
 * 与正文解析路径保持一致。
 */
export function replaceStationDeparturesFromSchedules(
  db: Database,
  serviceDate: string,
  revision: number,
): number {
  if (!scheduleTablesReady(db)) return 0;
  const stationCodes = readStationCodes(db);
  const rows = db
    .query(`
      SELECT ts.train_code, ts.cancelled, st.station_name, st.station_code,
             st.stop_sequence, st.departure_minutes
      FROM train_schedule ts
      JOIN train_stop st
        ON st.service_date = ts.service_date AND st.train_code = ts.train_code
      WHERE ts.service_date = ?
      ORDER BY ts.train_code, st.stop_sequence
    `)
    .all(serviceDate) as Array<{
    train_code: string;
    cancelled: number;
    station_name: string;
    station_code: string;
    stop_sequence: number;
    departure_minutes: number;
  }>;

  const trains: Array<{
    code: string;
    cancelled: boolean;
    stops: Array<{
      name: string;
      code: string;
      depMin: number;
      stopSeq: number;
    }>;
  }> = [];
  for (let i = 0; i < rows.length; i++) {
    const row = rows[i];
    if (trains.length === 0 || trains[trains.length - 1].code !== row.train_code) {
      trains.push({
        code: row.train_code,
        cancelled: Number(row.cancelled || 0) !== 0,
        stops: [],
      });
    }
    trains[trains.length - 1].stops.push({
      name: row.station_name,
      code: row.station_code,
      depMin: Number(row.departure_minutes || 0),
      stopSeq: Number(row.stop_sequence || 0),
    });
  }

  const departures: Omit<StationDepartureRecord, 'trainNo'>[] = [];
  for (let i = 0; i < trains.length; i++) {
    const train = trains[i];
    if (train.stops.length < 2) continue;
    const code = ServiceCalendar.baseCode(train.code);
    for (let stopIndex = 0; stopIndex < train.stops.length - 1; stopIndex++) {
      const stop = train.stops[stopIndex];
      const name = indexStationName(stop.name);
      if (!name) continue;
      const stationCode = String(stop.code || '').trim().toUpperCase()
        || stationCodes.get(name)
        || '';
      departures.push({
        serviceDate,
        stationName: name,
        stationCode,
        trainCode: code,
        depMin: stop.depMin,
        stopSeq: stop.stopSeq,
        cancelled: train.cancelled,
      });
    }
  }

  const remove = db.query('DELETE FROM station_departure WHERE service_date = ?');
  const insert = db.query(`
    INSERT OR REPLACE INTO station_departure (
      service_date, station_name, station_code, train_code,
      dep_min, stop_seq, cancelled
    ) VALUES (?, ?, ?, ?, ?, ?, ?)
  `);
  const mark = db.query(`
    UPDATE dated_snapshot SET station_index_revision = ?
    WHERE service_date = ?
  `);
  remove.run(serviceDate);
  for (let i = 0; i < departures.length; i++) {
    const row = departures[i];
    insert.run(
      row.serviceDate,
      row.stationName,
      row.stationCode,
      row.trainCode,
      row.depMin,
      row.stopSeq,
      row.cancelled ? 1 : 0,
    );
  }
  mark.run(revision, serviceDate);
  return departures.length;
}

function hasSchedules(db: Database, serviceDate: string): boolean {
  if (!scheduleTablesReady(db)) return false;
  return db
    .query('SELECT 1 FROM train_schedule WHERE service_date = ? LIMIT 1')
    .get(serviceDate) !== null;
}

export class SqliteStationDepartureStore {
  private readonly db: Database;
  private readonly ownsDb: boolean;
  private readonly overrides: SqliteTrainOverrideStore;

  constructor(fileOrDb: string | Database) {
    if (typeof fileOrDb === 'string') {
      this.db = openSnapshotsDb(fileOrDb);
      this.ownsDb = true;
    } else {
      this.db = fileOrDb;
      this.ownsDb = false;
    }
    this.overrides = new SqliteTrainOverrideStore(this.db);
  }

  /**
   * 查询某站在日期区间内的发车。
   *
   * 第一次访问旧快照会先补建索引；之后只读 `station_departure`，
   * 不再解析整份时刻表正文。
   */
  query(station: string, from: string, to: string): StationDepartureQuery {
    const name = indexStationName(station);
    if (!name || !isIsoDate(from) || !isIsoDate(to) || from > to) {
      return { rows: [], dates: [] };
    }
    const snapshots = this.db
      .query(`
        SELECT service_date, revision, station_index_revision, text,
               data_version, source
        FROM dated_snapshot
        WHERE service_date BETWEEN ? AND ?
        ORDER BY service_date
      `)
      .all(from, to) as Array<{
        service_date: string;
        revision: number;
        station_index_revision: number;
        text: string;
        data_version: string;
        source: string;
      }>;
    for (let i = 0; i < snapshots.length; i++) {
      const snapshot = snapshots[i];
      if (Number(snapshot.station_index_revision || 0) === Number(snapshot.revision || 0)) {
        continue;
      }
      const revision = Number(snapshot.revision || 0);
      const tx = this.db.transaction(() => {
        if (!hasSchedules(this.db, snapshot.service_date)) {
          const merged = applyTrainOverrides(
            String(snapshot.text || ''),
            this.overrides.list(snapshot.service_date),
          );
          replaceSchedulesFromText(this.db, snapshot.service_date, merged, {
            dataVersion: String(snapshot.data_version || ''),
            source: String(snapshot.source || ''),
            revision,
          });
        }
        replaceStationDeparturesFromSchedules(this.db, snapshot.service_date, revision);
      });
      tx();
    }

    const rows = this.db
      .query(`
        SELECT d.service_date, d.station_name,
               COALESCE(NULLIF(d.station_code, ''), si.telecode, '') AS station_code,
               d.train_code,
               COALESCE(i.train_no, '') AS train_no,
               d.dep_min, d.stop_seq, d.cancelled
        FROM station_departure d
        JOIN dated_snapshot s ON s.service_date = d.service_date
        LEFT JOIN station_identity si ON si.station_name = d.station_name
        LEFT JOIN train_identity i
          ON i.train_code = d.train_code
         AND i.service_date = d.service_date
         AND i.snapshot_revision = s.revision
        WHERE d.station_name = ?
          AND d.service_date BETWEEN ? AND ?
        ORDER BY d.service_date, d.dep_min, d.train_code, d.stop_seq
      `)
      .all(name, from, to) as Array<Record<string, unknown>>;
    return {
      dates: snapshots.map((snapshot) => snapshot.service_date),
      rows: rows.map((row) => ({
        serviceDate: String(row.service_date || ''),
        stationName: String(row.station_name || ''),
        stationCode: String(row.station_code || ''),
        trainCode: String(row.train_code || ''),
        trainNo: String(row.train_no || ''),
        depMin: Number(row.dep_min || 0),
        stopSeq: Number(row.stop_seq || 0),
        cancelled: Number(row.cancelled || 0) !== 0,
      })),
    };
  }

  close(): void {
    if (this.ownsDb) this.db.close();
  }
}
