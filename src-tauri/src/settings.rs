use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    net::IpAddr,
    path::Path,
};
use url::Url;

const MIN_POLLING_INTERVAL_MS: u64 = 5_000;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AuthMode {
    #[default]
    Dual,
    Lgn6Only,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonitorMode {
    #[default]
    Http,
    #[serde(rename = "tcp_keep_alive", alias = "http_keep_alive")]
    HttpKeepAlive,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Error,
    Warn,
    Info,
    #[default]
    Debug,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AddressGroups {
    pub sushe: Vec<String>,
    pub wlgn: Vec<String>,
    pub lgn: Vec<String>,
    pub lgn6: Vec<String>,
}
impl Default for AddressGroups {
    fn default() -> Self {
        Self {
            sushe: vec!["10.21.221.98".into()],
            wlgn: vec!["wlgn.bjut.edu.cn".into(), "10.21.251.3".into()],
            lgn: vec!["lgn.bjut.edu.cn".into(), "172.30.201.10".into()],
            lgn6: vec![
                "lgn6.bjut.edu.cn".into(),
                "[2001:da8:216:30c9::2]".into(),
                "[2001:da8:216:30c9::a]".into(),
            ],
        }
    }
}
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub auth_mode: AuthMode,
    pub monitor_mode: MonitorMode,
    #[serde(deserialize_with = "milliseconds")]
    pub polling_interval: u64,
    pub auto_auth_enabled: bool,
    pub auto_update: bool,
    pub start_on_login: bool,
    pub theme: String,
    pub log_level: Level,
    pub ipv4_test_url: String,
    pub ipv6_test_url: String,
    pub address_groups: AddressGroups,
}
// electron-store wrote the interval as either a number or a select value.
fn milliseconds<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Milliseconds {
        Number(u64),
        Text(String),
    }
    match Milliseconds::deserialize(deserializer)? {
        Milliseconds::Number(n) => Ok(n),
        Milliseconds::Text(s) => s.parse().map_err(serde::de::Error::custom),
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            auth_mode: AuthMode::Dual,
            monitor_mode: MonitorMode::Http,
            polling_interval: 10000,
            auto_auth_enabled: true,
            auto_update: true,
            start_on_login: false,
            theme: "auto".into(),
            log_level: Level::Debug,
            ipv4_test_url: "http://www.msftconnecttest.com/connecttest.txt".into(),
            ipv6_test_url: "http://ipv6.msftconnecttest.com/connecttest.txt".into(),
            address_groups: AddressGroups::default(),
        }
    }
}
pub fn bare_ip(s: &str) -> &str {
    s.strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .unwrap_or(s)
}
fn http_url(s: &str) -> Result<Url, String> {
    Url::parse(s)
        .ok()
        .filter(|u| {
            matches!(u.scheme(), "http" | "https")
                && u.host().is_some()
                && u.username().is_empty()
                && u.password().is_none()
        })
        .ok_or_else(|| "请输入有效的 HTTP 或 HTTPS 地址".into())
}

fn normalize_address(input: &str) -> Result<String, String> {
    let s = input.trim();
    if s.contains("://") {
        return Ok(http_url(s)?.to_string());
    }
    match bare_ip(s).parse::<IpAddr>() {
        Ok(IpAddr::V6(ip)) => return Ok(format!("[{ip}]")),
        Ok(IpAddr::V4(ip)) if !s.starts_with('[') => return Ok(ip.to_string()),
        _ => {}
    }
    if s.len() <= 253
        && !s.bytes().all(|c| c.is_ascii_digit() || c == b'.')
        && s.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return Ok(s.to_ascii_lowercase());
    }
    Err("请输入 IP、域名或 HTTP(S) 地址".into())
}

pub fn test_url(s: &str) -> Result<Url, String> {
    let s = s.trim();
    if s.contains("://") {
        http_url(s)
    } else {
        http_url(&format!("http://{}", normalize_address(s)?))
    }
}

