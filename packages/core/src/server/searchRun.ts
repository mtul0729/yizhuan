/**
 * 查询级搜索执行器：统一快照就绪、按查询补全、搜索、失效重跑与观测。
 *
 * Web 与 CLI 只负责把各自的运行时依赖适配成 snapshot / discovery 端口；
 * 失败降级和重跑策略集中在这里，避免两个入口各自复制一套流程。
 */
import type { SearchEngine, SearchExtras, SearchMode } from '../searchEngine';
import { isoDate } from '../text';
import type {
  Journey,
  PerfProfile,
  SearchOptions,
  SearchOutcome,
} from '../types';
import {
  DEFAULT_TRANSFER_MAX_JOURNEYS,
  discoveryNotice,
} from './searchNotice';
import type {
  DiscoverTransferResult,
  DiscoverWindowResult,
  DiscoveryPlanEffectDelta,
  SnapshotSyncReport,
} from './searchPortTypes';

export type SearchRunSyncPolicy = 'off' | 'if-missing' | 'always';
export type SearchRunSyncStatus = 'noop' | 'fresh' | 'synced' | 'failed';

export interface SearchRunSyncResult {
  status: SearchRunSyncStatus;
  report?: SnapshotSyncReport;
  /** 用户可读的同步失败提示；成功或未同步时为空。 */
  notice: string;
}

export type SearchRunEngine = Pick<
  SearchEngine,
  'getData' | 'resolveStation' | 'search' | 'invalidateSnapshotWindow'
>;

export interface SearchRunSnapshotPort {
  has(serviceDate: string): boolean;
  sync(serviceDate: string, days: number): Promise<SnapshotSyncReport>;
}

export interface SearchRunDiscoveryPort {
  direct(input: {
    serviceDate: string;
    from: string;
    to: string;
  }): Promise<DiscoverWindowResult>;
  transfer(input: {
    journeys: readonly Journey[];
    from: string;
    to: string;
  }): Promise<DiscoverTransferResult>;
  recordPlanEffect?(input: DiscoveryPlanEffectDelta): void;
}

export interface SearchRunRequest {
  from: string;
  to: string;
  options: SearchOptions;
  profile: PerfProfile;
  travelDate?: Date;
  mode?: SearchMode;
  slack?: number;
  verifyOnline?: boolean;
}

export interface SearchRunResult {
  outcome: SearchOutcome;
  sync: SearchRunSyncResult;
  pending: number;
  discoveryNotice: string;
}

export interface SearchRunnerOptions {
  engine: SearchRunEngine;
  snapshot?: SearchRunSnapshotPort;
  discovery?: SearchRunDiscoveryPort;
  syncPolicy?: SearchRunSyncPolicy;
  /** 同步失败后的退避时间；默认 10 分钟。 */
  syncRetryMs?: number;
  now?: () => number;
  log?: (line: string) => void;
}

const DEFAULT_SYNC_RETRY_MS = 10 * 60 * 1000;

function noSync(): SearchRunSyncResult {
  return { status: 'noop', notice: '' };
}

function localSearchExtras(
  request: SearchRunRequest,
  travelDate: Date | undefined,
): SearchExtras {
  return {
    mode: request.mode,
    slack: request.slack,
    travelDate,
    verifyOnline: request.verifyOnline,
  };
}

/**
 * 查询执行器。syncFailures 只在实例内保留；Web 复用一个实例得到退避，
 * CLI 每次命令创建一个实例即可。
 */
export class SearchRunner {
  private readonly engine: SearchRunEngine;
  private readonly snapshot: SearchRunSnapshotPort | null;
  private readonly discovery: SearchRunDiscoveryPort | null;
  private readonly syncPolicy: SearchRunSyncPolicy;
  private readonly syncRetryMs: number;
  private readonly now: () => number;
  private readonly log: (line: string) => void;
  private readonly syncFailures = new Map<string, number>();

  constructor(options: SearchRunnerOptions) {
    this.engine = options.engine;
    this.snapshot = options.snapshot || null;
    this.discovery = options.discovery || null;
    this.syncPolicy = options.syncPolicy || (this.snapshot ? 'if-missing' : 'off');
    this.syncRetryMs = Math.max(0, options.syncRetryMs ?? DEFAULT_SYNC_RETRY_MS);
    this.now = options.now || Date.now;
    this.log = options.log || (() => undefined);
  }

