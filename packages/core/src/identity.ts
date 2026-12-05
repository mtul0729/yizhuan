/** 稳定身份：12306 `train_no` 与站电报码，显示名只做查询索引。 */

export interface TrainIdentityRecord {
  /** 显示车次号，例如 G1。 */
  trainCode: string;
  /** 列车始发日，YYYY-MM-DD。 */
  serviceDate: string;
  /** 12306 内部车次号，例如 24000000G10L。 */
  trainNo: string;
  /** 获取身份时对应的日期快照版本。 */
  snapshotRevision?: number;
  /** 获取时间，Unix 毫秒。 */
  checkedAt: number;
  source: string;
  /** 来源优先级；省略时按 source 推导。 */
  sourcePriority?: number;
}

export interface StationIdentityRecord {
  stationName: string;
  telecode: string;
  source: string;
  updatedAt: number;
  sourcePriority?: number;
}

/** 身份来源优先级：人工最高，12306 次之，路路通离线包最低。 */
export function identitySourcePriority(source: string, explicit?: number): number {
  if (explicit !== undefined) return explicit;
  if (source === 'manual') return 400;
  if (source.indexOf('12306') === 0) return 100;
  if (source === 'lulutong') return 20;
  return 0;
}

export interface TrainIdentityWriter {
  writeTrains(records: TrainIdentityRecord[]): Promise<number>;
}

export interface IdentityCoverage {
  stationCount: number;
  trains: Array<{ serviceDate: string; count: number }>;
}
