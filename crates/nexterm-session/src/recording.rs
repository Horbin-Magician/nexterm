//! User-initiated terminal output recording. One bounded, non-blocking tap
//! after decoding and before display. Keystrokes and authentication never go
//! into this channel. Applications can of course echo what a user types.
use crate::{CancellationToken, Input, Session, profile::ProfileId};
use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    fs::{self, File},
    io::{AsyncReadExt, AsyncWriteExt},
    runtime::Handle,
    sync::{mpsc, watch},
};
use zeroize::Zeroizing;

const MAGIC: &[u8] = b"# Nexterm output v1\n";
#[derive(Clone)]
pub struct Options {
    pub directory: PathBuf,
    pub timestamp: bool,
    pub mib: u32,
    pub days: u32,
}
impl Options {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.directory.is_absolute()
                && self
                    .directory
                    .to_str()
                    .is_some_and(|p| !p.contains(char::is_control)),
            i18n::t("请输入本地日志绝对路径")
        );
        ensure!(
            (1..=1024).contains(&self.mib),
            i18n::t("单卷应为 1–1024 MiB")
        );
        ensure!(
            (1..=3650).contains(&self.days),
            i18n::t("保留天数应为 1–3650")
        );
        Ok(())
    }
}
#[derive(Clone, Default)]
pub struct Status {
    pub path: Option<PathBuf>,
    pub bytes: u64,
    pub error: Option<String>,
    pub closed: bool,
}
struct Gate {
    paused: AtomicBool,
    full: AtomicBool,
    stop: CancellationToken,
}
pub struct Log {
    gate: Arc<Gate>,
    pub status: watch::Receiver<Status>,
}
impl Log {
    pub fn pause(&self, pause: bool) {
        self.gate.paused.store(pause, Ordering::Release);
    }
    pub fn paused(&self) -> bool {
        self.gate.paused.load(Ordering::Acquire)
    }
    pub fn stop(&self) {
        self.gate.stop.cancel();
    }
    pub fn active(&self) -> bool {
        !self.gate.stop.is_cancelled() && !self.status.borrow().closed
    }
}
impl Drop for Log {
    fn drop(&mut self) {
        self.stop();
    }
}
type Chunk = Zeroizing<Vec<u8>>;
pub struct Sink {
    gate: Arc<Gate>,
    tx: mpsc::Sender<Chunk>,
}
impl Sink {
    pub(crate) fn feed(&self, bytes: &[u8]) -> bool {
        if self.gate.stop.is_cancelled() {
            return false;
        }
        if self.gate.paused.load(Ordering::Acquire) {
            return true;
        }
        for part in bytes.chunks(64 * 1024) {
            if self.tx.try_send(Zeroizing::new(part.to_vec())).is_err() {
                self.gate.full.store(true, Ordering::Release);
                self.gate.stop.cancel();
                return false;
            }
        }
        true
    }
}

impl Session {
    pub fn record(&self, handle: &Handle, config: Options) -> Result<Log> {
        config.validate()?;
        let (sink, log) = start(handle, config);
        self.send(Input::Log(sink))?;
        Ok(log)
    }
}
fn start(handle: &Handle, config: Options) -> (Sink, Log) {
    let gate = Arc::new(Gate {
        paused: AtomicBool::new(false),
        full: AtomicBool::new(false),
        stop: CancellationToken::new(),
    });
    let (tx, rx) = mpsc::channel(64);
    let (progress, status) = watch::channel(Status::default());
    let worker = gate.clone();
    handle.spawn(async move {
        let result = write(config, rx, &worker, &progress).await;
        progress.send_modify(|s| {
            s.closed = true;
            s.error = if worker.full.load(Ordering::Acquire) {
                Some(i18n::t("磁盘写入跟不上输出，日志已停止，尾部可能缺失").into())
            } else {
                result
                    .err()
                    .map(|e| i18n::fmt!("日志已停止。{e:#}", "Logging stopped. {e:#}"))
            };
        });
    });
    (
        Sink {
            gate: gate.clone(),
            tx,
        },
        Log { gate, status },
    )
}

async fn expire(root: &Path, days: u32) -> Result<()> {
    let mut entries = fs::read_dir(root).await?;
    let keep = Duration::from_secs(u64::from(days) * 86400);
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name();
        let Some(stem) = name
            .to_str()
            .and_then(|p| p.strip_prefix("nexterm-"))
            .and_then(|p| p.strip_suffix(".log"))
        else {
            continue;
        };
        if ProfileId::parse_str(stem).is_err() {
            continue;
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).await?;
        if !meta.is_file() || !meta.modified()?.elapsed().is_ok_and(|d| d >= keep) {
            continue;
        }
        let mut header = vec![0u8; MAGIC.len()];
        let mut f = File::open(&path).await?;
        if f.read_exact(&mut header).await.is_err() || header != MAGIC {
            continue;
        }
        drop(f);
        let current = fs::symlink_metadata(&path).await?;
        if current.is_file()
            && current.len() == meta.len()
            && current.modified()? == meta.modified()?
        {
            fs::remove_file(&path).await?;
        }
    }
    Ok(())
}
async fn open(root: &Path, progress: &watch::Sender<Status>) -> Result<File> {
    let path = root.join(format!("nexterm-{}.log", ProfileId::new_v4()));
    let mut opts = File::options();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    opts.mode(0o600);
    let mut f = opts.open(&path).await.context(i18n::t("无法创建日志"))?;
    f.write_all(MAGIC).await?;
    progress.send_modify(|s| s.path = Some(path));
    Ok(f)
}

