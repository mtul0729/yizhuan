//! 临客补录的候选车站与用户相关站排序。
//!
//! 只做纯字符串与记录计算，不访问设置文件、网络或数据库；外壳读取设置、
//! 查询 12306 车站大屏并把发现的车次交回这里参与排序。

use std::collections::{HashMap, HashSet};

use crate::lulutong::TimetableRecord;
use crate::service_calendar::base_code;

/// 大屏补录候选车站总数上限。
pub const BIG_SCREEN_STATION_LIMIT: usize = 200;
/// 用户相关站总数上限，避免挤占重点区域与高频兜底站的查询额度。
pub const USER_STATION_LIMIT: usize = 60;
/// 无直达车次时每个地点对最多采纳的中转候选站数。
pub const TRANSFER_CANDIDATE_LIMIT: usize = 8;
/// 最多采纳的地点对数（当前输入 1 对 + 历史 15 对）。
pub const MAX_USER_PAIRS: usize = 16;

const ENDPOINT_SCORE: i64 = 1_000_000_000_000;
const INTERMEDIATE_SCORE: i64 = 1_000_000_000;

/// 重点区域城市的站名前缀；与 TypeScript `regionPriority.ts` 一致。
pub const REGION_PRIORITY_PREFIXES: [&str; 89] = [
    "北京",
    "天津",
    "石家庄",
    "唐山",
    "秦皇岛",
    "邯郸",
    "邢台",
    "保定",
    "张家口",
    "承德",
    "沧州",
    "廊坊",
    "衡水",
    "定州",
    "辛集",
    "燕郊",
    "霸州",
    "三河",
    "涿州",
    "高碑店",
    "迁安",
    "遵化",
    "任丘",
    "黄骅",
    "唐山北",
    "北戴河",
    "石家庄北",
    "石家庄东",
    "天津西",
    "天津南",
    "天津北",
    "塘沽",
    "沈阳",
    "大连",
    "鞍山",
    "抚顺",
    "本溪",
    "丹东",
    "锦州",
    "营口",
    "阜新",
    "辽阳",
    "盘锦",
    "铁岭",
    "朝阳",
    "葫芦岛",
    "瓦房店",
    "庄河",
    "海城",
    "开原",
    "长春",
    "吉林",
    "四平",
    "辽源",
    "通化",
    "梅河口",
    "白城",
    "松原",
    "延吉",
    "珲春",
    "图们",
    "敦化",
    "龙井",
    "公主岭",
    "哈尔滨",
    "齐齐哈尔",
    "牡丹江",
    "佳木斯",
    "大庆",
    "绥化",
    "鸡西",
    "双鸭山",
    "伊春",
    "七台河",
    "鹤岗",
    "黑河",
    "绥芬河",
    "阿城",
    "双城",
    "尚志",
    "五常",
    "宁安",
    "海拉尔",
    "满洲里",
    "扎兰屯",
    "通辽",
    "赤峰",
    "乌兰浩特",
    "加格达奇",
];

/// 一对起终点（方向敏感，仅用于去重）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserStationPair {
    pub from: String,
    pub to: String,
}

/// 临客补录前的候选车站快照。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TempSupplementPlan {
    pub existing_codes: HashSet<String>,
    pub user_stations: Vec<String>,
    pub stations: Vec<String>,
    pub user_count: usize,
    pub region_count: usize,
    pub rest_count: usize,
}

fn clean_name(value: &str) -> String {
    value.trim().to_string()
}

/// 判断车站是否属于大屏查询重点区域。
pub fn is_region_priority_station(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && REGION_PRIORITY_PREFIXES
            .iter()
            .any(|prefix| trimmed.starts_with(prefix))
}

/// 从当前输入与历史记录构造地点对：当前输入优先，其后按历史索引配对。
pub fn build_user_pairs(
    from: &str,
    to: &str,
    from_history: &[String],
    to_history: &[String],
) -> Vec<UserStationPair> {
    let mut pairs = Vec::new();
    let mut seen = HashSet::new();
    add_user_pair(&mut pairs, &mut seen, from, to);
    let history_length = from_history.len().min(to_history.len());
    for index in 0..history_length {
        if pairs.len() >= MAX_USER_PAIRS {
            break;
        }
        add_user_pair(
            &mut pairs,
            &mut seen,
            &from_history[index],
            &to_history[index],
        );
    }
    pairs.truncate(MAX_USER_PAIRS);
    pairs
}

