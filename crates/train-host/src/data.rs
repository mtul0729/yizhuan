//! 数据目录解析与时刻表装载：文件读取留在宿主层，核心只接收文本。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use train_core::city_link;
use train_core::manual_stops::{
    MANUAL_STOPS_FILE, ManualStop, apply_manual_stops, load_manual_stops, save_manual_stops_text,
};
use train_core::seat_rules::SeatRules;
use train_core::{Timetable, load_window_from_source_with_manual_stops};

use crate::snapshots::{SqliteSnapshotSource, resolve_snapshot_db, state_data_dir};

pub const TIMETABLE_FILE: &str = "列车时刻表.txt";
pub const DUAL_NUMBERS_FILE: &str = "车次双编号.txt";
pub const STATION_SUPPLEMENT_FILE: &str = "车站补充.txt";
pub const STATION_EXCLUDE_FILE: &str = "车站排除.txt";

const APP_DIR: &str = "yizhuan";
const LEGACY_APP_DIR: &str = "train-transfer";

/// 搜索与查询共用的装载结果。
pub struct LoadedData {
    pub timetable: Timetable,
    pub seat_rules: SeatRules,
}

struct DataInputs {
    station_supplement: String,
    station_exclude: String,
    coordinates: String,
    platforms: String,
    timetable: String,
    manual_stops: String,
    seat_rules: String,
    excluded: String,
    local: String,
    public_local: String,
    official: String,
}

/// 时刻表站与补充站决定站全集；窗口加载必须复用同一顺序。
pub fn load_reference(path: &Path) -> Result<Timetable> {
    Ok(build_reference(&read_inputs_sync(path)?))
}

pub fn load_data(path: &Path) -> Result<LoadedData> {
    build_loaded_data(path, read_inputs_sync(path)?)
}

/// 读取双编号别名；缺失或不可读时返回空表，在线查询仍可按精确车次工作。
pub fn load_dual_number_aliases(path: &Path) -> HashMap<String, Vec<String>> {
    fs::read_to_string(path.join(DUAL_NUMBERS_FILE))
        .map(|text| train_core::dual_numbers::parse_dual_numbers_text(&text))
        .unwrap_or_default()
}

pub async fn load_data_async(path: &Path) -> Result<LoadedData> {
    build_loaded_data(path, read_inputs_async(path).await?)
}

async fn read_inputs_async(path: &Path) -> Result<DataInputs> {
    Ok(DataInputs {
        station_supplement: read_optional_async(path, STATION_SUPPLEMENT_FILE).await?,
        station_exclude: read_optional_async(path, STATION_EXCLUDE_FILE).await?,
        coordinates: read_optional_async(path, "火车站经纬度.txt").await?,
        platforms: read_optional_async(path, "站台信息.txt").await?,
        timetable: read_required_async(path, TIMETABLE_FILE).await?,
        manual_stops: read_optional_async(path, MANUAL_STOPS_FILE).await?,
        seat_rules: read_optional_async(path, "普速卧铺规则.txt").await?,
        excluded: read_optional_async(path, "假同城车站.txt").await?,
        local: read_optional_async(path, "同城车站.txt").await?,
        public_local: read_optional_async(path, "同城车站-公开知识.txt").await?,
        official: read_optional_async(path, "同城换乘时间.txt").await?,
    })
}

fn read_inputs_sync(path: &Path) -> Result<DataInputs> {
    Ok(DataInputs {
        station_supplement: read_optional(path, STATION_SUPPLEMENT_FILE)?,
        station_exclude: read_optional(path, STATION_EXCLUDE_FILE)?,
        coordinates: read_optional(path, "火车站经纬度.txt")?,
        platforms: read_optional(path, "站台信息.txt")?,
        timetable: read_required(path, TIMETABLE_FILE)?,
        manual_stops: read_optional(path, MANUAL_STOPS_FILE)?,
        seat_rules: read_optional(path, "普速卧铺规则.txt")?,
        excluded: read_optional(path, "假同城车站.txt")?,
        local: read_optional(path, "同城车站.txt")?,
        public_local: read_optional(path, "同城车站-公开知识.txt")?,
        official: read_optional(path, "同城换乘时间.txt")?,
    })
}

fn build_reference(inputs: &DataInputs) -> Timetable {
    let mut timetable = build_timetable(inputs);
    timetable.exclude_stations(&inputs.station_exclude);
    timetable.finish_load();
    timetable
}

