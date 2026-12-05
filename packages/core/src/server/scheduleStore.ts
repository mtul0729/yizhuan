/**
 * 结构化时刻表：`train_schedule` / `train_stop` 的解析与整体替换。
 *
 * 快照正文仍是可重建的物化副本；结构化表是搜索与按站索引的事实源。
 * 迁移和运行期写入都走这里，避免 TypeScript 与 Rust 各写一套行格式。
 */
import type { Database } from 'bun:sqlite';
import { snapshotTrainNo, stationKeyOf } from '../snapshotIdentity';
import { parseHm } from '../text';
import { isTrainCodeLine } from '../trainOverride';

export interface ParsedScheduleStop {
  stationName: string;
  stationCode: string;
  arrivalMin: number;
  departureMin: number;
}

export interface ParsedSchedule {
  code: string;
  trainNo: string;
  cancelled: boolean;
  stops: ParsedScheduleStop[];
}

export interface ScheduleMeta {
  dataVersion: string;
  source: string;
  revision: number;
}

function isTelecode(value: string): boolean {
  const text = value.trim().toUpperCase();
  return /^[A-Z]{3}$/.test(text);
}

export function readStationCodes(db: Database): Map<string, string> {
  const rows = db
    .query('SELECT station_name, telecode FROM station_identity')
    .all() as Array<{ station_name: string; telecode: string }>;
  const stationCodes = new Map<string, string>();
  for (let i = 0; i < rows.length; i++) {
    const name = stationKeyOf(String(rows[i].station_name || ''));
    const code = String(rows[i].telecode || '').trim().toUpperCase();
    if (name && isTelecode(code)) stationCodes.set(name, code);
  }
  return stationCodes;
}

/**
 * 解析整日正文为车次与停站。
 *
 * 时间从服务日 00:00 起算，跨日停靠的绝对分钟会超过 1440；同一趟车连续
 * 重复的站名只保留第一次，和按站索引的解析口径保持一致。
 */
export function parseSnapshotSchedules(
  serviceDate: string,
  text: string,
  stationCodes: Map<string, string>,
): ParsedSchedule[] {
  if (!serviceDate) return [];
  const lines = text.replace(/\r\n?/g, '\n').split('\n');
  const schedules: ParsedSchedule[] = [];
  let current: ParsedSchedule | null = null;
  let nextCancelled = false;
  let nextTrainNo = '';

  const flush = (): void => {
    const schedule = current;
    current = null;
    if (!schedule || schedule.stops.length < 2) return;
    const stops: ParsedScheduleStop[] = [];
    let depAbs = 0;
    for (let i = 0; i < schedule.stops.length; i++) {
      const stop = schedule.stops[i];
      const dwell = (stop.departureMin - stop.arrivalMin + 1440) % 1440;
      let arrAbs: number;
      if (i === 0) {
        arrAbs = stop.arrivalMin;
        depAbs = arrAbs + dwell;
      } else {
        const travel = (stop.arrivalMin - (depAbs % 1440) + 1440) % 1440;
        arrAbs = depAbs + travel;
        depAbs = arrAbs + dwell;
      }
      const previous = stops[stops.length - 1];
      if (previous && previous.stationName === stop.stationName) continue;
      stops.push({
        stationName: stop.stationName,
        stationCode: stop.stationCode,
        arrivalMin: arrAbs,
        departureMin: depAbs,
      });
    }
    if (stops.length < 2) return;
    schedules.push({ ...schedule, stops });
  };

  for (const line of lines) {
    if (!line) continue;
    const trimmed = line.trim();
    if (trimmed === '@cancelled') {
      nextCancelled = true;
      continue;
    }
    if (trimmed.startsWith('@train_no')) {
      const trainNo = snapshotTrainNo(trimmed);
      if (trainNo) nextTrainNo = trainNo;
      continue;
    }
    if (line.indexOf('\t') >= 0) {
      if (!current) continue;
      const parts = line.split('\t');
      if (parts.length < 3) continue;
      const stationName = parts[0].trim();
      const arrivalMin = parseHm(parts[1]);
      const departureMin = parseHm(parts[2]);
      if (!stationName || arrivalMin < 0 || departureMin < 0) continue;
      const fourth = parts[3] ? parts[3].trim().toUpperCase() : '';
      const stationCode = isTelecode(fourth)
        ? fourth
        : stationCodes.get(stationKeyOf(stationName)) || '';
      current.stops.push({ stationName, stationCode, arrivalMin, departureMin });
      continue;
    }
    if (!isTrainCodeLine(trimmed)) continue;
    flush();
    current = {
      code: trimmed.toUpperCase(),
      trainNo: nextTrainNo,
      cancelled: nextCancelled,
      stops: [],
    };
    nextTrainNo = '';
    nextCancelled = false;
  }
  flush();
  return schedules;
}

export function sourcePriority(source: string): number {
  if (source.startsWith('12306')) return 100;
  if (source === 'lulutong') return 20;
  if (source === 'manual') return 400;
  return 0;
}

/** 结构化表由 v12 引入；更早的迁移步骤尚未建表时直接跳过。 */
export function scheduleTablesReady(db: Database): boolean {
  const row = db
    .query(
      "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'train_schedule' LIMIT 1",
    )
    .get();
  return row !== null;
}

export function deleteSchedules(db: Database, serviceDate: string): void {
  if (!scheduleTablesReady(db)) return;
  db.query('DELETE FROM train_stop WHERE service_date = ?').run(serviceDate);
  db.query('DELETE FROM train_schedule WHERE service_date = ?').run(serviceDate);
}

/** 用解析结果整体替换某服务日的结构化行。调用方负责事务边界。 */
export function replaceSchedules(
  db: Database,
  serviceDate: string,
  schedules: ParsedSchedule[],
  meta: ScheduleMeta,
): number {
  deleteSchedules(db, serviceDate);
  if (!scheduleTablesReady(db)) return 0;
  const insertSchedule = db.query(`
    INSERT INTO train_schedule (
      service_date, train_code, train_no, cancelled, data_version,
      source, source_priority, revision
    ) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
  `);
  const insertStop = db.query(`
    INSERT INTO train_stop (
      service_date, train_code, stop_sequence, station_name,
      station_code, arrival_minutes, departure_minutes
    ) VALUES (?, ?, ?, ?, ?, ?, ?)
  `);
  const priority = sourcePriority(meta.source);
  for (let i = 0; i < schedules.length; i++) {
    const schedule = schedules[i];
    insertSchedule.run(
      serviceDate,
      schedule.code,
      schedule.trainNo,
      schedule.cancelled ? 1 : 0,
      meta.dataVersion,
      meta.source,
      priority,
      meta.revision,
    );
    for (let stopIndex = 0; stopIndex < schedule.stops.length; stopIndex++) {
      const stop = schedule.stops[stopIndex];
      insertStop.run(
        serviceDate,
        schedule.code,
        stopIndex,
        stop.stationName,
        stop.stationCode,
        stop.arrivalMin,
        stop.departureMin,
      );
    }
  }
  return schedules.length;
}

/** 从整日正文（已合并覆盖）整体替换结构化行。 */
export function replaceSchedulesFromText(
  db: Database,
  serviceDate: string,
  text: string,
  meta: ScheduleMeta,
): number {
  if (!scheduleTablesReady(db)) return 0;
  const schedules = parseSnapshotSchedules(serviceDate, text, readStationCodes(db));
  return replaceSchedules(db, serviceDate, schedules, meta);
}
