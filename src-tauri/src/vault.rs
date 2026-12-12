use crate::{network::Credentials, settings::save_json};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::Aead};
use base64::{Engine, engine::general_purpose::STANDARD};
use keyring::Entry;
use serde::{Deserialize, Serialize};
use std::{fs, io::ErrorKind, path::Path};

#[derive(Serialize, Deserialize)]
#[serde(tag = "storage", rename_all = "kebab-case")]
enum KeySource {
    Keyring,
    Machine { salt: String },
}
#[derive(Serialize, Deserialize)]
struct Envelope {
    key: KeySource,
    nonce: String,
    ciphertext: String,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Accounts {
    entries: Vec<Credentials>,
    selected: Option<usize>,
}

impl Accounts {
    fn decode(bytes: &[u8]) -> Result<Self, String> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Saved {
            Multiple(Accounts),
            Single(Credentials),
        }
        match serde_json::from_slice(bytes).map_err(|_| "凭证格式无效")? {
            Saved::Multiple(accounts) => Ok(accounts),
            Saved::Single(credentials) if credentials.empty() => Ok(Self::default()),
            Saved::Single(credentials) => Ok(Self {
                entries: vec![credentials],
                selected: Some(0),
            }),
        }
    }

    pub fn selected_credentials(&self) -> Option<&Credentials> {
        self.selected.and_then(|i| self.entries.get(i))
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.entries.is_empty() != self.selected.is_none()
            || self.selected.is_some_and(|i| i >= self.entries.len())
        {
            return Err("所选账号无效".into());
        }
        let mut usernames = std::collections::HashSet::new();
        for entry in &self.entries {
            let trimmed = entry.clone().for_manual_login();
            if !trimmed.complete() || entry.username != trimmed.username {
                return Err("请填写每个账号的学号和密码".into());
            }
            if !usernames.insert(entry.username.as_str()) {
                return Err("学号已存在".into());
            }
        }
        Ok(())
    }
}

fn machine_key(salt: &str) -> Result<[u8; 32], String> {
    let identity = machine_uid::get().map_err(|_| "无法读取本机标识，凭证未保存")?;
    if identity.trim().is_empty() {
        return Err("本机标识为空，凭证未保存".into());
    }
    let salt = STANDARD.decode(salt).map_err(|_| "凭证盐值无效")?;
    let mut key = [0; 32];
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(identity.as_bytes(), &salt, 120_000, &mut key);
    Ok(key)
}
fn system_key(create: bool) -> Result<[u8; 32], String> {
    let entry = Entry::new("com.quitsense.bjutautologin", "credentials-encryption-key")
        .map_err(|e| e.to_string())?;
    match entry.get_secret() {
        Ok(bytes) => bytes.try_into().map_err(|_| "系统凭证密钥长度异常".into()),
        Err(keyring::Error::NoEntry) if create => {
            let key: [u8; 32] = rand::random();
            entry.set_secret(&key).map_err(|e| e.to_string())?;
            Ok(key)
        }
        Err(e) => Err(e.to_string()),
    }
}
fn envelope(path: &Path) -> Result<Option<Envelope>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| "本地凭证文件无法读取".into()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
pub fn read(path: &Path) -> Result<Accounts, String> {
    let Some(saved) = envelope(path)? else {
        return Ok(Accounts::default());
    };
    let key = match saved.key {
        KeySource::Keyring => system_key(false)?,
        KeySource::Machine { salt } => machine_key(&salt)?,
    };
    let nonce: [u8; 12] = STANDARD
        .decode(saved.nonce)
        .ok()
        .and_then(|n| n.try_into().ok())
        .ok_or("凭证随机数无效")?;
    let ciphertext = STANDARD
        .decode(saved.ciphertext)
        .map_err(|_| "凭证编码无效")?;
    let bytes = Aes256Gcm::new((&key).into())
        .decrypt(Nonce::from_slice(&nonce), ciphertext.as_slice())
        .map_err(|_| "凭证解密失败")?;
    Accounts::decode(&bytes)
}
/// Returns true when the OS credential store was unavailable and the machine-bound fallback was used.
pub fn write(path: &Path, accounts: &Accounts) -> Result<bool, String> {
    if accounts.entries.is_empty() {
        return match fs::remove_file(path) {
            Ok(()) => Ok(false),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.to_string()),
        };
    }
    let (source, key) = match system_key(true) {
        Ok(key) => (KeySource::Keyring, key),
        Err(e) => {
            if matches!(envelope(path)?.map(|v| v.key), Some(KeySource::Keyring)) {
                return Err(format!("系统凭证库不可用：{e}"));
            }
            let salt = STANDARD.encode(rand::random::<[u8; 16]>());
            let key = machine_key(&salt)?;
            (KeySource::Machine { salt }, key)
        }
    };
    let fallback = matches!(source, KeySource::Machine { .. });
    let nonce: [u8; 12] = rand::random();
    let bytes = serde_json::to_vec(accounts).map_err(|e| e.to_string())?;
    let ciphertext = Aes256Gcm::new((&key).into())
        .encrypt(Nonce::from_slice(&nonce), bytes.as_slice())
        .map_err(|_| "凭证加密失败")?;
    save_json(
        path,
        &Envelope {
            key: source,
            nonce: STANDARD.encode(nonce),
            ciphertext: STANDARD.encode(ciphertext),
        },
    )
    .map_err(|e| e.to_string())?;
    Ok(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_legacy_credentials_as_the_selected_account() {
        let accounts = Accounts::decode(br#"{"username":"1001","password":"fixture"}"#).unwrap();
        assert_eq!(accounts.entries.len(), 1);
        assert_eq!(accounts.selected_credentials().unwrap().username, "1001");
        assert_eq!(accounts.selected_credentials().unwrap().password, "fixture");
        assert!(accounts.validate().is_ok());
        let partial = Accounts::decode(br#"{"username":"1001","password":""}"#).unwrap();
        assert_eq!(partial.selected_credentials().unwrap().username, "1001");
        assert!(!partial.selected_credentials().unwrap().complete());
        let empty = Accounts::decode(br#"{"username":"","password":""}"#).unwrap();
        assert!(empty.entries.is_empty());
        assert!(empty.selected_credentials().is_none());
    }

    #[test]
    fn persists_selection_and_rejects_duplicate_or_invalid_accounts() {
        let mut accounts = Accounts::decode(br#"{"entries":[{"username":"1001","password":"a"},{"username":"1002","password":"b"}],"selected":1}"#).unwrap();
        assert!(accounts.validate().is_ok());
        let reopened = Accounts::decode(&serde_json::to_vec(&accounts).unwrap()).unwrap();
        assert_eq!(reopened.selected_credentials().unwrap().username, "1002");
        assert_eq!(reopened.selected_credentials().unwrap().password, "b");

        accounts.selected = Some(2);
        assert!(accounts.validate().is_err());
        accounts.selected = Some(0);
        accounts.entries[1].username = "1001".into();
        assert!(accounts.validate().is_err());
    }
}
