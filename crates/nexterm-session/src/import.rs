//! An inert, bounded SSH Config reader. No shell, process, environment,
//! Include, glob expansion, IdentityAgent or Match evaluation is performed.
use crate::{
    network::{Link, Policy},
    profile::{Change, Method, Profile, ProfileBook, ProfileId},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::{Path, PathBuf},
};

pub struct Preview {
    pub entries: Vec<Entry>,
    pub warnings: Vec<String>,
}
pub struct Entry {
    pub profile: Profile,
    pub policy: Policy,
    pub jump: Option<String>,
    pub conflict: bool,
    pub selected: bool,
    pub use_key: bool,
    pub use_policy: bool,
}
impl Preview {
    pub fn changes(&self, book: &ProfileBook) -> Result<Change> {
        let selected: Vec<_> = self.entries.iter().filter(|e| e.selected).collect();
        ensure!(!selected.is_empty(), i18n::t("请勾选要导入的会话"));
        let mut network = book.network.clone();
        let mut changes = Vec::new();
        let mut ids = BTreeMap::new();
        for entry in &selected {
            let mut p = entry.profile.clone();
            if !entry.use_key {
                p.auth = Method::Password;
                p.key_path = None;
            }
            p.validate()?;
            if entry.use_policy && entry.policy != Policy::default() {
                network.sessions.insert(p.id, entry.policy);
            }
            ids.insert(p.name.to_ascii_lowercase(), p.id);
            changes.push(Change::Import(p));
        }
        for entry in selected {
            if let Some(alias) = &entry.jump {
                let id = ids
                    .get(&alias.to_ascii_lowercase())
                    .context(i18n::t("跳板必须一并选中，不能改为直连"))?;
                network.links.insert(
                    entry.profile.id,
                    Link {
                        jump: Some(*id),
                        proxy: None,
                    },
                );
            }
        }
        changes.push(Change::Network(Box::new(network)));
        Ok(Change::Batch(changes))
    }
}
type Values = BTreeMap<String, String>;
fn tokens(line: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut quoted = None;
    let mut value = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted.is_none() && c == '#' {
            break;
        }
        if matches!(c, '\'' | '"') && (quoted.is_none() || quoted == Some(c)) {
            quoted = if quoted.is_some() { None } else { Some(c) };
            continue;
        }
        if quoted.is_none()
            && (c.is_whitespace()
                || (c == '=' && out.len() <= 1 && (out.is_empty() || value.is_empty())))
        {
            if !value.is_empty() {
                out.push(std::mem::take(&mut value));
            }
        } else if c == '\\'
            && chars
                .peek()
                .is_some_and(|ch| matches!(ch, ' ' | '#' | '"' | '\''))
        {
            value.push(chars.next().unwrap());
        } else {
            value.push(c);
        }
    }
    ensure!(quoted.is_none(), i18n::t("引号未闭合"));
    if !value.is_empty() {
        out.push(value)
    }
    Ok(out)
}
fn identity(value: &str, home: &Path) -> Result<PathBuf> {
    ensure!(
        !value.contains(['%', '$', '\u{0}'])
            && !value.starts_with("\\\\")
            && !value.starts_with("//"),
        i18n::t("不支持变量或网络私钥路径")
    );
    let path = if let Some(rel) = value
        .strip_prefix("~/")
        .or_else(|| value.strip_prefix("~\\"))
    {
        home.join(rel)
    } else {
        PathBuf::from(value)
    };
    ensure!(
        path.is_absolute()
            && !path.to_string_lossy().starts_with("\\\\")
            && !path.to_string_lossy().starts_with("//"),
        i18n::t("仅可引用本机绝对私钥路径")
    );
    Ok(path)
}
fn parse_entry(
    alias: &str,
    values: &Values,
    home: &Path,
    user: &str,
) -> Result<(Profile, Policy, Option<String>)> {
    ensure!(
        !values.contains_key("proxycommand"),
        i18n::t("ProxyCommand 不受支持，已跳过以防误直连")
    );
    let address = values.get("hostname").map(String::as_str).unwrap_or(alias);
    let address = address
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .unwrap_or(address);
    let key_path = values
        .get("identityfile")
        .filter(|v| !v.eq_ignore_ascii_case("none"))
        .map(|v| identity(v, home))
        .transpose()?;
    let profile = Profile {
        id: ProfileId::new_v4(),
        name: alias.to_string(),
        group: "SSH Config".into(),
        host: address.into(),
        port: values
            .get("port")
            .map(|v| v.parse())
            .transpose()
            .context(i18n::t("端口无效"))?
            .unwrap_or(22),
        user: values.get("user").map_or(user, String::as_str).into(),
        auth: if key_path.is_some() {
            Method::Key
        } else {
            Method::Password
        },
        key_path,
    };
    profile.validate()?;
    let policy = Policy {
        timeout: values
            .get("connecttimeout")
            .map(|v| v.parse())
            .transpose()
            .context(i18n::t("连接超时无效"))?,
        keepalive: values
            .get("serveraliveinterval")
            .map(|v| v.parse())
            .transpose()
            .context(i18n::t("心跳间隔无效"))?,
        max_misses: values
            .get("serveralivecountmax")
            .map(|v| v.parse())
            .transpose()
            .context(i18n::t("心跳阈值无效"))?,
        ..Policy::default()
    };
    policy.validate()?;
    let jump = values
        .get("proxyjump")
        .filter(|v| !v.eq_ignore_ascii_case("none"))
        .cloned();
    Ok((profile, policy, jump))
}
pub fn load(path: &Path, book: &ProfileBook, home: &Path, user: &str) -> Result<Preview> {
    let mut raw = zeroize::Zeroizing::new(String::new());
    let file = std::fs::File::open(path).context(i18n::t("无法打开 SSH Config"))?;
    ensure!(file.metadata()?.is_file(), i18n::t("请选择普通文件"));
    file.take(1024 * 1024 + 1)
        .read_to_string(&mut raw)
        .context(i18n::t("请使用 UTF-8 SSH Config"))?;
    parse(&raw, book, home, user)
}
pub fn parse(raw: &str, book: &ProfileBook, home: &Path, user: &str) -> Result<Preview> {
    ensure!(raw.len() <= 1024 * 1024, i18n::t("SSH Config 超过 1 MiB"));
    let mut aliases = BTreeMap::<String, (String, Values)>::new();
    let mut globals = Vec::<(String, String)>::new();
    let mut defaults = true;
    let mut active = Vec::new();
    let mut warnings = Vec::new();
    let mut fields = 0;
    for (n, line) in raw.trim_start_matches('\u{feff}').lines().enumerate() {
        let line_no = n + 1;
        let mut fields_in_line = tokens(line)
            .with_context(|| i18n::fmt!("第 {line_no} 行", "Line {line_no}"))?
            .into_iter();
        let Some(directive) = fields_in_line.next() else {
            continue;
        };
        let keyword = directive.to_ascii_lowercase();
        if keyword == "host" || keyword == "match" {
            active.clear();
            defaults = false;
            if keyword == "match" {
                warnings.push(i18n::fmt!(
                    "第 {line_no} 行跳过 Match 块，未求值",
                    "Line {line_no} skipped Match block without evaluation"
                ));
                continue;
            }
            let patterns: Vec<_> = fields_in_line.collect();
            if patterns.iter().any(|v| v.starts_with('!')) {
                warnings.push(i18n::fmt!(
                    "第 {line_no} 行跳过带排除项的 Host 块",
                    "Line {line_no} skipped Host block with exclusions"
                ));
                continue;
            }
            for alias in patterns {
                if alias == "*" {
                    defaults = true;
                    continue;
                }
                if alias.contains(['?', '*', '[', ']', '%', '$'])
                    || alias.contains(char::is_control)
                {
                    warnings.push(i18n::fmt!(
                        "第 {line_no} 行跳过通配或动态别名",
                        "Line {line_no} skipped wildcard or dynamic alias"
                    ));
                    continue;
                }
                let key = alias.to_ascii_lowercase();
                if aliases.contains_key(&key) {
                    warnings.push(i18n::fmt!(
                        "第 {line_no} 行别名重复，保留各字段首次取值",
                        "Line {line_no} duplicate alias, first value per field retained"
                    ));
                } else {
                    ensure!(aliases.len() < 5000, i18n::t("一次最多预览 5000 个主机"));
                    fields += globals.iter().map(|(_, v)| v.len()).sum::<usize>();
                    ensure!(fields <= 4 * 1024 * 1024, i18n::t("展开的配置过大"));
                    aliases.insert(key.clone(), (alias, globals.iter().cloned().collect()));
                }
                active.push(key);
            }
            continue;
        }
        match keyword.as_str() {
            "hostname"
            | "port"
            | "user"
            | "identityfile"
            | "connecttimeout"
            | "serveraliveinterval"
            | "serveralivecountmax"
            | "proxyjump" => {}
            "proxycommand" => warnings.push(i18n::fmt!(
                "第 {line_no} 行忽略 ProxyCommand，不执行命令",
                "Line {line_no} ignored ProxyCommand. No command executed."
            )),
            _ => {
                let name =
                    if keyword.chars().all(|c| c.is_ascii_alphanumeric()) && keyword.len() < 40 {
                        directive.as_str()
                    } else {
                        i18n::t("未知指令")
                    };
                warnings.push(i18n::fmt!(
                    "第 {line_no} 行跳过 {name}",
                    "Line {line_no} skipped {name}"
                ));
                continue;
            }
        }
        let mut value = fields_in_line
            .next()
            .context(i18n::t("SSH Config 缺少参数"))?;
        if keyword == "proxycommand" {
            value.clear()
        } else if fields_in_line.next().is_some() {
            bail!(i18n::fmt!(
                "第 {line_no} 行包含多个值，请检查引号",
                "Line {line_no} multiple values. Check quotes."
            ))
        }
        ensure!(
            value.len() <= 4096,
            i18n::fmt!(
                "第 {line_no} 行参数过长",
                "Line {line_no} parameter too long"
            )
        );
        if defaults {
            if !globals.iter().any(|(k, _)| k == &keyword) {
                globals.push((keyword.clone(), value.clone()));
            }
            for (_, map) in aliases.values_mut() {
                if !map.contains_key(&keyword) {
                    fields += value.len();
                    ensure!(fields <= 4 * 1024 * 1024, i18n::t("展开的配置过大"));
                    map.insert(keyword.clone(), value.clone());
                }
            }
        } else {
            for alias in &active {
                let map = &mut aliases.get_mut(alias).unwrap().1;
                if !map.contains_key(&keyword) {
                    fields += value.len();
                    ensure!(fields <= 4 * 1024 * 1024, i18n::t("展开的配置过大"));
                    map.insert(keyword.clone(), value.clone());
                }
            }
        }
        ensure!(warnings.len() <= 4096, i18n::t("不支持的配置项过多"));
    }
    let mut entries = Vec::new();
    for (alias, values) in aliases.values() {
        match parse_entry(alias, values, home, user) {
            Ok((profile, policy, jump)) => {
                let conflict = book
                    .entries()
                    .iter()
                    .any(|p| p.name.eq_ignore_ascii_case(&profile.name));
                if conflict {
                    warnings.push(i18n::fmt!(
                        "{alias} 已存在，默认跳过。勾选后另建同名会话",
                        "{alias} already exists. Skipped by default. Select to create a duplicate."
                    ));
                }
                let use_key = profile.key_path.is_some();
                entries.push(Entry {
                    profile,
                    policy,
                    jump,
                    conflict,
                    selected: !conflict,
                    use_key,
                    use_policy: true,
                });
            }
            Err(e) => warnings.push(i18n::fmt!("跳过 {alias} · {e}", "Skipped {alias} · {e}")),
        }
    }
    let names: BTreeSet<_> = entries
        .iter()
        .map(|e| e.profile.name.to_ascii_lowercase())
        .collect();
    for e in &mut entries {
        if let Some(alias) = e.jump.as_ref()
            && !names.contains(&alias.to_ascii_lowercase())
        {
            e.selected = false;
            warnings.push(i18n::fmt!(
                "{} 的 ProxyJump 需要指向已列出的单一别名",
                "ProxyJump for {} must refer to a single listed alias",
                e.profile.name
            ));
        }
    }
    Ok(Preview { entries, warnings })
}