fn add_user_pair(
    pairs: &mut Vec<UserStationPair>,
    seen: &mut HashSet<String>,
    from: &str,
    to: &str,
) {
    let from = clean_name(from);
    let to = clean_name(to);
    if from.is_empty() || to.is_empty() {
        return;
    }
    let key = format!("{from}\u{1}{to}");
    if !seen.insert(key) {
        return;
    }
    pairs.push(UserStationPair { from, to });
}

struct TrainStops {
    names: Vec<String>,
    index: HashMap<String, usize>,
}

fn build_train_stops(records: &[TimetableRecord]) -> Vec<TrainStops> {
    let mut trains = Vec::new();
    for record in records {
        let mut names = Vec::new();
        let mut index = HashMap::new();
        for line in &record.station_lines {
            let Some(tab) = line.find('\t') else {
                continue;
            };
            if tab == 0 {
                continue;
            }
            let name = clean_name(&line[..tab]);
            if name.is_empty() || index.contains_key(&name) {
                continue;
            }
            index.insert(name.clone(), names.len());
            names.push(name);
        }
        if !names.is_empty() {
            trains.push(TrainStops { names, index });
        }
    }
    trains
}

fn bump(scores: &mut HashMap<String, i64>, name: &str, score: i64) {
    let name = clean_name(name);
    if name.is_empty() {
        return;
    }
    let entry = scores.entry(name).or_insert(score);
    if *entry < score {
        *entry = score;
    }
}

/// 收集用户相关站：起终点、直达车次的区间内停靠站、无直达时的高频中转候选站。
pub fn collect_user_stations(
    records: &[TimetableRecord],
    pairs: &[UserStationPair],
) -> Vec<String> {
    if pairs.is_empty() {
        return Vec::new();
    }
    let trains = build_train_stops(records);
    let mut global_freq: HashMap<String, usize> = HashMap::new();
    for train in &trains {
        for name in &train.names {
            *global_freq.entry(name.clone()).or_default() += 1;
        }
    }

    let mut scores: HashMap<String, i64> = HashMap::new();
    let mut hits: HashMap<String, usize> = HashMap::new();
    let mut transfer_scores: HashMap<String, i64> = HashMap::new();

    for (index, pair) in pairs.iter().enumerate() {
        let from = clean_name(&pair.from);
        let to = clean_name(&pair.to);
        let recency = (pairs.len() - index) as i64;
        if from.is_empty() && to.is_empty() {
            continue;
        }
        if from.is_empty() || to.is_empty() || from == to {
            let score = ENDPOINT_SCORE + recency * 1_000_000;
            bump(&mut scores, &from, score);
            bump(&mut scores, &to, score);
            continue;
        }
        bump(
            &mut scores,
            &from,
            ENDPOINT_SCORE
                + recency * 1_000_000
                + global_freq.get(&from).copied().unwrap_or(0) as i64,
        );
        bump(
            &mut scores,
            &to,
            ENDPOINT_SCORE
                + recency * 1_000_000
                + global_freq.get(&to).copied().unwrap_or(0) as i64,
        );

        let mut from_trains = Vec::new();
        let mut to_trains = Vec::new();
        let mut has_direct_train = false;
        for train in &trains {
            let from_index = train.index.get(&from).copied();
            let to_index = train.index.get(&to).copied();
            if from_index.is_some() {
                from_trains.push(train);
            }
            if to_index.is_some() {
                to_trains.push(train);
            }
            let (Some(from_index), Some(to_index)) = (from_index, to_index) else {
                continue;
            };
            has_direct_train = true;
            let start = from_index.min(to_index);
            let end = from_index.max(to_index);
            for name in &train.names[start..=end] {
                *hits.entry(name.clone()).or_default() += 1;
            }
        }

        if has_direct_train {
            continue;
        }
        let mut to_names = HashSet::new();
        for train in &to_trains {
            for name in &train.names {
                to_names.insert(name.as_str());
            }
        }
        let mut candidates = Vec::new();
        let mut candidate_set = HashSet::new();
        for train in &from_trains {
            for name in &train.names {
                if name == &from
                    || name == &to
                    || !to_names.contains(name.as_str())
                    || !candidate_set.insert(name.as_str())
                {
                    continue;
                }
                candidates.push(name.as_str());
            }
        }
        candidates.sort_by(|left, right| {
            let left_freq = global_freq.get(*left).copied().unwrap_or(0);
            let right_freq = global_freq.get(*right).copied().unwrap_or(0);
            right_freq.cmp(&left_freq).then_with(|| left.cmp(right))
        });
        for name in candidates.into_iter().take(TRANSFER_CANDIDATE_LIMIT) {
            let score = INTERMEDIATE_SCORE
                + recency * 10
                + global_freq.get(name).copied().unwrap_or(0) as i64;
            let entry = transfer_scores.entry(name.to_string()).or_insert(score);
            if *entry < score {
                *entry = score;
            }
        }
    }

    for (name, count) in hits {
        let score = INTERMEDIATE_SCORE
            + count as i64 * 1_000
            + global_freq.get(&name).copied().unwrap_or(0) as i64;
        bump(&mut scores, &name, score);
    }
    for (name, score) in transfer_scores {
        bump(&mut scores, &name, score);
    }

    let mut ranked: Vec<(String, i64)> = scores.into_iter().collect();
    ranked.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    ranked
        .into_iter()
        .take(USER_STATION_LIMIT)
        .map(|(name, _)| name)
        .collect()
}

