//! `data source` 参数：保存、查看与清除用户自己的数据源地址。

use std::path::PathBuf;

use clap::{ArgGroup, Args, Subcommand};

#[derive(Debug, Args)]
pub(crate) struct DataSourceArgs {
    #[command(subcommand)]
    pub(crate) command: DataSourceCommand,
}

#[derive(Debug, Subcommand)]
pub(crate) enum DataSourceCommand {
    /// 拉取远程 source.json 或读取本地文件，校验后保存数据源
    Set(DataSourceSetArgs),
    /// 查看当前数据源
    Show(DataSourceShowArgs),
    /// 探测数据源里的版本地址与下载镜像
    Check(DataSourceCheckArgs),
    /// 清除本机保存的数据源地址
    Clear(DataSourceClearArgs),
}

impl DataSourceCommand {
    pub(crate) fn json(&self) -> bool {
        match self {
            Self::Set(args) => args.json,
            Self::Show(args) => args.json,
            Self::Check(args) => args.json,
            Self::Clear(args) => args.json,
        }
    }
}

#[derive(Debug, Args)]
#[command(group(
    ArgGroup::new("source")
        .required(true)
        .args(["url", "file"])
))]
pub(crate) struct DataSourceSetArgs {
    /// source.json 的 http/https 地址
    pub(crate) url: Option<String>,
    /// 本地 source.json 文件路径
    #[arg(long, value_name = "PATH")]
    pub(crate) file: Option<PathBuf>,
    /// 数据目录；设置文件写在它的上一级
    #[arg(long, default_value_os_t = train_host::snapshots::state_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 输出 JSON
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct DataSourceShowArgs {
    /// 数据目录；设置文件写在它的上一级
    #[arg(long, default_value_os_t = train_host::snapshots::state_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 输出 JSON
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct DataSourceCheckArgs {
    /// 本地 source.json；缺省时检查已保存的数据源
    #[arg(long, value_name = "PATH")]
    pub(crate) file: Option<PathBuf>,
    /// 数据目录；设置文件写在它的上一级
    #[arg(long, default_value_os_t = train_host::snapshots::state_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 输出 JSON
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct DataSourceClearArgs {
    /// 数据目录；设置文件写在它的上一级
    #[arg(long, default_value_os_t = train_host::snapshots::state_data_dir())]
    pub(crate) data_dir: PathBuf,
    /// 输出 JSON
    #[arg(long)]
    pub(crate) json: bool,
}
