//! 一键更新执行器已下沉到 `train-host`，服务端只保留公开导出。

pub use train_host::update_runner::{LocalUpdateRunner, UpdateReport, UpdateRequest, UpdateRunner};