fn build_timetable(inputs: &DataInputs) -> Timetable {
    let mut timetable = Timetable::default();
    timetable.parse_station_list(&inputs.station_supplement);
    timetable.parse_text(&inputs.timetable, "", 0);
    timetable.parse_coordinates(&inputs.coordinates);
    timetable.parse_platforms(&inputs.platforms);
    timetable
}

fn build_loaded_data(path: &Path, inputs: DataInputs) -> Result<LoadedData> {
    let mut timetable = build_timetable(&inputs);
    if timetable.trains.is_empty() {
        bail!(
            "列车时刻表没有解析出任何车次：{}",
            path.join(TIMETABLE_FILE).display()
        );
    }
    apply_manual_stops(
        &mut timetable,
        &parse_manual_stops_text(&inputs.manual_stops),
    );
    timetable.exclude_stations(&inputs.station_exclude);
    timetable.finish_load();

    let checked_at = jiff::Timestamp::now().to_string();
    build_city_links_from_texts(
        &mut timetable,
        &inputs.excluded,
        &inputs.local,
        &inputs.public_local,
        &inputs.official,
        &checked_at,
    );

    let seat_rules = SeatRules::from_text(&inputs.seat_rules);
    Ok(LoadedData {
        timetable,
        seat_rules,
    })
}

pub fn build_city_links(timetable: &mut Timetable, path: &Path, checked_at: &str) -> Result<()> {
    let excluded = read_optional(path, "假同城车站.txt")?;
    let local = read_optional(path, "同城车站.txt")?;
    let public_local = read_optional(path, "同城车站-公开知识.txt")?;
    let official = read_optional(path, "同城换乘时间.txt")?;
    build_city_links_from_texts(
        timetable,
        &excluded,
        &local,
        &public_local,
        &official,
        checked_at,
    );
    Ok(())
}

fn build_city_links_from_texts(
    timetable: &mut Timetable,
    excluded: &str,
    local: &str,
    public_local: &str,
    official: &str,
    checked_at: &str,
) {
    city_link::build(
        timetable,
        excluded,
        local,
        public_local,
        official,
        checked_at,
    );
}

/// 从路路通 `runtime/station_name.js` 读取 12306 城市分组。
///
/// 文件缺失时返回空表；调用方按时刻表已有站名过滤，避免把不可查询的车站
/// 暴露给输入框。
pub fn load_city_index(cache_dir: &Path) -> BTreeMap<String, Vec<String>> {
    let path = cache_dir.join("runtime").join("station_name.js");
    let Ok(text) = fs::read_to_string(&path) else {
        return BTreeMap::new();
    };
    train_core::parse_station_city_index(&text)
}

/// 过滤掉时刻表里不存在的车站；没有剩余车站的城市不再返回。
pub fn filter_city_index(
    cities: BTreeMap<String, Vec<String>>,
    known_stations: &HashSet<String>,
) -> BTreeMap<String, Vec<String>> {
    let mut filtered = BTreeMap::new();
    for (city, stations) in cities {
        let kept: Vec<String> = stations
            .into_iter()
            .filter(|station| known_stations.contains(station))
            .collect();
        if !kept.is_empty() {
            filtered.insert(city, kept);
        }
    }
    filtered
}

/// 按乘车日加载窗口；窗口为空返回 `None`，由调用方回退到单份时刻表。
pub fn load_dated_data(
    path: &Path,
    travel_date: &str,
    max_arrival_days: i32,
    db: Option<&Path>,
) -> Result<Option<LoadedData>> {
    let seed = load_data(path)?;
    let reference = load_reference(path)?;
    let manual_stops = read_manual_stops(path);
    let db_path = resolve_snapshot_db(path, db);
    let source = SqliteSnapshotSource::open(&db_path)?;
    let Some(mut timetable) = load_window_from_source_with_manual_stops(
        &reference,
        &source,
        travel_date,
        max_arrival_days,
        Some(&seed.timetable),
        &manual_stops,
    )
    .map_err(|error| anyhow::anyhow!(error))?
    else {
        return Ok(None);
    };
    let checked_at = jiff::Timestamp::now().to_string();
    build_city_links(&mut timetable, path, &checked_at)?;
    Ok(Some(LoadedData {
        timetable,
        seat_rules: seed.seat_rules,
    }))
}

/// 手动补站文件缺失或损坏时返回空列表，不影响正常时刻表载入。
pub fn read_manual_stops(data_dir: &Path) -> Vec<ManualStop> {
    let path = data_dir.join(MANUAL_STOPS_FILE);
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_manual_stops_text(&text)
}

