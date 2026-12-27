//! Non-secret connection policy and immutable per-pane routing plans.
//! A stored credential is bound to the exact destination, account and method.
//! Credentials are obtained from the OS only after successful host verification.
use crate::{
    Connection, Trust,
    profile::{Method, Profile, ProfileBook, ProfileId},
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    time::Duration,
};
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    pub timeout: Option<u16>,
    pub keepalive: Option<u16>,
    pub max_misses: Option<u8>,
    pub retries: Option<u8>,
    pub backoff: Option<u16>,
}

impl Policy {
    pub const DEFAULTS: Self = Self {
        timeout: Some(15),
        keepalive: Some(20),
        max_misses: Some(3),
        retries: Some(0),
        backoff: Some(2),
    };
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.timeout.is_none_or(|v| (1..=300).contains(&v)),
            i18n::t("连接超时应为 1–300 秒")
        );
        ensure!(
            self.keepalive.is_none_or(|v| v <= 3600),
            i18n::t("心跳间隔应为 0–3600 秒，0 为关闭")
        );
        ensure!(
            self.max_misses.is_none_or(|v| (1..=20).contains(&v)),
            i18n::t("心跳失联阈值应为 1–20 次")
        );
        ensure!(
            self.retries.is_none_or(|v| v <= 10),
            i18n::t("自动重试应为 0–10 次，0 为关闭")
        );
        ensure!(
            self.backoff.is_none_or(|v| (1..=300).contains(&v)),
            i18n::t("初始退避应为 1–300 秒")
        );
        Ok(())
    }
    fn inherit(&mut self, parent: &Self) {
        self.timeout = self.timeout.or(parent.timeout);
        self.keepalive = self.keepalive.or(parent.keepalive);
        self.max_misses = self.max_misses.or(parent.max_misses);
        self.retries = self.retries.or(parent.retries);
        self.backoff = self.backoff.or(parent.backoff);
    }
    pub fn with_defaults(mut self) -> Self {
        self.inherit(&Self::DEFAULTS);
        self
    }
    pub fn limit(self) -> Duration {
        Duration::from_secs(self.timeout.unwrap_or(15).into())
    }
    /// completed is the number of *retries* already started, excluding the first connection.
    pub fn delay(self, completed: u8) -> Option<Duration> {
        (completed < self.retries.unwrap_or(0)).then(|| {
            let base = u64::from(self.backoff.unwrap_or(2));
            Duration::from_secs((base << completed.min(10)).min(300))
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProxyKind {
    Socks5,
    Http,
}
impl ProxyKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Socks5 => "SOCKS5",
            Self::Http => "HTTP CONNECT",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proxy {
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
}
impl Proxy {
    fn validate(&self) -> Result<()> {
        crate::validate_target(&self.host, self.port, "proxy").context(i18n::t("代理地址无效"))
    }
    pub fn address(&self) -> String {
        format!(
            "{} {}",
            self.kind.label(),
            crate::proxy::address(&self.host, self.port)
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Link {
    pub jump: Option<ProfileId>,
    pub proxy: Option<Proxy>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VaultItem {
    pub label: String,
    pub method: Method,
}

/// Keep binding data separate from display metadata. Saving changes to the
/// user, host, key or authentication method intentionally drops this grant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    id: ProfileId,
    host: String,
    port: u16,
    user: String,
    method: Method,
    key_path: Option<PathBuf>,
}
impl Binding {
    fn matches(&self, p: &Profile) -> bool {
        self.host == p.host
            && self.port == p.port
            && self.user == p.user
            && self.method == p.auth
            && self.key_path == p.key_path
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Enrollment {
    pub pending: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Network {
    pub default: Policy,
    pub groups: BTreeMap<String, Policy>,
    pub sessions: BTreeMap<ProfileId, Policy>,
    pub links: BTreeMap<ProfileId, Link>,
    pub vault: BTreeMap<ProfileId, VaultItem>,
    bindings: BTreeMap<ProfileId, Binding>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) imports: BTreeMap<ProfileId, Enrollment>,
}
impl Network {
    pub(crate) fn is_empty(&self) -> bool {
        self == &Self::default()
    }
    pub fn pending(&self, id: ProfileId) -> bool {
        self.imports.get(&id).is_some_and(|item| item.pending)
    }
    pub fn resolve(&self, profile: &Profile) -> Policy {
        let mut p = self.sessions.get(&profile.id).copied().unwrap_or_default();
        let mut group = profile.group.as_str();
        while !group.is_empty() {
            if let Some(parent) = self.groups.get(group) {
                p.inherit(parent);
            }
            group = group.rsplit_once('/').map_or("", |g| g.0)
        }
        p.inherit(&self.default);
        p.inherit(&Policy::DEFAULTS);
        p
    }
    pub fn reference(&self, profile: &Profile) -> Option<ProfileId> {
        self.bindings
            .get(&profile.id)
            .filter(|b| b.matches(profile))
            .map(|b| b.id)
    }
    pub fn users(&self, id: ProfileId) -> impl Iterator<Item = ProfileId> + '_ {
        self.bindings
            .iter()
            .filter_map(move |(key, b)| (b.id == id).then_some(*key))
    }
    pub fn bind(&mut self, p: &Profile, id: Option<ProfileId>) -> Result<()> {
        if let Some(id) = id {
            ensure!(!self.pending(p.id), i18n::t("请先核对并保存导入的会话"));
            ensure!(
                p.auth.accepts_secret() && self.vault.get(&id).is_some_and(|v| v.method == p.auth),
                i18n::t("凭据与认证方式不兼容")
            );
            self.bindings.insert(
                p.id,
                Binding {
                    id,
                    host: p.host.clone(),
                    port: p.port,
                    user: p.user.clone(),
                    method: p.auth,
                    key_path: p.key_path.clone(),
                },
            );
        } else {
            self.bindings.remove(&p.id);
        }
        Ok(())
    }
    pub fn forget(&mut self, id: ProfileId) {
        self.bindings.retain(|_, b| b.id != id);
        self.vault.remove(&id);
    }
    pub(crate) fn invalidate(&mut self, p: &Profile) {
        if self.reference(p).is_none() {
            self.bindings.remove(&p.id);
        }
    }
    pub(crate) fn remove(&mut self, id: ProfileId) {
        self.imports.remove(&id);
        self.sessions.remove(&id);
        self.links.remove(&id);
        self.bindings.remove(&id);
        // If any incoming link remains, validation refuses the whole save.
    }
    pub fn validate(&self, profiles: &[Profile]) -> Result<()> {
        let index: BTreeMap<_, _> = profiles.iter().map(|p| (p.id, p)).collect();
        self.default.validate()?;
        for (id, item) in &self.imports {
            ensure!(
                index.contains_key(id) && (!item.pending || !self.bindings.contains_key(id)),
                i18n::t("导入会话仍需要重新绑定凭据")
            );
        }
        for (group, policy) in &self.groups {
            ensure!(
                !group.trim().is_empty() && !group.contains(char::is_control),
                i18n::t("分组名称无效")
            );
            policy.validate()?;
        }
        for (id, policy) in &self.sessions {
            ensure!(
                index.contains_key(id),
                i18n::t("网络设置引用了不存在的会话")
            );
            policy.validate()?;
        }
        for (id, item) in &self.vault {
            ensure!(
                !id.is_nil()
                    && item.method.accepts_secret()
                    && !item.label.trim().is_empty()
                    && item.label.chars().count() <= 80
                    && !item.label.contains(char::is_control),
                i18n::t("系统凭据引用无效")
            );
        }
        for (id, b) in &self.bindings {
            ensure!(
                index.get(id).is_some_and(|p| b.matches(p))
                    && self.vault.get(&b.id).is_some_and(|v| v.method == b.method),
                i18n::t("凭据授权目标已改变，请重新关联")
            );
        }
        for (id, link) in &self.links {
            ensure!(
                link.jump.is_none() || link.proxy.is_none(),
                i18n::t("请在最外层跳板上配置代理")
            );
            if let Some(proxy) = &link.proxy {
                proxy.validate()?;
            }
            self.chain(index.get(id).context(i18n::t("会话已移除"))?, |key| {
                index.get(&key).copied()
            })?;
        }
        Ok(())
    }
    fn chain<'a>(
        &self,
        profile: &'a Profile,
        lookup: impl Fn(ProfileId) -> Option<&'a Profile>,
    ) -> Result<Vec<&'a Profile>> {
        let mut profiles = Vec::new();
        let mut seen = HashSet::new();
        let mut p = profile;
        loop {
            let host = p
                .host
                .parse::<std::net::IpAddr>()
                .map(|ip| ip.to_string())
                .unwrap_or_else(|_| p.host.trim_end_matches('.').to_ascii_lowercase());
            ensure!(
                seen.insert((host, p.port)),
                i18n::t("跳板路径出现循环或重复主机")
            );
            ensure!(profiles.len() < 9, i18n::t("最多使用 8 级跳板"));
            profiles.push(p);
            let Some(jump) = self.links.get(&p.id).and_then(|l| l.jump) else {
                break;
            };
            p = lookup(jump).context(i18n::t("跳板会话不存在或仍被引用，请先检查跳板设置"))?;
        }
        profiles.reverse();
        Ok(profiles)
    }
    pub fn plan(&self, book: &ProfileBook, profile: &Profile) -> Result<Plan> {
        let chain = self.chain(profile, |id| book.get(id))?;
        if let Some(p) = chain.iter().find(|p| self.pending(p.id)) {
            bail!(i18n::fmt!(
                "请先核对并保存导入的会话「{}」，重新指定认证方式",
                "Review imported session “{}”, set authentication and save first",
                p.name
            ));
        }
        let proxy = self.links.get(&chain[0].id).and_then(|l| l.proxy.clone());
        let hops = chain
            .into_iter()
            .map(|p| Node {
                profile: p.clone(),
                policy: self.resolve(p),
                reference: self.reference(p),
                imported: self.imports.contains_key(&p.id),
            })
            .collect();
        Ok(Plan { hops, proxy })
    }
}
#[derive(Clone)]
pub struct Node {
    pub imported: bool,
    pub profile: Profile,
    pub policy: Policy,
    pub reference: Option<ProfileId>,
}
#[derive(Clone)]
pub struct Plan {
    pub hops: Vec<Node>,
    pub proxy: Option<Proxy>,
}

impl Plan {
    pub fn policy(&self) -> Policy {
        self.hops.last().map_or(Policy::DEFAULTS, |h| h.policy)
    }
    pub fn describe(&self) -> String {
        self.proxy
            .iter()
            .map(Proxy::address)
            .chain(self.hops.iter().map(|h| h.profile.address()))
            .collect::<Vec<_>>()
            .join(" → ")
    }
    pub fn route(&self, secret: Zeroizing<String>, trust: Trust, ask: bool) -> Result<Route> {
        ensure!(
            self.hops.len() == 1 || matches!(trust, Trust::KnownHosts(_)),
            i18n::t("跳板和目标需要独立的主机验证")
        );
        let mut secret = Some(secret);
        let mut hops = Vec::new();
        for (index, h) in self.hops.iter().enumerate() {
            let last = index + 1 == self.hops.len();
            let value = if last {
                secret.take().unwrap_or_default()
            } else {
                Zeroizing::default()
            };
            let reference = value
                .is_empty()
                .then_some(h.reference)
                .flatten()
                .map(|id| Grant {
                    profile: h.profile.id,
                    id,
                });
            let prompt = (!last || ask) && value.is_empty() && h.profile.auth.accepts_secret();
            let scope = if h.imported {
                let Trust::KnownHosts(path) = &trust else {
                    bail!(i18n::t("导入主机需要显式信任"));
                };
                Trust::Imported(path.clone(), h.profile.id)
            } else {
                trust.clone()
            };
            let connection = h.profile.connection(value, scope)?;
            hops.push(Hop {
                connection,
                policy: h.policy,
                reference,
                prompt,
            });
        }
        Ok(Route {
            hops,
            proxy: self.proxy.clone(),
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Grant {
    profile: ProfileId,
    id: ProfileId,
}
impl Grant {
    fn current(&self, c: &Connection) -> Result<()> {
        let (Trust::KnownHosts(hosts) | Trust::Imported(hosts, _)) = &c.trust else {
            anyhow::bail!(i18n::t("需要本机凭据关联"))
        };
        let book = ProfileBook::load(hosts.parent().context(i18n::t("找不到用户配置目录"))?)?;
        let p = book.get(self.profile).context(i18n::t("原会话已被删除"))?;
        let method = match &c.auth {
            crate::Auth::Password(_) => p.auth == Method::Password,
            crate::Auth::Key { path, .. } => {
                p.auth == Method::Key && p.key_path.as_ref() == Some(path)
            }
            _ => false,
        };
        ensure!(
            method
                && p.host == c.host
                && p.port == c.port
                && p.user == c.user
                && book.network.reference(p) == Some(self.id),
            i18n::t("凭据关联已变化，请当次输入")
        );
        Ok(())
    }
    pub(crate) fn read(&self, c: &Connection) -> Result<Zeroizing<String>> {
        // A pane can outlive an unlink in another window. A native keychain
        // may itself prompt and block, so check again after it returns.
        self.current(c)?;
        let value = crate::vault::read(self.id)?;
        self.current(c)?;
        Ok(value)
    }
}
pub struct Hop {
    pub connection: Connection,
    pub policy: Policy,
    pub(crate) reference: Option<Grant>,
    pub prompt: bool,
}
impl From<Connection> for Hop {
    fn from(connection: Connection) -> Self {
        Self {
            connection,
            policy: Policy::DEFAULTS,
            reference: None,
            prompt: false,
        }
    }
}
pub struct Route {
    pub hops: Vec<Hop>,
    pub proxy: Option<Proxy>,
}
impl Route {
    pub fn direct(connection: Connection) -> Self {
        Self {
            hops: vec![connection.into()],
            proxy: None,
        }
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=9).contains(&self.hops.len()),
            i18n::t("SSH 路径需要 1–9 个节点")
        );
        let mut seen = HashSet::new();
        for h in &self.hops {
            h.connection.validate()?;
            h.policy.validate()?;
            ensure!(
                seen.insert((h.connection.host.to_ascii_lowercase(), h.connection.port)),
                i18n::t("连接路径有重复主机")
            );
        }
        if let Some(proxy) = &self.proxy {
            proxy.validate()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Change;
    fn server(name: &str) -> Profile {
        Profile {
            id: ProfileId::new_v4(),
            name: name.into(),
            group: "work/field/site".into(),
            host: format!("{name}.example"),
            port: 2222,
            user: "user".into(),
            auth: Method::Password,
            key_path: None,
        }
    }

    #[test]
    fn old_plan_cannot_use_unlinked_secret_or_another_targets_grant() {
        let dir = tempfile::tempdir().unwrap();
        let p = server("one");
        let other = server("two");
        let mut network = Network::default();
        let id = ProfileId::new_v4();
        network.vault.insert(
            id,
            VaultItem {
                label: "unit".into(),
                method: Method::Password,
            },
        );
        network.bind(&p, Some(id)).unwrap();
        network.bind(&other, Some(id)).unwrap();
        let book = ProfileBook::load(dir.path())
            .unwrap()
            .commit(dir.path(), Change::Save(p.clone()))
            .unwrap()
            .commit(dir.path(), Change::Save(other.clone()))
            .unwrap()
            .commit(dir.path(), Change::Network(Box::new(network.clone())))
            .unwrap();
        let old = Grant { id, profile: p.id };
        let c = p
            .connection(
                Zeroizing::default(),
                Trust::KnownHosts(dir.path().join("known_hosts")),
            )
            .unwrap();
        old.current(&c).unwrap();
        assert!(
            Grant {
                id,
                profile: other.id
            }
            .current(&c)
            .is_err()
        );
        network.bind(&p, None).unwrap();
        book.commit(dir.path(), Change::Network(Box::new(network)))
            .unwrap();
        assert!(old.current(&c).is_err());
    }
}
