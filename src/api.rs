//! Local API profiles. Only the desktop reads Keychain entries. The worker receives
//! resolved routes over an anonymous pipe, never via the book or process arguments.
use anyhow::{Context, Result, ensure};
#[cfg(target_os = "macos")]
use security_framework::passwords;
#[cfg(windows)]
#[path = "credentials.rs"]
mod passwords;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io::Write, path::PathBuf};
use url::Url;
use uuid::Uuid;

pub const GEMINI_BASE: &str = "https://generativelanguage.googleapis.com/v1beta/openai";
const SERVICE: &str = "local.forgestudio.desktop.api";
fn account(endpoint: &str, reference: &str) -> String {
    format!("{}:{:x}", reference, Sha256::digest(endpoint.as_bytes()))
}
pub type Routes = BTreeMap<String, Route>;
#[derive(Serialize, Deserialize)]
pub struct Route {
    #[serde(default)]
    pub a2a: bool,
    pub name: String,
    pub endpoint: String,
    pub model: String,
    pub key: String,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    #[serde(default)]
    pub a2a: bool,
    pub id: String,
    pub name: String,
    pub base: String,
    pub model: String,
    credential: Option<String>,
}

pub fn service_url(raw: &str) -> Result<Url> {
    let input = raw.trim();
    ensure!(
        !input.is_empty() && !input.contains(['\r', '\n', '\t', '\\']),
        "请填写有效的接口地址"
    );
    let url = Url::parse(input).context("接口地址无效，请包含 https://")?;
    ensure!(
        url.host().is_some()
            && (url.scheme() == "https"
                || url.scheme() == "http"
                    && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))),
        "接口须使用 HTTPS，本机可使用 HTTP"
    );
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "请勿在地址中填写账号、密钥、查询参数或片段"
    );
    Ok(url)
}

pub fn endpoint(raw: &str) -> Result<String> {
    let mut url = service_url(raw)?;
    let path = url.path().trim_end_matches('/');
    let path = if path.is_empty() { "/v1" } else { path };
    let full = if path.ends_with("/chat/completions") {
        path.to_string()
    } else {
        format!("{path}/chat/completions")
    };
    url.set_path(&full);
    Ok(url.into())
}

pub fn valid_model(model: &str) -> Result<()> {
    ensure!(
        !model.is_empty()
            && model.len() <= 200
            && !model.chars().any(|c| c.is_control() || c.is_whitespace()),
        "请填写模型 ID，不含空格或换行"
    );
    Ok(())
}

impl Profile {
    fn address(&self) -> Result<String> {
        if !self.a2a {
            return endpoint(&self.base);
        }
        let mut url = service_url(&self.base)?;
        if url.path() == "/" {
            url.set_path("/.well-known/agent-card.json");
        }
        Ok(url.into())
    }
    fn key_address(&self) -> Result<String> {
        let address = self.address()?;
        Ok(if self.a2a {
            format!("a2a:{address}")
        } else {
            address
        })
    }
    pub fn gemini() -> Self {
        Self {
            name: "Gemini Flash-Lite".into(),
            base: GEMINI_BASE.into(),
            model: "gemini-3.1-flash-lite".into(),
            ..Default::default()
        }
    }
    fn key_account(&self) -> Result<Option<String>> {
        self.credential
            .as_ref()
            .map(|id| Ok(account(&self.key_address()?, id)))
            .transpose()
    }
    pub fn has_key(&self) -> bool {
        self.credential.is_some()
    }
    pub fn effective_model<'a>(&'a self, override_id: &'a str) -> &'a str {
        if override_id.is_empty() {
            &self.model
        } else {
            override_id
        }
    }
    pub fn resolve(&self, model: &str) -> Result<Route> {
        let endpoint = self.address()?;
        let model = self.effective_model(model);
        if !self.a2a {
            valid_model(model)?;
        }
        let key = match &self.credential {
            Some(id) => String::from_utf8(
                passwords::get_generic_password(SERVICE, &account(&self.key_address()?, id))
                    .context("无法读取系统凭据库，请允许访问或重新保存 API 密钥")?,
            )?,
            None => String::new(),
        };
        Ok(Route {
            a2a: self.a2a,
            name: self.name.clone(),
            endpoint,
            model: model.into(),
            key,
        })
    }
}

