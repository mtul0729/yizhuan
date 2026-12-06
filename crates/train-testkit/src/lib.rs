//! 测试数据定位。公开仓库不附带真实时刻表，需要本机数据包时通过
//! `YIZHUAN_TEST_DATA_DIR` 或仓库下的 `data/base` 提供。

use std::path::PathBuf;

pub fn data_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(value) = std::env::var_os("YIZHUAN_TEST_DATA_DIR") {
        let text = value.to_string_lossy();
        if !text.trim().is_empty() {
            candidates.push(PathBuf::from(text.trim()));
        }
    }
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data/base"),
    );
    candidates
        .into_iter()
        .find(|dir| dir.join("列车时刻表.txt").is_file())
}

#[macro_export]
macro_rules! require_data {
    () => {
        match $crate::data_dir() {
            Some(dir) => dir,
            None => {
                eprintln!(
                    "跳过：未找到测试数据。请用 YIZHUAN_TEST_DATA_DIR 指向数据目录，\
                     或在仓库 data/base 放入可信数据包后重跑。"
                );
                return;
            }
        }
    };
}