  async run(request: SearchRunRequest): Promise<SearchRunResult> {
    const travelDate = validDate(request.travelDate);
    const travelIso = travelDate ? isoDate(travelDate) : '';
    let sync = noSync();
    let pending = 0;

    if (travelIso) {
      sync = await this.prepareSnapshot(travelIso, request.options.maxArrivalDays);
      if (sync.status === 'synced') this.engine.invalidateSnapshotWindow();
    }

    const runSearch = (): Promise<SearchOutcome> =>
      this.engine.search(
        request.from,
        request.to,
        request.options,
        request.profile,
        localSearchExtras(request, travelDate),
      );

    const data = this.engine.getData();
    const fromId = this.engine.resolveStation(request.from);
    const toId = this.engine.resolveStation(request.to);
    const canDiscover = !!travelIso && this.discovery !== null &&
      fromId >= 0 && toId >= 0 && fromId !== toId;
    // 同步失败且本地没有可用快照时，补全拿不到基线数据，直接跳过；
    // 若已有旧快照（always 模式），仍允许按查询补全。
    const directAllowed = sync.status !== 'failed' ||
      (this.snapshot ? this.snapshot.has(travelIso) : false);
    const fromName = fromId >= 0 ? data.stations[fromId].name : request.from;
    const toName = toId >= 0 ? data.stations[toId].name : request.to;

    if (canDiscover && directAllowed) {
      try {
        const direct = await this.discovery!.direct({
          serviceDate: travelIso,
          from: fromName,
          to: toName,
        });
        pending += direct.remaining;
        this.logDiscoveryResult('按查询补全', direct);
        if (direct.created + direct.updated > 0) this.engine.invalidateSnapshotWindow();
      } catch (error) {
        this.log('按查询补全失败（不影响搜索）：' + errorMessage(error));
      }
    }

    let outcome = await runSearch();
    if (
      canDiscover &&
      outcome.journeys.length > 0 &&
      outcome.journeys.length <= DEFAULT_TRANSFER_MAX_JOURNEYS
    ) {
      try {
        const plansBefore = outcome.journeys.length;
        const transfer = await this.discovery!.transfer({
          journeys: outcome.journeys,
          from: fromName,
          to: toName,
        });
        pending += transfer.remaining;
        for (let i = 0; i < transfer.results.length; i++) {
          this.logDiscoveryResult('按查询补全换乘段', transfer.results[i]);
        }
        if (transfer.changed) {
          this.engine.invalidateSnapshotWindow();
          outcome = await runSearch();
        }
        if (transfer.results.length > 0) {
          try {
            this.discovery!.recordPlanEffect?.({
              serviceDate: travelIso,
              fromStation: fromName,
              toStation: toName,
              plansBefore,
              plansAfter: outcome.journeys.length,
            });
          } catch (error) {
            this.log('换乘段规划效果写入失败（不影响搜索）：' + errorMessage(error));
          }
        }
      } catch (error) {
        this.log('换乘段补全失败（不影响搜索）：' + errorMessage(error));
      }
    }

    return {
      outcome,
      sync,
      pending,
      discoveryNotice: discoveryNotice(pending),
    };
  }

  private async prepareSnapshot(serviceDate: string, days: number): Promise<SearchRunSyncResult> {
    if (!this.snapshot || this.syncPolicy === 'off') return noSync();
    if (this.syncPolicy === 'if-missing' && this.snapshot.has(serviceDate)) {
      return { status: 'fresh', notice: '' };
    }
    const failedAt = this.syncFailures.get(serviceDate);
    if (failedAt !== undefined && this.now() - failedAt < this.syncRetryMs) {
      return {
        status: 'failed',
        notice: '自动补全 ' + serviceDate + ' 的时刻表未成功。',
      };
    }
    try {
      const report = await this.snapshot.sync(serviceDate, days);
      const ok = this.snapshot.has(serviceDate);
      if (ok) {
        this.syncFailures.delete(serviceDate);
        return { status: 'synced', report, notice: '' };
      }
      this.syncFailures.set(serviceDate, this.now());
      return {
        status: 'failed',
        report,
        notice: '自动补全 ' + serviceDate + ' 的时刻表未成功。',
      };
    } catch (error) {
      this.log('快照同步失败 ' + serviceDate + '：' + errorMessage(error));
      this.syncFailures.set(serviceDate, this.now());
      return {
        status: 'failed',
        notice: '自动补全 ' + serviceDate + ' 的时刻表未成功。',
      };
    }
  }

  private logDiscoveryResult(label: string, result: DiscoverWindowResult): void {
    if (result.created + result.updated > 0) {
      this.log(
        label + ' ' + result.serviceDate + ' ' + result.from + '→' + result.to +
        '：新增 ' + result.created + ' 趟、更新 ' + result.updated + ' 趟',
      );
    } else if (result.reason && result.reason.indexOf('失败') >= 0) {
      this.log(label + ' ' + result.serviceDate + '：' + result.reason);
    }
  }
}

function validDate(value: Date | undefined): Date | undefined {
  return value && !Number.isNaN(value.getTime()) ? value : undefined;
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