pub struct Registry {
    pub path: PathBuf,
}
impl Registry {
    pub fn user() -> Result<Self> {
        Ok(Self {
            path: crate::system::config()?.join("agents.json"),
        })
    }
    pub fn list(&self) -> Result<Vec<Profile>> {
        ensure!(!self.path.is_symlink(), "不支持符号链接形式的 API 配置");
        if !self.path.try_exists()? {
            return Ok(vec![]);
        }
        serde_json::from_slice(&fs::read(&self.path)?).context("本机 API 配置损坏，已停止写入")
    }
    fn replace(&self, old: &[Profile], new: &[Profile]) -> Result<()> {
        let dir = self.path.parent().context("配置目录无效")?;
        fs::create_dir_all(dir)?;
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path.with_extension("lock"))?;
        lock.lock()?;
        ensure!(self.list()? == old, "配置已在另一窗口更改，请重新打开面板");
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&serde_json::to_vec_pretty(new)?)?;
        file.as_file().sync_all()?;
        file.persist(&self.path)?;
        Ok(())
    }
    // A key is never silently reused on a changed endpoint.
    pub fn save(
        &self,
        profiles: &mut Vec<Profile>,
        mut draft: Profile,
        key: &str,
        clear: bool,
    ) -> Result<String> {
        draft.name = draft.name.trim().into();
        draft.model = draft.model.trim().into();
        draft.base = draft.base.trim().trim_end_matches('/').into();
        ensure!(
            !draft.name.is_empty()
                && draft.name.chars().count() <= 32
                && !draft.name.chars().any(char::is_control),
            "请填写 1–32 字的配置名称"
        );
        ensure!(
            !profiles
                .iter()
                .any(|p| p.name == draft.name && p.id != draft.id),
            "配置名称已存在"
        );
        if draft.a2a {
            draft.model.clear();
        } else {
            valid_model(&draft.model)?;
        }
        let address = draft.key_address()?;
        let key = key.trim();
        ensure!(
            key.len() <= 4096 && key.bytes().all(|b| b.is_ascii_graphic()),
            "密钥格式无效，请只填写密钥本身"
        );
        ensure!(key.is_empty() || !clear, "请先取消清除密钥");
        let mut next = profiles.clone();
        let old = if draft.id.is_empty() {
            draft.id = format!("api:{}", Uuid::new_v4());
            None
        } else {
            Some(
                profiles
                    .iter()
                    .find(|p| p.id == draft.id)
                    .context("找不到原配置")?,
            )
        };
        if address == endpoint(GEMINI_BASE)? {
            ensure!(
                !key.is_empty() || (!clear && old.is_some_and(Profile::has_key)),
                "请填写 Google AI Studio 的 Gemini API Key，或使用本地 Gemini CLI 登录"
            );
        }
        let previous = old.and_then(|p| p.credential.clone());
        let old_account = old.map(Profile::key_account).transpose()?.flatten();
        draft.credential = if clear {
            None
        } else if !key.is_empty() {
            Some(Uuid::new_v4().to_string())
        } else {
            if let Some(p) = old
                && p.has_key()
            {
                ensure!(
                    p.key_address()? == address,
                    "地址变更后须重新输入密钥或勾选清除密钥"
                );
            }
            previous.clone()
        };
        let id = draft.id.clone();
        let credential = draft.credential.clone();
        if let Some(row) = next.iter_mut().find(|p| p.id == id) {
            *row = draft;
        } else {
            next.push(draft);
        }
        if let Some(k) = &credential
            && !key.is_empty()
        {
            passwords::set_generic_password(SERVICE, &account(&address, k), key.as_bytes())
                .context("写入系统凭据库失败")?;
        }
        if let Err(e) = self.replace(profiles, &next) {
            if let Some(k) = &credential
                && !key.is_empty()
            {
                let _ = passwords::delete_generic_password(SERVICE, &account(&address, k));
            }
            return Err(e);
        }
        *profiles = next;
        if previous != credential {
            remove_key(old_account)?;
        }
        Ok(id)
    }
    pub fn remove(&self, profiles: &mut Vec<Profile>, id: &str) -> Result<()> {
        let mut next = profiles.clone();
        let index = next.iter().position(|r| r.id == id).context("找不到配置")?;
        let profile = next.remove(index);
        self.replace(profiles, &next)?;
        *profiles = next;
        remove_key(profile.key_account()?)
    }
}
fn remove_key(key: Option<String>) -> Result<()> {
    if let Some(k) = key
        && let Err(_error) = passwords::delete_generic_password(SERVICE, &k)
    {
        #[cfg(target_os = "macos")]
        if _error.code() == -25300 {
            return Ok(());
        }
        anyhow::bail!("配置已更新，旧密钥未能移除，请在系统凭据库中检查 {SERVICE}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn draft(name: &str) -> Profile {
        Profile {
            name: name.into(),
            base: "https://unit.invalid/v1".into(),
            model: "custom/model:free".into(),
            ..Default::default()
        }
    }
    #[test]
    fn paths_and_credentials_are_checked() {
        for valid in [
            "https://unit.invalid",
            "https://unit.invalid/v1/",
            "https://unit.invalid/v1/chat/completions",
        ] {
            assert_eq!(
                endpoint(valid).unwrap(),
                "https://unit.invalid/v1/chat/completions"
            );
        }
        assert_eq!(
            endpoint("http://127.0.0.1:5000/openai/v2/").unwrap(),
            "http://127.0.0.1:5000/openai/v2/chat/completions"
        );
        for bad in [
            "http://unit.invalid",
            "https://name:pass@unit.invalid",
            "https://unit.invalid/?api_key=test",
            "ftp://localhost",
            "https://unit.invalid/#token",
        ] {
            assert!(endpoint(bad).is_err());
        }
        let mut p = draft("one");
        p.credential = Some("key-ref".into());
        let first = p.key_account().unwrap();
        p.base = "https://another.invalid".into();
        assert_ne!(first, p.key_account().unwrap());
    }
    #[test]
    fn profiles_survive_rename_and_prevent_lost_updates() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Registry {
            path: dir.path().join("agents.json"),
        };
        let mut profiles = store.list()?;
        let id = store.save(&mut profiles, draft("快"), "", false)?;
        let mut stale = profiles.clone();
        assert!(store.save(&mut profiles, draft("快"), "", false).is_err());
        let second = store.save(&mut profiles, draft("慢"), "", false)?;
        assert!(store.remove(&mut stale, &id).is_err());
        let mut edited = profiles[0].clone();
        edited.name = "快速校验".into();
        assert_eq!(store.save(&mut profiles, edited, "", false)?, id);
        let loaded = store.list()?;
        assert_eq!(loaded[0].resolve("")?.model, "custom/model:free");
        assert_eq!(loaded[1].resolve("override")?.model, "override");
        store.remove(&mut profiles, &id)?;
        assert_eq!(store.list()?[0].id, second);
        Ok(())
    }
    #[test]
    #[ignore = "Creates then removes a random dummy item in the local macOS keychain"]
    fn temporary_keychain_roundtrip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Registry {
            path: dir.path().join("agents.json"),
        };
        let mut profiles = store.list()?;
        let first = format!("test-{}", Uuid::new_v4());
        let id = store.save(&mut profiles, draft("test"), &first, false)?;
        let test = (|| -> Result<()> {
            let old = profiles[0].clone();
            ensure!(
                !fs::read_to_string(&store.path)?.contains(&first),
                "plaintext"
            );
            ensure!(old.resolve("")?.key == first, "wrong key");
            let mut changed = old.clone();
            changed.base = "https://new.invalid".into();
            ensure!(
                store.save(&mut profiles, changed, "", false).is_err(),
                "endpoint change"
            );
            store.save(&mut profiles, old.clone(), "replacement", false)?;
            ensure!(old.resolve("").is_err(), "old key");
            ensure!(profiles[0].resolve("")?.key == "replacement", "new key");
            Ok(())
        })();
        let last = profiles[0].clone();
        store.remove(&mut profiles, &id)?;
        ensure!(last.resolve("").is_err(), "undeleted key");
        test
    }
}
