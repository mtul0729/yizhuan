//! 服务端 DTO：只定义与 TypeScript Web API 对齐的 JSON 结构。

use serde::Serialize;
use train_core::Timetable;

use crate::state::ServerOptions;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostPaths {
    pub root: String,
    pub data_dir: String,
    pub cache_dir: String,
    pub backup_dir: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataInfo {
    pub version: String,
    pub service_date: String,
    pub station_count: usize,
    pub train_count: usize,
    pub station_names: Vec<String>,
    /// 12306 城市名 → 可查询车站；同名车站排在最前，供 Web 输入框选择。
    pub cities: Vec<CityInfo>,
    pub paths: HostPaths,
}

#[derive(Debug, Clone, Serialize)]
pub struct CityInfo {
    pub name: String,
    pub stations: Vec<String>,
}

impl DataInfo {
    pub fn empty(options: &ServerOptions) -> Self {
        Self {
            version: String::new(),
            service_date: String::new(),
            station_count: 0,
            train_count: 0,
            station_names: Vec::new(),
            cities: Vec::new(),
            paths: HostPaths {
                root: options.root.to_string_lossy().into_owned(),
                data_dir: options.data_dir.to_string_lossy().into_owned(),
                cache_dir: options.cache_dir.to_string_lossy().into_owned(),
                backup_dir: options.backup_dir.to_string_lossy().into_owned(),
            },
        }
    }

    pub fn from_timetable(options: &ServerOptions, timetable: &Timetable) -> Self {
        let known: std::collections::HashSet<String> = timetable
            .stations
            .iter()
            .map(|station| station.name.clone())
            .collect();
        let cities = train_host::data::filter_city_index(
            train_host::data::load_city_index(&options.cache_dir),
            &known,
        )
        .into_iter()
        .map(|(name, stations)| CityInfo { name, stations })
        .collect();
        Self {
            version: timetable.data_version.clone(),
            service_date: timetable.service_date.clone(),
            station_count: timetable.stations.len(),
            train_count: timetable.trains.len(),
            station_names: timetable
                .stations
                .iter()
                .map(|station| station.name.clone())
                .collect(),
            cities,
            paths: HostPaths {
                root: options.root.to_string_lossy().into_owned(),
                data_dir: options.data_dir.to_string_lossy().into_owned(),
                cache_dir: options.cache_dir.to_string_lossy().into_owned(),
                backup_dir: options.backup_dir.to_string_lossy().into_owned(),
            },
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub can_network: bool,
    pub can_update: bool,
    pub can_open_folder: bool,
    pub can_import_file: bool,
    pub platform: &'static str,
    pub can_online: bool,
    pub can_account: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub data: DataInfo,
    pub capabilities: Capabilities,
    pub settings: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrainStopItem {
    pub station: String,
    pub arr: String,
    pub dep: String,
    pub manual: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrainStopsPayload {
    pub code: String,
    pub stops: Vec<TrainStopItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SavedCount {
    pub saved: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct SavedFlag {
    pub saved: bool,
}
