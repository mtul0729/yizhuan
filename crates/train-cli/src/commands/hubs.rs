use anyhow::{Result, bail};
use train_core::hub_recommend::{HUB_RECOMMEND_LIMIT, HubRecommendOptions, HubRecommender};
use train_core::{hub_recommendation_text, is_iso_date, resolve_station};
use train_host::data::load_search_data;

use crate::args::*;
use crate::output::*;

pub(crate) fn run_hubs(args: HubsArgs) -> Result<()> {
    if args.limit == 0 || args.limit > HUB_RECOMMEND_LIMIT {
        bail!("--limit 需要在 1–{HUB_RECOMMEND_LIMIT} 之间");
    }
    if let Some(date) = &args.date
        && !is_iso_date(date)
    {
        bail!("--date 需要 YYYY-MM-DD，收到 {date}");
    }
    let data =
        load_search_data(&args.data_dir, args.date.as_deref(), args.db.as_deref(), 4)?.timetable;
    let from = resolve_station(&data, &args.from)
        .ok_or_else(|| anyhow::anyhow!("找不到出发站：{}", args.from.trim()))?;
    let to = resolve_station(&data, &args.to)
        .ok_or_else(|| anyhow::anyhow!("找不到目的站：{}", args.to.trim()))?;
    if from == to {
        bail!("出发站与目的站相同。");
    }

    let hubs = HubRecommender::new(&data).recommend(
        from,
        to,
        &HubRecommendOptions {
            allowed_types: args.types.unwrap_or_else(default_types),
            include_same_city_at_origin: args.same_city,
            limit: Some(args.limit),
            ..HubRecommendOptions::default()
        },
    );

    if args.json {
        let output = HubsJson {
            from: data.station_name(from).to_string(),
            to: data.station_name(to).to_string(),
            data_version: data.data_version.clone(),
            data_date: data.service_date.clone(),
            data_dir: args.data_dir.display().to_string(),
            count: hubs.len(),
            hubs: hubs
                .iter()
                .map(|hub| HubJson {
                    station_id: hub.station_id,
                    station: hub.station.clone(),
                    prev_minutes: hub.prev_minutes,
                    prev_trains: hub.prev_trains,
                    next_minutes: hub.next_minutes,
                    next_trains: hub.next_trains,
                    total_minutes: hub.total_minutes,
                })
                .collect(),
        };
        print_json(&output)?;
        return Ok(());
    }

    if hubs.is_empty() {
        println!("没有找到可用的中转枢纽（两端没有共同直达站）。");
        return Ok(());
    }
    println!(
        "【{} → {}】中转枢纽推荐\n",
        data.station_name(from),
        data.station_name(to)
    );
    println!("{}", hub_recommendation_text(&hubs, args.limit));
    Ok(())
}
