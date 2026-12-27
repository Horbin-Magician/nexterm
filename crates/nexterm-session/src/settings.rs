//! Metadata-only, versioned user preferences. Compare the original bytes
//! under a sibling lock before replacing a file shared by multiple windows.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
    sync::Arc,
};

use crate::{DEFAULT_HISTORY, Encoding, MAX_HISTORY, profile::Profile};

const MAX_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone)]
pub struct Store<T> {
    pub data: T,
    raw: Option<Arc<str>>,
}

impl<T: Default> Default for Store<T> {
    fn default() -> Self {
        Self {
            data: T::default(),
            raw: None,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document<T> {
    schema_version: u32,
    settings: T,
}

fn read(path: &Path) -> Result<Option<String>> {
    match fs::symlink_metadata(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
        Ok(meta) => ensure!(meta.is_file(), i18n::t("配置路径必须是普通文件")),
    }
    let mut raw = String::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_string(&mut raw)?;
    ensure!(raw.len() as u64 <= MAX_BYTES, i18n::t("配置文件超过 4 MiB"));
    Ok(Some(raw))
}

pub trait Settings: Default + Serialize + DeserializeOwned {
    const FILE: &'static str;
    fn validate(&self) -> Result<()>;
}

impl<T: Settings> Store<T> {
    pub fn load(dir: &Path) -> Result<Self> {
        let Some(raw) = read(&dir.join(T::FILE))? else {
            return Ok(Self::default());
        };
        let doc: Document<T> = toml::from_str(&raw).map_err(|_| {
            anyhow::anyhow!(i18n::fmt!(
                "{} 格式无效，已保留原件",
                "Invalid {} format. Original preserved.",
                T::FILE
            ))
        })?;
        ensure!(
            doc.schema_version == 1,
            i18n::fmt!("{} 版本不受支持", "Unsupported {} version", T::FILE)
        );
        doc.settings.validate()?;
        Ok(Self {
            data: doc.settings,
            raw: Some(raw.into()),
        })
    }

    pub fn save(&self, dir: &Path, data: T) -> Result<Self> {
        data.validate()?;
        let raw = toml::to_string_pretty(&Document {
            schema_version: 1,
            settings: &data,
        })
        .context(i18n::t("无法写入设置"))?;
        ensure!(raw.len() as u64 <= MAX_BYTES, i18n::t("配置文件超过 4 MiB"));
        fs::create_dir_all(dir)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(format!("{}.lock", T::FILE)))?;
        lock.try_lock().context(i18n::t("另一窗口正在保存设置"))?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(raw.as_bytes())?;
        temp.as_file().sync_all()?;
        let path = dir.join(T::FILE);
        ensure!(
            read(&path)?.as_deref() == self.raw.as_deref(),
            i18n::fmt!(
                "{} 已被其他窗口修改，请刷新后重试",
                "{} changed in another window. Refresh and retry.",
                T::FILE
            )
        );
        temp.persist(path)
            .context(i18n::t("保存失败，原设置已保留"))?;
        Ok(Self {
            data,
            raw: Some(raw.into()),
        })
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
    System,
    Custom,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Cursor {
    #[default]
    Terminal,
    Block,
    Beam,
    Underline,
}

/// None inherits. Explicit 0, false and an empty rule list are real overrides.
#[derive(Clone, Default, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Appearance {
    pub font: Option<String>,
    pub fallback: Option<String>,
    pub size: Option<u16>,
    pub height: Option<u16>,
    pub spacing: Option<i16>,
    pub cursor: Option<Cursor>,
    pub blink: Option<bool>,
    pub theme: Option<Theme>,
    pub foreground: Option<u32>,
    pub background: Option<u32>,
    pub history: Option<usize>,
    pub encoding: Option<Encoding>,
    pub highlights: Option<bool>,
    pub keywords: Option<Vec<String>>,
    /// Disabled entries belong to the same scope as their keyword list.
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub muted_keywords: std::collections::BTreeSet<String>,
}

impl Appearance {
    pub fn validate(&self) -> Result<()> {
        for name in [&self.font, &self.fallback].into_iter().flatten() {
            ensure!(
                name.len() <= 256 && !name.contains(char::is_control),
                i18n::t("字体名称无效")
            );
        }
        ensure!(
            (10..=40).contains(&self.size.unwrap_or(15)),
            i18n::t("字号范围为 10–40 px")
        );
        ensure!(
            (100..=220).contains(&self.height.unwrap_or(145)),
            i18n::t("行高范围为 100–220%")
        );
        ensure!(
            (-1..=10).contains(&self.spacing.unwrap_or(0)),
            i18n::t("字距范围为 −1–10 px")
        );
        ensure!(
            self.history.unwrap_or(DEFAULT_HISTORY) <= MAX_HISTORY,
            i18n::t("历史上限为 100000 行")
        );
        ensure!(
            self.foreground.unwrap_or(0) <= 0xffffff && self.background.unwrap_or(0) <= 0xffffff,
            i18n::t("请输入六位十六进制颜色")
        );
        ensure!(
            self.muted_keywords.iter().all(|word| self
                .keywords
                .as_ref()
                .is_some_and(|words| words.contains(word))),
            i18n::t("已停用的关键词不在当前列表中")
        );
        if let Some(words) = &self.keywords {
            ensure!(
                words.len() <= 24
                    && words.iter().all(|s| !s.trim().is_empty()
                        && s.len() <= 128
                        && !s.contains(char::is_control)),
                i18n::t("最多 24 个高亮词，每项 1–128 字节")
            );
        }
        Ok(())
    }

    pub fn active_keywords(&self) -> impl Iterator<Item = &String> {
        self.keywords
            .iter()
            .flatten()
            .filter(|word| !self.muted_keywords.contains(*word))
    }

    pub fn inherit(&mut self, parent: &Appearance) {
        if self.keywords.is_none() {
            self.muted_keywords.clone_from(&parent.muted_keywords);
        }
        macro_rules! fill {
            ($($key:ident),*) => {$(if self.$key.is_none() { self.$key = parent.$key.clone(); })*};
        }
        fill!(
            font, fallback, size, height, spacing, cursor, blink, theme, foreground, background,
            history, encoding, highlights, keywords
        );
    }

    pub fn terminal(&self) -> crate::TerminalOptions {
        crate::TerminalOptions {
            encoding: self.encoding.unwrap_or_default(),
            history: self.history.unwrap_or(DEFAULT_HISTORY),
        }
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub terminal: Appearance,
    pub groups: BTreeMap<String, Appearance>,
    pub sessions: BTreeMap<String, Appearance>,
}

impl Settings for Preferences {
    const FILE: &'static str = "preferences.toml";

    fn validate(&self) -> Result<()> {
        self.terminal.validate()?;
        for (path, style) in &self.groups {
            ensure!(
                !path.is_empty() && !path.contains(char::is_control),
                i18n::t("分组名称无效")
            );
            style.validate()?;
        }
        for (id, style) in &self.sessions {
            ensure!(id.parse::<uuid::Uuid>().is_ok(), i18n::t("会话标识无效"));
            style.validate()?;
        }
        Ok(())
    }
}

impl Preferences {
    pub fn resolve(&self, profile: &Profile) -> Appearance {
        let mut result = self
            .sessions
            .get(&profile.id.to_string())
            .cloned()
            .unwrap_or_default();
        let mut group = profile.group.as_str();
        while !group.is_empty() {
            if let Some(parent) = self.groups.get(group) {
                result.inherit(parent);
            }
            group = group.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
        }
        result.inherit(&self.terminal);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflicts_future_versions_and_invalid_values_keep_original_bytes() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::<Preferences>::load(d.path()).unwrap();
        let mut p = Preferences::default();
        p.terminal.size = Some(20);
        let saved = store.save(d.path(), p.clone()).unwrap();
        assert_eq!(Store::<Preferences>::load(d.path()).unwrap().data, p);
        assert!(store.save(d.path(), Preferences::default()).is_err());
        p.terminal.history = Some(MAX_HISTORY + 1);
        assert!(saved.save(d.path(), p).is_err());
        assert_eq!(
            Store::<Preferences>::load(d.path()).unwrap().data,
            saved.data
        );
        let path = d.path().join(Preferences::FILE);
        let newer = "schema_version = 9\n[settings]\n";
        fs::write(&path, newer).unwrap();
        assert!(Store::<Preferences>::load(d.path()).is_err());
        assert!(saved.save(d.path(), Preferences::default()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), newer);
    }

    #[test]
    fn disabled_keywords_follow_the_list_but_never_mask_a_local_override() {
        let global = Appearance {
            keywords: Some(vec!["slow".into(), "断开".into()]),
            muted_keywords: ["slow".to_owned()].into_iter().collect(),
            ..Default::default()
        };
        let d = tempfile::tempdir().unwrap();
        Store::<Preferences>::load(d.path())
            .unwrap()
            .save(
                d.path(),
                Preferences {
                    terminal: global.clone(),
                    ..Default::default()
                },
            )
            .unwrap();
        let mut inherited = Appearance::default();
        inherited.inherit(&Store::<Preferences>::load(d.path()).unwrap().data.terminal);
        assert_eq!(inherited, global);
        assert_eq!(inherited.active_keywords().collect::<Vec<_>>(), ["断开"]);
        let mut child = Appearance {
            keywords: Some(vec!["slow".into()]),
            ..Default::default()
        };
        child.inherit(&global);
        assert_eq!(child.active_keywords().collect::<Vec<_>>(), ["slow"]);
        child.muted_keywords.insert("orphan".into());
        assert!(child.validate().is_err());
    }

    #[test]
    fn nearest_ancestor_and_per_field_inheritance_keep_explicit_zero_and_false() {
        let id = uuid::Uuid::new_v4();
        let profile = Profile {
            id,
            group: "ops/eu/db".into(),
            name: "db".into(),
            host: "localhost".into(),
            port: 22,
            user: "demo".into(),
            auth: crate::profile::Method::Password,
            key_path: None,
        };
        let mut p = Preferences::default();
        p.terminal.size = Some(12);
        p.terminal.blink = Some(true);
        p.groups.insert(
            "ops".into(),
            Appearance {
                size: Some(14),
                history: Some(5000),
                ..Appearance::default()
            },
        );
        p.groups.insert(
            "ops/eu".into(),
            Appearance {
                size: Some(16),
                ..Appearance::default()
            },
        );
        p.sessions.insert(
            id.to_string(),
            Appearance {
                size: Some(18),
                history: Some(0),
                blink: Some(false),
                ..Appearance::default()
            },
        );
        let effective = p.resolve(&profile);
        assert_eq!(
            (effective.size, effective.blink, effective.history),
            (Some(18), Some(false), Some(0))
        );
        p.sessions.clear();
        assert_eq!(p.resolve(&profile).size, Some(16));
        p.groups.clear();
        assert_eq!(p.resolve(&profile).size, Some(12));
    }
}
