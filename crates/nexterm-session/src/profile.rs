//! A profile contains only connection metadata. Authentication secrets are
//! accepted by `connection` once and are never part of the serialized types.
pub mod backup;
mod list_state;
use crate::network::Network;
pub use list_state::ListState;
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
pub use uuid::Uuid as ProfileId;
use zeroize::Zeroizing;

use crate::{Auth, Connection, Trust, validate_target};

const SCHEMA: u32 = 3;
const MAX_BYTES: u64 = 4 * 1024 * 1024;
pub const FILENAME: &str = "profiles.toml";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    Password,
    Key,
    Agent,
    Interactive,
}

impl Method {
    pub fn accepts_secret(self) -> bool {
        matches!(self, Self::Key | Self::Password)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub id: ProfileId,
    pub name: String,
    #[serde(default)]
    pub group: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: Method,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_path: Option<PathBuf>,
}

impl Profile {
    pub fn validate(&self) -> Result<()> {
        self.validate_bound(false)
    }

    // Only a newly restored, blocked entry may lack a key path.
    fn validate_bound(&self, pending: bool) -> Result<()> {
        validate_target(&self.host, self.port, &self.user)?;
        ensure!(!self.id.is_nil(), i18n::t("会话标识无效"));
        ensure!(!self.name.trim().is_empty(), i18n::t("请输入会话名称"));
        ensure!(
            !self.name.contains(char::is_control) && !self.group.contains(char::is_control),
            i18n::t("名称和分组不能包含控制字符")
        );
        match (self.auth, &self.key_path) {
            (Method::Password | Method::Interactive | Method::Agent, None) => {}
            (Method::Interactive | Method::Agent, Some(_)) => {
                bail!(i18n::t("此认证方式无需私钥路径"))
            }
            (Method::Password, Some(_)) => bail!(i18n::t("密码会话不能保存私钥路径")),
            (Method::Key, None) if pending => {}
            (Method::Key, None) => bail!(i18n::t("请选择 OpenSSH 私钥文件")),
            (Method::Key, Some(path)) => {
                ensure!(
                    path.is_absolute()
                        && path.to_str().is_some_and(|s| !s.contains(char::is_control)),
                    i18n::t("私钥需要使用有效的 UTF-8 绝对路径")
                );
            }
        }
        Ok(())
    }

    /// Paths may cease to be readable between launches. Validate the file on
    /// save and again before dialing, without blocking access to other profiles.
    pub fn connection(&self, secret: Zeroizing<String>, trust: Trust) -> Result<Connection> {
        self.validate()?;
        let auth = match self.auth {
            Method::Password => Auth::Password(secret),
            Method::Agent => Auth::Agent(None),
            Method::Interactive => Auth::Interactive,
            Method::Key => Auth::Key {
                path: self.key_path.clone().context(i18n::t("请选择私钥文件"))?,
                passphrase: (!secret.is_empty()).then_some(secret),
            },
        };
        Ok(Connection {
            host: self.host.clone(),
            port: self.port,
            user: self.user.clone(),
            auth,
            trust,
        })
    }

    pub fn address(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.port == 22 {
            format!("{}@{host}", self.user)
        } else {
            format!("{}@{host}:{}", self.user, self.port)
        }
    }
}

pub(crate) fn check_key_file(path: &Path) -> Result<()> {
    let meta = fs::metadata(path).context(i18n::t("无法读取私钥文件，请重新选择"))?;
    ensure!(
        meta.is_file() && meta.len() > 0,
        i18n::t("请选择非空的私钥文件")
    );
    File::open(path).context(i18n::t("无法打开私钥文件，请检查权限"))?;
    Ok(())
}

#[derive(Deserialize)]
struct Header {
    schema_version: u32,
}

/// Metadata stays separate from the connection snapshot. Existing layouts
/// and histories refer only to the immutable ID.
#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Details {
    pub tags: Vec<String>,
    pub notes: String,
    pub favorite: bool,
    pub pinned: bool,
    pub production: bool,
    pub order: Option<u32>,
}

