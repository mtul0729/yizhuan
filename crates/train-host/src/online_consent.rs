//! 在线查询同意状态。
//!
//! 默认关闭；只有用户在设置里显式打开后才允许访问 12306。状态保存在数据
//! 目录旁，属于本机状态，不进入 `source.json`，也不随数据包分发。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const ONLINE_CONSENT_FILE: &str = "在线查询.json";
pub const CURRENT_CONSENT_VERSION: u32 = 1;
pub const CONSENT_REQUIRED_MESSAGE: &str =
    "在线查询默认关闭。请先在设置中阅读风险说明并开启在线查询。";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OnlineConsent {
    pub enabled: bool,
    #[serde(default)]
    pub consent_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consented_at: Option<String>,
}

impl OnlineConsent {
    /// 只有当前版本的同意才算开启；版本升级后需要重新确认。
    pub fn active(&self) -> bool {
        self.enabled && self.consent_version >= CURRENT_CONSENT_VERSION
    }
}

/// 与数据源设置同级，避免整包导入替换 `data/` 时丢失。
pub fn path_for_data_dir(data_dir: &Path) -> PathBuf {
    data_dir
        .parent()
        .unwrap_or(data_dir)
        .join(ONLINE_CONSENT_FILE)
}

pub fn load_sync(data_dir: &Path) -> Result<OnlineConsent, String> {
    let path = path_for_data_dir(data_dir);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(OnlineConsent::default());
        }
        Err(error) => return Err(format!("读取在线查询设置失败：{error}")),
    };
    if text.trim().is_empty() {
        return Ok(OnlineConsent::default());
    }
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("解析在线查询设置失败：{error}"))
}

pub async fn load(data_dir: &Path) -> Result<OnlineConsent, String> {
    let path = path_for_data_dir(data_dir);
    let text = match tokio::fs::read_to_string(&path).await {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(OnlineConsent::default());
        }
        Err(error) => return Err(format!("读取在线查询设置失败：{error}")),
    };
    if text.trim().is_empty() {
        return Ok(OnlineConsent::default());
    }
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("解析在线查询设置失败：{error}"))
}

/// 读不到或损坏时按关闭处理，绝不因为状态文件异常而联网。
pub fn is_enabled_sync(data_dir: &Path) -> bool {
    load_sync(data_dir)
        .map(|consent| consent.active())
        .unwrap_or(false)
}

pub fn ensure_enabled_sync(data_dir: &Path) -> Result<(), String> {
    if is_enabled_sync(data_dir) {
        Ok(())
    } else {
        Err(CONSENT_REQUIRED_MESSAGE.to_string())
    }
}

pub async fn set_enabled(data_dir: &Path, enabled: bool) -> Result<OnlineConsent, String> {
    let path = path_for_data_dir(data_dir);
    let consent = if enabled {
        OnlineConsent {
            enabled: true,
            consent_version: CURRENT_CONSENT_VERSION,
            consented_at: Some(jiff::Timestamp::now().to_string()),
        }
    } else {
        OnlineConsent::default()
    };
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| format!("创建在线查询设置目录失败：{error}"))?;
    }
    let text = serde_json::to_string_pretty(&consent)
        .map_err(|error| format!("序列化在线查询设置失败：{error}"))?;
    tokio::fs::write(&path, text.as_bytes())
        .await
        .map_err(|error| format!("写入在线查询设置失败：{error}"))?;
    restrict_permissions(&path).await?;
    Ok(consent)
}

async fn restrict_permissions(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .await
            .map_err(|error| format!("设置在线查询文件权限失败：{error}"))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "yizhuan-online-consent-{label}-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_millisecond()
        ))
    }

    #[test]
    fn defaults_to_disabled_when_file_is_missing() {
        let root = temp_root("missing");
        let data_dir = root.join("data");
        let consent = load_sync(&data_dir).unwrap();
        assert!(!consent.active());
        assert!(load_sync(&root.join("data")).is_ok());
    }

    #[tokio::test]
    async fn requires_current_consent_version() {
        let root = temp_root("version");
        let data_dir = root.join("data");
        tokio::fs::create_dir_all(&root).await.unwrap();
        tokio::fs::write(
            path_for_data_dir(&data_dir),
            r#"{"enabled":true,"consentVersion":0}"#,
        )
        .await
        .unwrap();
        assert!(!is_enabled_sync(&data_dir));
        assert!(ensure_enabled_sync(&data_dir).is_err());

        let consent = set_enabled(&data_dir, true).await.unwrap();
        assert!(consent.active());
        assert_eq!(consent.consent_version, CURRENT_CONSENT_VERSION);
        assert!(ensure_enabled_sync(&data_dir).is_ok());

        let consent = set_enabled(&data_dir, false).await.unwrap();
        assert!(!consent.active());
        assert!(consent.consented_at.is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn fails_closed_on_corrupt_state() {
        let root = temp_root("corrupt");
        let data_dir = root.join("data");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(path_for_data_dir(&data_dir), "not json").unwrap();
        assert!(!is_enabled_sync(&data_dir));
        assert!(ensure_enabled_sync(&data_dir).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
