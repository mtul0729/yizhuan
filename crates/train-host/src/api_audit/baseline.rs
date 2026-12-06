//! 巡检基线：只记录接口 id、字段路径和类型。

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::shape::Shape;

const BASELINE_VERSION: u32 = 1;
const EMBEDDED: &str = include_str!("../../api-baseline.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Baseline {
    pub(crate) version: u32,
    #[serde(default)]
    pub(crate) endpoints: BTreeMap<String, EndpointBaseline>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct EndpointBaseline {
    #[serde(default)]
    pub(crate) paths: Shape,
}

impl Baseline {
    pub(crate) fn embedded() -> Result<Self> {
        Self::parse(EMBEDDED).context("内嵌 API 基线无法解析")
    }

    pub(crate) fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path)
            .with_context(|| format!("读取 API 基线失败：{}", path.display()))?;
        Self::parse(&text).with_context(|| format!("解析 API 基线失败：{}", path.display()))
    }

    fn parse(text: &str) -> Result<Self> {
        let baseline: Self = serde_json::from_str(text)?;
        if baseline.version != BASELINE_VERSION {
            bail!(
                "API 基线版本不支持：{}，当前支持 {}",
                baseline.version,
                BASELINE_VERSION
            );
        }
        Ok(baseline)
    }

    pub(crate) fn paths(&self, endpoint: &str) -> Option<&Shape> {
        self.endpoints.get(endpoint).map(|entry| &entry.paths)
    }

    pub(crate) fn set_paths(&mut self, endpoint: &str, paths: Shape) {
        self.endpoints
            .insert(endpoint.to_string(), EndpointBaseline { paths });
    }

    pub(crate) fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("创建基线目录失败：{}", parent.display()))?;
        }
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        fs::write(path, text).with_context(|| format!("写入 API 基线失败：{}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_baseline_is_valid() {
        let baseline = Baseline::embedded().unwrap();
        assert_eq!(baseline.version, BASELINE_VERSION);
    }

    #[test]
    fn round_trips_without_timestamps() {
        let mut baseline = Baseline {
            version: BASELINE_VERSION,
            endpoints: BTreeMap::new(),
        };
        baseline.set_paths(
            "demo",
            BTreeMap::from([("$.data".to_string(), "object".to_string())]),
        );
        let text = serde_json::to_string(&baseline).unwrap();
        let parsed = Baseline::parse(&text).unwrap();
        assert_eq!(
            parsed.paths("demo").unwrap().get("$.data"),
            Some(&"object".to_string())
        );
        assert!(!text.contains("generated"));
    }
}
