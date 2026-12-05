/** 快照正文中的稳定身份元数据：车次 `train_no` 与站电报码。 */
import { ServiceCalendar } from './serviceCalendar';
import { normalizeStationName } from './stationCodes';

const TRAIN_CODE_RE = /^[A-Za-z][A-Za-z0-9]*(?:\/[A-Za-z0-9]+)*$/;
const NUMBER_ONLY_RE = /^\d{1,5}$/;
const TELE_CODE_RE = /^[A-Z]{3}$/;
const TRAIN_NO_RE = /^[0-9A-Za-z]{6,24}$/;
const STATION_SUFFIXES = ['火车站', '车站', '站'];

function isTrainCode(line: string): boolean {
  const text = line.trim();
  if (!text || text.length > 24) return false;
  if (text.indexOf('：') >= 0 || text.indexOf('，') >= 0 || text.indexOf('。') >= 0) {
    return false;
  }
  return NUMBER_ONLY_RE.test(text) || TRAIN_CODE_RE.test(text);
}

/** 站名归一键：去掉展示后缀，与按站索引共用同一套规则。 */
export function stationKeyOf(raw: string): string {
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

/** 解析 `@train_no 24000000G10L`；格式不合法时返回空串。 */
export function snapshotTrainNo(line: string): string {
  const text = line.trim();
  if (!text.startsWith('@train_no')) return '';
  const value = text.slice('@train_no'.length).replace(/^[=:：\s]+/, '').trim();
  return TRAIN_NO_RE.test(value) ? value : '';
}

function isTrainNoMetadata(line: string): boolean {
  return /^@train_no(?:[=:：\s]|$)/.test(line.trim());
}

/**
 * 只保留影响排班的正文，供 revision / content_hash 使用。
 *
 * `@train_no` 和停靠站第四列电报码是稳定身份元数据，补齐或更新它们不应让
 * 逐车开行状态失效，因此不参与内容哈希。
 */
export function stripSnapshotIdentityMetadata(text: string): string {
  const lines = text.split(/\r?\n/);
  const result: string[] = [];
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (isTrainNoMetadata(line)) continue;
    if (line.indexOf('\t') >= 0) {
      const parts = line.split('\t');
      if (parts.length >= 4 && TELE_CODE_RE.test(parts[3].trim().toUpperCase())) {
        result.push(parts.slice(0, 3).join('\t'));
        continue;
      }
    }
    result.push(line);
  }
  return result.join('\n');
}

/**
 * 将已知稳定身份写入快照正文；函数幂等，已有元数据会先被移除再按表重建。
 *
 * - 车次：在车次行前插入 `@train_no <12306 train_no>`。
 * - 停靠站：在 `站名<Tab>到达<Tab>出发` 后追加 3 位电报码。
 */
export function enrichSnapshotIdentity(
  text: string,
  trainNos: ReadonlyMap<string, string>,
  stationCodes: ReadonlyMap<string, string>,
): string {
  const newline = text.indexOf('\r\n') >= 0 ? '\r\n' : '\n';
  const lines = stripSnapshotIdentityMetadata(text).split('\n');
  const result: string[] = [];
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (line.indexOf('\t') >= 0) {
      const parts = line.split('\t');
      if (parts.length >= 3) {
        const code = stationCodes.get(stationKeyOf(parts[0]));
        if (code) {
          result.push(parts.slice(0, 3).join('\t') + '\t' + code);
          continue;
        }
      }
      result.push(line);
      continue;
    }
    if (isTrainCode(line)) {
      const trainNo = trainNos.get(ServiceCalendar.baseCode(line));
      if (trainNo && TRAIN_NO_RE.test(trainNo)) {
        result.push('@train_no ' + trainNo);
      }
    }
    result.push(line);
  }
  return result.join(newline);
}
