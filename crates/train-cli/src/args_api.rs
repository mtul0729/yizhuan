use std::path::PathBuf;

use clap::{Args, Subcommand};

#[derive(Debug, Args)]
pub(crate) struct ApiArgs {
    #[command(subcommand)]
    pub(crate) command: ApiCommand,
}

#[derive(Debug, Subcommand)]
pub(crate) enum ApiCommand {
    /// 联网检查 12306 与路路通接口契约
    Check(ApiCheckArgs),
}

impl ApiCommand {
    pub(crate) fn json(&self) -> bool {
        match self {
            Self::Check(args) => args.json,
        }
    }
}

#[derive(Debug, Args)]
pub(crate) struct ApiCheckArgs {
    /// 余票样本车次；省略时取余票结果的第一趟
    #[arg(long)]
    pub(crate) train: Option<String>,
    /// 乘车日期 YYYY-MM-DD；默认五天后
    #[arg(long)]
    pub(crate) date: Option<String>,
    /// 出发站
    #[arg(long, default_value = "北京南")]
    pub(crate) from: String,
    /// 目的站
    #[arg(long, default_value = "上海虹桥")]
    pub(crate) to: String,
    /// 单次请求超时（毫秒）
    #[arg(long, default_value_t = 12_000, value_parser = clap::value_parser!(u64).range(1..))]
    pub(crate) timeout_ms: u64,
    /// 读取外部基线，而不是仓库内置基线
    #[arg(long)]
    pub(crate) baseline: Option<PathBuf>,
    /// 把本次安全样本写回外部基线；必须同时指定 --baseline
    #[arg(long, requires = "baseline")]
    pub(crate) update_baseline: bool,
    /// 额外检查账号二维码创建；不读取登录会话
    #[arg(long)]
    pub(crate) include_account: bool,
    /// 新字段也视为失败
    #[arg(long)]
    pub(crate) strict: bool,
    /// 输出 JSON 报告
    #[arg(long)]
    pub(crate) json: bool,
}
