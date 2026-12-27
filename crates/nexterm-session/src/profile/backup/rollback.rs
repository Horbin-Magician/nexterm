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
        ensure!(generated(name), "只能从本机的会话备份回退");
        let raw = read_file(&dir.join(name))?.context("回退文件不存在")?;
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
        let raw = self.book.original.as_deref().context("找不到备份数据")?;
        current.replace(
            dir,
            raw,
            self.book.version,
            || {
                ensure!(
                    read_file(&dir.join(&self.name))?.as_deref() == Some(raw),
                    "本机备份已变化，已取消回退"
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
