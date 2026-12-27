//! A process holds an exclusive lock on one one-byte marker. A publication
//! that has no definitive acknowledgement is *never replayed*. Only a bit
//! survives the process, never a hostname, filename, payload or instruction.
mod diagnostics;
#[cfg(test)]
mod tests;
use anyhow::{Context as _, Result, ensure};
pub use diagnostics::{Code, Preview, export, preview, record};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};
use uuid::Uuid;

static CURRENT: OnceLock<Option<Journal>> = OnceLock::new();

const RUNNING: u8 = b'R';
const WRITING: u8 = b'W';
const CHECK: u8 = b'?';
const CLOSED: u8 = b'X';

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct History {
    pub crashes: usize,
    pub unconfirmed: usize,
    pub unavailable: bool,
}
impl History {
    pub fn interrupted(self) -> bool {
        self.crashes > 0 || self.unconfirmed > 0
    }
}

struct Marker {
    path: PathBuf,
    file: File,
    flag: u8,
}
impl Marker {
    fn put(&mut self, next: u8) -> Result<()> {
        if self.flag != next {
            self.file.rewind()?;
            self.file.write_all(&[next])?;
            self.file.sync_data()?;
            self.flag = next;
        }
        Ok(())
    }
    fn retire(&mut self) -> Result<()> {
        use same_file::Handle;
        ensure!(
            !self.path.is_symlink()
                && Handle::from_file(self.file.try_clone()?)? == Handle::from_path(&self.path)?,
            i18n::t("启动标记已变化")
        );
        self.put(CLOSED)?;
        fs::remove_file(&self.path).context(i18n::t("无法清理启动标记"))
    }
}
struct State {
    marker: Marker,
    pending: u64,
    stopping: bool,
}
struct Journal {
    state: Mutex<State>,
    previous: Mutex<Vec<Marker>>,
}

fn generated(path: &Path) -> bool {
    let Some(s) = path
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("v1-"))
        .and_then(|s| s.strip_suffix(".run"))
    else {
        return false;
    };
    Uuid::parse_str(s).is_ok_and(|u| u.to_string() == s)
}

impl Journal {
    fn open(root: &Path) -> Result<Self> {
        let dir = root.join("runs");
        fs::create_dir_all(&dir)?;
        ensure!(!dir.is_symlink(), i18n::t("启动标记目录不允许使用符号链接"));
        // Serialize create + lock, even when several clients launch at once.
        let path = dir.join("startup.lock");
        ensure!(!path.is_symlink(), i18n::t("启动锁不是普通文件"));
        let gate = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        let until = std::time::Instant::now() + std::time::Duration::from_millis(500);
        loop {
            match gate.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < until => {
                    std::thread::sleep(std::time::Duration::from_millis(5))
                }
                Err(e) => return Err(e.into()),
            }
        }
        let mut previous = Vec::new();
        for item in fs::read_dir(&dir)? {
            let item = item?;
            let path = item.path();
            if !generated(&path) || !item.file_type()?.is_file() || item.metadata()?.len() > 1 {
                continue;
            }
            let mut file = match OpenOptions::new().read(true).write(true).open(&path) {
                Ok(file) => file,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            match file.try_lock() {
                Err(std::fs::TryLockError::WouldBlock) => continue,
                Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
                Ok(()) => {}
            }
            // A malformed/truncated file is conservatively treated as an interrupted write.
            let mut flag = [WRITING];
            if file.read(&mut flag)? == 0 || !matches!(flag[0], RUNNING | WRITING | CHECK | CLOSED)
            {
                flag[0] = WRITING;
            }
            let mut old = Marker {
                file,
                path,
                flag: flag[0],
            };
            if old.flag == CLOSED {
                let _ = old.retire();
            } else {
                previous.push(old);
                if previous.len() == 256 {
                    break;
                }
            }
        }
        let path = dir.join(format!("v1-{}.run", Uuid::new_v4()));
        let file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)?;
        file.try_lock()?;
        let mut marker = Marker {
            path,
            file,
            flag: 0,
        };
        marker.put(RUNNING)?;
        Ok(Self {
            state: Mutex::new(State {
                marker,
                pending: 0,
                stopping: false,
            }),
            previous: Mutex::new(previous),
        })
    }
    fn history(&self) -> History {
        let previous = self.previous.lock().unwrap_or_else(|e| e.into_inner());
        History {
            crashes: previous.iter().filter(|m| m.flag != CHECK).count(),
            unconfirmed: previous.iter().filter(|m| m.flag != RUNNING).count(),
            unavailable: false,
        }
    }
    fn acknowledge(&self) -> Result<()> {
        let mut previous = self.previous.lock().unwrap_or_else(|e| e.into_inner());
        while let Some(old) = previous.last_mut() {
            old.retire()?;
            previous.pop();
        }
        Ok(())
    }
    fn begin(&self) -> Result<()> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(!state.stopping, i18n::t("应用正在退出"));
        state
            .marker
            .put(WRITING)
            .context(i18n::t("无法保存待核对标记，未提交文件"))?;
        state.pending += 1;
        Ok(())
    }
    fn end(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.stopping {
            return;
        }
        state.pending -= 1;
        if state.pending == 0 && state.marker.put(RUNNING).is_err() {
            record(Code::MarkerFailure);
        }
    }
    fn stop(&self) -> Result<()> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.stopping {
            return Ok(());
        }
        state.stopping = true;
        if state.pending == 0 {
            state.marker.retire()
        } else {
            state.marker.put(CHECK)
        }
    }
}

