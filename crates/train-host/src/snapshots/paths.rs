//! 快照数据库路径解析。

use std::path::{Path, PathBuf};

/// 与 TypeScript CLI 一致：仓库种子目录只读，运行时数据库落到本机 state。
pub fn resolve_snapshot_db(data_dir: &Path, explicit: Option<&Path>) -> PathBuf {
    if let Some(path) = explicit {
        return crate::data::absolute_path(path);
    }
    if let Some(path) = std::env::var_os("TRAIN_SNAPSHOT_DB") {
        let text = path.to_string_lossy();
        let text = text.trim();
        if !text.is_empty() {
            return crate::data::absolute_path(Path::new(text));
        }
    }
    let repo_seed = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/base");
    if same_path(data_dir, &repo_seed) {
        return state_data_dir().join("snapshots.db");
    }
    data_dir.join("snapshots.db")
}

fn same_path(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

pub fn state_data_dir() -> PathBuf {
    crate::data::state_root().join("data")
}
