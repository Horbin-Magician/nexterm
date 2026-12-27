use super::*;
use crate::{remote_child, validate_local_name};
use russh_sftp::{
    client::error::Error,
    protocol::{FileAttributes, OpenFlags, StatusCode},
};
use std::{
    collections::VecDeque,
    path::{Component, Path, PathBuf},
    time::UNIX_EPOCH,
};
use tokio::fs;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Location {
    Local(PathBuf),
    Remote(String),
}
impl Location {
    pub fn remote(&self) -> bool {
        matches!(self, Self::Remote(_))
    }
    pub fn display(&self) -> String {
        match self {
            Self::Local(p) => p.display().to_string(),
            Self::Remote(p) => p.clone(),
        }
    }
    pub fn name(&self) -> &str {
        match self {
            Self::Local(p) => p.file_name().and_then(|s| s.to_str()).unwrap_or(""),
            Self::Remote(p) => p.rsplit('/').next().unwrap_or(""),
        }
    }
    pub fn parent(&self) -> Option<Self> {
        match self {
            Self::Local(p) => p.parent().map(|v| Self::Local(v.to_owned())),
            Self::Remote(p) if p != "/" => p
                .rsplit_once('/')
                .map(|(v, _)| Self::Remote(if v.is_empty() { "/" } else { v }.to_owned())),
            _ => None,
        }
    }
    pub fn child(&self, name: &str) -> Result<Self> {
        match self {
            Self::Remote(p) => Ok(Self::Remote(remote_child(p, name)?)),
            Self::Local(p) => {
                validate_local_name(name)?;
                ensure!(name.len() <= 255, i18n::t("本地文件名过长"));
                Ok(Self::Local(p.join(name)))
            }
        }
    }
    pub(super) fn validate(&self) -> Result<()> {
        match self {
            Self::Remote(path) => ensure!(
                path.starts_with('/')
                    && !path.contains(char::is_control)
                    && !path.contains('\\')
                    && (path == "/" || path[1..].split('/').all(|s| !matches!(s, "" | "." | ".."))),
                i18n::t("远程路径需要规范绝对路径")
            ),
            Self::Local(path) => ensure!(
                path.is_absolute()
                    && path.to_str().is_some_and(|p| !p.contains(char::is_control))
                    && !path.components().any(|c| matches!(c, Component::ParentDir)),
                i18n::t("请选择有效的本地绝对路径")
            ),
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: Location,
    pub kind: EntryKind,
    pub size: Option<u64>,
    pub mtime: Option<u64>,
    pub mode: Option<u32>,
    pub owner: Option<(u32, u32)>,
}

impl Item {
    fn local(path: Location, meta: &std::fs::Metadata) -> Self {
        #[cfg(windows)]
        let special = {
            use std::os::windows::fs::MetadataExt;
            meta.file_attributes() & 0x400 != 0
        };
        #[cfg(not(windows))]
        let special = meta.is_symlink();
        let kind = if special {
            EntryKind::Other
        } else if meta.is_dir() {
            EntryKind::Folder
        } else if meta.is_file() {
            EntryKind::File
        } else {
            EntryKind::Other
        };
        #[cfg(unix)]
        let (mode, owner) = {
            use std::os::unix::fs::MetadataExt;
            (Some(meta.mode() & 0o7777), Some((meta.uid(), meta.gid())))
        };
        #[cfg(not(unix))]
        let (mode, owner) = (None, None);
        Self {
            path,
            kind,
            size: (kind == EntryKind::File).then_some(meta.len()),
            mtime: meta
                .modified()
                .ok()
                .and_then(|v| v.duration_since(UNIX_EPOCH).ok())
                .map(|v| v.as_secs()),
            mode,
            owner,
        }
    }
    fn remote(path: Location, meta: &FileAttributes) -> Self {
        let kind = if meta.is_symlink() {
            EntryKind::Other
        } else if meta.is_dir() {
            EntryKind::Folder
        } else if meta.is_regular() {
            EntryKind::File
        } else {
            EntryKind::Other
        };
        Self {
            path,
            kind,
            // Windows READDIR may report zero for a directory even when LSTAT
            // returns the directory index size. Neither value is file content.
            size: meta.size.filter(|_| kind == EntryKind::File),
            mtime: meta.mtime.map(u64::from),
            mode: meta.permissions.map(|m| m & 0o7777),
            owner: meta.uid.zip(meta.gid),
        }
    }
    pub fn hidden(&self) -> bool {
        self.path.name().starts_with('.')
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Name,
    Modified,
    Size,
    Kind,
}
#[derive(Clone, Debug)]
pub struct Listing {
    pub directory: Location,
    pub items: Vec<Item>,
    pub skipped: usize,
    pub recursive: bool,
}
impl Listing {
    pub fn filtered(&self, filter: &str, show_hidden: bool, sort: Sort, desc: bool) -> Vec<usize> {
        let query = filter.trim().to_lowercase();
        let mut rows: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, f)| {
                ((show_hidden || !f.hidden())
                    && (query.is_empty() || f.path.name().to_lowercase().contains(&query)))
                .then_some(i)
            })
            .collect();
        rows.sort_by(|&a, &b| {
            let (a, b) = (&self.items[a], &self.items[b]);
            let order = match sort {
                Sort::Name => a.path.name().cmp(b.path.name()),
                Sort::Modified => a.mtime.cmp(&b.mtime),
                Sort::Size => a.size.cmp(&b.size),
                Sort::Kind => a.kind.cmp(&b.kind),
            }
            .then_with(|| a.path.cmp(&b.path));
            (a.kind != EntryKind::Folder)
                .cmp(&(b.kind != EntryKind::Folder))
                .then(if desc { order.reverse() } else { order })
        });
        rows
    }
}
pub(super) fn uncertain(err: Error) -> anyhow::Error {
    if crate::transfer::definitive_status(&err) {
        err.into()
    } else {
        anyhow::Error::from(err).context(crate::FailureKind::Unconfirmed)
    }
}

impl Work<'_> {
    pub(super) async fn stat(&self, path: &Location) -> Result<Option<Item>> {
        path.validate()?;
        match path {
            Location::Local(p) => match fs::symlink_metadata(p).await {
                Ok(m) => Ok(Some(Item::local(path.clone(), &m))),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e.into()),
            },
            Location::Remote(p) => match self.sftp.symlink_metadata(p).await {
                Ok(m) => Ok(Some(Item::remote(path.clone(), &m))),
                Err(Error::Status(s)) if s.status_code == StatusCode::NoSuchFile => Ok(None),
                Err(e) => Err(e.into()),
            },
        }
    }
    pub(super) async fn directory(&self, input: Location) -> Result<Location> {
        let path = match input {
            Location::Remote(path) => {
                ensure!(
                    !path.contains(char::is_control),
                    i18n::t("路径包含控制字符")
                );
                let canonical = self
                    .sftp
                    .canonicalize(&path)
                    .await?
                    .into_string()
                    .map_err(|_| anyhow::anyhow!(i18n::t("远程路径不是 UTF-8")))?;
                Location::Remote(canonical)
            }
            Location::Local(path) => {
                ensure!(path.is_absolute(), i18n::t("请输入本地绝对路径"));
                Location::Local(fs::canonicalize(path).await?)
            }
        };
        ensure!(
            self.stat(&path)
                .await?
                .is_some_and(|m| m.kind == EntryKind::Folder),
            i18n::t("目录不可用")
        );
        Ok(path)
    }
    pub(super) async fn check_parent(&self, path: &Location) -> Result<()> {
        path.validate()?;
        ensure!(!path.name().is_empty(), i18n::t("不能修改根目录"));
        let parent = path.parent().context(i18n::t("缺少父目录"))?;
        let canonical = self.directory(parent.clone()).await?;
        ensure!(canonical == parent, i18n::t("父目录已被替换或重定向"));
        Ok(())
    }
    pub(super) async fn inspect(&self, item: &Item) -> Result<Item> {
        self.check_parent(&item.path).await?;
        ensure!(
            item.kind != EntryKind::Other,
            i18n::t("默认不操作链接或特殊文件")
        );
        let current = self
            .stat(&item.path)
            .await?
            .context(i18n::t("文件属性已变化，请刷新后重试"))?;
        self.check()?;
        Ok(current)
    }
    pub(super) async fn verify(&self, item: &Item) -> Result<()> {
        ensure!(
            self.inspect(item).await? == *item,
            i18n::t("文件属性已变化，请刷新后重试")
        );
        Ok(())
    }
    pub(super) async fn list(&self, root: Location) -> Result<Listing> {
        let directory = self.directory(root).await?;
        let mut items = Vec::new();
        let mut skipped = 0;
        match &directory {
            Location::Local(path) => {
                let mut stream = fs::read_dir(path).await?;
                while let Some(entry) = stream.next_entry().await? {
                    self.check()?;
                    ensure!(
                        items.len() < MAX_NODES,
                        i18n::t("目录超过 16384 项，请缩小范围")
                    );
                    let child = Location::Local(entry.path());
                    if child.validate().is_err() {
                        skipped += 1;
                        continue;
                    }
                    match fs::symlink_metadata(entry.path()).await {
                        Ok(meta) => items.push(Item::local(child, &meta)),
                        Err(_) => skipped += 1,
                    }
                }
            }
            Location::Remote(path) => {
                for entry in self.sftp.read_dir(path).await? {
                    self.check()?;
                    ensure!(
                        items.len() < MAX_NODES,
                        i18n::t("目录超过 16384 项，请缩小范围")
                    );
                    let Some(child) = entry
                        .file_name()
                        .into_string()
                        .ok()
                        .and_then(|name| directory.child(&name).ok())
                    else {
                        skipped += 1;
                        continue;
                    };
                    items.push(Item::remote(child, &entry.metadata()));
                }
            }
        }
        items.sort_by(|a, b| (a.kind, &a.path).cmp(&(b.kind, &b.path)));
        Ok(Listing {
            directory,
            items,
            skipped,
            recursive: false,
        })
    }
    pub(super) async fn search(&self, root: Location, query: String) -> Result<Listing> {
        let query = query.trim().to_lowercase();
        ensure!(!query.is_empty(), i18n::t("请填写搜索关键词"));
        let directory = self.directory(root).await?;
        let mut queue = VecDeque::from([(directory.clone(), 0)]);
        let mut items = Vec::new();
        let mut skipped = 0;
        let mut visited = 0;
        while let Some((dir, depth)) = queue.pop_front() {
            self.check()?;
            let Ok(children) = self.list(dir.clone()).await else {
                skipped += 1;
                continue;
            };
            if children.directory != dir {
                skipped += 1;
                continue;
            }
            visited += children.items.len();
            ensure!(
                visited <= MAX_NODES,
                i18n::t("搜索已达到 16384 项上限，请缩小范围")
            );
            skipped += children.skipped;
            for child in children.items {
                if child.kind == EntryKind::Folder {
                    if depth < MAX_DEPTH {
                        queue.push_back((child.path.clone(), depth + 1))
                    } else {
                        skipped += 1
                    }
                }
                if child.path.name().to_lowercase().contains(&query) {
                    items.push(child);
                }
            }
            self.progress.send_modify(|p| {
                p.items = visited;
                p.current = dir.display();
            });
        }
        self.check()?;
        Ok(Listing {
            directory,
            items,
            skipped,
            recursive: true,
        })
    }

    pub(super) async fn create(&self, path: &Location, folder: bool) -> Result<()> {
        crate::recovery::publish(async {
            self.check_parent(path).await?;
            ensure!(
                self.stat(path).await?.is_none(),
                i18n::t("已有同名项，未覆盖")
            );
            self.check()?;
            match path {
                Location::Local(p) if folder => fs::create_dir(p).await?,
                Location::Local(p) => {
                    fs::File::create_new(p).await?.sync_all().await?;
                }
                Location::Remote(p) if folder => {
                    self.sftp.create_dir(p).await.map_err(uncertain)?
                }
                Location::Remote(p) => {
                    let mut attrs = FileAttributes::empty();
                    attrs.permissions = Some(0o600);
                    self.sftp
                        .open_with_flags_and_attributes(
                            p,
                            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
                            attrs,
                        )
                        .await
                        .map_err(uncertain)?
                        .close()
                        .await
                        .context(crate::FailureKind::Unconfirmed)?;
                }
            }
            Ok(())
        })
        .await
    }
    pub(super) async fn rename(&self, item: &Item, name: &str) -> Result<Location> {
        crate::recovery::publish(async {
            self.verify(item).await?;
            let path = item
                .path
                .parent()
                .context(i18n::t("不可重命名根目录"))?
                .child(name)?;
            ensure!(
                self.stat(&path).await?.is_none(),
                i18n::t("已有同名项，未覆盖")
            );
            self.check()?;
            match (&item.path, &path) {
                (Location::Local(from), Location::Local(to)) => {
                    let from = from.clone();
                    let to = to.clone();
                    tokio::task::spawn_blocking(move || rename_local(&from, &to)).await??;
                }
                (Location::Remote(from), Location::Remote(to)) => {
                    self.sftp.rename(from, to).await.map_err(uncertain)?
                }
                _ => bail!(i18n::t("无法跨端重命名")),
            }
            Ok(path)
        })
        .await
    }
    pub(super) async fn delete(&self, item: &Item) -> Result<()> {
        crate::recovery::publish(async {
            self.verify(item).await?;
            let folder = item.kind == EntryKind::Folder;
            // Directories must be empty. Never run a recursive delete on a user's behalf.
            match &item.path {
                Location::Local(p) if folder => fs::remove_dir(p).await?,
                Location::Local(p) => fs::remove_file(p).await?,
                Location::Remote(p) if folder => {
                    self.sftp.remove_dir(p).await.map_err(uncertain)?
                }
                Location::Remote(p) => self.sftp.remove_file(p).await.map_err(uncertain)?,
            }
            Ok(())
        })
        .await
    }
    pub(super) async fn change_mode(&self, item: &Item, bits: u32) -> Result<()> {
        crate::recovery::publish(async {
            ensure!(bits <= 0o777, i18n::t("请输入 000–777 的八进制权限"));
            self.verify(item).await?;
            let Location::Remote(path) = &item.path else {
                bail!(i18n::t("chmod 仅支持远端条目"))
            };
            let mut attrs = FileAttributes::empty();
            attrs.permissions = Some(bits);
            self.sftp
                .set_metadata(path, attrs)
                .await
                .map_err(uncertain)?;
            ensure!(
                self.stat(&item.path)
                    .await?
                    .is_some_and(|m| m.mode == Some(bits)),
                i18n::t("服务器未应用指定权限，请刷新核对")
            );
            Ok(())
        })
        .await
    }
}

#[cfg(windows)]
fn rename_local(from: &Path, to: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let a = from
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    let b = to.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    // SAFETY: both validated, NUL-terminated UTF-16 paths outlive the call.
    // MoveFileW fails if another writer created the destination first.
    if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(a.as_ptr(), b.as_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}
#[cfg(unix)]
fn rename_local(from: &Path, to: &Path) -> Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?;
    Ok(())
}
