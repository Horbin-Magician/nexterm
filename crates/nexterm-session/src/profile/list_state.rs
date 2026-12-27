//! Window preferences are separate from connection metadata. Never serialize
//! editor fields, credentials, tab contents, paths or a history of queries.
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::Path,
};
use tempfile::NamedTempFile;

const NAME: &str = "session-list.toml";
const LIMIT: u64 = 256 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListState {
    pub query: String,
    pub collapsed: BTreeSet<String>,
}

impl ListState {
    fn check(&self) -> Result<()> {
        ensure!(
            self.query.chars().count() <= 4096
                && !self.query.contains(char::is_control)
                && self.collapsed.iter().all(|g| !g.contains(char::is_control)),
            i18n::t("筛选状态无效")
        );
        Ok(())
    }
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join(NAME);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Ok(m) if m.is_file() && m.len() <= LIMIT => {}
            _ => bail!(i18n::t("无法读取筛选状态")),
        }
        let mut raw = String::new();
        File::open(path)?.take(LIMIT + 1).read_to_string(&mut raw)?;
        ensure!(raw.len() as u64 <= LIMIT, i18n::t("筛选状态过大"));
        let data: Self =
            toml::from_str(&raw).map_err(|_| anyhow::anyhow!(i18n::t("筛选状态无效")))?;
        data.check()?;
        Ok(data)
    }

    /// Advisory UI state must never overwrite changes made by another window.
    pub fn save(&self, dir: &Path, original: &Self) -> Result<()> {
        if self == original {
            return Ok(());
        }
        self.check()?;
        let raw = toml::to_string(self)?;
        ensure!(raw.len() as u64 <= LIMIT, i18n::t("筛选状态过大"));
        fs::create_dir_all(dir)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("session-list.lock"))?;
        lock.try_lock()?;
        ensure!(
            &Self::load(dir)? == original,
            i18n::t("筛选状态已在其他窗口更新")
        );
        let mut tmp = NamedTempFile::new_in(dir)?;
        tmp.write_all(raw.as_bytes())?;
        tmp.as_file().sync_all()?;
        tmp.persist(dir.join(NAME))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persists_one_filter_and_preserves_foreign_edits() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let dir = dir.path();
        let initial = ListState::load(dir)?;
        let current = ListState {
            query: "测试  web".into(),
            collapsed: ["开发环境".into(), String::new()].into(),
        };
        current.save(dir, &initial)?;
        assert_eq!(ListState::load(dir)?, current);
        let stale = ListState {
            query: "older".into(),
            ..Default::default()
        };
        assert!(stale.save(dir, &initial).is_err());
        assert_eq!(ListState::load(dir)?, current);
        assert!(!dir.join(super::super::FILENAME).exists());
        initial.save(dir, &current)?;
        assert!(!fs::read_to_string(dir.join(NAME))?.contains("web"));
        Ok(())
    }
    #[test]
    fn corrupt_preferences_are_never_overwritten() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(NAME);
        fs::write(&path, "foreign = 'untouched'")?;
        let state = ListState {
            query: "new".into(),
            ..Default::default()
        };
        assert!(ListState::load(dir.path()).is_err());
        assert!(state.save(dir.path(), &ListState::default()).is_err());
        assert_eq!(fs::read_to_string(path)?, "foreign = 'untouched'");
        Ok(())
    }
}