/// 把用户相关站中不在频率榜里的表外站补到候选列表头部。
pub fn merge_missing_user_stations(names: &[String], user_stations: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut extra = Vec::new();
    for raw in names {
        let name = clean_name(raw);
        if !name.is_empty() {
            seen.insert(name);
        }
    }
    for raw in user_stations {
        let name = clean_name(raw);
        if name.is_empty() || !seen.insert(name.clone()) {
            continue;
        }
        extra.push(name);
    }
    extra.extend(names.iter().cloned());
    extra
}

/// 三段式重排：用户相关站 → 京津冀/东北重点站 → 其余高频站。
pub fn order_stations_by_user_first(
    names: &[String],
    user_stations: &[String],
    limit: usize,
) -> Vec<String> {
    let capped = limit.min(BIG_SCREEN_STATION_LIMIT);
    let mut user = Vec::new();
    let mut region = Vec::new();
    let mut others = Vec::new();
    let mut seen = HashSet::new();
    for raw in names {
        let name = clean_name(raw);
        if name.is_empty() || !seen.insert(name.clone()) {
            continue;
        }
        if user_stations.iter().any(|station| station == &name) {
            user.push(name);
        } else if is_region_priority_station(&name) {
            region.push(name);
        } else {
            others.push(name);
        }
    }
    user.into_iter()
        .chain(region)
        .chain(others)
        .take(capped)
        .collect()
}

