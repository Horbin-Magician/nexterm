//! Deliberately a closed vocabulary. No formatting arguments, raw errors,
//! server strings, environment variables, paths, session ids or commands.
use anyhow::{Context, Result, ensure};
use std::{
    collections::VecDeque,
    fmt::Write as _,
    io::Write as _,
    path::Path,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    Startup,
    SafeMode,
    Interrupted,
    Reviewed,
    LayoutRestored,
    MarkerFailure,
    Unconfirmed,
    ProfilesUnavailable,
    PreferencesUnavailable,
    LayoutUnavailable,
    Connected,
    Disconnected,
    ConnectionFailed,
    UpdateCheck,
    UpdateFailure,
    PackageVerified,
}
const CAP: usize = 128;
static EVENTS: Mutex<VecDeque<(u64, Code)>> = Mutex::new(VecDeque::new());

pub fn record(code: Code) {
    let when = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut log = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    if log.len() == CAP {
        log.pop_front();
    }
    log.push_back((when, code));
}

pub struct Preview(String);
impl Preview {
    pub fn text(&self) -> &str {
        &self.0
    }
}

pub fn preview() -> Preview {
    let previous = super::history();
    let mut text = format!(
        "Nexterm {}\nOS={} arch={}\ninterrupted={} review={} tracking={}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        previous.crashes,
        previous.unconfirmed,
        !previous.unavailable
    );
    text.push_str("unix_time  event\n");
    for (when, code) in EVENTS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        let _ = writeln!(text, "{when}  {code:?}");
    }
    Preview(text)
}

/// Only export the exact snapshot that the user has just reviewed.
pub fn export(snapshot: &Preview, path: &Path) -> Result<()> {
    ensure!(path.is_absolute(), i18n::t("请选择完整的诊断文件路径"));
    let parent = path.parent().context(i18n::t("请选择诊断文件位置"))?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(snapshot.text().as_bytes())?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)
        .context(i18n::t("无法保存诊断报告，请选择不存在的新文件"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_export_matches_preview_and_never_replaces_an_existing_file() {
        for _ in 0..1000 {
            record(Code::ConnectionFailed)
        }
        let snapshot = preview();
        assert!(snapshot.text().lines().count() <= CAP + 4);
        assert!(snapshot.text().len() < 8192);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.txt");
        record(Code::Disconnected);
        export(&snapshot, &path).unwrap();
        assert!(export(&preview(), &path).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), snapshot.text());
    }
}
