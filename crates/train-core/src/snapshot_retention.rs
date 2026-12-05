//! 快照保留策略：计算保留窗口、受保护的最新快照与待删除日期。
//!
//! 核心只做纯计算；真正的 SQLite 删除由外壳执行，避免核心依赖数据库。

use std::collections::HashSet;

use crate::dated_snapshots::{add_days_iso, is_iso_date};

pub const DEFAULT_KEEP_PAST_DAYS: i32 = 3;
pub const DEFAULT_KEEP_MIN_SNAPSHOTS: usize = 1;
/// 不限制未来日期时使用的哨兵上界。
pub const KEEP_FUTURE_ALL: &str = "9999-12-31";

/// 清理选项，对齐 TypeScript `SnapshotRetentionOptions`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionOptions {
    pub today: String,
    pub keep_past_days: i32,
    pub keep_future_days: Option<i32>,
    pub keep_min_snapshots: usize,
}

impl RetentionOptions {
    pub fn new(today: &str) -> Self {
        Self {
            today: today.to_string(),
            keep_past_days: DEFAULT_KEEP_PAST_DAYS,
            keep_future_days: None,
            keep_min_snapshots: DEFAULT_KEEP_MIN_SNAPSHOTS,
        }
    }
}

/// 保留窗口与删除计划；`protected` 是无论窗口如何都至少保留的最新快照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionPlan {
    pub today: String,
    pub keep_from: String,
    pub keep_to: String,
    pub protected: Vec<String>,
    pub removed: Vec<String>,
}

impl RetentionPlan {
    pub fn keeps_future(&self) -> bool {
        self.keep_to == KEEP_FUTURE_ALL
    }

    pub fn keeps_date(&self, service_date: &str) -> bool {
        (service_date >= self.keep_from.as_str() && service_date <= self.keep_to.as_str())
            || self.protected.iter().any(|date| date == service_date)
    }
}

/// 按快照日期列表计算清理计划；列表可以无序，结果按日期升序。
pub fn plan_retention(
    snapshot_dates: &[String],
    options: &RetentionOptions,
) -> Result<RetentionPlan, String> {
    if !is_iso_date(&options.today) {
        return Err(format!("参考日期不合法：{}", options.today));
    }
    let keep_from = add_days_iso(&options.today, -options.keep_past_days.max(0));
    let keep_to = match options.keep_future_days {
        Some(days) => add_days_iso(&options.today, days.max(0)),
        None => KEEP_FUTURE_ALL.to_string(),
    };
    if keep_from.is_empty() || keep_to.is_empty() {
        return Err("保留窗口超出可表示的日期范围".to_string());
    }

    let mut dates = snapshot_dates.to_vec();
    dates.sort();
    dates.dedup();
    let keep_min = options.keep_min_snapshots.max(1);
    let protected_start = dates.len().saturating_sub(keep_min);
    let protected: Vec<String> = dates[protected_start..].to_vec();
    let protected_set: HashSet<&str> = protected.iter().map(String::as_str).collect();
    let removed: Vec<String> = dates
        .iter()
        .filter(|date| {
            (date.as_str() < keep_from.as_str() || date.as_str() > keep_to.as_str())
                && !protected_set.contains(date.as_str())
        })
        .cloned()
        .collect();
    Ok(RetentionPlan {
        today: options.today.clone(),
        keep_from,
        keep_to,
        protected,
        removed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dates(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn default_keeps_recent_past_and_all_future_dates() {
        let options = RetentionOptions::new("2026-12-01");
        let plan = plan_retention(
            &dates(&[
                "2026-11-20",
                "2026-11-27",
                "2026-11-28",
                "2026-12-01",
                "2026-12-10",
            ]),
            &options,
        )
        .unwrap();
        assert_eq!(plan.keep_from, "2026-11-28");
        assert_eq!(plan.keep_to, "9999-12-31");
        assert!(plan.keeps_future());
        assert_eq!(plan.removed, vec!["2026-11-20", "2026-11-27"]);
        assert_eq!(plan.protected, vec!["2026-12-10"]);
        assert!(plan.keeps_date("2026-11-28"));
        assert!(!plan.keeps_date("2026-11-27"));
    }

    #[test]
    fn future_limit_removes_dates_beyond_keep_to() {
        let options = RetentionOptions {
            keep_future_days: Some(2),
            ..RetentionOptions::new("2026-12-01")
        };
        let plan = plan_retention(
            &dates(&["2026-11-30", "2026-12-03", "2026-12-04", "2026-12-05"]),
            &options,
        )
        .unwrap();
        assert_eq!(plan.keep_to, "2026-12-03");
        assert_eq!(plan.removed, vec!["2026-12-04"]);
        assert_eq!(plan.protected, vec!["2026-12-05"]);
        assert!(plan.keeps_date("2026-12-05"));
    }

    #[test]
    fn keep_min_protects_latest_snapshots_even_outside_window() {
        let options = RetentionOptions {
            keep_past_days: 0,
            keep_future_days: Some(0),
            keep_min_snapshots: 2,
            ..RetentionOptions::new("2026-12-01")
        };
        let plan = plan_retention(
            &dates(&["2026-11-20", "2026-11-21", "2026-11-30", "2026-12-05"]),
            &options,
        )
        .unwrap();
        assert_eq!(plan.protected, vec!["2026-11-30", "2026-12-05"]);
        assert_eq!(plan.removed, vec!["2026-11-20", "2026-11-21"]);
    }

    #[test]
    fn sorts_and_deduplicates_snapshot_dates() {
        let options = RetentionOptions {
            keep_past_days: 0,
            keep_future_days: Some(0),
            ..RetentionOptions::new("2026-12-01")
        };
        let plan = plan_retention(
            &dates(&["2026-12-01", "2026-11-30", "2026-12-01"]),
            &options,
        )
        .unwrap();
        assert_eq!(plan.protected, vec!["2026-12-01"]);
        assert_eq!(plan.removed, vec!["2026-11-30"]);
    }

    #[test]
    fn rejects_invalid_reference_date() {
        let error = plan_retention(
            &dates(&["2026-12-01"]),
            &RetentionOptions::new("2026-02-30"),
        )
        .unwrap_err();
        assert!(error.contains("参考日期不合法"));
    }
}
