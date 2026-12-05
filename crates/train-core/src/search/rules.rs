use std::collections::HashSet;

use crate::seat_rules::SeatRules;
use crate::service_calendar::schedule_key;
use crate::types::Train;

use super::SearchOptions;

pub(crate) fn type_allowed(type_char: char, allowed: &HashSet<char>) -> bool {
    allowed.is_empty() || allowed.contains(&type_char)
}

/// 用户屏蔽车次规则：车型字母 + 数字区间。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BanRule {
    pub(crate) type_char: char,
    pub(crate) min: i64,
    pub(crate) max: i64,
    pub(crate) match_any: bool,
}

pub(crate) fn pass_bed_rule(code: &str, opt: &SearchOptions) -> bool {
    pass_bed_rule_fields(
        code,
        opt.bed_rules.as_ref(),
        opt.exclude_no_hard_seat,
        opt.exclude_all_soft_sleeper,
    )
}

pub(crate) fn pass_bed_rule_fields(
    code: &str,
    rules: Option<&SeatRules>,
    exclude_no_hard_seat: bool,
    exclude_all_soft_sleeper: bool,
) -> bool {
    let Some(rules) = rules else {
        return true;
    };
    if exclude_no_hard_seat && rules.is_all_sleeper(code) {
        return false;
    }
    if exclude_all_soft_sleeper && rules.is_soft_only(code) {
        return false;
    }
    true
}

pub(crate) fn parse_bans(raw: &[String]) -> Vec<BanRule> {
    let mut rules = Vec::new();
    for value in raw {
        for token in
            value.split(|ch: char| matches!(ch, ',' | '，' | ';' | '；') || ch.is_whitespace())
        {
            let token = token.trim().to_uppercase();
            if token.is_empty() {
                continue;
            }
            let mut chars = token.chars();
            let Some(type_char) = chars.next() else {
                continue;
            };
            if !type_char.is_ascii_uppercase() {
                continue;
            }
            let rest: String = chars.collect();
            let mut rule = BanRule {
                type_char,
                min: 0,
                max: 0,
                match_any: false,
            };
            if rest.is_empty() {
                rule.match_any = true;
                rules.push(rule);
                continue;
            }
            if let Some(dash) = rest.find('-') {
                let left = rest[..dash].trim();
                let mut right = rest[dash + 1..].trim().to_string();
                if right
                    .chars()
                    .next()
                    .is_some_and(|ch| ch.is_ascii_uppercase())
                {
                    right = right.chars().skip(1).collect();
                }
                let (Some(x), Some(y)) = (parse_strict_int(left), parse_strict_int(&right)) else {
                    continue;
                };
                rule.min = x.min(y);
                rule.max = x.max(y);
            } else {
                let Some(number) = parse_strict_int(&rest) else {
                    continue;
                };
                rule.min = number;
                rule.max = number;
            }
            rules.push(rule);
        }
    }
    rules
}

fn parse_strict_int(value: &str) -> Option<i64> {
    let text = value.trim();
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    text.parse::<i64>().ok()
}

pub(crate) fn is_banned(
    train: &Train,
    bans: &[BanRule],
    banned_schedules: &HashSet<String>,
) -> bool {
    if !banned_schedules.is_empty() {
        let key = schedule_key(&train.code, &train.service_date);
        if !key.is_empty() && banned_schedules.contains(&key) {
            return true;
        }
    }
    bans.iter().any(|rule| {
        rule.type_char == train.type_char
            && (rule.match_any
                || (train.number_value >= rule.min && train.number_value <= rule.max))
    })
}
