//! Local PTYs never use the SSH, trust or file subsystems.
use anyhow::{Context, Result, bail, ensure};
use bytes::Bytes;
use nexterm_terminal::Terminal;
use portable_pty::{Child, CommandBuilder, PtySize};
use std::{
    io::{Read, Write},
    path::PathBuf,
    time::Duration,
};
use tokio::{
    sync::mpsc,
    task::spawn_blocking,
    time::{sleep, timeout},
};

use crate::{
    Event, Size, Worker,
    terminal_io::{Reader, TerminalIo, Writer},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalProgram {
    pub label: String,
    pub path: PathBuf,
    pub distribution: Option<String>,
}

impl LocalProgram {
    pub fn custom(path: PathBuf) -> Self {
        Self {
            label: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            path,
            distribution: None,
        }
    }

    /// Only enumerate installed programs. In particular, never launch the WSL
    /// stub to detect distributions: on some systems that offers installation.
    pub fn available() -> Vec<Self> {
        let mut list = Vec::new();
        let mut add = |label: &str, path: PathBuf, distribution: Option<String>| {
            if path.is_absolute() && path.is_file() {
                list.push(Self {
                    label: label.into(),
                    path,
                    distribution,
                });
            }
        };
        #[cfg(windows)]
        {
            let system = PathBuf::from(
                std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()),
            )
            .join("System32");
            if let Some(dir) = std::env::var_os("ProgramFiles") {
                add(
                    "PowerShell 7",
                    PathBuf::from(dir).join("PowerShell/7/pwsh.exe"),
                    None,
                );
            }
            add(
                "Windows PowerShell",
                system.join("WindowsPowerShell/v1.0/powershell.exe"),
                None,
            );
            add("CMD", system.join("cmd.exe"), None);
            if let Ok(key) = windows_registry::CURRENT_USER
                .open(r"Software\Microsoft\Windows\CurrentVersion\Lxss")
                && let Ok(subkeys) = key.keys()
            {
                for id in subkeys {
                    if let Ok(distro) = key.open(id).and_then(|k| k.get_string("DistributionName"))
                        && !distro.is_empty()
                        && !distro.starts_with('-')
                        && !distro.contains(char::is_control)
                    {
                        add(
                            &format!("WSL · {distro}"),
                            system.join("wsl.exe"),
                            Some(distro),
                        );
                    }
                }
            }
        }
        #[cfg(unix)]
        {
            add("zsh", PathBuf::from("/bin/zsh"), None);
            add("Bash", PathBuf::from("/bin/bash"), None);
            add(
                "Bash (Homebrew)",
                PathBuf::from("/opt/homebrew/bin/bash"),
                None,
            );
        }
        list
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalShell {
    pub program: LocalProgram,
    pub directory: Option<PathBuf>,
    pub clean_start: bool,
}

impl LocalShell {
    fn command(&self) -> Result<CommandBuilder> {
        let exe = &self.program.path;
        ensure!(
            exe.is_absolute() && exe.is_file(),
            i18n::t("程序不可用，请重新选择可执行文件的绝对路径")
        );
        #[cfg(windows)]
        ensure!(
            exe.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe")),
            i18n::t("请选择 .exe 程序")
        );
        let mut cmd = CommandBuilder::new(exe.as_os_str());
        if self.clean_start {
            let name = exe
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase();
            match name.as_str() {
                "cmd.exe" => cmd.arg("/D"),
                "pwsh.exe" | "powershell.exe" => cmd.args(["-NoProfile", "-NoLogo"]),
                "zsh" => cmd.arg("-f"),
                "bash" => cmd.args(["--noprofile", "--norc"]),
                _ => {}
            }
        }
        if let Some(distro) = &self.program.distribution {
            ensure!(
                LocalProgram::available().contains(&self.program),
                i18n::t("此 WSL 发行版不可用，请重新选择")
            );
            cmd.arg("--distribution");
            cmd.arg(distro);
        }
        if let Some(cwd) = &self.directory {
            ensure!(
                cwd.is_absolute() && cwd.is_dir(),
                i18n::t("启动目录不可用，请选择本机的绝对目录")
            );
            cmd.cwd(cwd);
        } else if let Some(dir) =
            std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        {
            let path = PathBuf::from(dir);
            if path.is_absolute() && path.is_dir() {
                cmd.cwd(path);
            }
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "Nexterm");
        Ok(cmd)
    }
}

pub(super) enum Command {
    Input(Vec<u8>),
    Resize(Size),
    Exit,
}

fn dimensions(size: Size) -> PtySize {
    PtySize {
        rows: size.rows(),
        cols: size.cols(),
        ..Default::default()
    }
}

struct Process(Box<dyn Child + Send + Sync>);

impl Process {
    async fn wait(&mut self) -> Result<()> {
        loop {
            if self.0.try_wait()?.is_some() {
                return Ok(());
            }
            sleep(Duration::from_millis(50)).await;
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

struct Running {
    process: Process,
    input: mpsc::Sender<Command>,
    output: mpsc::Receiver<Result<Bytes>>,
    read: tokio::task::JoinHandle<()>,
    write: tokio::task::JoinHandle<Result<()>>,
}

fn launch(shell: LocalShell, size: Size) -> Result<Running> {
    let cmd = shell.command()?;
    let pair = portable_pty::native_pty_system()
        .openpty(dimensions(size))
        .context(i18n::t("无法创建本地伪终端"))?;
    let master = pair.master;
    let mut reader = master.try_clone_reader()?;
    let mut writer = master.take_writer()?;
    let process = Process(
        pair.slave
            .spawn_command(cmd)
            .context(i18n::t("本地 Shell 启动失败，请检查程序和启动目录"))?,
    );
    drop(pair.slave);
    let (input, mut commands) = mpsc::channel(16);
    let (tx, output) = mpsc::channel(32);
    // Drain the console while the master is being released. ConPTY may
    // block in ClosePseudoConsole if its last output isn't consumed.
    let read = spawn_blocking(move || {
        let mut buf = vec![0u8; 32 * 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if !tx.is_closed() {
                        let _ = tx.blocking_send(Ok(Bytes::copy_from_slice(&buf[..n])));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::UnexpectedEof
                    ) =>
                {
                    break;
                }
                Err(e) => {
                    let _ = tx.blocking_send(Err(e.into()));
                    break;
                }
            }
        }
    });
    let write = spawn_blocking(move || {
        while let Some(command) = commands.blocking_recv() {
            match command {
                Command::Input(data) => {
                    writer.write_all(&data)?;
                    writer.flush()?;
                }
                Command::Resize(size) => master.resize(dimensions(size))?,
                Command::Exit => break,
            }
        }
        Ok(())
    });
    Ok(Running {
        process,
        input,
        output,
        read,
        write,
    })
}

pub(super) async fn run(shell: LocalShell, mut worker: Worker) -> Result<()> {
    drop(worker.files);
    drop(worker.browsing);
    let size = *worker.size.borrow_and_update();
    let Running {
        mut process,
        input,
        output,
        read,
        mut write,
    } = spawn_blocking(move || launch(shell, size)).await??;
    if worker.stop.is_cancelled() {
        return Ok(());
    }
    worker
        .events
        .send(Event::Ready)
        .await
        .map_err(|_| anyhow::anyhow!(i18n::t("窗口已关闭")))?;
    let io = TerminalIo {
        integration: worker.integration,
        encoding: crate::Encoding::Utf8,
        input: worker.input,
        sizes: worker.size,
        visible: worker.visible,
        frames: worker.frames,
        events: worker.events.clone(),
    };
    let mut terminal = Terminal::with_history(size, worker.terminal.history);
    let mut writer_done = false;
    let result = {
        let session = io.run(
            Reader::Local(output),
            Writer::Local(input.clone()),
            Vec::new(),
            &mut terminal,
        );
        tokio::pin!(session);
        tokio::select! {
            _=worker.stop.cancelled()=>Ok(()),
            done=&mut session=>done,
            done=&mut write=>{writer_done=true;done?},
            exited=process.wait()=>{
                exited?;
                // Release the master so that the reader reaches EOF even
                // on Windows, where the app owns the pseudo console.
                let _=input.try_send(Command::Exit);
                timeout(Duration::from_secs(2),&mut session).await.context(i18n::t("本地终端等待输出超时"))?
            },
        }
    };
    drop(input);
    let reap = spawn_blocking(move || drop(process));
    timeout(Duration::from_secs(4), async {
        reap.await?;
        if !writer_done {
            let write_result = write.await?;
            if !worker.stop.is_cancelled() {
                write_result?;
            }
        }
        read.await?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context(i18n::t("本地终端清理超时"))??;
    let _ = worker
        .events
        .send(Event::Scrollback(Box::new(terminal.into_scrollback())))
        .await;
    if result.is_ok() && !worker.stop.is_cancelled() {
        let _ = worker.events.send(Event::ShellExited).await;
    }
    if worker.stop.is_cancelled() {
        return Ok(());
    }
    if let Err(error) = result {
        bail!(i18n::fmt!(
            "本地终端已停止 · {error}",
            "Local terminal stopped · {error}"
        ))
    }
    Ok(())
}
