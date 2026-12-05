//! 进程内共享的 12306 请求节流。
//!
//! 同类请求按“开始时间”排队，不同类互不影响。锁只在计算下一个可用时间
//! 时短暂持有，不会跨 `await`；因此并发任务会各自拿到错开的时间片，而不是
//! 每个任务单独 sleep 后一起冲出去。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tokio::time::Instant;

/// 需要独立限速的 12306 请求类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lane {
    /// 车站大屏：响应最大，单次可达数百 KB。
    StationBoard,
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
            Self::TrainIdentity => Duration::from_millis(140),
            Self::Online => Duration::from_millis(500),
        }
    }
}

/// 可独立构造的节流器；生产使用 [`global`]，测试和基准可建局部实例。
pub struct Pacer {
    next_start: Mutex<HashMap<Lane, Instant>>,
}

impl Pacer {
    pub fn new() -> Self {
        Self {
            next_start: Mutex::new(HashMap::new()),
        }
    }

    /// 占用该类别下一个开始时间，必要时等待。
    pub async fn wait(&self, lane: Lane) {
        let now = Instant::now();
        let start = {
            let mut next = self
                .next_start
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let start = next.get(&lane).copied().unwrap_or(now).max(now);
            next.insert(lane, start + lane.interval());
            start
        };
        let delay = start.saturating_duration_since(Instant::now());
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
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
}