pub async fn read_manual_stops_async(data_dir: &Path) -> Vec<ManualStop> {
    let path = data_dir.join(MANUAL_STOPS_FILE);
    let Ok(text) = tokio::fs::read_to_string(path).await else {
        return Vec::new();
    };
    parse_manual_stops_text(&text)
}

fn parse_manual_stops_text(text: &str) -> Vec<ManualStop> {
    load_manual_stops(text, &jiff::Timestamp::now().to_string())
}

/// 保存手动补站，保留用户自己写的注释。
pub fn write_manual_stops(data_dir: &Path, stops: &[ManualStop]) -> Result<()> {
    let path = data_dir.join(MANUAL_STOPS_FILE);
    let existing = fs::read_to_string(&path).unwrap_or_default();
    fs::write(path, save_manual_stops_text(&existing, stops))?;
    Ok(())
}

pub async fn write_manual_stops_async(data_dir: &Path, stops: &[ManualStop]) -> Result<()> {
    let path = data_dir.join(MANUAL_STOPS_FILE);
    let existing = tokio::fs::read_to_string(&path).await.unwrap_or_default();
    tokio::fs::write(path, save_manual_stops_text(&existing, stops)).await?;
    Ok(())
}

/// 日期模式优先使用快照窗口；显式指定数据库时错误上抛，默认路径失败才降级。
pub fn load_search_data(
    data_dir: &Path,
    date: Option<&str>,
    db: Option<&Path>,
    max_arrival_days: i32,
) -> Result<LoadedData> {
    let Some(date) = date else {
        return load_data(data_dir);
    };
    match load_dated_data(data_dir, date, max_arrival_days, db) {
        Ok(Some(data)) => Ok(data),
        Ok(None) => {
            log::warn!("警告：{date} 没有可用的日期快照，回退到单份时刻表。");
            load_data(data_dir)
        }
        Err(error) if db.is_some() => Err(error),
        Err(error) => {
            log::warn!("警告：日期快照不可用，回退到单份时刻表：{error}");
            load_data(data_dir)
        }
    }
}

pub fn read_optional(dir: &Path, name: &str) -> Result<String> {
    let path = dir.join(name);
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error.into()),
    }
}

fn read_required(dir: &Path, name: &str) -> Result<String> {
    let path = dir.join(name);
    fs::read_to_string(&path).with_context(|| missing_data_hint(&path))
}

async fn read_optional_async(dir: &Path, name: &str) -> Result<String> {
    let path = dir.join(name);
    match tokio::fs::read_to_string(path).await {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error.into()),
    }
}

async fn read_required_async(dir: &Path, name: &str) -> Result<String> {
    let path = dir.join(name);
    tokio::fs::read_to_string(&path)
        .await
        .with_context(|| missing_data_hint(&path))
}

fn missing_data_hint(path: &Path) -> String {
    format!(
        "找不到 {}。请先配置数据源并初始化：\n  yizhuan data source set <source.json 地址>\n  yizhuan update --apply",
        path.display()
    )
}

/// 读取离线数据目录中的第一个可用文件。
pub fn read_runtime_bytes(root: &Path, names: &[&str]) -> Result<Vec<u8>> {
    for name in names {
        let path = root.join(name);
        if path.is_file() {
            return fs::read(&path)
                .with_context(|| format!("读取离线数据失败：{}", path.display()));
        }
    }
    bail!("离线数据目录缺少 {}", names.join(" / "))
}

pub fn read_runtime_text(root: &Path, names: &[&str]) -> Result<String> {
    let bytes = read_runtime_bytes(root, names)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn current_local_date() -> String {
    jiff::ZonedDateTime::now().date().to_string()
}

pub fn data_dir_usable(dir: &Path) -> bool {
    dir.join(TIMETABLE_FILE).is_file()
}

pub fn repo_seed_data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/base")
}

/// 只读命令的数据目录：显式参数 → 环境变量 → 本机部署数据 → 仓库种子数据。
pub fn resolve_read_data_dir(explicit: Option<&Path>) -> Result<PathBuf> {
    resolve_read_data_dir_with_source(explicit).map(|(dir, _)| dir)
}

