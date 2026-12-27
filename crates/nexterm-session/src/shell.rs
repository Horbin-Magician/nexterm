//! Opt-in shell messages. Each installation has a fresh routing id, never
//! shared between connections. This prevents stale/cross-pane updates, not
//! spoofing by a process with access to the same PTY. Signals are data only.
use crate::{Input, Mode, Session, clean_paste};
use anyhow::{Result, ensure};
use std::time::{Duration, Instant};
use tokio::sync::{oneshot, watch};
use uuid::Uuid;
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    Bash,
    Zsh,
}
impl Shell {
    pub fn label(self) -> &'static str {
        match self {
            Self::Bash => "Bash 5.1+",
            Self::Zsh => "zsh",
        }
    }
}

pub fn quote(value: &str) -> Result<String> {
    ensure!(
        !value.contains(char::is_control),
        i18n::t("参数不能包含控制字符")
    );
    Ok(format!("'{}'", value.replace('\'', "'\\''")))
}
pub fn change_directory(path: &str) -> Result<String> {
    ensure!(valid_path(path), i18n::t("仅接受规范远程绝对路径"));
    Ok(format!("builtin cd -- {}", quote(path)?))
}
fn valid_path(p: &str) -> bool {
    p.starts_with('/')
        && !p.contains(['\\', '\u{fffd}'])
        && !p.contains(char::is_control)
        && (p == "/"
            || p[1..]
                .split('/')
                .all(|name| !matches!(name, "" | "." | "..")))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installation {
    pub shell: Shell,
    id: Uuid,
}
impl Installation {
    pub fn new(shell: Shell) -> Self {
        Self {
            shell,
            id: Uuid::new_v4(),
        }
    }
    pub fn command(&self) -> String {
        // The prompt hook reports only status and cwd. Never capture the command,
        // the line editor buffer, environment, or shell history.
        let after = r#"__nx_after() { local s=$?; builtin printf '\033]133;D;%s;aid=__NX_ID__\007' "$s"; if [[ $PWD != *[[:cntrl:]]* ]]; then builtin printf '\033]7;file://nexterm-__NX_ID__%s\007' "$PWD"; fi; return __NX_RETURN__; }"#;
        let hook = match self.shell {
            Shell::Bash => {
                r#"if [[ -n $BASH_VERSION ]] && (( BASH_VERSINFO[0] > 5 || (BASH_VERSINFO[0] == 5 && BASH_VERSINFO[1] >= 1) )); then if [[ -z ${__nx_installed+set} ]]; then __nx_ps0=${PS0-}; __nx_prompts=("${PROMPT_COMMAND[@]}"); __nx_installed=1; fi; AFTER; PS0='\e]133;C;aid=__NX_ID__\a'"$__nx_ps0"; PROMPT_COMMAND=(__nx_after "${__nx_prompts[@]}"); else builtin printf '%s\n' 'Nexterm needs Bash 5.1+'; fi"#
            }
            Shell::Zsh => {
                r#"if [[ -n $ZSH_VERSION ]]; then autoload -Uz add-zsh-hook; __nx_before() { builtin printf '\033]133;C;aid=__NX_ID__\007'; }; AFTER; add-zsh-hook preexec __nx_before; add-zsh-hook precmd __nx_after; else builtin printf '%s\n' 'Nexterm needs zsh'; fi"#
            }
        };
        // Existing Bash PROMPT_COMMAND entries expect the user's $? value.
        // A nonzero zsh hook instead stops subsequent hooks.
        hook.replace("AFTER", after)
            .replace(
                "__NX_RETURN__",
                if self.shell == Shell::Bash {
                    r#""$s""#
                } else {
                    "0"
                },
            )
            .replace("__NX_ID__", &self.id.simple().to_string())
    }
    pub fn remove(&self) -> &'static str {
        match self.shell {
            Shell::Bash => {
                r#"if [[ -n $BASH_VERSION && -n ${__nx_installed+set} ]]; then PS0=$__nx_ps0; PROMPT_COMMAND=("${__nx_prompts[@]}"); unset __nx_ps0 __nx_prompts __nx_installed; unset -f __nx_after; fi"#
            }
            Shell::Zsh => {
                r#"if [[ -n $ZSH_VERSION ]]; then add-zsh-hook -d preexec __nx_before; add-zsh-hook -d precmd __nx_after; unfunction __nx_before __nx_after; fi"#
            }
        }
    }
}
#[derive(Clone, Debug)]
pub struct Completion {
    pub number: u64,
    pub elapsed: Duration,
    pub exit: u8,
}
#[derive(Clone, Debug)]
pub struct Signal {
    pub source: Installation,
    pub sequence: u64,
    pub directory: Option<String>,
    pub running: bool,
    pub last: Option<Completion>,
}
pub(crate) struct Observer {
    state: Signal,
    started: Option<Instant>,
    next: u64,
    command: String,
    result: String,
    cwd: String,
    buffer: Vec<u8>,
    phase: u8,
}
impl Observer {
    pub fn new(source: Installation) -> Self {
        let id = source.id.simple();
        Self {
            command: format!("133;C;aid={id}"),
            result: format!(";aid={id}"),
            cwd: format!("7;file://nexterm-{id}"),
            state: Signal {
                source,
                sequence: 0,
                directory: None,
                running: false,
                last: None,
            },
            started: None,
            next: 0,
            buffer: vec![],
            phase: 0,
        }
    }
    fn finish(&mut self) {
        let Ok(text) = std::str::from_utf8(&self.buffer) else {
            return;
        };
        if let Some(p) = text.strip_prefix(&self.cwd) {
            if !valid_path(p) {
                return;
            }
            self.state.directory = Some(p.to_owned());
        } else if text == self.command {
            self.next += 1;
            self.started = Some(Instant::now());
            self.state.running = true;
        } else if let Some(code) = text
            .strip_prefix("133;D;")
            .and_then(|v| v.strip_suffix(&self.result))
        {
            let Some(start) = self.started.take() else {
                return;
            };
            self.state.running = false;
            self.state.last = code.parse::<u8>().ok().map(|exit| Completion {
                number: self.next,
                exit,
                elapsed: start.elapsed(),
            });
        } else {
            return;
        }
        self.state.sequence += 1;
    }
    pub(crate) fn feed(&mut self, data: &[u8], updates: &watch::Sender<Option<Signal>>) {
        let old = self.state.sequence;
        for &b in data {
            match (self.phase, b) {
                (2, 7) | (3, b'\\') => {
                    self.finish();
                    self.phase = 0;
                }
                (2, 27) => self.phase = 3,
                (_, 27) => self.phase = 1,
                (1 | 3, b']') => {
                    self.phase = 2;
                    self.buffer.clear();
                }
                (2, 32..=255) if self.buffer.len() < 8192 => self.buffer.push(b),
                _ => self.phase = 0,
            }
        }
        if old != self.state.sequence {
            updates.send_replace(Some(self.state.clone()));
        }
    }
}

