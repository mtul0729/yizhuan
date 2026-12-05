/**
 * 日期快照读取契约：核心只认这个接口，不关心正文存在 SQLite、HTTP 还是构建产物里。
 */

export interface SnapshotRecord {
  /** 始发日，YYYY-MM-DD。 */
  serviceDate: string;
  text: string;
  trainCount: number;
  dataVersion: string;
  fetchedAt: string;
  source: string;
  /** 同一服务日每次正文变化递增；逐车状态用它判断是否已过期。 */
  revision?: number;
  /** 正文的 sha256；重复抓取相同内容时不提升 revision。 */
  contentHash?: string;
}

export interface SnapshotMeta {
  serviceDate: string;
  trainCount: number;
  dataVersion: string;
  fetchedAt: string;
  source: string;
  revision?: number;
  contentHash?: string;
}

export interface SnapshotWriteOptions {
  /** 车次数；省略时从表头“共计 N 趟”读取。 */
  trainCount?: number;
  dataVersion?: string;
  fetchedAt?: string;
  source?: string;
}

/** 查询窗口的只读数据源。空窗口返回空数组，不抛错。 */
export interface SnapshotSource {
  readWindow(from: string, to: string): Promise<SnapshotRecord[]>;
  /** 距参考日最近的一份快照，用于主表为空时建立站点索引。 */
  nearest(referenceDate: string): Promise<SnapshotRecord | null>;
}

/** 更新器写入日期快照的最小能力。 */
export interface SnapshotWriter {
  write(
    serviceDate: string,
    text: string,
    options?: SnapshotWriteOptions,
  ): Promise<SnapshotMeta>;
}
