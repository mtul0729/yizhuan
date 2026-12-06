use std::collections::HashSet;
use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use train_core::is_iso_date;
use train_core::search::PRODUCT_ALLOWED_TYPES;
use train_host::snapshots::ConflictSelector;

fn default_data_dir() -> PathBuf {
    train_host::snapshots::state_data_dir()
}

#[path = "args_api.rs"]
mod api_args;
#[path = "args_data_source.rs"]
mod data_source_args;
#[path = "args_query.rs"]
mod query;
#[path = "args_search.rs"]
mod search_args;

pub(crate) use api_args::{ApiArgs, ApiCommand};
pub(crate) use data_source_args::{
    DataSourceArgs, DataSourceCheckArgs, DataSourceClearArgs, DataSourceCommand, DataSourceSetArgs,
    DataSourceShowArgs,
};
pub(crate) use query::{InfoArgs, StationsArgs, StopsArgs};
pub(crate) use search_args::{ProfileArg, SearchArgs, SeparatedList};

/// 列车中转查询的 Rust 命令行。
#[derive(Debug, Parser)]
#[command(name = "yizhuan", version, about = "驿转 CLI：列车中转查询")]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// 按出发站和目的站查询中转方案
    #[command(override_usage = "yizhuan search <出发站> <目的站> [选项]")]
    Search(SearchArgs),
    /// 按关键字搜索车站
    Stations(StationsArgs),
    /// 显示数据目录、版本与数据规模
    Info(InfoArgs),
    /// 显示某车次的停靠站
    Stops(StopsArgs),
    /// 查看时刻表载入统计
    Stats(StatsArgs),
    /// 只查询直达车次，不展开换乘
    Direct(DirectArgs),
    /// 多换乘束搜索
    Multi(MultiArgs),
    /// 拆段替换：先算最优方案，再把高铁 / 动车段拆成多段
    Split(SplitArgs),
    /// 无解时的中转枢纽推荐
    Hubs(HubsArgs),
    /// 查询余票、票价、正晚点或车内换座（直连 12306）
    Online(OnlineArgs),
    /// 盘点日期快照与按需同步账本
    Snapshots(SnapshotsArgs),
    /// 从路路通离线包更新时刻表；默认 dry-run，--apply 才写入
    Update(UpdateArgs),
    /// 生成或校验数据清单
    DataCheck(DataCheckArgs),
    /// 导出或导入完整状态种子包
    Data(DataArgs),
    /// 盘点派生数据来源与优先级
    Provenance(ProvenanceArgs),
    /// 联网巡检上游 API 契约
    Api(ApiArgs),
}

impl Command {
    pub(crate) fn json(&self) -> bool {
        match self {
            Self::Search(args) => args.json,
            Self::Stations(args) => args.json,
            Self::Info(args) => args.json,
            Self::Stops(args) => args.json,
            Self::Stats(args) => args.json,
            Self::Direct(args) => args.json,
            Self::Multi(args) => args.json,
            Self::Split(args) => args.json,
            Self::Hubs(args) => args.json,
            Self::Online(args) => args.json,
            Self::Snapshots(args) => args.command.json(),
            Self::Update(args) => args.json,
            Self::DataCheck(args) => args.json,
            Self::Data(args) => args.command.json(),
            Self::Provenance(args) => args.json,
            Self::Api(args) => args.command.json(),
        }
    }
}

