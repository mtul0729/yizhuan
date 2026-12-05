use std::path::PathBuf;

use clap::Args;

#[derive(Debug, Args)]
pub(crate) struct StationsArgs {
    /// 站名关键字；省略时列出全部车站
    pub(crate) keyword: Option<String>,
    /// 最多显示多少个车站（1–5000）
    #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u16).range(1..=5000))]
    pub(crate) limit: u16,
    /// 数据目录；默认使用本机部署数据或仓库种子数据
    #[arg(long)]
    pub(crate) data_dir: Option<PathBuf>,
    /// 输出 JSON
    #[arg(long)]
    pub(crate) json: bool,
    /// 输出数据目录等调试信息
    #[arg(long)]
    pub(crate) verbose: bool,
}

#[derive(Debug, Args)]
pub(crate) struct InfoArgs {
    /// 数据目录；默认使用本机部署数据或仓库种子数据
    #[arg(long)]
    pub(crate) data_dir: Option<PathBuf>,
    /// 输出 JSON
    #[arg(long)]
    pub(crate) json: bool,
    /// 输出数据目录等调试信息
    #[arg(long)]
    pub(crate) verbose: bool,
}

#[derive(Debug, Args)]
pub(crate) struct StopsArgs {
    /// 车次，如 G1
    pub(crate) train: String,
    /// 数据目录；默认使用本机部署数据或仓库种子数据
    #[arg(long)]
    pub(crate) data_dir: Option<PathBuf>,
    /// 输出 JSON
    #[arg(long)]
    pub(crate) json: bool,
    /// 输出数据目录等调试信息
    #[arg(long)]
    pub(crate) verbose: bool,
}
