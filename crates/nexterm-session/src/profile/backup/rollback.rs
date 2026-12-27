//! Byte-exact rollback for this machine's own migration copies. Never accept
//! a caller-provided path as a profile book or execute any imported content.
use super::*;

#[derive(Clone)]
pub struct Rollback {
    name: String,
    book: ProfileBook,
}
fn generated(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".bak") else {
        return false;
    };
    let Some((kind, id)) = stem.split_once('-') else {
        return false;
    };
    matches!(
        kind,
        "profiles.v1" | "profiles.v2" | "profiles.v3" | "profiles.before"
    ) && ProfileId::parse_str(id).is_ok_and(|v| v.to_string() == id)
}
impl Rollback {
    /// Preserve the exact machine-local profile bytes before handing a
    /// verified package to the OS. No global credentials are copied.
    pub fn checkpoint(dir: &Path) -> Result<Option<String>> {
        fs::create_dir_all(dir)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("profiles.lock"))?;
        lock.try_lock()
            .context(i18n::t("另一窗口正在修改会话，请稍后重试"))?;
        let source = dir.join(FILENAME);
        let Some(contents) = read_file(&source)? else {
            return Ok(None);
        };
        let name = format!("profiles.before-{}.bak", ProfileId::new_v4());
        let mut file = NamedTempFile::new_in(dir)?;
        file.write_all(contents.as_bytes())?;
        file.as_file().sync_all()?;
        ensure!(
            read_file(&source)?.as_deref() == Some(contents.as_str()),
            i18n::t("会话文件已变化，请重新检查")
        );
        file.persist_noclobber(dir.join(&name))
            .context(i18n::t("无法备份当前配置，未打开安装包"))?;
        Ok(Some(name))
    }

    pub fn available(dir: &Path) -> Result<Vec<String>> {
        let mut found = Vec::new();
        for item in fs::read_dir(dir)? {
            let file = item?;
            if let Some(s) = file.file_name().to_str()
                && generated(s)
                && file.file_type()?.is_file()
            {
                found.push((file.metadata()?.modified()?, s.to_owned()));
            }
        }
        found.sort_unstable_by(|a, b| b.cmp(a));
        Ok(found.into_iter().map(|(_, name)| name).collect())
    }
    pub fn load(dir: &Path, name: &str) -> Result<Self> {
        ensure!(generated(name), i18n::t("只能从本机的会话备份回退"));
        let raw = read_file(&dir.join(name))?.context(i18n::t("回退文件不存在"))?;
        let book = ProfileBook::parse(raw)?;
        Ok(Self {
            name: name.to_owned(),
            book,
        })
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn version(&self) -> u32 {
        self.book.version
    }
    pub fn entries(&self) -> &[Profile] {
        self.book.entries()
    }
    pub fn commit(self, current: &ProfileBook, dir: &Path) -> Result<ProfileBook> {
        let backup = format!("profiles.before-{}.bak", ProfileId::new_v4());
        let raw = self
            .book
            .original
            .as_deref()
            .context(i18n::t("找不到备份数据"))?;
        current.replace(
            dir,
            raw,
            self.book.version,
            || {
                ensure!(
                    read_file(&dir.join(&self.name))?.as_deref() == Some(raw),
                    i18n::t("本机备份已变化，已取消回退")
                );
                Ok(())
            },
            Some(&backup),
        )?;
        Ok(self.book)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn upgrade_checkpoint_keeps_the_original_file_and_uses_an_exclusive_copy() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        assert_eq!(Rollback::checkpoint(dir).unwrap(), None);
        let text = include_bytes!("../../../../../tests/fixtures/profiles/v1.toml");
        fs::write(dir.join(FILENAME), text).unwrap();
        let name = Rollback::checkpoint(dir).unwrap().unwrap();
        assert_eq!(fs::read(dir.join(FILENAME)).unwrap(), text);
        assert_eq!(fs::read(dir.join(&name)).unwrap(), text);
        assert_eq!(Rollback::load(dir, &name).unwrap().version(), 1);
        assert_ne!(name, Rollback::checkpoint(dir).unwrap().unwrap());
    }
    #[test]
    fn only_recognize_generated_names() {
        assert!(generated(&format!(
            "profiles.v1-{}.bak",
            ProfileId::new_v4()
        )));
        for value in [
            "../profiles.v1-junk.bak",
            "profiles.toml",
            "profiles.before-no.bak",
            "other.bak",
        ] {
            assert!(!generated(value));
        }
    }
}