/// 只读命令的数据目录与来源标签；JSON 输出需要同时展示两者。
pub fn resolve_read_data_dir_with_source(
    explicit: Option<&Path>,
) -> Result<(PathBuf, &'static str)> {
    if let Some(dir) = explicit {
        let dir = absolute_path(dir);
        if data_dir_usable(&dir) {
            return Ok((dir, "--data-dir"));
        }
        if dir != state_data_dir() {
            bail!("数据目录 {} 缺少 {}", dir.display(), TIMETABLE_FILE);
        }
    }

    if let Some(env) = std::env::var_os("TRAIN_DATA_DIR") {
        let text = env.to_string_lossy();
        let text = text.trim();
        if !text.is_empty() {
            let dir = absolute_path(Path::new(text));
            if !data_dir_usable(&dir) {
                bail!("TRAIN_DATA_DIR={} 缺少 {}", dir.display(), TIMETABLE_FILE);
            }
            return Ok((dir, "TRAIN_DATA_DIR"));
        }
    }

    let state_dir = state_data_dir();
    if data_dir_usable(&state_dir) {
        return Ok((state_dir, "本机部署数据"));
    }

    bail!(
        "找不到时刻表数据。请先配置数据源并初始化：\n  yizhuan data source set <source.json 地址>\n  yizhuan update --apply\n也可以导入朋友分享的数据包：\n  yizhuan data import --from <数据包目录>\n或用 --data-dir / TRAIN_DATA_DIR 指定目录。"
    )
}

/// 把相对路径按当前工作目录展开，保证 JSON 里的 `dataDir` 与本机一致。
pub fn absolute_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    match std::env::current_dir() {
        Ok(cwd) => cwd.join(path),
        Err(_) => path.to_path_buf(),
    }
}

/// 可写数据目录：显式参数 → 环境变量 → 本机 state；不回退到仓库种子。
pub fn resolve_writable_data_dir(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(dir) = explicit {
        if dir.exists() && !dir.is_dir() {
            bail!("数据目录不是文件夹：{}", dir.display());
        }
        return Ok(dir.to_path_buf());
    }

    if let Some(env) = std::env::var_os("TRAIN_DATA_DIR") {
        let text = env.to_string_lossy();
        let text = text.trim();
        if !text.is_empty() {
            let dir = PathBuf::from(text);
            if dir.exists() && !dir.is_dir() {
                bail!("TRAIN_DATA_DIR 不是文件夹：{}", dir.display());
            }
            return Ok(dir);
        }
    }

    Ok(state_data_dir())
}

/// 本机状态根目录：`TRAIN_STATE_HOME` → `XDG_STATE_HOME` → Windows
/// `%LOCALAPPDATA%` → `~/.local/state`。
pub fn state_home() -> PathBuf {
    if let Some(base) = env_path("TRAIN_STATE_HOME") {
        return base;
    }
    if let Some(base) = env_path("XDG_STATE_HOME") {
        return base;
    }
    #[cfg(windows)]
    if let Some(base) = env_path("LOCALAPPDATA") {
        return base;
    }
    #[cfg(windows)]
    if let Some(profile) = env_path("USERPROFILE") {
        return profile.join("AppData/Local");
    }
    if let Some(home) = env_path("HOME") {
        return home.join(".local/state");
    }
    PathBuf::from(".local/state")
}

