//! 快照读取：字段形状与 `GET /api/snapshots/window` / `nearest` 一致。

use std::path::Path;

use train_host::snapshots::{WindowQuery, read_nearest, read_window};

use crate::{FfiError, failure};

pub(crate) fn window(data_dir: &Path, from: &str, to: &str) -> Result<String, FfiError> {
    let view = read_window(
        data_dir,
        WindowQuery::Range {
            from: from.to_string(),
            to: to.to_string(),
        },
    )
    .map_err(failure)?;
    serde_json::to_string(&view).map_err(failure)
}

pub(crate) fn nearest(data_dir: &Path, date: &str) -> Result<String, FfiError> {
    let view = read_nearest(data_dir, date).map_err(failure)?;
    serde_json::to_string(&view).map_err(failure)
}
