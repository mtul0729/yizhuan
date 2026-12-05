//! 只读查询命令：`stations`、`info`、`stops`。

use anyhow::{Result, bail};
use serde::Serialize;
use train_core::format_hm_with_day;
use train_host::data::{LoadedData, load_data, resolve_read_data_dir_with_source};
use train_host::snapshots::{open_snapshots_db, resolve_snapshot_db};

use crate::args::{InfoArgs, StationsArgs, StopsArgs};
use crate::output::print_json;

fn load_query_data(
    data_dir: Option<&std::path::Path>,
    db: Option<&std::path::Path>,
) -> Result<(LoadedData, std::path::PathBuf, &'static str)> {
    let (dir, source) = resolve_read_data_dir_with_source(data_dir)?;
    let db_path = resolve_snapshot_db(&dir, db);
    open_snapshots_db(&db_path)?;
    let data = load_data(&dir)?;
    Ok((data, dir, source))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StationsJson {
    keyword: String,
    data_version: String,
    data_date: String,
    data_dir: String,
    count: usize,
    stations: Vec<StationJson>,
}

#[derive(Serialize)]
struct StationJson {
    id: usize,
    name: String,
}

pub(crate) fn run_stations(args: StationsArgs) -> Result<()> {
    let keyword = args
        .keyword
        .as_deref()
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    let (loaded, dir, _) = load_query_data(args.data_dir.as_deref(), None)?;
    let data = &loaded.timetable;
    let needle = keyword.to_lowercase();
    let matches: Vec<usize> = data
        .display_order
        .iter()
        .copied()
        .filter(|id| needle.is_empty() || data.station_name(*id).to_lowercase().contains(&needle))
        .collect();
    let selected: Vec<usize> = matches.iter().copied().take(args.limit as usize).collect();

    if args.json {
        print_json(&StationsJson {
            keyword,
            data_version: data.data_version.clone(),
            data_date: data.service_date.clone(),
            data_dir: dir.display().to_string(),
            count: matches.len(),
            stations: selected
                .iter()
                .map(|id| StationJson {
                    id: *id,
                    name: data.station_name(*id).to_string(),
                })
                .collect(),
        })?;
        return Ok(());
    }

    if matches.is_empty() {
        println!("没有找到匹配的车站。");
        return Ok(());
    }
    for id in &selected {
        println!("{}", data.station_name(*id));
    }
    if matches.len() > selected.len() {
        eprintln!(
            "（共 {} 个，已显示前 {} 个；用 --limit 调整）",
            matches.len(),
            selected.len()
        );
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InfoJson {
    data_dir: String,
    source: &'static str,
    version: String,
    service_date: String,
    station_count: usize,
    train_count: usize,
}

pub(crate) fn run_info(args: InfoArgs) -> Result<()> {
    let (loaded, dir, source) = load_query_data(args.data_dir.as_deref(), None)?;
    let data = &loaded.timetable;
    if args.json {
        print_json(&InfoJson {
            data_dir: dir.display().to_string(),
            source,
            version: data.data_version.clone(),
            service_date: data.service_date.clone(),
            station_count: data.stations.len(),
            train_count: data.trains.len(),
        })?;
        return Ok(());
    }
    let version = if data.data_version.is_empty() {
        "—"
    } else {
        &data.data_version
    };
    let service_date = if data.service_date.is_empty() {
        "—"
    } else {
        &data.service_date
    };
    println!("数据目录：{}", dir.display());
    println!("数据来源：{source}");
    println!("数据版本：{version}");
    println!("开行日期：{service_date}");
    println!("车站：{} 个", data.stations.len());
    println!("车次：{} 趟", data.trains.len());
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StopsJson {
    query: String,
    data_version: String,
    data_date: String,
    data_dir: String,
    count: usize,
    trains: Vec<TrainStopsJson>,
}

#[derive(Serialize)]
struct TrainStopsJson {
    code: String,
    #[serde(rename = "type")]
    type_char: String,
    stops: Vec<StopJson>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StopJson {
    station: String,
    arrive: String,
    depart: String,
    arrive_minutes: i32,
    depart_minutes: i32,
    platform: String,
}

fn normalize_train_code(code: &str) -> String {
    let mut text = code.trim().to_uppercase();
    if let Some(index) = text.find('/') {
        text.truncate(index);
    }
    if let Some(index) = text.find('[') {
        text.truncate(index);
    }
    if !text.chars().any(|ch| ch.is_ascii_alphabetic()) {
        text.insert(0, 'N');
    }
    text
}

fn train_stops(data: &train_core::Timetable, train: &train_core::Train) -> Vec<StopJson> {
    train
        .stops
        .iter()
        .map(|stop| StopJson {
            station: data.station_name(stop.station).to_string(),
            arrive: format_hm_with_day(stop.arr, 0),
            depart: format_hm_with_day(stop.dep, 0),
            arrive_minutes: stop.arr,
            depart_minutes: stop.dep,
            platform: data.platform(&train.code, stop.station),
        })
        .collect()
}

pub(crate) fn run_stops(args: StopsArgs) -> Result<()> {
    let query = args.train.trim().to_string();
    if query.is_empty() {
        bail!("车次不能为空");
    }
    let (loaded, dir, _) = load_query_data(args.data_dir.as_deref(), None)?;
    let data = &loaded.timetable;
    let upper = query.to_uppercase();
    let mut matches: Vec<&train_core::Train> = data
        .trains
        .iter()
        .filter(|train| train.code.to_uppercase() == upper)
        .collect();
    if matches.is_empty() {
        let normalized = normalize_train_code(&upper);
        matches = data
            .trains
            .iter()
            .filter(|train| normalize_train_code(&train.code) == normalized)
            .collect();
    }

    if args.json {
        print_json(&StopsJson {
            query,
            data_version: data.data_version.clone(),
            data_date: data.service_date.clone(),
            data_dir: dir.display().to_string(),
            count: matches.len(),
            trains: matches
                .iter()
                .map(|train| TrainStopsJson {
                    code: train.code.clone(),
                    type_char: train.type_char.to_string(),
                    stops: train_stops(data, train),
                })
                .collect(),
        })?;
        return Ok(());
    }

    if matches.is_empty() {
        println!("没有找到车次 {query}。");
        return Ok(());
    }
    for train in matches {
        let stops = train_stops(data, train);
        let first = stops
            .first()
            .map(|stop| stop.station.as_str())
            .unwrap_or("");
        let last = stops.last().map(|stop| stop.station.as_str()).unwrap_or("");
        println!("{}  {} → {}  {} 站", train.code, first, last, stops.len());
        for stop in stops {
            if stop.platform.is_empty() {
                println!("  {}\t{}\t{}", stop.station, stop.arrive, stop.depart);
            } else {
                println!(
                    "  {}\t{}\t{}\t{}站台",
                    stop.station, stop.arrive, stop.depart, stop.platform
                );
            }
        }
        println!();
    }
    Ok(())
}
