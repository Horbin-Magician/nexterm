//! Interpret only the text selected by the user. Shell output is untrusted,
//! including on a local PTY. Never translate an SSH path into a host path.
use crate::tab::{Page, Tab};
use gpui::*;
use nexterm_session::{CellPoint, Hit, Pattern, Snapshot, validate_local_name};
use std::{net::IpAddr, path::Path, sync::LazyLock};

static LINKS: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(
        concat!(
           r#"https?://[^\s<>"']+|(?:[0-9a-f]{0,4}:){2,7}[0-9a-f]{0,4}|(?:[0-9]{1,3}\.){3}[0-9]{1,3}"#,
           r#"|"(?:[a-z]:[\\/]|/)[^"\n]+"|'(?:[a-z]:[\\/]|/)[^'\n]+'"#,
           r#"|(?:[a-z]:[\\/]|/)[^\s<>"']+"#
        ),
        false,
        true,
    )
    .unwrap()
});

#[derive(Debug, PartialEq)]
enum Link {
    Web(String),
    Address(String),
    Path(String, Syntax),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Syntax {
    Drive,
    Posix,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Action {
    Web,
    RevealLocal,
    LocateRemote,
}

impl Link {
    fn text(&self) -> &str {
        match self {
            Self::Web(value) | Self::Address(value) | Self::Path(value, _) => value,
        }
    }

    fn action(&self, local: bool, wsl: bool, sftp: bool) -> Option<Action> {
        match self {
            Self::Web(_) => Some(Action::Web),
            Self::Address(_) => None,
            Self::Path(_, Syntax::Posix) if !local && sftp => Some(Action::LocateRemote),
            Self::Path(_, syntax)
                if local && !wsl && (*syntax == Syntax::Drive) == cfg!(windows) =>
            {
                Some(Action::RevealLocal)
            }
            _ => None,
        }
    }
}

fn link(text: &str) -> Option<Link> {
    let text = match text.as_bytes() {
        [b'"', .., b'"'] | [b'\'', .., b'\''] => &text[1..text.len() - 1],
        _ => text,
    };
    if text.len() > 2048
        || text.chars().any(|ch| {
            ch.is_control()
                || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}')
        })
    {
        return None;
    }
    if let Ok(ip) = text.parse::<IpAddr>() {
        return Some(Link::Address(ip.to_string()));
    }
    if let [drive, b':', b'\\' | b'/', tail @ ..] = text.as_bytes()
        && drive.is_ascii_alphabetic()
        && !tail.is_empty()
        && text[3..]
            .split(['\\', '/'])
            .all(|part| validate_local_name(part).is_ok())
    {
        return Some(Link::Path(text.to_owned(), Syntax::Drive));
    }
    if text.contains('\\') {
        return None;
    }
    if text.starts_with('/')
        && !text.starts_with("//")
        && !text.split('/').any(|s| matches!(s, "." | ".."))
    {
        return Some(Link::Path(text.to_owned(), Syntax::Posix));
    }
    let url = url::Url::parse(text.trim_end_matches(['.', ',', ';', '。', '，'])).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| Link::Web(url.into()))
}

impl Tab {
    fn link_action(&self, link: &Link) -> Option<Action> {
        link.action(
            self.local.is_some(),
            self.local
                .as_ref()
                .is_some_and(|s| s.program.distribution.is_some()),
            self.can_locate_remote(),
        )
    }

