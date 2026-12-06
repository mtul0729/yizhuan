//! JSON 响应形状提取与基线比较。
//!
//! 数组元素统一折叠为 `[]`，只保留路径与类型，不保存响应正文。这样基线
//! 可以安全提交到公开仓库，也能稳定比较不同日期、不同车次的样本。

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

pub(crate) type Shape = BTreeMap<String, String>;

const MAX_DEPTH: usize = 16;
const MAX_ARRAY_SAMPLES: usize = 24;
const MAX_PATHS: usize = 4_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShapeDrift {
    pub(crate) path: String,
    pub(crate) expected: String,
    pub(crate) actual: Vec<String>,
}

/// 提取 JSON 的路径 → 类型集合。同一路径出现多种类型时用 `|` 连接并排序。
pub(crate) fn shape_of(value: &Value) -> Shape {
    shape_of_with(value, |_, key| key.to_string())
}

/// 提取形状，并允许调用方改写对象键的路径片段。
///
/// 上游有些对象把样本本身当作键，例如余票线路表 `data.map.<电报码>` 和
/// 票价 `data.<席别编码>`。用固定占位符折叠这些键后，换车次或站对不会
/// 产生假漂移，同时仍能发现值类型的变化。
pub(crate) fn shape_of_with(value: &Value, normalize_key: impl Fn(&str, &str) -> String) -> Shape {
    let mut types: BTreeMap<String, BTreeSet<&'static str>> = BTreeMap::new();
    walk(value, "$", 0, &mut types, &normalize_key);
    types
        .into_iter()
        .map(|(path, types)| (path, join_types(types)))
        .collect()
}

fn walk<F>(
    value: &Value,
    path: &str,
    depth: usize,
    types: &mut BTreeMap<String, BTreeSet<&'static str>>,
    normalize_key: &F,
) where
    F: Fn(&str, &str) -> String + ?Sized,
{
    if depth > MAX_DEPTH || types.len() >= MAX_PATHS {
        return;
    }
    let kind = match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    };
    types.entry(path.to_string()).or_default().insert(kind);
    match value {
        Value::Object(object) => {
            for (key, child) in object {
                let segment = normalize_key(path, key);
                let child_path = format!("{path}.{segment}");
                walk(child, &child_path, depth + 1, types, normalize_key);
            }
        }
        Value::Array(items) => {
            let item_path = format!("{path}[]");
            for item in items.iter().take(MAX_ARRAY_SAMPLES) {
                walk(item, &item_path, depth + 1, types, normalize_key);
            }
        }
        _ => {}
    }
}

fn join_types(types: BTreeSet<&'static str>) -> String {
    types.into_iter().collect::<Vec<_>>().join("|")
}

/// 比较基线与实际响应。
///
/// 缺失和改型是漂移；新字段单独返回，由调用方决定只提示还是升级为失败。
pub(crate) fn compare(expected: &Shape, actual: &Shape) -> (Vec<ShapeDrift>, Vec<String>) {
    let mut drifts = Vec::new();
    for (path, expected_types) in expected {
        let Some(actual_types) = actual.get(path) else {
            drifts.push(ShapeDrift {
                path: path.clone(),
                expected: expected_types.clone(),
                actual: Vec::new(),
            });
            continue;
        };
        if !compatible(expected_types, actual_types) {
            drifts.push(ShapeDrift {
                path: path.clone(),
                expected: expected_types.clone(),
                actual: actual_types.split('|').map(str::to_string).collect(),
            });
        }
    }
    let mut added = actual
        .keys()
        .filter(|path| !expected.contains_key(*path))
        .cloned()
        .collect::<Vec<_>>();
    added.sort();
    (drifts, added)
}