/// 从当前记录与用户地点对生成临客补录计划。
pub fn plan_temp_supplement(
    records: &[TimetableRecord],
    user_pairs: &[UserStationPair],
) -> TempSupplementPlan {
    let mut existing_codes = HashSet::new();
    for record in records {
        for part in record.display_name.split('/') {
            let code = base_code(part);
            if !code.is_empty() {
                existing_codes.insert(code);
            }
        }
    }

    let mut frequency: Vec<(String, usize)> = Vec::new();
    let mut frequency_index: HashMap<String, usize> = HashMap::new();
    for record in records {
        let mut seen_in_train = HashSet::new();
        for line in &record.station_lines {
            let Some(tab) = line.find('\t') else {
                continue;
            };
            if tab == 0 {
                continue;
            }
            let name = clean_name(&line[..tab]);
            if name.is_empty() || !seen_in_train.insert(name.clone()) {
                continue;
            }
            if let Some(index) = frequency_index.get(&name).copied() {
                frequency[index].1 += 1;
            } else {
                frequency_index.insert(name.clone(), frequency.len());
                frequency.push((name, 1));
            }
        }
    }
    frequency.sort_by_key(|entry| std::cmp::Reverse(entry.1));

    let user_stations = collect_user_stations(records, user_pairs);
    let ranked: Vec<String> = frequency.into_iter().map(|(name, _)| name).collect();
    let candidates = merge_missing_user_stations(&ranked, &user_stations);
    let stations =
        order_stations_by_user_first(&candidates, &user_stations, BIG_SCREEN_STATION_LIMIT);
    let user_count = stations
        .iter()
        .filter(|name| user_stations.iter().any(|station| station == *name))
        .count();
    let region_count = stations
        .iter()
        .filter(|name| {
            !user_stations.iter().any(|station| station == *name)
                && is_region_priority_station(name)
        })
        .count();
    let rest_count = stations.len() - user_count - region_count;
    TempSupplementPlan {
        existing_codes,
        user_stations,
        stations,
        user_count,
        region_count,
        rest_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(code: &str, stations: &[&str]) -> TimetableRecord {
        TimetableRecord::new(
            -1,
            code,
            stations
                .iter()
                .map(|station| format!("{station}\t08:00\t08:00"))
                .collect(),
        )
    }

    #[test]
    fn orders_user_stations_before_region_and_frequency() {
        let names = ["上海虹桥", "北京南", "天津", "杭州东"].map(str::to_string);
        let user = vec!["杭州东".to_string()];
        assert_eq!(
            order_stations_by_user_first(&names, &user, 4),
            vec!["杭州东", "北京南", "天津", "上海虹桥"]
        );
        assert!(is_region_priority_station(" 北京南 "));
        assert!(is_region_priority_station("哈尔滨西"));
        assert!(!is_region_priority_station("上海虹桥"));
    }

    #[test]
    fn collects_endpoints_and_intermediate_stations() {
        let records = vec![
            record("G1", &["北京南", "济南西", "上海虹桥"]),
            record("G2", &["北京南", "南京南", "上海虹桥"]),
        ];
        let pairs = vec![UserStationPair {
            from: "北京南".to_string(),
            to: "上海虹桥".to_string(),
        }];
        let stations = collect_user_stations(&records, &pairs);
        let endpoints: HashSet<&str> = stations[..2].iter().map(String::as_str).collect();
        assert_eq!(endpoints, HashSet::from(["北京南", "上海虹桥"]));
        assert!(stations.contains(&"济南西".to_string()));
    }

    #[test]
    fn merges_missing_user_stations_and_builds_plan() {
        let records = vec![record("G1", &["北京南", "济南西", "上海虹桥"])];
        let pairs = vec![UserStationPair {
            from: "北京南".to_string(),
            to: "临客站".to_string(),
        }];
        let user = collect_user_stations(&records, &pairs);
        assert!(user.contains(&"临客站".to_string()));
        let merged = merge_missing_user_stations(&["济南西".to_string()], &user);
        assert_eq!(merged[0], "北京南");
        assert_eq!(merged[1], "临客站");

        let plan = plan_temp_supplement(&records, &pairs);
        assert!(plan.existing_codes.contains("G1"));
        assert_eq!(plan.stations.len(), 4);
        assert!(plan.stations.contains(&"临客站".to_string()));
    }

    #[test]
    fn no_direct_train_keeps_bounded_shared_transfer_candidates() {
        let records = vec![
            record(
                "G1",
                &[
                    "A", "X", "M1", "M2", "M3", "M4", "M5", "M6", "M7", "M8", "M9",
                ],
            ),
            record("G2", &["X", "Y"]),
            record(
                "G3",
                &[
                    "B", "M9", "M8", "M7", "M6", "M5", "M4", "M3", "M2", "M1", "Z",
                ],
            ),
        ];
        let stations = collect_user_stations(
            &records,
            &[UserStationPair {
                from: "A".to_string(),
                to: "B".to_string(),
            }],
        );
        let candidates = stations.iter().filter(|name| name.starts_with('M')).count();
        assert_eq!(candidates, TRANSFER_CANDIDATE_LIMIT);
        assert!(!stations.contains(&"X".to_string()));
        assert!(!stations.contains(&"Y".to_string()));
        assert!(!stations.contains(&"Z".to_string()));
    }

    #[test]
    fn builds_deduplicated_user_pairs_from_current_and_history() {
        let pairs = build_user_pairs(
            "北京南",
            "上海虹桥",
            &["北京南".to_string(), "天津".to_string()],
            &["上海虹桥".to_string(), "济南西".to_string()],
        );
        assert_eq!(
            pairs,
            vec![
                UserStationPair {
                    from: "北京南".to_string(),
                    to: "上海虹桥".to_string(),
                },
                UserStationPair {
                    from: "天津".to_string(),
                    to: "济南西".to_string(),
                },
            ]
        );
    }
}