impl Settings {
    pub fn validate(&mut self) -> Result<(), String> {
        if self.polling_interval < MIN_POLLING_INTERVAL_MS {
            return Err("轮询间隔不得低于 5 秒".into());
        }
        if self.polling_interval > 2_147_483_647 {
            return Err("轮询间隔超出范围".into());
        }
        if !matches!(self.theme.as_str(), "auto" | "light" | "dark") {
            return Err("主题无效".into());
        }
        test_url(&self.ipv4_test_url)?;
        test_url(&self.ipv6_test_url)?;
        let groups = &mut self.address_groups;
        for group in [
            &mut groups.sushe,
            &mut groups.wlgn,
            &mut groups.lgn,
            &mut groups.lgn6,
        ] {
            let mut seen = std::collections::HashSet::new();
            for address in group {
                *address = normalize_address(address)?;
                if !seen.insert(address.as_str()) {
                    return Err("群组中已有此地址".into());
                }
            }
        }
        Ok(())
    }
    pub fn network_changed(&self, other: &Self) -> bool {
        self.auth_mode != other.auth_mode
            || self.monitor_mode != other.monitor_mode
            || self.polling_interval != other.polling_interval
            || self.auto_auth_enabled != other.auto_auth_enabled
            || self.ipv4_test_url != other.ipv4_test_url
            || self.ipv6_test_url != other.ipv6_test_url
            || self.address_groups != other.address_groups
    }
}
pub fn save_json<T: Serialize>(path: &Path, data: &T) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("缺少配置目录"))?;
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut file, data)?;
    file.flush()?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}
fn read_settings(bytes: &[u8]) -> Result<(Settings, bool), String> {
    let json: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let legacy = json.get("networkOverrides");
    let mut settings: Settings = serde_json::from_value(json.clone()).map_err(|e| e.to_string())?;
    if json.get("addressGroups").is_none()
        && let Some(legacy) = legacy
    {
        let g = &mut settings.address_groups;
        for (key, group) in [
            ("sushe", &mut g.sushe),
            ("wlgn", &mut g.wlgn),
            ("lgn", &mut g.lgn),
            ("lgn6", &mut g.lgn6),
        ] {
            let old = &legacy[key];
            if old["enabled"] == true || (key == "lgn6" && settings.auth_mode == AuthMode::Lgn6Only)
            {
                let values = old["address"].as_str().into_iter().chain(
                    old["addresses"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str()),
                );
                let mut preferred = Vec::new();
                for value in values {
                    let address = normalize_address(value)?;
                    if !preferred.contains(&address) {
                        preferred.push(address);
                    }
                }
                group.retain(|address| !preferred.contains(address));
                group.splice(..0, preferred);
            }
        }
    }
    Ok((settings, legacy.is_some()))
}