    pub(super) fn inspect_link(
        &mut self,
        hit: Hit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(frame) = &self.frame else {
            return false;
        };
        let doc = Snapshot::visible(frame);
        let point = CellPoint {
            line: hit.row as i32 - frame.offset as i32,
            column: hit.col as u16,
        };
        let Some(target) = doc.find(&LINKS, || false).and_then(|result| {
            result
                .matches
                .iter()
                .find(|m| m.contains(point))
                .and_then(|m| doc.matched_text(m))
                .and_then(link)
        }) else {
            return false;
        };
        let action = self.link_action(&target);
        let mut buttons = vec![
            PromptButton::cancel(i18n::t("取消")),
            PromptButton::new(i18n::t("复制")),
        ];
        if let Some(action) = action {
            buttons.push(PromptButton::new(match action {
                Action::Web => i18n::t("打开网页"),
                Action::RevealLocal => i18n::t("在文件夹中显示"),
                Action::LocateRemote => i18n::t("在文件面板定位"),
            }));
        }
        #[cfg(feature = "ui-smoke")]
        let simulated = self.surface.link_prompt.as_mut().map(|(choice, preview)| {
            *preview = target.text().to_owned();
            // Simulated consent never launches another program.
            if *choice == 2 && action != Some(Action::LocateRemote) {
                0
            } else {
                *choice
            }
        });
        #[cfg(not(feature = "ui-smoke"))]
        let simulated = None::<usize>;
        let answer = simulated.is_none().then(|| {
            window.prompt(
                PromptLevel::Info,
                i18n::t("核对终端输出中的目标"),
                Some(target.text()),
                &buttons,
                cx,
            )
        });
        let generation = self.generation;
        cx.spawn_in(window, async move |view, cx| {
            let choice = match answer {
                Some(answer) => answer.await.ok(),
                None => simulated,
            };
            if choice == Some(2) && action == Some(Action::RevealLocal) {
                let path = Path::new(target.text()).to_owned();
                if !cx
                    .background_executor()
                    .spawn(async move {
                        path.parent().is_some_and(Path::is_dir)
                            && path.try_exists().unwrap_or(false)
                    })
                    .await
                {
                    return;
                }
            }
            let _ = view.update_in(cx, |t, _, cx| {
                if !t.foreground
                    || t.generation != generation
                    || t.page != Page::Terminal
                    || t.blocked()
                {
                    return;
                }
                if choice == Some(1) {
                    t.copy_local(target.text().to_owned(), i18n::t("已复制目标"), cx);
                } else if choice == Some(2) && action == t.link_action(&target) {
                    match action {
                        Some(Action::Web) => cx.open_url(target.text()),
                        Some(Action::LocateRemote) => {
                            t.locate_remote_path(target.text());
                            cx.notify();
                        }
                        Some(Action::RevealLocal) => cx.reveal_path(Path::new(target.text())),
                        None => {}
                    }
                }
            });
        })
        .detach();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Link, link};
    #[test]
    fn absolute_paths_are_never_reinterpreted_across_hosts() {
        use super::{Action, Syntax};
        let drive = link(r#""C:\demo data\报告.txt""#).unwrap();
        let unix = link("'/srv/demo data/报告.txt'").unwrap();
        assert_eq!(
            drive,
            Link::Path(r"C:\demo data\报告.txt".into(), Syntax::Drive)
        );
        assert_eq!(
            unix,
            Link::Path("/srv/demo data/报告.txt".into(), Syntax::Posix)
        );
        assert_eq!(drive.action(false, false, true), None);
        assert_eq!(unix.action(false, false, true), Some(Action::LocateRemote));
        assert_eq!(unix.action(false, false, false), None);
        for path in [&drive, &unix] {
            assert_eq!(path.action(true, true, false), None);
        }
        assert_eq!(
            drive.action(true, false, false),
            cfg!(windows).then_some(Action::RevealLocal)
        );
        assert_eq!(
            unix.action(true, false, false),
            cfg!(unix).then_some(Action::RevealLocal)
        );
        assert_eq!(
            link("2001:db8::1").unwrap().action(true, false, false),
            None
        );
        for text in [
            r"\\server\share",
            r"C:\dir\NUL",
            r"C:\a\..\b",
            r"C:\a:ads",
            "C:/a\u{202e}.txt",
            "/a/../b",
            "file:///tmp/test",
            "https://host\\other",
        ] {
            assert_eq!(link(text), None, "{text}");
        }
        // Compile the expression in headless test runs too.
        std::sync::LazyLock::force(&super::LINKS);
    }

    #[test]
    fn untrusted_links_never_launch_arbitrary_protocols_or_hide_the_host() {
        for s in [
            "file:///tmp/x",
            "javascript:alert(1)",
            "https://user@example.org",
            "https://example.org/\u{202e}evil",
            "//server/share",
            "/a\nb",
        ] {
            assert_eq!(link(s), None);
        }
        assert_eq!(
            link("https://example.org."),
            Some(Link::Web("https://example.org/".into()))
        );
        assert_eq!(link("::1"), Some(Link::Address("::1".into())));
        assert_eq!(
            link("/var/log/warn"),
            Some(Link::Path("/var/log/warn".into(), super::Syntax::Posix))
        );
    }
}
