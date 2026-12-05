use super::{OnlineEnhancementResult, SeatChangeResult, TicketSeat, seat_available};

pub fn format_online_result(result: &OnlineEnhancementResult) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "{} · {}\n",
        non_empty_or(&result.train, "—"),
        non_empty_or(&result.date, "—")
    ));
    let availability = &result.availability;
    if availability.status == "ok" {
        let items = availability
            .items
            .iter()
            .map(format_ticket_seat)
            .filter(|text| !text.trim().is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let text = if !items.is_empty() {
            items
        } else {
            availability
                .message
                .clone()
                .unwrap_or_else(|| "暂无可售席别".to_string())
        };
        out.push_str(&format!(
            "余票：{}{}\n",
            text,
            if availability.exchange == Some(true) {
                " · 可积分兑换"
            } else {
                ""
            }
        ));
    } else {
        out.push_str(&format!(
            "余票：{}\n",
            availability
                .message
                .as_deref()
                .filter(|text| !text.is_empty())
                .unwrap_or("暂不可用")
        ));
    }

    let punctuality = &result.punctuality;
    if punctuality.status == "ok" {
        let text = if let Some(delay) = punctuality.delay_minutes {
            if delay > 0 {
                format!("晚点 {delay} 分钟")
            } else {
                "正点".to_string()
            }
        } else if let Some(expected_time) = punctuality
            .expected_time
            .as_deref()
            .filter(|text| !text.is_empty())
        {
            let prefix = if punctuality.estimated == Some(true) {
                "预计 "
            } else {
                "时刻表 "
            };
            let suffix = if punctuality.expected_kind.as_deref() == Some("arrive") {
                " 到达"
            } else {
                " 出发"
            };
            format!("{prefix}{expected_time}{suffix}")
        } else {
            punctuality
                .message
                .clone()
                .filter(|text| !text.is_empty())
                .unwrap_or_else(|| "暂不可用".to_string())
        };
        out.push_str(&format!("正晚点：{text}\n"));
    } else {
        out.push_str(&format!(
            "正晚点：{}\n",
            punctuality
                .message
                .as_deref()
                .filter(|text| !text.is_empty())
                .unwrap_or("暂不可用")
        ));
    }
    out
}

pub fn format_seat_change_result(result: &SeatChangeResult) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "{} · {}\n",
        non_empty_or(&result.train, "—"),
        non_empty_or(&result.date, "—")
    ));
    if result.status != "ok" {
        out.push_str(&format!(
            "车内换座：{}\n",
            result
                .message
                .as_deref()
                .filter(|text| !text.is_empty())
                .unwrap_or("暂不可用")
        ));
        return out;
    }
    if result.options.is_empty() {
        out.push_str(&format!(
            "车内换座：{}\n",
            result
                .message
                .as_deref()
                .filter(|text| !text.is_empty())
                .unwrap_or("没有找到可用方案")
        ));
        return out;
    }
    for option in &result.options {
        let price = option
            .total_price
            .map(|price| format!(" · 合计 ¥{}", format_number(price)))
            .unwrap_or_default();
        out.push_str(&format!(
            "车内换座：{}{price}\n",
            non_empty_or(&option.change_station, "—")
        ));
        let mut dates = option
            .segments
            .iter()
            .map(|segment| segment.date.as_str())
            .filter(|date| !date.is_empty());
        let first_date = dates.next();
        let show_segment_date = dates.any(|date| Some(date) != first_date);
        for segment in &option.segments {
            let availability = &segment.availability;
            let seats = if availability.status == "ok" {
                let text = availability
                    .items
                    .iter()
                    .filter(|item| seat_available(item))
                    .map(format_seat_change_seat)
                    .filter(|text| !text.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                if text.is_empty() {
                    "有票".to_string()
                } else {
                    text
                }
            } else {
                availability
                    .message
                    .clone()
                    .filter(|text| !text.is_empty())
                    .unwrap_or_else(|| "暂不可用".to_string())
            };
            let date_prefix = if show_segment_date && !segment.date.is_empty() {
                format!("{} ", segment.date)
            } else {
                String::new()
            };
            out.push_str(&format!(
                "  {date_prefix}{}→{} {} {seats}\n",
                segment.from, segment.to, segment.train
            ));
        }
    }
    out.push_str("说明：同一列车分段购票，中途不下车；重联列车前后组可能不连通。\n");
    out
}

fn format_ticket_seat(item: &TicketSeat) -> String {
    let mut text = format!("{} {}", item.seat, item.count);
    if let Some(price) = item.price {
        text.push_str(&format!(" ¥{}", format_number(price)));
    }
    if let Some(discount) = item.discount {
        text.push_str(&format!(" {}折", format_number(discount)));
    }
    text
}

fn format_seat_change_seat(item: &TicketSeat) -> String {
    let mut text = format!("{} {}", item.seat, item.count);
    if let Some(price) = item.price {
        text.push_str(&format!(" ¥{}", format_number(price)));
    }
    text
}

fn format_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() <= i64::MAX as f64 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

fn non_empty_or<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    if value.is_empty() { fallback } else { value }
}