#[derive(Default)]
struct Plain {
    line_start: bool,
    stamp: String,
    text: Zeroizing<String>,
}
impl Plain {
    fn push(&mut self, c: char) {
        if self.line_start {
            self.text.push_str(&self.stamp);
        }
        self.line_start = c == '\n';
        self.text.push(c);
    }
}
impl vte::Perform for Plain {
    fn print(&mut self, c: char) {
        if !c.is_control() {
            self.push(c)
        }
    }
    fn execute(&mut self, b: u8) {
        if matches!(b, b'\n' | b'\t') {
            self.push(b as char);
        }
    }
}
async fn write(
    config: Options,
    mut rx: mpsc::Receiver<Chunk>,
    gate: &Gate,
    progress: &watch::Sender<Status>,
) -> Result<()> {
    let folder = fs::canonicalize(&config.directory)
        .await
        .context(i18n::t("请先创建日志目录"))?;
    let root = folder.join("Nexterm-logs");
    match fs::create_dir(&root).await {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    ensure!(
        fs::canonicalize(&root).await? == root && fs::symlink_metadata(&root).await?.is_dir(),
        i18n::t("日志子目录无效")
    );
    expire(&root, config.days).await?;
    let mut file = open(&root, progress).await?;
    let mut parser = vte::Parser::new();
    let mut plain = Plain {
        line_start: true,
        ..Default::default()
    };
    let limit = config.mib as usize * 1024 * 1024;
    let mut size = MAGIC.len();
    let mut stopped = false;
    loop {
        let chunk = tokio::select! {
            biased;
            _=gate.stop.cancelled(),if !stopped=>{rx.close();stopped=true;continue;}
            value=rx.recv()=>match value{Some(v)=>v,None=>break}
        };
        if config.timestamp {
            let t = time::OffsetDateTime::now_utc();
            plain.stamp = format!(
                "[{} {:02}:{:02}:{:02} UTC] ",
                t.date(),
                t.hour(),
                t.minute(),
                t.second()
            );
        }
        parser.advance(&mut plain, &chunk);
        let mut rest = plain.text.as_str();
        while !rest.is_empty() {
            let n = rest.floor_char_boundary((limit - size).min(rest.len()));
            if n == 0 {
                file.sync_all().await?;
                file = open(&root, progress).await?;
                size = MAGIC.len();
                continue;
            }
            file.write_all(&rest.as_bytes()[..n]).await?;
            size += n;
            rest = &rest[n..];
        }
        progress.send_modify(|s| s.bytes = s.bytes.saturating_add(plain.text.len() as u64));
        plain.text = Zeroizing::default();
    }
    file.sync_all().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn pause_rotate_utf8_and_expire_only_private_logs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Nexterm-logs");
        std::fs::create_dir(&root).unwrap();
        let mut old = vec![];
        for bytes in [MAGIC, b"foreign"] {
            let p = root.join(format!("nexterm-{}.log", ProfileId::new_v4()));
            std::fs::write(&p, bytes).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&p)
                .unwrap()
                .set_modified(std::time::SystemTime::now() - Duration::from_secs(86400 * 5))
                .unwrap();
            old.push(p);
        }
        let (sink, mut log) = start(
            &Handle::current(),
            Options {
                directory: dir.path().to_owned(),
                days: 3,
                mib: 1,
                timestamp: true,
            },
        );
        log.pause(true);
        assert!(sink.feed(b"secret-ignored\n"));
        log.pause(false);
        assert!(sink.feed(b"\x1b]0;title-ignored\x07\x1b[36mhello\x1b[m\n"));
        let text = "甲".repeat(365_000);
        assert!(sink.feed(text.as_bytes()));
        log.stop();
        log.status.wait_for(|s| s.closed).await.unwrap();
        assert!(log.status.borrow().error.is_none());
        assert!(!old[0].exists() && old[1].exists());
        let mut lines = String::new();
        let mut files = 0;
        for f in std::fs::read_dir(&root).unwrap() {
            let p = f.unwrap().path();
            if p == old[1] {
                continue;
            }
            let data = std::fs::read_to_string(p).unwrap();
            assert!(data.len() <= 1024 * 1024);
            lines += &data;
            files += 1;
        }
        assert_eq!(files, 2);
        assert!(lines.contains(" UTC] hello"));
        assert!(!lines.contains("ignored"));
        assert_eq!(lines.matches('甲').count(), 365_000);
    }
}