impl Details {
    fn validate(&self) -> Result<()> {
        ensure!(
            self.notes.len() <= 2048 && !self.notes.contains(char::is_control),
            i18n::t("备注限 2048 字节且不可包含控制字符")
        );
        ensure!(
            self.tags.len() <= 32
                && self.tags.iter().all(|s| !s.trim().is_empty()
                    && s.len() <= 96
                    && !s.contains(char::is_control)),
            i18n::t("最多 32 个标签，每个标签上限 96 字节")
        );
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Data {
    schema_version: u32,
    #[serde(default, skip_serializing_if = "Network::is_empty")]
    network: Network,
    profiles: Vec<Profile>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    details: BTreeMap<ProfileId, Details>,
}

pub enum Change {
    Network(Box<Network>),
    Save(Profile),
    /// Add a previously reviewed reference without opening external files.
    Import(Profile),
    Delete(ProfileId),
    Details(ProfileId, Details),
    Move {
        id: ProfileId,
        group: String,
        before: Option<ProfileId>,
    },
    Batch(Vec<Change>),
}

/// Only publish a new snapshot to the UI after the atomic replacement succeeds.
/// Keep the original bytes so another instance's edits can never be lost.
#[derive(Default, Clone)]
pub struct ProfileBook {
    pub network: Network,
    profiles: Vec<Profile>,
    details: BTreeMap<ProfileId, Details>,
    version: u32,
    original: Option<Arc<str>>,
}

impl ProfileBook {
    pub fn load(directory: &Path) -> Result<Self> {
        let Some(raw) = read_file(&directory.join(FILENAME))? else {
            return Ok(Self::default());
        };
        Self::parse(raw)
    }
    fn parse(raw: String) -> Result<Self> {
        // Do not echo TOML parser diagnostics: they may include untrusted file contents.
        let header: Header = toml::from_str(&raw).map_err(parse_error)?;
        ensure!(
            (1..=SCHEMA).contains(&header.schema_version),
            i18n::fmt!(
                "不支持 profiles.toml 版本 {}。请使用匹配的版本打开",
                "Unsupported profiles.toml version {}. Use a compatible version.",
                header.schema_version
            )
        );
        let data: Data = toml::from_str(&raw).map_err(parse_error)?;
        let mut seen = HashSet::new();
        for (index, profile) in data.profiles.iter().enumerate() {
            profile
                .validate_bound(data.network.pending(profile.id))
                .with_context(|| {
                    i18n::fmt!(
                        "profiles.toml 中的第 {} 项无效",
                        "Invalid entry {} in profiles.toml",
                        index + 1
                    )
                })?;
            ensure!(
                seen.insert(profile.id),
                i18n::t("profiles.toml 含重复的会话标识")
            );
        }
        ensure!(
            data.schema_version >= 2 || (data.details.is_empty() && data.network.is_empty()),
            i18n::t("扩展设置需要新版会话格式")
        );
        ensure!(
            header.schema_version >= 3 || data.network.imports.is_empty(),
            i18n::t("导入状态需要新版会话格式")
        );
        data.network.validate(&data.profiles)?;
        for (id, info) in &data.details {
            ensure!(seen.contains(id), i18n::t("扩展设置引用了不存在的会话"));
            info.validate()?;
        }
        Ok(Self {
            network: data.network,
            profiles: data.profiles,
            details: data.details,
            version: data.schema_version,
            original: Some(raw.into()),
        })
    }

    pub fn entries(&self) -> &[Profile] {
        &self.profiles
    }

    pub fn get(&self, id: ProfileId) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    pub fn details(&self, id: ProfileId) -> &Details {
        static EMPTY: std::sync::LazyLock<Details> = std::sync::LazyLock::new(Details::default);
        self.details.get(&id).unwrap_or(&EMPTY)
    }

    pub fn filtered(&self, query: &str) -> Vec<&Profile> {
        let query = query.to_lowercase();
        let mut result = self
            .profiles
            .iter()
            .filter(|item| {
                if query.trim().is_empty() {
                    return true;
                }
                let info = self.details(item.id);
                let all = format!(
                    "{}\n{}\n{}\n{}\n{}\n{}",
                    item.group,
                    item.name,
                    item.address(),
                    item.port,
                    info.notes,
                    info.tags.join(" ")
                )
                .to_lowercase();
                query.split_whitespace().all(|word| all.contains(word))
            })
            .collect::<Vec<_>>();
        result.sort_by_cached_key(|p| {
            let info = self.details(p.id);
            (
                p.group.is_empty(),
                p.group.split('/').collect::<Vec<_>>(),
                !info.pinned,
                !info.favorite,
                info.order.unwrap_or(u32::MAX),
                p.name.to_lowercase(),
                p.address(),
            )
        });
        result
    }

    fn apply(&mut self, change: Change) -> Result<()> {
        match change {
            Change::Network(network) => self.network = *network,
            Change::Import(profile) => {
                profile.validate()?;
                ensure!(
                    self.get(profile.id).is_none(),
                    i18n::t("导入标识冲突，请重新预览")
                );
                self.profiles.push(profile);
            }
            Change::Save(profile) => {
                self.network.invalidate(&profile);
                if let Some(item) = self.network.imports.get_mut(&profile.id) {
                    item.pending = false;
                }
                profile.validate()?;
                if let Some(key) = &profile.key_path
                    && self
                        .get(profile.id)
                        .is_none_or(|old| old.key_path.as_ref() != Some(key))
                {
                    check_key_file(key)?;
                }
                if let Some(old) = self.profiles.iter_mut().find(|p| p.id == profile.id) {
                    *old = profile;
                } else {
                    self.profiles.push(profile);
                }
            }
            Change::Delete(id) => {
                ensure!(
                    self.get(id).is_some(),
                    i18n::t("找不到要删除的会话，请刷新列表")
                );
                self.network.remove(id);
                self.profiles.retain(|p| p.id != id);
                self.details.remove(&id);
            }
            Change::Details(id, details) => {
                ensure!(self.get(id).is_some(), i18n::t("会话已移除"));
                details.validate()?;
                if details == Details::default() {
                    self.details.remove(&id);
                } else {
                    self.details.insert(id, details);
                }
            }
            Change::Move { id, group, before } => {
                ensure!(
                    group.len() <= 512 && !group.contains(char::is_control),
                    i18n::t("分组无效")
                );
                ensure!(
                    id != before.unwrap_or_default() && self.get(id).is_some(),
                    i18n::t("拖动已失效")
                );
                let mut peers: Vec<_> = self
                    .filtered("")
                    .into_iter()
                    .filter(|p| p.group == group && p.id != id)
                    .map(|p| p.id)
                    .collect();
                let index = if let Some(other) = before {
                    peers
                        .iter()
                        .position(|p| *p == other)
                        .context(i18n::t("目标已移动，请刷新列表"))?
                } else {
                    peers.len()
                };
                peers.insert(index, id);
                for (n, key) in peers.into_iter().enumerate() {
                    self.details.entry(key).or_default().order = Some(n as u32);
                }
                self.profiles.iter_mut().find(|p| p.id == id).unwrap().group = group;
            }
            Change::Batch(_) => bail!(i18n::t("不可嵌套批量修改")),
        }
        Ok(())
    }

    /// Run on a blocking worker. All Nexterm writers lock the same sibling
    /// file because replacing the TOML also changes its file identity.
    pub fn commit(&self, directory: &Path, change: Change) -> Result<Self> {
        self.guarded_commit(directory, change, || Ok(()))
    }

    pub(crate) fn guarded_commit(
        &self,
        directory: &Path,
        change: Change,
        action: impl FnOnce() -> Result<()>,
    ) -> Result<Self> {
        let mut next = self.clone();
        match change {
            Change::Batch(items) => {
                for item in items {
                    next.apply(item)?;
                }
            }
            item => next.apply(item)?,
        }
        self.publish(directory, next, action, None)
    }

    fn publish(
        &self,
        directory: &Path,
        next: Self,
        action: impl FnOnce() -> Result<()>,
        backup: Option<&str>,
    ) -> Result<Self> {
        next.network.validate(&next.profiles)?;
        for entry in &next.profiles {
            entry.validate_bound(next.network.pending(entry.id))?;
        }
        let extended = !next.network.is_empty()
            || !next.details.is_empty()
            || self.version >= 2
            || next
                .profiles
                .iter()
                .any(|p| matches!(p.auth, Method::Interactive | Method::Agent));
        let data = Data {
            schema_version: if self.version >= 3 || !next.network.imports.is_empty() {
                SCHEMA
            } else if extended {
                2
            } else {
                1
            },
            network: next.network,
            profiles: next.profiles,
            details: next.details,
        };
        let raw = toml::to_string_pretty(&data).context(i18n::t("无法编码会话配置"))?;
        self.replace(directory, &raw, data.schema_version, action, backup)?;
        Ok(Self {
            network: data.network,
            profiles: data.profiles,
            details: data.details,
            version: data.schema_version,
            original: Some(raw.into()),
        })
    }

    fn writer(directory: &Path) -> Result<File> {
        fs::create_dir_all(directory).context(i18n::t("无法创建 Nexterm 配置目录"))?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("profiles.lock"))
            .context(i18n::t("无法打开会话配置锁"))?;
        lock.try_lock()
            .context(i18n::t("另一个窗口正在保存，请稍后重试"))?;
        Ok(lock)
    }

    fn check_original(&self, path: &Path) -> Result<()> {
        ensure!(
            read_file(path)?.as_deref() == self.original.as_deref(),
            i18n::t("会话配置已被其他程序修改，请刷新列表后重试")
        );
        Ok(())
    }

    /// Only the native credential value changes. A TOML write here could
    /// fail *after* the password was successfully updated in the OS.
    pub(crate) fn with_current(
        &self,
        directory: &Path,
        action: impl FnOnce() -> Result<()>,
    ) -> Result<Self> {
        let _lock = Self::writer(directory)?;
        self.check_original(&directory.join(FILENAME))?;
        action()?;
        Ok(self.clone())
    }

    fn replace(
        &self,
        directory: &Path,
        raw: &str,
        version: u32,
        action: impl FnOnce() -> Result<()>,
        backup: Option<&str>,
    ) -> Result<()> {
        ensure!(raw.len() as u64 <= MAX_BYTES, i18n::t("会话配置超过 4 MiB"));
        let _lock = Self::writer(directory)?;
        let path = directory.join(FILENAME);
        let mut temp = NamedTempFile::new_in(directory).context(i18n::t("无法创建临时配置文件"))?;
        temp.write_all(raw.as_bytes())
            .context(i18n::t("写入临时配置失败"))?;
        temp.as_file()
            .sync_all()
            .context(i18n::t("刷新临时配置失败"))?;
        self.check_original(&path)?;
        if (self.version < version || backup.is_some())
            && let Some(previous) = &self.original
        {
            // Never replace an existing backup or follow a link.
            let mut copy = NamedTempFile::new_in(directory)?;
            copy.write_all(previous.as_bytes())?;
            copy.as_file().sync_all()?;
            let name = backup.map(str::to_owned).unwrap_or_else(|| {
                format!("profiles.v{}-{}.bak", self.version, ProfileId::new_v4())
            });
            copy.persist_noclobber(directory.join(name))
                .context(i18n::t("旧版配置备份失败，已取消升级"))?;
        }
        action()?;
        // The native keychain can display a prompt. An external editor is
        // not required to obey our lock while the user is responding.
        self.check_original(&path)?;
        temp.persist(path)
            .context(i18n::t("保存失败，原会话配置已保留"))?;
        Ok(())
    }
}

fn parse_error(err: toml::de::Error) -> anyhow::Error {
    match err.span() {
        Some(span) => anyhow::anyhow!(i18n::fmt!(
            "profiles.toml 格式异常（字节 {} 附近），请检查后刷新",
            "Malformed profiles.toml near byte {}. Check and refresh.",
            span.start + 1
        )),
        None => anyhow::anyhow!(i18n::t("profiles.toml 格式异常，请检查后刷新")),
    }
}

fn read_file(path: &Path) -> Result<Option<String>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).context(i18n::t("无法检查 profiles.toml")),
        Ok(meta) => ensure!(meta.is_file(), i18n::t("profiles.toml 必须是普通文件")),
    }
    let file = File::open(path).context(i18n::t("无法打开 profiles.toml"))?;
    let mut raw = String::new();
    file.take(MAX_BYTES + 1)
        .read_to_string(&mut raw)
        .context(i18n::t("无法读取 UTF-8 会话配置"))?;
    ensure!(raw.len() as u64 <= MAX_BYTES, i18n::t("会话配置超过 4 MiB"));
    Ok(Some(raw))
}

#[cfg(test)]
mod guarded_tests {
    use super::*;

    #[test]
    fn preserve_external_changes_during_native_credential_prompt() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let original = ProfileBook::default()
            .commit(dir, Change::Batch(vec![]))
            .unwrap();
        let path = dir.join(FILENAME);
        let external = "# changed while waiting for approval\nschema_version = 1\nprofiles = []\n";
        let result = original.guarded_commit(dir, Change::Batch(vec![]), || {
            fs::write(&path, external)?;
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), external);
        assert!(
            original
                .with_current(dir, || panic!("obsolete reference used"))
                .is_err()
        );
        let current = ProfileBook::load(dir).unwrap();
        current.with_current(dir, || Ok(())).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), external);
    }
}
