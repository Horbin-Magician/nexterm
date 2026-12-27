//! Portable *session metadata*. These types deliberately have no local key
//! path, vault, free-form note, trust store, launch command or runtime state.
//! Rebasing IDs keeps local layouts, recent history and launch actions from
//! acquiring a different target, including on a deliberate replacement.
mod envelope;
mod rollback;
#[cfg(test)]
mod tests;
pub use rollback::Rollback;

use super::*;
use crate::network::{Enrollment, Link, Policy};
use std::collections::HashMap;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: ProfileId,
    name: String,
    group: String,
    host: String,
    port: u16,
    user: String,
    method: Method,
    favorite: bool,
    pinned: bool,
    production: bool,
    tags: Vec<String>,
    order: Option<u32>,
    policy: Policy,
    link: Option<Link>,
}
impl Entry {
    fn profile(&self, id: ProfileId, name: String) -> Profile {
        Profile {
            id,
            name,
            group: self.group.clone(),
            host: self.host.clone(),
            port: self.port,
            user: self.user.clone(),
            auth: self.method,
            key_path: None,
        }
    }
    fn details(&self) -> Details {
        Details {
            production: self.production,
            favorite: self.favorite,
            pinned: self.pinned,
            tags: self.tags.clone(),
            notes: String::new(),
            order: self.order,
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Archive {
    version: u16,
    sessions: Vec<Entry>,
}
impl Archive {
    fn from_book(book: &ProfileBook) -> Self {
        let sessions = book
            .entries()
            .iter()
            .map(|p| {
                let info = book.details(p.id);
                Entry {
                    id: p.id,
                    name: p.name.clone(),
                    group: p.group.clone(),
                    host: p.host.clone(),
                    port: p.port,
                    user: p.user.clone(),
                    method: p.auth,
                    favorite: info.favorite,
                    pinned: info.pinned,
                    production: info.production,
                    tags: info.tags.clone(),
                    order: info.order,
                    policy: book.network.resolve(p),
                    link: book.network.links.get(&p.id).cloned(),
                }
            })
            .collect();
        Self {
            version: 1,
            sessions,
        }
    }
    fn validate(&self) -> Result<()> {
        ensure!(self.version == 1, i18n::t("会话备份版本不受支持"));
        ensure!(
            (1..=16384).contains(&self.sessions.len()),
            i18n::t("备份需要包含 1–16384 个会话")
        );
        let mut ids = HashSet::new();
        let mut profiles = Vec::new();
        let mut network = Network::default();
        for entry in &self.sessions {
            ensure!(ids.insert(entry.id), i18n::t("备份包含重复标识"));
            let p = entry.profile(entry.id, entry.name.clone());
            p.validate_bound(true)?;
            entry.details().validate()?;
            entry.policy.validate()?;
            if let Some(link) = &entry.link {
                network.links.insert(entry.id, link.clone());
            }
            profiles.push(p);
        }
        network.validate(&profiles)
    }
}

/// Export exactly the in-memory snapshot that was shown for approval.
pub fn export(book: &ProfileBook, destination: &Path, pass: &str) -> Result<()> {
    let archive = Archive::from_book(book);
    archive.validate()?;
    let data = Zeroizing::new(toml::to_string(&archive).context(i18n::t("无法编码备份"))?);
    envelope::write(destination, pass, data.as_bytes())
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Choice {
    Add,
    Skip,
    Rename,
    Replace,
}
impl Choice {
    pub fn label(self) -> &'static str {
        match self {
            Self::Add => i18n::t("新增"),
            Self::Skip => i18n::t("跳过"),
            Self::Rename => i18n::t("另存"),
            Self::Replace => i18n::t("覆盖"),
        }
    }
}
#[derive(Clone)]
pub struct Row {
    pub profile: Profile,
    pub production: bool,
    pub existing: Option<Profile>,
    pub conflict: bool,
    pub renamed: String,
    pub link: Option<Link>,
    pub choice: Choice,
}
impl Row {
    pub fn name(&self) -> &str {
        if self.choice == Choice::Rename {
            &self.renamed
        } else {
            &self.profile.name
        }
    }
    pub fn choices(&self) -> &'static [Choice] {
        use Choice::*;
        if !self.conflict {
            &[Add, Skip]
        } else if self.existing.is_some() {
            &[Skip, Rename, Replace]
        } else {
            &[Skip, Rename]
        }
    }
}
#[derive(Clone, Default, Debug)]
pub struct Counts {
    pub added: usize,
    pub skipped: usize,
    pub renamed: usize,
    pub replaced: usize,
}
impl Counts {
    pub fn summary(&self) -> String {
        i18n::fmt!(
            "新增 {}    另存 {}    覆盖 {}    跳过 {}",
            "Add {}    Save as {}    Replace {}    Skip {}",
            self.added,
            self.renamed,
            self.replaced,
            self.skipped
        )
    }
}
#[derive(Clone)]
pub struct Import {
    original: ProfileBook,
    entries: Vec<Entry>,
    rows: Vec<Row>,
}

fn label(group: &str, name: &str) -> (String, String) {
    (group.trim().to_lowercase(), name.trim().to_lowercase())
}

pub fn open(book: &ProfileBook, path: &Path, pass: &str) -> Result<Import> {
    let bytes = envelope::read(path, pass)?;
    let archive: Archive = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|s| toml::from_str(s).ok())
        .context(i18n::t("备份中的会话格式异常"))?;
    Import::new(book, archive)
}
impl Import {
    fn new(book: &ProfileBook, archive: Archive) -> Result<Self> {
        archive.validate()?;
        let mut existing = HashMap::<_, Vec<_>>::new();
        let mut names = HashSet::new();
        for p in book.entries() {
            let key = label(&p.group, &p.name);
            existing.entry(key.clone()).or_default().push(p);
            names.insert(key);
        }
        let mut reserved = names.clone();
        reserved.extend(archive.sessions.iter().map(|e| label(&e.group, &e.name)));
        let mut rows = vec![];
        let mut suffixes = HashMap::new();
        for e in &archive.sessions {
            let key = label(&e.group, &e.name);
            let homonyms = existing.get(&key).map_or(&[][..], Vec::as_slice);
            let same = book.get(e.id);
            let conflict = !names.insert(key.clone()) || same.is_some();
            // Multiple local names or different UUID/name collisions must
            // never cause a guessed replacement.
            let candidate = match (same, homonyms) {
                (Some(p), []) => Some(p),
                (None, [p]) => Some(*p),
                (Some(p), [other]) if p.id == other.id => Some(p),
                _ => None,
            };
            let mut renamed = e.name.clone();
            if conflict {
                let n = suffixes.entry(key).or_insert(2usize);
                loop {
                    renamed = format!("{} ({})", e.name, n);
                    *n += 1;
                    if reserved.insert(label(&e.group, &renamed)) {
                        break;
                    }
                }
            }
            rows.push(Row {
                profile: e.profile(e.id, e.name.clone()),
                production: e.production,
                existing: candidate.cloned(),
                conflict,
                renamed,
                link: e.link.clone(),
                choice: if !conflict {
                    Choice::Add
                } else if same.is_some() || !homonyms.is_empty() {
                    Choice::Skip
                } else {
                    Choice::Rename
                },
            });
        }
        Ok(Self {
            original: book.clone(),
            entries: archive.sessions,
            rows,
        })
    }
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }
    pub fn choice(&mut self, index: usize, choice: Choice) -> Result<()> {
        let r = self.rows.get_mut(index).context(i18n::t("该会话不存在"))?;
        ensure!(
            r.choices().contains(&choice),
            i18n::t("此项无法使用该冲突处理方式")
        );
        r.choice = choice;
        Ok(())
    }
    pub fn counts(&self) -> Counts {
        let mut c = Counts::default();
        for r in &self.rows {
            match r.choice {
                Choice::Add => c.added += 1,
                Choice::Replace => c.replaced += 1,
                Choice::Skip => c.skipped += 1,
                Choice::Rename => c.renamed += 1,
            }
        }
        c
    }
    pub fn review(&self) -> Result<Restoration> {
        let mut target = self.original.clone();
        let mut mapped = BTreeMap::new();
        let mut removed = HashSet::new();
        for r in &self.rows {
            if r.choice == Choice::Skip {
                continue;
            }
            if r.choice == Choice::Replace {
                let old = r.existing.as_ref().context(i18n::t("找不到要覆盖的会话"))?;
                ensure!(removed.insert(old.id), i18n::t("不能重复覆盖同一会话"));
            }
            mapped.insert(r.profile.id, ProfileId::new_v4());
        }
        ensure!(!mapped.is_empty(), i18n::t("所有会话均已跳过"));
        // Never redirect an unrelated local client's jump to a newly
        // imported host. The incoming package must be self-contained too.
        for (id, link) in &target.network.links {
            if !removed.contains(id) && link.jump.is_some_and(|j| removed.contains(&j)) {
                bail!(i18n::t("覆盖项仍是本机会话的跳板，请选择另存或先调整依赖"));
            }
        }
        for id in &removed {
            target.network.remove(*id);
            target.details.remove(id);
        }
        target.profiles.retain(|p| !removed.contains(&p.id));
        let mut reserved: HashSet<_> = target
            .profiles
            .iter()
            .map(|p| label(&p.group, &p.name))
            .collect();
        for (row, item) in self.rows.iter().zip(&self.entries) {
            if row.choice == Choice::Skip {
                continue;
            }
            ensure!(
                reserved.insert(label(&item.group, row.name())),
                i18n::t("目标名称重复，请调整冲突选择")
            );
            let id = mapped[&item.id];
            target
                .profiles
                .push(item.profile(id, row.name().to_owned()));
            let details = item.details();
            if details != Details::default() {
                target.details.insert(id, details);
            }
            target.network.sessions.insert(id, item.policy);
            target
                .network
                .imports
                .insert(id, Enrollment { pending: true });
            if let Some(mut link) = item.link.clone() {
                if let Some(old) = link.jump {
                    link.jump = Some(*mapped.get(&old).with_context(|| {
                        i18n::fmt!("「{}」依赖的跳板已跳过，请同时导入或另存跳板", "A jump required by “{}” was skipped. Include it or save it separately.", item.name)
                    })?);
                }
                target.network.links.insert(id, link);
            }
        }
        target.network.validate(&target.profiles)?;
        Ok(Restoration {
            backup: self
                .original
                .original
                .is_some()
                .then(|| format!("profiles.before-{}.bak", ProfileId::new_v4())),
            original: self.original.clone(),
            target,
            counts: self.counts(),
        })
    }
}

/// No files or credentials are touched until this reviewed object is consumed.
pub struct Restoration {
    backup: Option<String>,
    pub counts: Counts,
    original: ProfileBook,
    target: ProfileBook,
}
impl Restoration {
    pub fn local_copy(&self) -> Option<&str> {
        self.backup.as_deref()
    }
    pub fn commit(self, directory: &Path) -> Result<ProfileBook> {
        self.original
            .publish(directory, self.target, || Ok(()), self.backup.as_deref())
    }
}