#[derive(Debug, Args)]
pub(crate) struct StatsArgs {
    /// 数据目录；默认使用仓库内的种子数据
    #[arg(long, default_value_os_t = default_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 乘车日期 YYYY-MM-DD；指定后按日期快照窗口统计
    #[arg(long)]
    pub(crate) date: Option<String>,
    /// 快照数据库；默认数据目录下 snapshots.db，仓库种子目录使用本机 state
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct DirectArgs {
    /// 数据目录；默认使用仓库内的种子数据
    #[arg(long, default_value_os_t = default_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 乘车日期 YYYY-MM-DD；指定后加载 [D-2, D+maxArrivalDays] 快照窗口
    #[arg(long)]
    pub(crate) date: Option<String>,
    /// 快照数据库；默认数据目录下 snapshots.db，仓库种子目录使用本机 state
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 关闭按查询补全（车站大屏）
    #[arg(long)]
    pub(crate) no_discover: bool,
    /// 按查询补全预算（0–8）；0 等同于关闭
    #[arg(long, default_value_t = 4)]
    pub(crate) discover_budget: usize,
    /// 出发站；支持「北京南站」这类后缀
    #[arg(long)]
    pub(crate) from: String,
    /// 目的站
    #[arg(long)]
    pub(crate) to: String,
    /// 最早出发 HH:MM
    #[arg(long, value_parser = parse_clock_value)]
    pub(crate) depart: Option<i32>,
    /// 最晚出发 HH:MM
    #[arg(long, value_parser = parse_clock_value)]
    pub(crate) before: Option<i32>,
    /// 最早到达 HH:MM
    #[arg(long, value_parser = parse_clock_value)]
    pub(crate) arrive_after: Option<i32>,
    /// 最晚到达 HH:MM
    #[arg(long, value_parser = parse_clock_value)]
    pub(crate) arrive_before: Option<i32>,
    /// 只保留次日到达
    #[arg(long)]
    pub(crate) next_day: bool,
    /// 只保留出发当天到达
    #[arg(long)]
    pub(crate) same_day: bool,
    /// 最晚到达日；0 表示出发当天
    #[arg(long, default_value_t = 4)]
    pub(crate) max_arrival_days: i32,
    /// 车型字母，如 G,D；all 表示不限
    #[arg(long, value_parser = parse_types_value)]
    pub(crate) types: Option<HashSet<char>>,
    /// 排除全卧铺车次
    #[arg(long)]
    pub(crate) exclude_no_hard_seat: bool,
    /// 排除全软卧车次
    #[arg(long)]
    pub(crate) exclude_soft_sleeper: bool,
    /// 最多返回方案数
    #[arg(long, default_value_t = 50)]
    pub(crate) top: usize,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct HubsArgs {
    /// 数据目录；默认使用仓库内的种子数据
    #[arg(long, default_value_os_t = default_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 乘车日期 YYYY-MM-DD；指定后加载 [D-2, D+maxArrivalDays] 快照窗口
    #[arg(long)]
    pub(crate) date: Option<String>,
    /// 快照数据库；默认数据目录下 snapshots.db，仓库种子目录使用本机 state
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 出发站；支持「北京南站」这类后缀
    #[arg(long)]
    pub(crate) from: String,
    /// 目的站
    #[arg(long)]
    pub(crate) to: String,
    /// 车型字母，如 G,D；all 表示不限
    #[arg(long, value_parser = parse_types_value)]
    pub(crate) types: Option<HashSet<char>>,
    /// 出发端包含同城站
    #[arg(long)]
    pub(crate) same_city: bool,
    /// 最多返回枢纽数
    #[arg(long, default_value_t = 10)]
    pub(crate) limit: usize,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct OnlineArgs {
    /// 车次，如 G531
    pub(crate) train: String,
    /// 乘车日期 YYYY-MM-DD；默认今天
    #[arg(long)]
    pub(crate) date: Option<String>,
    /// 出发站
    #[arg(long)]
    pub(crate) from: String,
    /// 目的站
    #[arg(long)]
    pub(crate) to: String,
    /// 数据目录；车内换座时用于读取停站
    #[arg(long, default_value_os_t = default_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 快照数据库；默认数据目录下 snapshots.db，仓库种子目录使用本机 state
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 查询同车分段（车内换座）
    #[arg(long)]
    pub(crate) seat_change: bool,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct SnapshotsArgs {
    #[command(subcommand)]
    pub(crate) command: SnapshotsCommand,
}

#[derive(Debug, Args)]
pub(crate) struct UpdateArgs {
    /// 数据目录；默认本机 state，不更新仓库种子
    #[arg(long)]
    pub(crate) data_dir: Option<PathBuf>,
    /// 开行日期 YYYY-MM-DD；默认本地今天
    #[arg(long)]
    pub(crate) date: Option<String>,
    /// 真正写入；默认只做 dry-run
    #[arg(long)]
    pub(crate) apply: bool,
    /// 只做 dry-run（默认行为）
    #[arg(long, conflicts_with = "apply")]
    pub(crate) dry_run: bool,
    /// 从 12306 补录临客
    #[arg(long, conflicts_with = "no_temp")]
    pub(crate) with_temp: bool,
    /// 不补录临客
    #[arg(long)]
    pub(crate) no_temp: bool,
    /// 不自动新建车站
    #[arg(long, alias = "no-add-stations")]
    pub(crate) no_new_stations: bool,
    /// 路路通离线包缓存目录；默认 update 缓存目录
    #[arg(long)]
    pub(crate) cache_dir: Option<PathBuf>,
    /// 快照数据库；默认数据目录下 snapshots.db
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 输出 JSON
    #[arg(long)]
    pub(crate) json: bool,
    /// 把进度写到 stderr
    #[arg(long)]
    pub(crate) verbose: bool,
}

#[derive(Debug, Args)]
pub(crate) struct DataCheckArgs {
    /// 数据目录；默认仓库种子
    #[arg(long, default_value_os_t = default_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 清单缺失时按当前数据生成
    #[arg(long)]
    pub(crate) write_manifest: bool,
    /// 把警告也视为失败
    #[arg(long)]
    pub(crate) strict: bool,
    /// 输出 JSON
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct DataArgs {
    #[command(subcommand)]
    pub(crate) command: DataCommand,
}

#[derive(Debug, Subcommand)]
pub(crate) enum DataCommand {
    /// 从本机状态库导出完整种子包
    Export(DataExportArgs),
    /// 把完整种子包导入空状态库
    Import(DataImportArgs),
    /// 只读比较候选批次与当前种子
    Diff(DataDiffArgs),
    /// 人工确认后把候选合并成新种子
    Merge(DataMergeArgs),
    /// 配置用户自己的数据源地址
    Source(DataSourceArgs),
}

impl DataCommand {
    pub(crate) fn json(&self) -> bool {
        match self {
            Self::Export(args) => args.json,
            Self::Import(args) => args.json,
            Self::Diff(args) => args.json,
            Self::Merge(args) => args.json,
            Self::Source(args) => args.command.json(),
        }
    }
}

/// 状态包类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum DataProfile {
    Seed,
    Candidate,
}

#[derive(Debug, Args)]
pub(crate) struct DataExportArgs {
    /// 状态包类型；candidate 需要同时指定 --base
    #[arg(long, value_enum, default_value_t = DataProfile::Seed)]
    pub(crate) profile: DataProfile,
    /// 基线服务日 YYYY-MM-DD
    #[arg(long)]
    pub(crate) date: String,
    /// 候选批次对照的种子目录（含 manifest.json）
    #[arg(long, required_if_eq("profile", "candidate"))]
    pub(crate) base: Option<PathBuf>,
    /// 输出目录
    #[arg(long, default_value = "artifacts/state")]
    pub(crate) out: PathBuf,
    /// 数据目录；用于解析默认快照库
    #[arg(long, default_value_os_t = default_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 快照数据库；默认按数据目录解析
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 覆盖非空输出目录
    #[arg(long)]
    pub(crate) force: bool,
    /// 同时导出 base/ 静态参考数据，形成可私下分享的完整数据包
    #[arg(long)]
    pub(crate) with_base: bool,
    /// 输出 JSON
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct DataImportArgs {
    /// 数据包目录；支持带 state/ 与 base/ 的整包，或旧的 state 目录
    #[arg(long = "from", default_value = "artifacts/state")]
    pub(crate) source: PathBuf,
    /// 目标数据目录；默认本机 state
    #[arg(long)]
    pub(crate) data_dir: Option<PathBuf>,
    /// 目标快照数据库；默认按数据目录解析
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 覆盖目标数据目录中已有的数据
    #[arg(long)]
    pub(crate) force: bool,
    /// 输出 JSON
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct DataDiffArgs {
    /// 当前完整种子目录
    #[arg(long)]
    pub(crate) seed: PathBuf,
    /// 候选批次目录
    #[arg(long)]
    pub(crate) candidate: PathBuf,
    /// 非 JSON 输出最多显示多少条明细
    #[arg(long, default_value_t = 50)]
    pub(crate) limit: usize,
    /// 输出 JSON
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct DataMergeArgs {
    /// 当前完整种子目录
    #[arg(long)]
    pub(crate) seed: PathBuf,
    /// 候选批次目录
    #[arg(long)]
    pub(crate) candidate: PathBuf,
    /// 新种子输出目录
    #[arg(long)]
    pub(crate) out: PathBuf,
    /// 覆盖非空输出目录
    #[arg(long)]
    pub(crate) force: bool,
    /// 逐条确认冲突，格式 <表>:<主键>
    #[arg(long = "accept-conflict")]
    pub(crate) accept_conflict: Vec<ConflictSelector>,
    /// 输出 JSON
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct ProvenanceArgs {
    /// 数据目录；默认仓库种子
    #[arg(long, default_value_os_t = default_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 快照数据库；默认数据目录下 snapshots.db
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 只看某种来源类型
    #[arg(long)]
    pub(crate) kind: Option<String>,
    /// 只看某个来源
    #[arg(long)]
    pub(crate) source: Option<String>,
    /// 只看某个键
    #[arg(long)]
    pub(crate) key: Option<String>,
    /// 非 JSON 输出最多显示多少条
    #[arg(long, default_value_t = 50)]
    pub(crate) limit: usize,
    /// 显示全部明细
    #[arg(long)]
    pub(crate) all: bool,
    /// 输出 JSON
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Subcommand)]
pub(crate) enum SnapshotsCommand {
    /// 只盘点窗口内每天的新鲜 / 过期 / 退避状态，不入队也不联网
    Plan(SnapshotPlanArgs),
    /// 盘点并入队，再用路路通离线包刷新窗口内的服务日
    Sync(SnapshotSyncArgs),
    /// 把缺失或过期的服务日写入刷新队列，不联网
    Enqueue(SnapshotEnqueueArgs),
    /// 列出日期快照摘要与刷新账本
    List(SnapshotListArgs),
    /// 删除保留窗口之外的快照、账本与过期状态
    Prune(SnapshotPruneArgs),
    /// 解析路路通离线包并渲染某日时刻表正文，不写数据库
    Render(SnapshotRenderArgs),
    /// 单趟局部同步：只补或校正一趟车的停站
    Train(SnapshotTrainArgs),
    /// 查询某站在日期区间内的发车
    Station(SnapshotStationArgs),
    /// 主动核验某站某日发车的 12306 开行状态
    Status(SnapshotStatusArgs),
    /// 统计按查询补全的产出与重查效果，不联网
    DiscoveryStats(SnapshotDiscoveryStatsArgs),
    /// 用 12306 车站大屏发现并补全查询站对缺失的车次
    Discover(SnapshotDiscoverArgs),
    /// 为已核验车次补 12306 `train_no`，并导入站名电报码
    Identity(SnapshotIdentityArgs),
}

impl SnapshotsCommand {
    pub(crate) fn json(&self) -> bool {
        match self {
            Self::Plan(args) => args.json,
            Self::Sync(args) => args.json,
            Self::Enqueue(args) => args.json,
            Self::List(args) => args.json,
            Self::Prune(args) => args.json,
            Self::Render(_) => false,
            Self::Train(args) => args.json,
            Self::Station(args) => args.json,
            Self::Status(args) => args.json,
            Self::DiscoveryStats(args) => args.json,
            Self::Discover(args) => args.json,
            Self::Identity(args) => args.json,
        }
    }
}

#[derive(Debug, Args)]
pub(crate) struct SnapshotPlanArgs {
    /// 数据目录；默认使用仓库内的种子数据
    #[arg(long, default_value_os_t = default_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 乘车日期 YYYY-MM-DD
    #[arg(long)]
    pub(crate) date: String,
    /// 最晚到达日；0 表示只覆盖乘车日前后
    #[arg(long, default_value_t = 1)]
    pub(crate) days: i32,
    /// 快照新鲜期（分钟）
    #[arg(long, default_value_t = 10)]
    pub(crate) ttl: i64,
    /// 快照数据库；默认数据目录下 snapshots.db，仓库种子目录使用本机 state
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct SnapshotEnqueueArgs {
    /// 数据目录；默认使用仓库内的种子数据
    #[arg(long, default_value_os_t = default_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 乘车日期 YYYY-MM-DD
    #[arg(long)]
    pub(crate) date: String,
    /// 最晚到达日；0 表示只覆盖乘车日前后
    #[arg(long, default_value_t = 1)]
    pub(crate) days: i32,
    /// 快照数据库；默认数据目录下 snapshots.db，仓库种子目录使用本机 state
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct SnapshotSyncArgs {
    /// 乘车日期 YYYY-MM-DD
    #[arg(long)]
    pub(crate) date: String,
    /// 最晚到达日；0 表示只覆盖乘车日前后
    #[arg(long, default_value_t = 1)]
    pub(crate) days: i32,
    /// 本次最多刷新几个服务日
    #[arg(
        long,
        default_value_t = 4,
        value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(0..=16)
    )]
    pub(crate) budget: usize,
    /// 忽略 TTL 与失败退避，强制刷新整窗（仍受预算限制）
    #[arg(long)]
    pub(crate) force: bool,
    /// 快照新鲜期（分钟）
    #[arg(long, default_value_t = 10)]
    pub(crate) ttl: i64,
    /// 可写数据目录；默认本机 state，不接受仓库种子
    #[arg(long)]
    pub(crate) data_dir: Option<PathBuf>,
    /// 快照数据库；默认数据目录下 snapshots.db
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 路路通缓存目录；默认 update 缓存目录
    #[arg(long)]
    pub(crate) cache_dir: Option<PathBuf>,
    /// 从 12306 车站大屏补录临客 / 表外缺失车次
    #[arg(long)]
    pub(crate) with_temp: bool,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct SnapshotListArgs {
    /// 数据目录；默认使用仓库内的种子数据
    #[arg(long, default_value_os_t = default_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 快照数据库；默认数据目录下 snapshots.db，仓库种子目录使用本机 state
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct SnapshotPruneArgs {
    /// 数据目录；默认使用仓库内的种子数据
    #[arg(long, default_value_os_t = default_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 参考日期 YYYY-MM-DD；默认本机今天
    #[arg(long)]
    pub(crate) date: Option<String>,
    /// 保留今天之前几天
    #[arg(long, default_value_t = 3)]
    pub(crate) keep_past: i32,
    /// 保留今天之后几天；省略则未来日期全保留
    #[arg(long)]
    pub(crate) keep_future: Option<i32>,
    /// 无论如何至少保留最新几份快照
    #[arg(long, default_value_t = 1)]
    pub(crate) keep_min: usize,
    /// 快照数据库；默认数据目录下 snapshots.db，仓库种子目录使用本机 state
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct SnapshotRenderArgs {
    /// 路路通离线数据目录（含 t_i / s_i / t_rule / t*.dat）
    #[arg(long)]
    pub(crate) runtime: PathBuf,
    /// 乘车日期 YYYY-MM-DD
    #[arg(long)]
    pub(crate) date: String,
    /// 离线数据版本；省略时读取 runtime/ver.txt
    #[arg(long)]
    pub(crate) version: Option<String>,
    /// 输出文件；省略时写到标准输出
    #[arg(long)]
    pub(crate) out: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub(crate) struct SnapshotTrainArgs {
    /// 数据目录；默认使用仓库内的种子数据
    #[arg(long, default_value_os_t = default_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 乘车日期 YYYY-MM-DD
    #[arg(long)]
    pub(crate) date: String,
    /// 车次，如 G1
    pub(crate) train: String,
    /// 12306 内部车次号；省略时从车次身份表读取
    #[arg(long)]
    pub(crate) train_no: Option<String>,
    /// 只保留按顺序经过「出发站 → 目的站」的车次
    #[arg(long)]
    pub(crate) from: Option<String>,
    /// 只保留按顺序经过「出发站 → 目的站」的车次
    #[arg(long)]
    pub(crate) to: Option<String>,
    /// 快照数据库；默认数据目录下 snapshots.db，仓库种子目录使用本机 state
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct SnapshotStationArgs {
    /// 站名；支持「北京南站」这类后缀
    pub(crate) station: String,
    /// 数据目录；默认使用仓库内的种子数据
    #[arg(long)]
    pub(crate) data_dir: Option<PathBuf>,
    /// 起始服务日 YYYY-MM-DD；默认今天往前 2 天
    #[arg(long)]
    pub(crate) from: Option<String>,
    /// 结束服务日 YYYY-MM-DD；默认今天往后 7 天
    #[arg(long)]
    pub(crate) to: Option<String>,
    /// 快照数据库；默认数据目录下 snapshots.db，仓库种子目录使用本机 state
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct SnapshotStatusArgs {
    /// 服务日 YYYY-MM-DD
    #[arg(long, value_parser = parse_iso_date)]
    pub(crate) date: String,
    /// 站名；支持「北京南站」这类后缀
    #[arg(long)]
    pub(crate) station: String,
    /// 本次最多核验几趟车，0 只盘点
    #[arg(
        long,
        default_value_t = 24,
        value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(0..=128)
    )]
    pub(crate) budget: usize,
    /// 忽略已有状态缓存，重核全部车次
    #[arg(long)]
    pub(crate) force: bool,
    /// 可写数据目录；默认本机 state，不接受仓库种子
    #[arg(long)]
    pub(crate) data_dir: Option<PathBuf>,
    /// 快照数据库；默认数据目录下 snapshots.db
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct SnapshotDiscoveryStatsArgs {
    /// 数据目录；默认使用仓库内的种子数据
    #[arg(long)]
    pub(crate) data_dir: Option<PathBuf>,
    /// 起始服务日 YYYY-MM-DD
    #[arg(long)]
    pub(crate) from: Option<String>,
    /// 结束服务日 YYYY-MM-DD
    #[arg(long)]
    pub(crate) to: Option<String>,
    /// 只统计出发站或目的站为指定站名的记录
    #[arg(long)]
    pub(crate) station: Option<String>,
    /// 快照数据库；默认数据目录下 snapshots.db，仓库种子目录使用本机 state
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct SnapshotDiscoverArgs {
    /// 服务日 YYYY-MM-DD
    #[arg(long)]
    pub(crate) date: String,
    /// 出发站；支持「北京南站」这类后缀
    #[arg(long)]
    pub(crate) from: String,
    /// 目的站
    #[arg(long)]
    pub(crate) to: String,
    /// 本次最多补几趟车
    #[arg(
        long,
        default_value_t = 4,
        value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(0..=64)
    )]
    pub(crate) budget: usize,
    /// 可写数据目录；默认本机 state，不接受仓库种子
    #[arg(long)]
    pub(crate) data_dir: Option<PathBuf>,
    /// 快照数据库；默认数据目录下 snapshots.db
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 路路通缓存目录；默认 update 缓存目录
    #[arg(long)]
    pub(crate) cache_dir: Option<PathBuf>,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct SnapshotIdentityArgs {
    /// 服务日 YYYY-MM-DD
    #[arg(long)]
    pub(crate) date: String,
    /// 可写数据目录；默认本机 state，不接受仓库种子
    #[arg(long)]
    pub(crate) data_dir: Option<PathBuf>,
    /// 路路通缓存目录；默认 update 缓存目录
    #[arg(long)]
    pub(crate) cache_dir: Option<PathBuf>,
    /// 快照数据库；默认数据目录下 snapshots.db
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 最多请求多少个 12306 车次前缀
    #[arg(
        long,
        default_value_t = 8,
        value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(0..=16)
    )]
    pub(crate) budget: usize,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct MultiArgs {
    /// 数据目录；默认使用仓库内的种子数据
    #[arg(long, default_value_os_t = default_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 乘车日期 YYYY-MM-DD；指定后加载 [D-2, D+maxArrivalDays] 快照窗口
    #[arg(long)]
    pub(crate) date: Option<String>,
    /// 快照数据库；默认数据目录下 snapshots.db，仓库种子目录使用本机 state
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 关闭按查询补全（车站大屏）
    #[arg(long)]
    pub(crate) no_discover: bool,
    /// 按查询补全预算（0–8）；0 等同于关闭
    #[arg(long, default_value_t = 4)]
    pub(crate) discover_budget: usize,
    /// 出发站；支持「北京南站」这类后缀
    #[arg(long)]
    pub(crate) from: String,
    /// 目的站
    #[arg(long)]
    pub(crate) to: String,
    /// 最早出发 HH:MM
    #[arg(long, value_parser = parse_clock_value)]
    pub(crate) depart: Option<i32>,
    /// 最晚出发 HH:MM
    #[arg(long, value_parser = parse_clock_value)]
    pub(crate) before: Option<i32>,
    /// 最早到达 HH:MM
    #[arg(long, value_parser = parse_clock_value)]
    pub(crate) arrive_after: Option<i32>,
    /// 最晚到达 HH:MM
    #[arg(long, value_parser = parse_clock_value)]
    pub(crate) arrive_before: Option<i32>,
    /// 只保留次日到达
    #[arg(long)]
    pub(crate) next_day: bool,
    /// 只保留出发当天到达
    #[arg(long)]
    pub(crate) same_day: bool,
    /// 最晚到达日；0 表示出发当天
    #[arg(long, default_value_t = 4)]
    pub(crate) max_arrival_days: i32,
    /// 车型字母，如 G,D；all 表示不限
    #[arg(long, value_parser = parse_types_value)]
    pub(crate) types: Option<HashSet<char>>,
    /// 最多换乘次数（0–3）
    #[arg(long, default_value_t = 3)]
    pub(crate) max_transfers: usize,
    /// 最小换乘分钟
    #[arg(long, default_value_t = 15)]
    pub(crate) min_transfer: i32,
    /// 换乘余量：从最小换乘分钟中减去，最低 1 分钟
    #[arg(long, default_value_t = 0)]
    pub(crate) slack: i32,
    /// 只允许在这些站换乘，可逗号分隔
    #[arg(long, value_delimiter = ',')]
    pub(crate) transfer_station: Vec<String>,
    /// 必须经过这些站，可逗号分隔
    #[arg(long, value_delimiter = ',')]
    pub(crate) must_pass: Vec<String>,
    /// 屏蔽车次，可逗号分隔；支持 G1234A / K1-99
    #[arg(long, value_delimiter = ',')]
    pub(crate) ban: Vec<String>,
    /// 出发端包含同城站
    #[arg(long)]
    pub(crate) same_city: bool,
    /// 允许隔夜衔接：单次等待 12 小时、总时长 48 小时
    #[arg(long)]
    pub(crate) overnight: bool,
    /// 性能档位：desktop 或 mobile
    #[arg(long, default_value = "desktop")]
    pub(crate) profile: String,
    /// 排除全卧铺车次
    #[arg(long)]
    pub(crate) exclude_no_hard_seat: bool,
    /// 排除全软卧车次
    #[arg(long)]
    pub(crate) exclude_soft_sleeper: bool,
    /// 最多返回方案数
    #[arg(long, default_value_t = 50)]
    pub(crate) top: usize,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct SplitArgs {
    /// 数据目录；默认使用仓库内的种子数据
    #[arg(long, default_value_os_t = default_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 乘车日期 YYYY-MM-DD；指定后加载 [D-2, D+maxArrivalDays] 快照窗口
    #[arg(long)]
    pub(crate) date: Option<String>,
    /// 快照数据库；默认数据目录下 snapshots.db，仓库种子目录使用本机 state
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// 关闭按查询补全（车站大屏）
    #[arg(long)]
    pub(crate) no_discover: bool,
    /// 按查询补全预算（0–8）；0 等同于关闭
    #[arg(long, default_value_t = 4)]
    pub(crate) discover_budget: usize,
    /// 出发站；支持「北京南站」这类后缀
    #[arg(long)]
    pub(crate) from: String,
    /// 目的站
    #[arg(long)]
    pub(crate) to: String,
    /// 最早出发 HH:MM
    #[arg(long, value_parser = parse_clock_value)]
    pub(crate) depart: Option<i32>,
    /// 最晚出发 HH:MM
    #[arg(long, value_parser = parse_clock_value)]
    pub(crate) before: Option<i32>,
    /// 最晚到达日；0 表示出发当天
    #[arg(long, default_value_t = 4)]
    pub(crate) max_arrival_days: i32,
    /// 车型字母，如 G,D；all 表示不限
    #[arg(long, value_parser = parse_types_value)]
    pub(crate) types: Option<HashSet<char>>,
    /// 最多换乘次数（0–3）
    #[arg(long, default_value_t = 3)]
    pub(crate) max_transfers: usize,
    /// 最小换乘分钟
    #[arg(long, default_value_t = 15)]
    pub(crate) min_transfer: i32,
    /// 换乘余量：从最小换乘分钟中减去，最低 1 分钟
    #[arg(long, default_value_t = 0)]
    pub(crate) slack: i32,
    /// 只允许在这些站换乘，可逗号分隔
    #[arg(long, value_delimiter = ',')]
    pub(crate) transfer_station: Vec<String>,
    /// 必须经过这些站，可逗号分隔
    #[arg(long, value_delimiter = ',')]
    pub(crate) must_pass: Vec<String>,
    /// 屏蔽车次，可逗号分隔；支持 G1234A / K1-99
    #[arg(long, value_delimiter = ',')]
    pub(crate) ban: Vec<String>,
    /// 性能档位：desktop 或 mobile；只影响每站标签上限
    #[arg(long, default_value = "desktop")]
    pub(crate) profile: String,
    /// 排除全卧铺车次
    #[arg(long)]
    pub(crate) exclude_no_hard_seat: bool,
    /// 排除全软卧车次
    #[arg(long)]
    pub(crate) exclude_soft_sleeper: bool,
    /// 最多返回方案数
    #[arg(long, default_value_t = 50)]
    pub(crate) top: usize,
    /// 输出 JSON，便于与 TypeScript 版本对照
    #[arg(long)]
    pub(crate) json: bool,
}

pub(crate) fn default_types() -> HashSet<char> {
    PRODUCT_ALLOWED_TYPES.iter().copied().collect()
}

fn parse_types_value(raw: &str) -> Result<HashSet<char>, String> {
    if raw.trim().eq_ignore_ascii_case("all") {
        return Ok(HashSet::new());
    }
    let mut types = HashSet::new();
    for ch in raw.chars() {
        if ch == ',' || ch == '，' || ch.is_whitespace() {
            continue;
        }
        let upper = ch.to_ascii_uppercase();
        if !upper.is_ascii_uppercase() {
            return Err(format!("--types 需要车型字母，收到 {ch}"));
        }
        types.insert(upper);
    }
    if types.is_empty() {
        return Err("--types 需要车型字母，例如 G,D 或 all".to_string());
    }
    Ok(types)
}

fn parse_iso_date(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if is_iso_date(value) {
        Ok(value.to_string())
    } else {
        Err(format!("需要 YYYY-MM-DD，收到 {raw}"))
    }
}

fn parse_clock_value(raw: &str) -> Result<i32, String> {
    let time = jiff::civil::Time::strptime("%H:%M", raw.trim())
        .map_err(|_| format!("时间需要 HH:MM，收到 {raw}"))?;
    Ok(i32::from(time.hour()) * 60 + i32::from(time.minute()))
}