fn env_path(name: &str) -> Option<PathBuf> {
    let value = std::env::var_os(name)?;
    let text = value.to_string_lossy();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

fn cache_home() -> PathBuf {
    if let Some(cache) = env_path("XDG_CACHE_HOME") {
        return cache;
    }
    #[cfg(windows)]
    if let Some(base) = env_path("LOCALAPPDATA") {
        return base;
    }
    #[cfg(windows)]
    if let Some(profile) = env_path("USERPROFILE") {
        return profile.join("AppData/Local");
    }
    if let Some(home) = env_path("HOME") {
        return home.join(".cache");
    }
    PathBuf::from(".cache")
}

/// 默认状态根目录；旧版本目录存在且新目录缺失时原地迁移。
pub fn state_root() -> PathBuf {
    migrate_app_dir(&state_home())
}

fn cache_root() -> PathBuf {
    migrate_app_dir(&cache_home())
}

/// 在同一个父目录内把旧产品目录改名为新目录。
///
/// 新目录已存在时以新目录为准，保留旧目录供用户自行清理；改名失败时
/// 继续使用旧目录，避免创建空的新目录让用户误以为数据丢失。
fn migrate_app_dir(base: &Path) -> PathBuf {
    let current = base.join(APP_DIR);
    let legacy = base.join(LEGACY_APP_DIR);
    if current.exists() || !legacy.is_dir() {
        return current;
    }
    match fs::rename(&legacy, &current) {
        Ok(()) => {
            log::info!("已将本机目录迁移到 {}", current.display());
            current
        }
        Err(error) => {
            if current.exists() {
                return current;
            }
            log::warn!(
                "无法迁移 {} 到 {}：{error}；继续使用旧目录。",
                legacy.display(),
                current.display()
            );
            legacy
        }
    }
}

/// 路路通更新缓存：`TRAIN_UPDATE_CACHE` → `XDG_CACHE_HOME` → Windows
/// `%LOCALAPPDATA%\yizhuan\cache` 或 `~/.cache/yizhuan`。
pub fn update_cache_dir() -> PathBuf {
    if let Some(explicit) = std::env::var_os("TRAIN_UPDATE_CACHE") {
        let text = explicit.to_string_lossy();
        if !text.trim().is_empty() {
            return PathBuf::from(text.trim());
        }
    }
    let base = cache_root();
    #[cfg(windows)]
    {
        base.join("cache/lulutong")
    }
    #[cfg(not(windows))]
    {
        base.join("lulutong")
    }
}

pub fn resolve_snapshot_cache_dir(explicit: Option<&Path>) -> PathBuf {
    if let Some(dir) = explicit {
        let text = dir.to_string_lossy();
        if !text.trim().is_empty() {
            return dir.to_path_buf();
        }
    }
    update_cache_dir()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

    fn temp_data_dir() -> PathBuf {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("yizhuan-data-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn loads_city_index_and_filters_unknown_stations() {
        let dir = temp_data_dir();
        fs::create_dir_all(dir.join("runtime")).unwrap();
        fs::write(
            dir.join("runtime").join("station_name.js"),
            "@aoh|上海虹桥|AOH|shanghaihongqiao|shhq|2|0712|上海\
@shh|上海|SHH|shanghai|sh|1|0712|上海\
@bjn|北京南|VNP|beijingnan|bjn|1|0357|北京",
        )
        .unwrap();

        let cities = load_city_index(&dir);
        assert_eq!(
            cities.get("上海"),
            Some(&vec!["上海".to_string(), "上海虹桥".to_string()])
        );

        let known: HashSet<String> = ["上海".to_string(), "上海虹桥".to_string()]
            .into_iter()
            .collect();
        let filtered = filter_city_index(cities, &known);
        assert_eq!(
            filtered.get("上海"),
            Some(&vec!["上海".to_string(), "上海虹桥".to_string()])
        );
        assert!(!filtered.contains_key("北京"));
    }

    #[test]
    fn missing_city_index_file_returns_empty_map() {
        assert!(load_city_index(&temp_data_dir()).is_empty());
    }

    #[test]
    fn writable_data_dir_can_start_empty() {
        let dir = temp_data_dir().join("empty");
        assert!(!dir.exists());
        assert_eq!(resolve_writable_data_dir(Some(&dir)).unwrap(), dir);
    }

    #[test]
    fn missing_timetable_explains_first_update() {
        let dir = temp_data_dir().join("empty");
        let error = match load_data(&dir) {
            Ok(_) => panic!("空数据目录不应加载成功"),
            Err(error) => error.to_string(),
        };
        assert!(error.contains("yizhuan data source set"), "{error}");
        assert!(error.contains("yizhuan update --apply"), "{error}");
    }

    #[test]
    fn migrates_legacy_app_dir_when_new_is_absent() {
        let base = temp_data_dir();
        let legacy = base.join(LEGACY_APP_DIR);
        fs::create_dir_all(legacy.join("data")).unwrap();
        fs::write(legacy.join("data").join("marker.txt"), "ok").unwrap();

        let root = migrate_app_dir(&base);

        assert_eq!(root, base.join(APP_DIR));
        assert_eq!(
            fs::read_to_string(root.join("data/marker.txt")).unwrap(),
            "ok"
        );
        assert!(!legacy.exists());
    }

    #[test]
    fn keeps_new_dir_and_legacy_when_both_exist() {
        let base = temp_data_dir();
        fs::create_dir_all(base.join(LEGACY_APP_DIR)).unwrap();
        fs::create_dir_all(base.join(APP_DIR)).unwrap();

        let root = migrate_app_dir(&base);

        assert_eq!(root, base.join(APP_DIR));
        assert!(base.join(LEGACY_APP_DIR).is_dir());
    }

    #[test]
    fn loads_manual_stops_before_grouping() {
        let dir = temp_data_dir();
        fs::write(
            dir.join(TIMETABLE_FILE),
            "G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:05\n",
        )
        .unwrap();
        fs::write(
            dir.join(MANUAL_STOPS_FILE),
            "G1\t丙站\t09:00\t09:05\t自动\n",
        )
        .unwrap();

        let loaded = load_data(&dir).unwrap();
        let train = &loaded.timetable.trains[0];
        assert_eq!(train.stops.len(), 3);
        assert_eq!(
            loaded.timetable.station_name(train.stops[1].station),
            "丙站"
        );
        assert_eq!(loaded.timetable.display_order.len(), 3);

        let stops = read_manual_stops(&dir);
        assert_eq!(stops.len(), 1);
        write_manual_stops(&dir, &stops).unwrap();
        assert!(
            fs::read_to_string(dir.join(MANUAL_STOPS_FILE))
                .unwrap()
                .contains("G1\t丙站\t09:00\t09:05\t自动")
        );

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ignores_missing_manual_stops_file() {
        let dir = temp_data_dir();
        assert!(read_manual_stops(&dir).is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn async_loader_matches_sync_loader() {
        let dir = temp_data_dir();
        fs::write(
            dir.join(TIMETABLE_FILE),
            "G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:05\n",
        )
        .unwrap();
        fs::write(
            dir.join(MANUAL_STOPS_FILE),
            "G1\t丙站\t09:00\t09:05\t自动\n",
        )
        .unwrap();

        let sync_loaded = load_data(&dir).unwrap();
        let async_loaded = load_data_async(&dir).await.unwrap();
        assert_eq!(
            sync_loaded.timetable.trains.len(),
            async_loaded.timetable.trains.len()
        );
        assert_eq!(
            sync_loaded.timetable.trains[0].stops.len(),
            async_loaded.timetable.trains[0].stops.len()
        );

        let stops = read_manual_stops_async(&dir).await;
        assert_eq!(stops.len(), 1);
        write_manual_stops_async(&dir, &stops).await.unwrap();
        assert!(
            tokio::fs::read_to_string(dir.join(MANUAL_STOPS_FILE))
                .await
                .unwrap()
                .contains("G1\t丙站\t09:00\t09:05\t自动")
        );

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn coordinates_for_unknown_station_do_not_create_it() {
        let dir = temp_data_dir();
        fs::write(
            dir.join(TIMETABLE_FILE),
            "G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n",
        )
        .unwrap();
        fs::write(
            dir.join("火车站经纬度.txt"),
            "甲站\t120.1,30.2\n丙站\t121.3,31.4\n",
        )
        .unwrap();

        let loaded = load_data(&dir).unwrap();
        assert!(loaded.timetable.find_station("丙站").is_none());
        assert_eq!(loaded.timetable.display_order.len(), 2);
        assert!(loaded.timetable.stations[loaded.timetable.index["甲站"]].has_coord);

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn exclude_file_hides_station_from_display_order() {
        let dir = temp_data_dir();
        fs::write(
            dir.join(TIMETABLE_FILE),
            "G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n",
        )
        .unwrap();
        fs::write(dir.join(STATION_EXCLUDE_FILE), "# 旧站\n乙站\n").unwrap();

        let loaded = load_data(&dir).unwrap();
        let yizhan = loaded.timetable.find_station("乙站").unwrap();
        assert!(!loaded.timetable.display_order.contains(&yizhan));
        assert_eq!(loaded.timetable.trains[0].stops.len(), 2);

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn supplement_file_adds_station_to_display_order() {
        let dir = temp_data_dir();
        fs::write(
            dir.join(TIMETABLE_FILE),
            "G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n",
        )
        .unwrap();
        fs::write(dir.join(STATION_SUPPLEMENT_FILE), "丙站\n").unwrap();

        let loaded = load_data(&dir).unwrap();
        let bingzhan = loaded.timetable.find_station("丙站").unwrap();
        assert!(loaded.timetable.display_order.contains(&bingzhan));
        assert_eq!(loaded.timetable.display_order.len(), 3);

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn legacy_station_list_is_ignored() {
        let dir = temp_data_dir();
        fs::write(
            dir.join(TIMETABLE_FILE),
            "G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n",
        )
        .unwrap();
        fs::write(dir.join("全国火车站列表.txt"), "丙站\n甲站\n").unwrap();

        let loaded = load_data(&dir).unwrap();
        assert!(loaded.timetable.find_station("丙站").is_none());
        assert_eq!(loaded.timetable.display_order.len(), 2);

        fs::remove_dir_all(dir).unwrap();
    }
}