pub fn load(path: &Path, old_root: &Path) -> Result<(Settings, bool), String> {
    let mut migrated = false;
    let mut save_current_format = false;
    let mut settings = match fs::read(path) {
        Ok(bytes) => {
            let (s, legacy) = read_settings(&bytes).map_err(|e| format!("无法读取设置：{e}"))?;
            save_current_format = legacy;
            s
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut initial = Settings::default();
            for name in ["bjut-auto-login", "BJUT Network Autologin"] {
                let old = old_root.join(name).join("config.json");
                if old.is_file() {
                    let bytes = fs::read(old).map_err(|e| e.to_string())?;
                    initial = read_settings(&bytes)
                        .map_err(|e| format!("无法导入旧设置：{e}"))?
                        .0;
                    migrated = true;
                    break;
                }
            }
            initial
        }
        Err(e) => return Err(e.to_string()),
    };
    if settings.polling_interval < MIN_POLLING_INTERVAL_MS {
        settings.polling_interval = MIN_POLLING_INTERVAL_MS;
        save_current_format = true;
    }
    settings.validate()?;
    if save_current_format || !path.exists() {
        save_json(path, &settings).map_err(|e| e.to_string())?;
    }
    Ok((settings, migrated))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_alive_preserves_the_original_mode_id() {
        for id in ["tcp_keep_alive", "http_keep_alive"] {
            let mode: MonitorMode = serde_json::from_value(serde_json::json!(id)).unwrap();
            assert_eq!(mode, MonitorMode::HttpKeepAlive);
            assert_eq!(serde_json::to_value(mode).unwrap(), "tcp_keep_alive");
        }
    }

    #[test]
    fn polling_interval_requires_five_seconds_and_upgrades_existing_preferences() {
        let mut settings = Settings {
            polling_interval: 4_999,
            ..Settings::default()
        };
        assert!(settings.validate().is_err());
        settings.polling_interval = 5_000;
        assert!(settings.validate().is_ok());

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"pollingInterval":"4999","theme":"dark"}"#).unwrap();
        let (loaded, _) = load(&path, dir.path()).unwrap();
        assert_eq!(loaded.polling_interval, 5_000);
        assert_eq!(loaded.theme, "dark");
        let persisted: Settings = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(persisted.polling_interval, 5_000);
    }

    #[test]
    fn import_electron_preferences_once_and_exclude_secrets() {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join("bjut-auto-login");
        fs::create_dir(&old).unwrap();
        let bytes = br#"{"pollingInterval":"600000","credentials":{"password":"fixture"},"theme":"dark","authMode":"lgn6-only"}"#;
        fs::write(old.join("config.json"), bytes).unwrap();
        let path = root.path().join("next/settings.json");
        let (settings, migrated) = load(&path, root.path()).unwrap();
        assert!(migrated);
        assert_eq!(settings.polling_interval, 600000);
        assert!(!settings.address_groups.lgn6.is_empty());
        assert_eq!(settings.monitor_mode, MonitorMode::Http);
        assert!(!fs::read_to_string(&path).unwrap().contains("fixture"));
        assert_eq!(fs::read(old.join("config.json")).unwrap(), bytes);
        assert!(!load(&path, root.path()).unwrap().1);
    }
    #[test]
    fn migrate_single_addresses_and_drop_old_dns_setting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"theme":"dark","networkOverrides":{"dns":{"enabled":true,"address":"obsolete"},"lgn":{"enabled":true,"address":"test.example"}}}"#).unwrap();
        let (s, _) = load(&path, dir.path()).unwrap();
        assert_eq!(s.theme, "dark");
        assert_eq!(
            s.address_groups.lgn,
            ["test.example", "lgn.bjut.edu.cn", "172.30.201.10"]
        );
        let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(json.get("networkOverrides").is_none());
        assert!(json["addressGroups"].get("dns").is_none());
        assert_eq!(load(&path, dir.path()).unwrap().0, s);
    }
    #[test]
    fn all_modes_accept_addresses_and_empty_groups() {
        let mut s = Settings {
            auth_mode: AuthMode::Lgn6Only,
            ..Settings::default()
        };
        s.address_groups.sushe.clear();
        s.address_groups.lgn6 = [
            "192.0.2.1",
            "::1",
            "Example.COM",
            "https://host:8080/Test",
            "http://[::1]/",
        ]
        .map(str::to_owned)
        .into();
        s.validate().unwrap();
        assert_eq!(s.address_groups.lgn6[1], "[::1]");
        assert_eq!(s.address_groups.lgn6[2], "example.com");
        assert_eq!(s.address_groups.lgn6[3], "https://host:8080/Test");
        s.address_groups.lgn6.push("[::1]".into());
        assert!(s.validate().is_err());
        for address in [
            "999.1.2.3",
            "[127.0.0.1]",
            "bad.-host",
            "ftp://example.org",
            "https://user:pass@host/",
        ] {
            assert!(normalize_address(address).is_err(), "{address}");
        }
        assert_eq!(test_url("::1").unwrap().as_str(), "http://[::1]/");
    }
}
