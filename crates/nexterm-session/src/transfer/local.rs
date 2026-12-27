//! Keep the original file handle so a replaced or redirected temporary
//! pathname is not knowingly published or removed. Runs on the blocking pool.
use std::{fs, io::ErrorKind, path::Path};

use anyhow::Result;
use same_file::Handle;
use tempfile::TempPath;

use crate::FailureKind;

pub(super) struct StagedFile {
    path: Option<TempPath>,
    original: Handle,
}

impl StagedFile {
    pub fn path(&self) -> &Path {
        self.path.as_ref().unwrap()
    }

    pub fn create(dir: &Path) -> Result<(fs::File, Self)> {
        let (file, mut path) = tempfile::Builder::new()
            .prefix(".nexterm-")
            .suffix(".part")
            .tempfile_in(dir)?
            .into_parts();
        let original = Handle::from_file(file.try_clone()?)?;
        // All removals, including on drop, first compare the file identity.
        path.disable_cleanup(true);
        Ok((
            file,
            Self {
                path: Some(path),
                original,
            },
        ))
    }

    pub(super) fn reopen(&self) -> Result<fs::File> {
        let path = self.path();
        anyhow::ensure!(self.owns(path), i18n::t("本地临时文件已被替换"));
        let file = fs::OpenOptions::new().read(true).write(true).open(path)?;
        anyhow::ensure!(
            Handle::from_file(file.try_clone()?)? == self.original,
            i18n::t("临时文件在打开时发生变化")
        );
        Ok(file)
    }
    fn owns(&self, path: &Path) -> bool {
        fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
            && Handle::from_path(path).is_ok_and(|handle| handle == self.original)
    }

    pub fn finish(self, target: &Path, prepared: Result<u64>) -> (Result<u64>, Option<String>) {
        let mut marker = None;
        let prepared = prepared.and_then(|bytes| {
            marker = Some(crate::recovery::Publication::begin()?);
            Ok(bytes)
        });
        let outcome = self.persist(target, prepared);
        if let Some(mark) = marker {
            mark.confirmed()
        }
        outcome
    }

    fn persist(mut self, target: &Path, prepared: Result<u64>) -> (Result<u64>, Option<String>) {
        let path = self.path.take().unwrap();
        if !self.owns(&path) {
            return (
                Err(anyhow::anyhow!(i18n::t(
                    "无法确认本地临时文件归属，已停止提交和清理"
                ))),
                Some(path.display().to_string()),
            );
        }
        let staging = path.to_path_buf();
        let (error, path) = match prepared {
            Err(error) => (error, path),
            Ok(bytes) => match path.persist_noclobber(target) {
                Ok(()) => {
                    // A successful hard-link fallback can still leave the
                    // staging link. Report it separately from publication.
                    let leftover = self.owns(&staging).then(|| staging.display().to_string());
                    return (Ok(bytes), leftover);
                }
                Err(e) => {
                    let error = if e.error.kind() == ErrorKind::AlreadyExists
                        || fs::symlink_metadata(target).is_ok()
                    {
                        anyhow::Error::new(FailureKind::Conflict)
                    } else {
                        anyhow::Error::new(e.error).context(i18n::t("本地另存失败"))
                    };
                    (error, e.path)
                }
            },
        };
        let name = path.display().to_string();
        let cleanup =
            !self.owns(&path) || path.close().is_err_and(|e| e.kind() != ErrorKind::NotFound);
        (Err(error), cleanup.then_some(name))
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        if let Some(path) = self.path.take()
            && self.owns(&path)
        {
            let _ = path.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partial_download_followed_by_disk_full_is_cleaned_without_publication() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let (mut file, stage) = StagedFile::create(dir.path()).unwrap();
        file.write_all(b"partial data").unwrap();
        drop(file);
        let target = dir.path().join("file");
        let error = std::io::Error::from(ErrorKind::StorageFull);
        let (result, cleanup) = stage.finish(&target, Err(error.into()));
        assert_eq!(
            result
                .unwrap_err()
                .downcast::<std::io::Error>()
                .unwrap()
                .kind(),
            ErrorKind::StorageFull
        );
        assert!(cleanup.is_none());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn never_publish_or_remove_a_replacement_at_the_same_path() {
        for publish in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (file, stage) = StagedFile::create(dir.path()).unwrap();
            let path = stage.path.as_ref().unwrap().to_path_buf();
            let target = dir.path().join("result");
            fs::rename(&path, dir.path().join("moved")).unwrap();
            fs::write(&path, b"other").unwrap();
            drop(file);
            if publish {
                let (result, warning) = stage.finish(&target, Ok(0));
                assert!(result.is_err() && warning.is_some());
            } else {
                drop(stage);
            }
            assert!(!target.exists());
            assert_eq!(fs::read(path).unwrap(), b"other");
        }
    }
}
