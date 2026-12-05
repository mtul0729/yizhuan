//! 进程内共享的 12306 请求节流。
//!
//! 同类请求按“开始时间”排队，不同类互不影响。锁只在计算下一个可用时间
//! 时短暂持有，不会跨 `await`；因此并发任务会各自拿到错开的时间片，而不是
//! 每个任务单独 sleep 后一起冲出去。收到明确的限流信号后只降速，不会因为
//! 单次成功就恢复，也不做自动加速。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tokio::time::Instant;

use crate::upstream_signal::UpstreamSignal;

/// 没有 `Retry-After` 时的最小限流冷却时间。
const RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(1);
/// 反复被限流时，lane 间隔最多放大到基线的 8 倍。
const MAX_INTERVAL_MULTIPLIER: u32 = 8;
/// 连续成功多少次后，才把放大后的间隔缩小一档。
const RECOVERY_SUCCESSES: u32 = 10;

/// 需要独立限速的 12306 请求类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lane {
    /// 车站大屏：响应最大，单次可达数百 KB。
    StationBoard,
    /// 单趟停站：响应约 1KB，单次约 128–136ms。
    TrainStops,
    /// 车次身份前缀搜索。
    TrainIdentity,
    /// 余票、票价、正晚点与账号请求。
    Online,
}

impl Lane {
    /// 当前保守间隔；来自迁移前的实现，后续由离线回放与真实采样统一调整。
    pub const fn interval(self) -> Duration {
        match self {
            Self::StationBoard => Duration::from_millis(70),
            // 与实测单次往返时间接近：串行补全不会额外变慢，同时限制并发查询的突发。
            Self::TrainStops => Duration::from_millis(140),
            Self::TrainIdentity => Duration::from_millis(140),
            Self::Online => Duration::from_millis(500),
        }
    }

    const fn max_interval(self) -> Duration {
        self.interval().saturating_mul(MAX_INTERVAL_MULTIPLIER)
    }
}

struct LaneState {
    next_start: Option<Instant>,
    interval: Duration,
    cooldown_until: Option<Instant>,
    success_streak: u32,
}

impl LaneState {
    fn new(lane: Lane) -> Self {
        Self {
            next_start: None,
            interval: lane.interval(),
            cooldown_until: None,
            success_streak: 0,
        }
    }
}

/// 可独立构造的节流器；生产使用 [`global`]，测试和基准可建局部实例。
pub struct Pacer {
    lanes: Mutex<HashMap<Lane, LaneState>>,
}

impl Pacer {
    pub fn new() -> Self {
        Self {
            lanes: Mutex::new(HashMap::new()),
        }
    }

    /// 占用该类别下一个开始时间，必要时等待。
    pub async fn wait(&self, lane: Lane) {
        let start = self.reserve(lane);
        let delay = start.saturating_duration_since(Instant::now());
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
    }

    /// 同步版本；只允许在阻塞调用栈中使用，不能从 async runtime 线程调用。
    pub fn wait_blocking(&self, lane: Lane) {
        let start = self.reserve(lane);
        let delay = start.saturating_duration_since(Instant::now());
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
    }

    /// 记录上游信号。只有明确限流才降速；成功只按固定窗口逐档恢复。
    pub fn observe(&self, lane: Lane, signal: UpstreamSignal) {
        let now = Instant::now();
        let mut lanes = self
            .lanes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let state = lanes.entry(lane).or_insert_with(|| LaneState::new(lane));
        match signal {
            UpstreamSignal::RateLimited { retry_after, .. } => {
                state.interval = state.interval.saturating_mul(2).min(lane.max_interval());
                let until = now + retry_after.unwrap_or(RATE_LIMIT_COOLDOWN);
                state.cooldown_until = Some(
                    state
                        .cooldown_until
                        .map_or(until, |cooldown| cooldown.max(until)),
                );
                state.next_start = Some(state.next_start.map_or(until, |next| next.max(until)));
                state.success_streak = 0;
            }
            UpstreamSignal::Ok => {
                if state.interval > lane.interval() {
                    state.success_streak = state.success_streak.saturating_add(1);
                    if state.success_streak >= RECOVERY_SUCCESSES {
                        state.interval = (state.interval / 2).max(lane.interval());
                        state.success_streak = 0;
                    }
                }
            }
            UpstreamSignal::Transient { .. }
            | UpstreamSignal::AuthRequired { .. }
            | UpstreamSignal::Permanent { .. } => {
                state.success_streak = 0;
            }
        }
    }

    fn reserve(&self, lane: Lane) -> Instant {
        let now = Instant::now();
        let mut lanes = self
            .lanes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let state = lanes.entry(lane).or_insert_with(|| LaneState::new(lane));
        let ready = state.next_start.unwrap_or(now).max(now);
        let start = state
            .cooldown_until
            .map_or(ready, |cooldown| ready.max(cooldown));
        state.next_start = Some(start + state.interval);
        start
    }

    #[cfg(test)]
    fn current_interval(&self, lane: Lane) -> Duration {
        let lanes = self
            .lanes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        lanes
            .get(&lane)
            .map_or_else(|| lane.interval(), |state| state.interval)
    }
}

impl Default for Pacer {
    fn default() -> Self {
        Self::new()
    }
}

fn global_pacer() -> &'static Pacer {
    static PACER: OnceLock<Pacer> = OnceLock::new();
    PACER.get_or_init(Pacer::new)
}