/// Executables opt in before opening the first window. Standalone library
/// clients and isolated protocol tests never touch a real configuration root.
pub fn initialize(dir: &Path) {
    CURRENT.get_or_init(|| Journal::open(dir).ok());
    record(Code::Startup);
    let previous = history();
    if previous.interrupted() {
        record(Code::Interrupted)
    }
    if previous.unavailable {
        record(Code::MarkerFailure)
    }
}

pub fn history() -> History {
    match CURRENT.get() {
        Some(Some(j)) => j.history(),
        Some(None) => History {
            unavailable: true,
            ..Default::default()
        },
        None => History::default(),
    }
}

pub fn acknowledge() -> Result<()> {
    if let Some(Some(j)) = CURRENT.get() {
        j.acknowledge()?;
        record(Code::Reviewed);
    }
    Ok(())
}

pub fn shutdown() {
    if let Some(Some(j)) = CURRENT.get() {
        let _ = j.stop();
    }
}

#[must_use]
pub(crate) struct Publication(Option<&'static Journal>);
impl Publication {
    pub(crate) fn begin() -> Result<Self> {
        let Some(current) = CURRENT.get() else {
            return Ok(Self(None));
        };
        let j = current
            .as_ref()
            .context(i18n::t("无法记录文件提交，请检查本机配置目录权限"))?;
        j.begin()?;
        Ok(Self(Some(j)))
    }
    // Dropping a future during a request cannot demonstrate its outcome.
    // Only an explicit completion clears the pending bit.
    pub(crate) fn confirmed(self) {
        if let Some(j) = self.0 {
            j.end();
        }
    }
}

pub(crate) async fn publish<T>(operation: impl Future<Output = Result<T>>) -> Result<T> {
    if CURRENT.get().is_none() {
        return operation.await;
    }
    let mark = tokio::task::spawn_blocking(Publication::begin).await??;
    let result = operation.await;
    if result.as_ref().is_err_and(|e| {
        e.downcast_ref::<crate::FailureKind>() == Some(&crate::FailureKind::Unconfirmed)
    }) {
        record(Code::Unconfirmed);
    } else {
        // A bookkeeping failure must never misreport an acknowledged file.
        if tokio::task::spawn_blocking(move || mark.confirmed())
            .await
            .is_err()
        {
            record(Code::MarkerFailure);
        }
    }
    result
}