/// Commands from a tool must pass the live PTY mode check as a single unit.
pub struct Submission {
    text: Zeroizing<String>,
    expected: Mode,
    execute: bool,
    pub(crate) change: Option<Option<Installation>>,
    pub(crate) accepted: oneshot::Sender<Result<()>>,
}
impl Submission {
    pub(crate) fn encode(&self, current: Mode, encoding: crate::Encoding) -> Result<Vec<u8>> {
        ensure!(
            current.same_paste_mode(self.expected) && !current.alternate,
            i18n::t("终端模式已变化，请重新核对")
        );
        ensure!(
            current.bracketed_paste || !self.text.contains(['\n', '\t']),
            i18n::t("终端未启用括号粘贴，禁止提交多行或制表符")
        );
        let mut bytes = Zeroizing::new(current.paste(&self.text));
        if self.execute {
            bytes.push(b'\r');
        }
        encoding
            .encode(std::str::from_utf8(&bytes)?)
            .ok_or_else(|| anyhow::anyhow!(i18n::t("当前编码无法表示命令")))
    }
}
impl Session {
    pub fn submit(
        &self,
        text: Zeroizing<String>,
        expected: Mode,
        execute: bool,
    ) -> Result<oneshot::Receiver<Result<()>>> {
        self.enqueue(text, expected, execute, None)
    }
    pub fn integrate(
        &self,
        installation: &Installation,
        expected: Mode,
        enable: bool,
    ) -> Result<oneshot::Receiver<Result<()>>> {
        let text = if enable {
            installation.command()
        } else {
            installation.remove().to_owned()
        };
        self.enqueue(
            Zeroizing::new(text),
            expected,
            true,
            Some(enable.then(|| installation.clone())),
        )
    }
    fn enqueue(
        &self,
        text: Zeroizing<String>,
        expected: Mode,
        execute: bool,
        change: Option<Option<Installation>>,
    ) -> Result<oneshot::Receiver<Result<()>>> {
        ensure!(
            !self.stop.is_cancelled() && !expected.alternate,
            i18n::t("终端不可用或正在全屏程序中")
        );
        ensure!(
            !text.is_empty() && text.len() <= 64 * 1024 && clean_paste(&text) == *text,
            i18n::t("请检查命令长度或控制字符")
        );
        let (accepted, reply) = oneshot::channel();
        self.send(Input::Submit(Submission {
            text,
            expected,
            execute,
            change,
            accepted,
        }))?;
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shell_paths_never_become_arguments_or_commands() {
        assert_eq!(
            change_directory("/a ' b/$foo;rm").unwrap(),
            r#"builtin cd -- '/a '\'' b/$foo;rm'"#
        );
        for path in [
            "relative",
            "//server",
            "/../logs",
            "/line\nnext",
            "/a\\b",
            "/a/./b",
        ] {
            assert!(change_directory(path).is_err());
        }
        let bash = Installation::new(Shell::Bash);
        assert!(bash.command().contains("PROMPT_COMMAND[@]"));
    }
    #[test]
    fn routing_fragmented_osc_and_incomplete_markers() {
        let inst = Installation::new(Shell::Zsh);
        let key = inst.id.simple().to_string();
        let mut reader = Observer::new(inst);
        let (tx, rx) = watch::channel(None);
        reader.feed(b"\x1b]7;file://nexterm-unknown/path\x07", &tx);
        assert!(rx.borrow().is_none());
        let data = format!(
            "\x1b]7;file://nexterm-{key}/中文 a'\x1b\\\x1b]133;C;aid={key}\x07\x1b]133;D;42;aid=other\x07"
        );
        for b in data.bytes() {
            reader.feed(&[b], &tx);
        }
        let state = rx.borrow().clone().unwrap();
        assert_eq!(state.directory.as_deref(), Some("/中文 a'"));
        assert!(state.running && state.last.is_none());
        let data = format!("\x1b]133;D;42;aid={key}\x07\x1b]7;file://nexterm-{key}/a/../b\x07");
        reader.feed(data.as_bytes(), &tx);
        let state = rx.borrow().clone().unwrap();
        assert_eq!(state.sequence, 3);
        assert!(!state.running);
        assert_eq!(state.last.unwrap().exit, 42);
    }
}

#[cfg(test)]
mod real {
    use super::*;
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    #[test]
    fn native_interactive_prompt_reports_start_end_and_working_directory() {
        #[cfg(target_os = "macos")]
        let (program, args, shell) = ("/bin/zsh", vec!["-f", "-i"], Shell::Zsh);
        #[cfg(windows)]
        let (program, args, shell) = (
            "C:\\Program Files\\Git\\bin\\bash.exe",
            vec!["--noprofile", "--norc", "-i"],
            Shell::Bash,
        );
        #[cfg(all(unix, not(target_os = "macos")))]
        let (program, args, shell) = (
            "/bin/bash",
            vec!["--noprofile", "--norc", "-i"],
            Shell::Bash,
        );
        if !std::path::Path::new(program).is_file() {
            eprintln!("skipped unavailable local test shell {program}");
            return;
        }
        let home = tempfile::tempdir().unwrap();
        let folder = "a ' b";
        std::fs::create_dir(home.path().join(folder)).unwrap();
        let hook = Installation::new(shell);
        let cmd = format!(
            "{}\n{}\nfalse\n{}\ntrue\nexit\n",
            hook.command(),
            format_args!("builtin cd -- {}", quote(folder).unwrap()),
            hook.remove()
        );
        let output_path = home.path().join("console");
        let log = std::fs::File::create(&output_path).unwrap();
        let mut proc = Command::new(program)
            .args(args)
            .env("HOME", home.path())
            .env("HISTFILE", "")
            .env("PROMPT_COMMAND", "builtin printf 'ORIGINAL=%s\\n' \"$?\"")
            .env("PS1", "")
            .env("TERM", "dumb")
            .env_remove("BASH_ENV")
            .env_remove("ZDOTDIR")
            .current_dir(home.path())
            .stdin(Stdio::piped())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        proc.stdin
            .take()
            .unwrap()
            .write_all(cmd.as_bytes())
            .unwrap();
        assert!(proc.wait().unwrap().success());
        let data = std::fs::read(&output_path).unwrap();
        if shell == Shell::Bash {
            assert!(String::from_utf8_lossy(&data).contains("ORIGINAL=1"));
        }
        let mut observer = Observer::new(hook);
        let (tx, rx) = watch::channel(None);
        observer.feed(&data, &tx);
        let status = rx.borrow().clone().expect("missing shell signal");
        assert!(status.directory.unwrap().ends_with(folder));
        assert_eq!(status.last.unwrap().exit, 1);
    }
}
