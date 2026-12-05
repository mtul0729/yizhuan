use std::collections::HashSet;
use std::path::PathBuf;

use clap::{Args, ValueEnum};
use train_core::SearchMode;

use super::{parse_clock_value, parse_iso_date, parse_types_value};

#[derive(Debug, Clone, Copy, Default, ValueEnum)]
pub(crate) enum ModeArg {
    #[default]
    Normal,
    Multi,
    Split,
}

impl ModeArg {
    pub(crate) fn search_mode(self) -> SearchMode {
        match self {
            ModeArg::Normal => SearchMode::Normal,
            ModeArg::Multi => SearchMode::Multi,
            ModeArg::Split => SearchMode::Split,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, ValueEnum)]
pub(crate) enum ProfileArg {
    #[default]
    Desktop,
    Mobile,
}

#[derive(Debug, Clone)]
pub(crate) struct IsoDateList(pub(crate) Vec<String>);

pub(crate) fn parse_iso_date_list(raw: &str) -> Result<IsoDateList, String> {
    let texts = split_list(raw);
    if texts.is_empty() {
        return Err("--dates 至少需要一个 YYYY-MM-DD".to_string());
    }
    if texts.len() > 31 {
        return Err("--dates 一次最多比较 31 天".to_string());
    }
    let mut dates = Vec::new();
    for text in texts {
        if !dates.iter().any(|existing| existing == &text) {
            dates.push(parse_iso_date(&text)?);
        }
    }
    Ok(IsoDateList(dates))
}

#[derive(Debug, Clone)]
pub(crate) struct SeparatedList(pub(crate) Vec<String>);

pub(crate) fn parse_separated_list(raw: &str) -> Result<SeparatedList, String> {
    Ok(SeparatedList(split_list(raw)))
}

pub(crate) fn split_list(raw: &str) -> Vec<String> {
    raw.split(|ch: char| matches!(ch, ',' | '，' | ';' | '；') || ch.is_whitespace())
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect()
}

#[derive(Debug, Args)]
pub(crate) struct SearchArgs {
    /// 出发站；支持「北京南站」这类后缀
    pub(crate) from: String,
    /// 目的站
    pub(crate) to: String,
    /// 新建查询的数据目录；默认使用本机部署数据或仓库种子数据
    #[arg(long)]
    pub(crate) data_dir: Option<PathBuf>,
    /// 快照数据库；默认使用环境变量或数据目录下的 snapshots.db
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 乘车日期 YYYY-MM-DD，默认今天；与 --dates 互斥
    #[arg(long, group = "travel_date", value_parser = parse_iso_date)]
    pub(crate) date: Option<String>,
    /// 一次比较多个乘车日，支持逗号、中文逗号、分号或空白分隔；与 --date 互斥
    #[arg(long, group = "travel_date", value_parser = parse_iso_date_list)]
    pub(crate) dates: Option<IsoDateList>,
    /// 最早出发 HH:MM
    #[arg(long, value_parser = parse_clock_value)]
    pub(crate) depart: Option<i32>,
    /// 最晚出发 HH:MM
    #[arg(long = "depart-before", value_parser = parse_clock_value)]
    pub(crate) depart_before: Option<i32>,
    /// 最早到达 HH:MM
    #[arg(long = "arrive-after", value_parser = parse_clock_value)]
    pub(crate) arrive_after: Option<i32>,
    /// 最晚到达 HH:MM
    #[arg(long = "arrive-before", value_parser = parse_clock_value)]
    pub(crate) arrive_before: Option<i32>,
    /// 只保留出发当天到达
    #[arg(long = "same-day")]
    pub(crate) same_day: bool,
    /// 只保留次日到达
    #[arg(long = "next-day")]
    pub(crate) next_day: bool,
    /// 出发时间不限
    #[arg(long = "any-time")]
    pub(crate) any_time: bool,
    /// 最多中转次数（0–3）
    #[arg(long = "max-transfers", default_value_t = 3, value_parser = clap::value_parser!(u16).range(0..=3))]
    pub(crate) max_transfers: u16,
    /// 最小换乘分钟（0–240）
    #[arg(long = "min-transfer", default_value_t = 15, value_parser = clap::value_parser!(i32).range(0..=240))]
    pub(crate) min_transfer: i32,
    /// 最多返回方案数（1–200）
    #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u16).range(1..=200))]
    pub(crate) top: u16,
    /// 车型字母，如 G,D；all 表示不限
    #[arg(long, value_parser = parse_types_value, default_value = "GDCSTKZNVY")]
    pub(crate) types: HashSet<char>,
    /// 禁用车次或区间，支持逗号、中文逗号、分号和空白分隔
    #[arg(long, value_parser = parse_separated_list)]
    pub(crate) ban: Vec<SeparatedList>,
    /// 只允许在这些站换乘
    #[arg(long = "transfer-station", value_parser = parse_separated_list)]
    pub(crate) transfer_station: Vec<SeparatedList>,
    /// 必须经过这些站
    #[arg(long = "must-pass", value_parser = parse_separated_list)]
    pub(crate) must_pass: Vec<SeparatedList>,
    /// 出发端包含同城站
    #[arg(long = "same-city")]
    pub(crate) same_city: bool,
    /// 多换乘允许隔夜衔接
    #[arg(long)]
    pub(crate) overnight: bool,
    /// 搜索模式
    #[arg(long, value_enum, default_value_t = ModeArg::Normal)]
    pub(crate) mode: ModeArg,
    /// 紧凑换乘可少等分钟（0–240）
    #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(i32).range(0..=240))]
    pub(crate) slack: i32,
    /// 多换乘性能档位
    #[arg(long, value_enum, default_value_t = ProfileArg::Desktop)]
    pub(crate) profile: ProfileArg,
    /// 排除全列无硬座
    #[arg(long = "exclude-no-hard-seat")]
    pub(crate) exclude_no_hard_seat: bool,
    /// 排除全软卧
    #[arg(long = "exclude-soft-sleeper")]
    pub(crate) exclude_all_soft_sleeper: bool,
    /// 联网核验 12306 停运车（默认开启）
    #[arg(long)]
    pub(crate) verify: bool,
    /// 跳过 12306 停运核验
    #[arg(long = "no-verify")]
    pub(crate) no_verify: bool,
    /// 查询前按需刷新该日期窗口的本地快照
    #[arg(long)]
    pub(crate) sync: bool,
    /// 单次最多刷新几个服务日（0–16）
    #[arg(long = "sync-budget", default_value_t = 4, value_parser = clap::value_parser!(u16).range(0..=16))]
    pub(crate) sync_budget: u16,
    /// 关闭按查询补全
    #[arg(long = "no-discover")]
    pub(crate) no_discover: bool,
    /// 按查询补全预算（0–8）
    #[arg(long = "discover-budget", default_value_t = 4, value_parser = clap::value_parser!(u16).range(0..=8))]
    pub(crate) discover_budget: u16,
    /// 输出 JSON
    #[arg(long)]
    pub(crate) json: bool,
    /// 输出数据目录、耗时等调试信息
    #[arg(long)]
    pub(crate) verbose: bool,
}

impl SearchArgs {
    pub(crate) fn allowed_types(&self) -> HashSet<char> {
        if self.types.is_empty() {
            HashSet::new()
        } else {
            self.types.clone()
        }
    }
}
