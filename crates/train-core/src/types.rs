use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

/// 同城接驳边的时间来源：完整本地表、公开知识表、12306 官方兜底、
/// 前缀距离估算。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CityLinkSource {
    Local,
    #[serde(rename = "local-public")]
    LocalPublic,
    Official,
    Auto,
}

impl CityLinkSource {
    pub fn priority(self) -> u16 {
        match self {
            CityLinkSource::Local => 300,
            CityLinkSource::LocalPublic => 250,
            CityLinkSource::Official => 80,
            CityLinkSource::Auto => 10,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            CityLinkSource::Local => "local",
            CityLinkSource::LocalPublic => "local-public",
            CityLinkSource::Official => "official",
            CityLinkSource::Auto => "auto",
        }
    }
}

/// 同城接驳边。`to` 为目标站整数 ID，`minutes` 为接驳耗时。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CityLink {
    pub to: usize,
    pub minutes: i32,
    pub source: CityLinkSource,
    pub source_priority: u16,
    pub checked_at: String,
    pub data_version: String,
}

impl CityLink {
    pub fn new(
        to: usize,
        minutes: i32,
        source: CityLinkSource,
        checked_at: &str,
        data_version: &str,
    ) -> Self {
        Self {
            to,
            minutes,
            source,
            source_priority: source.priority(),
            checked_at: checked_at.to_string(),
            data_version: data_version.to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Station {
    pub id: usize,
    pub name: String,
    pub lon: f64,
    pub lat: f64,
    pub has_coord: bool,
    pub links: Vec<CityLink>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stop {
    pub station: usize,
    pub arr: i32,
    pub dep: i32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Train {
    pub code: String,
    pub type_char: char,
    pub stops: Vec<Stop>,
    pub number_value: i64,
    pub tail: String,
    pub service_date: String,
    pub schedule_key: String,
    pub train_no: String,
    pub cancelled: bool,
    pub group_id: usize,
}

impl Train {
    pub fn stop_count(&self) -> usize {
        self.stops.len()
    }
}

/// 车上段。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Leg {
    pub train_id: usize,
    pub code: String,
    pub from_station: usize,
    pub to_station: usize,
    pub dep_abs: i32,
    pub arr_abs: i32,
    pub service_date: String,
}

impl Leg {
    pub fn duration(&self) -> i32 {
        self.arr_abs - self.dep_abs
    }
}

/// 同城接驳段。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CityLeg {
    pub from_station: usize,
    pub to_station: usize,
    pub start_abs: i32,
    pub end_abs: i32,
    pub minutes: i32,
    pub source: CityLinkSource,
}

/// 行程中的顺序项，始终按时间顺序排列。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum SequenceItem {
    Leg(Leg),
    City(CityLeg),
}

impl SequenceItem {
    pub fn from_station(&self) -> usize {
        match self {
            SequenceItem::Leg(leg) => leg.from_station,
            SequenceItem::City(city) => city.from_station,
        }
    }

    pub fn to_station(&self) -> usize {
        match self {
            SequenceItem::Leg(leg) => leg.to_station,
            SequenceItem::City(city) => city.to_station,
        }
    }
}

/// 一条完整行程。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Journey {
    pub legs: Vec<Leg>,
    pub city_legs: Vec<CityLeg>,
    pub sequence: Vec<SequenceItem>,
    pub first_dep: i32,
    pub arrival: i32,
    pub high_speed_legs: usize,
}

impl Journey {
    pub fn duration(&self) -> i32 {
        self.arrival - self.first_dep
    }

    pub fn transfer_count(&self) -> usize {
        self.legs.len().saturating_sub(1)
    }

    /// 到达日相对出发日的偏移：出发当天=0，次日=1，第 3 天=2。
    pub fn arrival_day_offset(&self) -> i32 {
        if self.first_dep < 0 || self.arrival < 0 {
            return 0;
        }
        self.arrival.div_euclid(1440) - self.first_dep.div_euclid(1440)
    }

    /// 把前置同城接驳锚定到首段列车，并重算行程起止时间。
    ///
    /// 搜索阶段只保证接驳后能赶上列车，接驳标签本身从查询窗口起点计时；
    /// 展示时必须改为“列车发车时刻减去接驳分钟”，否则会出现 00:00 接驳
    /// 和偏短的全程耗时。尾部接驳同样以实际最后一段为准重算到达时间。
    pub fn anchor_city_legs(&mut self) {
        let Some(first_leg_index) = self
            .sequence
            .iter()
            .position(|item| matches!(item, SequenceItem::Leg(_)))
        else {
            return;
        };
        let mut anchor = match &self.sequence[first_leg_index] {
            SequenceItem::Leg(leg) => leg.dep_abs,
            SequenceItem::City(_) => return,
        };
        for index in (0..first_leg_index).rev() {
            if let SequenceItem::City(city) = &mut self.sequence[index] {
                city.end_abs = anchor;
                city.start_abs = anchor - city.minutes;
                anchor = city.start_abs;
            }
        }
        if let Some(first) = self.sequence.first() {
            self.first_dep = match first {
                SequenceItem::Leg(leg) => leg.dep_abs,
                SequenceItem::City(city) => city.start_abs,
            };
        }
        if let Some(last) = self.sequence.last() {
            self.arrival = match last {
                SequenceItem::Leg(leg) => leg.arr_abs,
                SequenceItem::City(city) => city.end_abs,
            };
        }
        self.city_legs = self
            .sequence
            .iter()
            .filter_map(|item| match item {
                SequenceItem::City(city) => Some(city.clone()),
                SequenceItem::Leg(_) => None,
            })
            .collect();
    }

