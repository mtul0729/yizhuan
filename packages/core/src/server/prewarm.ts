/**
 * 空闲预建：按固定间隔为未来若干服务日补快照。
 *
 * 预建只复用按需同步的窗口与预算，失败只写账本，不影响查询；默认关闭，
 * 由服务端显式启用或通过 CLI `snapshots prewarm` 交给外部调度。
 */
import { isoDate } from '../text';
import {
  SnapshotSynchronizer,
  type SnapshotSynchronizerOptions,
  type SnapshotSyncReport,
} from './snapshotSync';

const MINUTE = 60 * 1000;
const HOUR = 60 * MINUTE;

export interface SnapshotPrewarmerOptions extends SnapshotSynchronizerOptions {
  /** 乘车日后再看几天到达；默认 6，即今天起 7 个未来服务日（窗口另含回看 2 天）。 */
  days?: number;
  /** 单次预建最多刷新几个服务日，默认 2。 */
  budget?: number;
  /** 忽略 TTL 与失败退避，强制刷新整窗。 */
  force?: boolean;
  /** 两次预建的间隔，默认 6 小时。 */
  intervalMs?: number;
  /** 启动后首次预建的延迟，默认 5 分钟。 */
  initialDelayMs?: number;
  /** 生成今天日期；测试注入。 */
  today?: () => string;
  /** 清理时保留过去几天，默认 3。 */
  keepPastDays?: number;
  /** 清理时保留未来几天；省略时未来日期全保留。 */
  keepFutureDays?: number;
  /** 至少保留最新几份快照，默认 1。 */
  keepMinSnapshots?: number;
  onReport?: (report: SnapshotSyncReport) => void;
  onError?: (error: unknown) => void;
}

export class SnapshotPrewarmer {
  private readonly options: SnapshotPrewarmerOptions;
  private readonly days: number;
  private readonly budget: number;
  private readonly intervalMs: number;
  private readonly initialDelayMs: number;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private running = false;
  private stopped = true;

  constructor(options: SnapshotPrewarmerOptions) {
    this.options = options;
    this.days = Math.max(0, Math.floor(options.days ?? 6));
    this.budget = Math.max(0, Math.floor(options.budget ?? 2));
    this.intervalMs = Math.max(MINUTE, Math.floor(options.intervalMs ?? 6 * HOUR));
    this.initialDelayMs = Math.max(0, Math.floor(options.initialDelayMs ?? 5 * MINUTE));
  }

  /** 启动后台定时器；重复调用无副作用。定时器 unref，不阻止进程退出。 */
  start(): void {
    if (!this.stopped) return;
    this.stopped = false;
    this.schedule(this.initialDelayMs);
  }

  stop(): void {
    this.stopped = true;
    if (this.timer !== null) {
      clearTimeout(this.timer);
      this.timer = null;
    }
  }

  /**
   * 立即预建一次。上一轮尚未结束时返回 null，避免同一进程内叠加同步。
   * 失败写账本并通过 onError 报告，不抛出。
   */
  async runOnce(): Promise<SnapshotSyncReport | null> {
    if (this.running) return null;
    this.running = true;
    const today = this.options.today ? this.options.today() : isoDate(new Date());
    const sync = new SnapshotSynchronizer({
      ...this.options,
      ttlMs: this.options.ttlMs ?? 6 * HOUR,
    });
    try {
      const report = await sync.syncWindow(
        today,
        this.days,
        this.budget,
        this.options.force === true,
      );
      await sync.prune({
        today,
        keepPastDays: this.options.keepPastDays,
        keepFutureDays: this.options.keepFutureDays,
        keepMinSnapshots: this.options.keepMinSnapshots,
      });
      this.options.onReport?.(report);
      return report;
    } catch (error) {
      this.options.onError?.(error);
      this.options.log?.(
        '空闲预建失败：' + (error instanceof Error ? error.message : String(error)),
      );
      return null;
    } finally {
      sync.close();
      this.running = false;
    }
  }

  private schedule(delayMs: number): void {
    this.timer = setTimeout(() => {
      this.timer = null;
      void this.tick();
    }, delayMs);
    const timer = this.timer as unknown as { unref?: () => void };
    if (typeof timer.unref === 'function') timer.unref();
  }

  private async tick(): Promise<void> {
    if (this.stopped) return;
    await this.runOnce();
    if (this.stopped) return;
    this.schedule(this.intervalMs);
  }
}