fn compatible(expected: &str, actual: &str) -> bool {
    let expected = expected.split('|').collect::<BTreeSet<_>>();
    let actual = actual.split('|').collect::<BTreeSet<_>>();
    // `null` 在真实响应里经常只是“这一次没值”，不足以上报为类型变化。
    actual
        .iter()
        .filter(|kind| **kind != "null")
        .all(|kind| expected.contains(kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_array_items_into_one_path() {
        let shape = shape_of(&serde_json::json!({
            "data": {
                "result": [
                    {"train": "G1", "count": 1},
                    {"train": "G2", "count": "2", "extra": true}
                ]
            }
        }));
        assert_eq!(shape.get("$.data.result"), Some(&"array".to_string()));
        assert_eq!(shape.get("$.data.result[]"), Some(&"object".to_string()));
        assert_eq!(
            shape.get("$.data.result[].train"),
            Some(&"string".to_string())
        );
        assert_eq!(
            shape.get("$.data.result[].count"),
            Some(&"number|string".to_string())
        );
        assert_eq!(
            shape.get("$.data.result[].extra"),
            Some(&"boolean".to_string())
        );
    }

    #[test]
    fn reports_missing_and_type_changes_but_separates_new_fields() {
        let expected = shape_of(&serde_json::json!({
            "data": {"result": [], "status": true, "old": "x"}
        }));
        let actual = shape_of(&serde_json::json!({
            "data": {"result": ["row"], "status": "true", "new": 1}
        }));
        let (drifts, added) = compare(&expected, &actual);
        assert_eq!(
            drifts,
            vec![
                ShapeDrift {
                    path: "$.data.old".to_string(),
                    expected: "string".to_string(),
                    actual: Vec::new(),
                },
                ShapeDrift {
                    path: "$.data.status".to_string(),
                    expected: "boolean".to_string(),
                    actual: vec!["string".to_string()],
                },
            ]
        );
        assert_eq!(
            added,
            vec!["$.data.new".to_string(), "$.data.result[]".to_string()]
        );
    }

    #[test]
    fn null_still_satisfies_scalar_and_array_items_satisfy_empty_baseline() {
        let expected = shape_of(&serde_json::json!({"data": {"result": [], "message": "ok"}}));
        let actual = shape_of(&serde_json::json!({
            "data": {"result": ["row"], "message": null}
        }));
        let (drifts, added) = compare(&expected, &actual);
        assert!(drifts.is_empty());
        assert_eq!(added, vec!["$.data.result[]".to_string()]);
    }

    #[test]
    fn rejects_type_replacement_even_when_null_is_present() {
        let expected = shape_of(&serde_json::json!({"value": "x"}));
        let actual = shape_of(&serde_json::json!({"value": ["x", null]}));
        let (drifts, _) = compare(&expected, &actual);
        assert_eq!(drifts.len(), 1);
        assert_eq!(drifts[0].actual, vec!["array"]);
    }

    #[test]
    fn folds_left_ticket_route_map_keys() {
        let shape = shape_of_with(
            &serde_json::json!({
                "data": {
                    "map": {"AOH": "北京南", "BJP": "北京"},
                    "result": ["row"]
                }
            }),
            |parent, key| {
                if parent == "$.data.map" {
                    "*".to_string()
                } else {
                    key.to_string()
                }
            },
        );
        assert_eq!(shape.get("$.data.map.*"), Some(&"string".to_string()));
        assert!(!shape.contains_key("$.data.map.AOH"));
        assert_eq!(shape.get("$.data.result"), Some(&"array".to_string()));
    }

    #[test]
    fn folds_ticket_price_seat_keys_but_keeps_identity_fields() {
        let shape = shape_of_with(
            &serde_json::json!({
                "data": {
                    "train_no": "24000G5310",
                    "OT": [{"code": "O"}],
                    "A9": "553",
                    "WZ": "无座"
                }
            }),
            |parent, key| {
                if parent == "$.data" && !matches!(key, "train_no" | "OT") {
                    "*".to_string()
                } else {
                    key.to_string()
                }
            },
        );
        assert_eq!(shape.get("$.data.*"), Some(&"string".to_string()));
        assert_eq!(shape.get("$.data.train_no"), Some(&"string".to_string()));
        assert_eq!(shape.get("$.data.OT"), Some(&"array".to_string()));
        assert!(!shape.contains_key("$.data.A9"));
    }
}