    /// `T{train_id}@{service_date}:{from}>{to}; / C{from}>{to};`，按 sequence 顺序拼接。
    pub fn signature(&self) -> String {
        let mut out = String::new();
        for item in &self.sequence {
            match item {
                SequenceItem::Leg(leg) => out.push_str(&format!(
                    "T{}@{}:{}>{};",
                    leg.train_id, leg.service_date, leg.from_station, leg.to_station
                )),
                SequenceItem::City(city) => {
                    out.push_str(&format!("C{}>{};", city.from_station, city.to_station))
                }
            }
        }
        out
    }
}

#[derive(Debug, Default, Clone)]
pub struct Timetable {
    pub stations: Vec<Station>,
    pub index: HashMap<String, usize>,
    pub trains: Vec<Train>,
    /// 站台号，键为 `车次\t站名`。
    pub platforms: HashMap<String, String>,
    pub display_order: Vec<usize>,
    /// 被 `车站排除.txt` 排除的站名；站仍保留给车次引用，但不进入联想。
    pub excluded: HashSet<String>,
    pub served: HashSet<usize>,
    pub data_version: String,
    pub service_date: String,
    /// 本次查询实际使用的快照服务日，升序；单快照模式为空。
    pub snapshot_dates: Vec<String>,
    /// 是否按乘车日期加载了多份快照；单份种子时刻表为 false。
    pub windowed: bool,
    /// 窗口起点（乘车日）；单份种子时刻表为空。
    pub window_start_date: String,
    /// 用于“数据取自哪天”的展示日期；窗口缺当天时取最近快照。
    pub as_of_date: String,
    pub warnings: Vec<String>,
}

impl Timetable {
    pub fn new_station(&mut self, name: &str) -> usize {
        let name = name.trim();
        if let Some(&id) = self.index.get(name) {
            return id;
        }
        let id = self.stations.len();
        self.stations.push(Station {
            id,
            name: name.to_string(),
            lon: 0.0,
            lat: 0.0,
            has_coord: false,
            links: Vec::new(),
        });
        self.index.insert(name.to_string(), id);
        id
    }

    pub fn find_station(&self, name: &str) -> Option<usize> {
        self.index.get(name.trim()).copied()
    }

    /// 把另一份时刻表里由正文补出来的站并进来，保留原站 ID 顺序。
    ///
    /// 只复制坐标，不复制同城接驳边；链接必须等窗口正文解析完后统一重建。
    pub fn add_station_from(&mut self, station: &Station) -> usize {
        if let Some(&id) = self.index.get(station.name.as_str()) {
            return id;
        }
        let id = self.new_station(&station.name);
        let target = &mut self.stations[id];
        target.lon = station.lon;
        target.lat = station.lat;
        target.has_coord = station.has_coord;
        self.push_display_order(id);
        id
    }

    pub fn station_name(&self, id: usize) -> &str {
        self.stations
            .get(id)
            .map(|station| station.name.as_str())
            .unwrap_or("")
    }

    /// 联想与同城索引使用的站名：按展示顺序，已排除的站不出现。
    pub fn display_station_names(&self) -> impl Iterator<Item = &str> {
        self.display_order
            .iter()
            .map(|id| self.station_name(*id))
            .filter(|name| !name.is_empty())
    }

    pub fn cancelled_count(&self) -> usize {
        self.trains.iter().filter(|train| train.cancelled).count()
    }

    pub fn push_display_order(&mut self, id: usize) {
        if self.is_excluded(id) {
            return;
        }
        if !self.display_order.contains(&id) {
            self.display_order.push(id);
        }
    }

    /// 解析排除清单；只影响展示全集，不删除车次仍在使用的站。
    pub fn exclude_stations(&mut self, text: &str) {
        for line in crate::text::split_lines(text) {
            let name = line.trim();
            if name.is_empty() || name.starts_with('#') {
                continue;
            }
            self.excluded.insert(name.to_string());
        }
        let kept: Vec<usize> = self
            .display_order
            .iter()
            .copied()
            .filter(|id| !self.is_excluded(*id))
            .collect();
        self.display_order = kept;
    }

    pub fn is_excluded(&self, id: usize) -> bool {
        self.stations
            .get(id)
            .is_some_and(|station| self.excluded.contains(&station.name))
    }
}