/// 使用进程级共享闸门等待一个请求时间片。
pub async fn wait(lane: Lane) {
    global_pacer().wait(lane).await;
}

/// 同步版进程级闸门。
pub fn wait_blocking(lane: Lane) {
    global_pacer().wait_blocking(lane);
}

/// 把一次响应信号交给进程级节流器。
pub fn observe(lane: Lane, signal: UpstreamSignal) {
    global_pacer().observe(lane, signal);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn same_lane_starts_are_spaced_even_when_tasks_are_concurrent() {
        let pacer = Arc::new(Pacer::new());
        let started = Instant::now();
        let mut tasks = Vec::new();
        for _ in 0..3 {
            let pacer = Arc::clone(&pacer);
            tasks.push(tokio::spawn(async move {
                pacer.wait(Lane::StationBoard).await;
            }));
        }
        for task in tasks {
            task.await.unwrap();
        }
        assert_eq!(
            started.elapsed(),
            Lane::StationBoard.interval() * 2,
            "三个请求应只相隔两个间隔"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn lanes_do_not_block_each_other() {
        let pacer = Arc::new(Pacer::new());
        let started = Instant::now();
        pacer.wait(Lane::StationBoard).await;
        pacer.wait(Lane::TrainStops).await;
        pacer.wait(Lane::TrainIdentity).await;
        pacer.wait(Lane::Online).await;
        assert_eq!(started.elapsed(), Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_request_does_not_push_the_next_start_further_out() {
        let pacer = Arc::new(Pacer::new());
        let started = Instant::now();
        pacer.wait(Lane::StationBoard).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        pacer.wait(Lane::StationBoard).await;
        assert_eq!(started.elapsed(), Duration::from_secs(1));
    }

    #[tokio::test(start_paused = true)]
    async fn retry_after_delays_requests_and_doubles_the_interval() {
        let pacer = Arc::new(Pacer::new());
        let started = Instant::now();
        pacer.observe(
            Lane::StationBoard,
            UpstreamSignal::RateLimited {
                status: 429,
                retry_after: Some(Duration::from_secs(3)),
            },
        );
        assert_eq!(
            pacer.current_interval(Lane::StationBoard),
            Lane::StationBoard.interval() * 2
        );

        pacer.wait(Lane::StationBoard).await;
        assert_eq!(started.elapsed(), Duration::from_secs(3));

        pacer.wait(Lane::StationBoard).await;
        assert_eq!(
            started.elapsed(),
            Duration::from_secs(3) + Lane::StationBoard.interval() * 2
        );
    }

    #[tokio::test(start_paused = true)]
    async fn missing_retry_after_uses_a_fixed_cooldown() {
        let pacer = Arc::new(Pacer::new());
        let started = Instant::now();
        pacer.observe(
            Lane::Online,
            UpstreamSignal::RateLimited {
                status: 403,
                retry_after: None,
            },
        );
        pacer.wait(Lane::Online).await;
        assert_eq!(started.elapsed(), RATE_LIMIT_COOLDOWN);
    }

    #[tokio::test(start_paused = true)]
    async fn train_stops_brake_is_independent_from_station_board() {
        let pacer = Arc::new(Pacer::new());
        pacer.observe(
            Lane::TrainStops,
            UpstreamSignal::RateLimited {
                status: 429,
                retry_after: None,
            },
        );
        assert_eq!(
            pacer.current_interval(Lane::TrainStops),
            Lane::TrainStops.interval() * 2
        );
        assert_eq!(
            pacer.current_interval(Lane::StationBoard),
            Lane::StationBoard.interval()
        );

        let started = Instant::now();
        pacer.wait(Lane::StationBoard).await;
        assert_eq!(started.elapsed(), Duration::ZERO);
        pacer.wait(Lane::TrainStops).await;
        assert_eq!(started.elapsed(), RATE_LIMIT_COOLDOWN);
    }

    #[tokio::test(start_paused = true)]
    async fn repeated_rate_limits_cap_backoff_and_successes_recover_one_step_at_a_time() {
        let pacer = Arc::new(Pacer::new());
        for _ in 0..10 {
            pacer.observe(
                Lane::TrainIdentity,
                UpstreamSignal::RateLimited {
                    status: 429,
                    retry_after: None,
                },
            );
        }
        assert_eq!(
            pacer.current_interval(Lane::TrainIdentity),
            Lane::TrainIdentity.max_interval()
        );

        for _ in 0..RECOVERY_SUCCESSES - 1 {
            pacer.observe(Lane::TrainIdentity, UpstreamSignal::Ok);
        }
        assert_eq!(
            pacer.current_interval(Lane::TrainIdentity),
            Lane::TrainIdentity.max_interval()
        );

        pacer.observe(Lane::TrainIdentity, UpstreamSignal::Ok);
        assert_eq!(
            pacer.current_interval(Lane::TrainIdentity),
            Lane::TrainIdentity.max_interval() / 2
        );

        for _ in 0..RECOVERY_SUCCESSES * 4 {
            pacer.observe(Lane::TrainIdentity, UpstreamSignal::Ok);
        }
        assert_eq!(
            pacer.current_interval(Lane::TrainIdentity),
            Lane::TrainIdentity.interval()
        );
    }

    #[tokio::test]
    async fn transient_errors_do_not_change_pacing() {
        let pacer = Arc::new(Pacer::new());
        pacer.observe(Lane::Online, UpstreamSignal::Transient { status: 503 });
        assert_eq!(
            pacer.current_interval(Lane::Online),
            Lane::Online.interval()
        );
    }
}
