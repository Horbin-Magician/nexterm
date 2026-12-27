//! Treat shell activation as untrusted data. Only the raw authority grammar
//! below is accepted. Never normalize away a path or print rejected input.
use nexterm_session::profile::{ProfileBook, ProfileId};
use std::ffi::OsString;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Request {
    Locate(String),
    Prefill {
        host: String,
        port: u16,
        user: String,
    },
    Safe,
    Invalid,
}

pub(crate) const HELP: &str = "nexterm [--safe-mode | --session NAME_OR_UUID | [--uri] ssh://[USER@]HOST[:PORT]]\n\
     Opens a form for review. No automatic connections or commands.";

pub(crate) fn arguments(values: Vec<OsString>) -> Option<Request> {
    if values.is_empty() {
        return None;
    }
    let Some(args) = values
        .iter()
        .map(|v| v.to_str())
        .collect::<Option<Vec<_>>>()
    else {
        return Some(Request::Invalid);
    };
    Some(match args.as_slice() {
        ["--safe-mode"] => Request::Safe,
        ["--session", key]
            if key.len() <= 1024
                && !key.trim().is_empty()
                && !key.contains(char::is_control)
                && !key.contains("://") =>
        {
            Request::Locate(key.to_string())
        }
        [uri] | ["--uri", uri] => uri_request(uri),
        _ => Request::Invalid,
    })
}

pub(crate) fn initial() -> Option<Request> {
    #[cfg(feature = "ui-smoke")]
    if let Some(dir) = crate::smoke::test_directory() {
        return std::fs::read_to_string(dir.join("request.argv"))
            .ok()
            .and_then(|s| arguments(s.lines().map(OsString::from).collect()));
    }
    arguments(std::env::args_os().skip(1).collect())
}

static SAFE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

pub(crate) fn prepare(initial: &Option<Request>) {
    use nexterm_session::recovery;
    if let Some(dir) = crate::workspace::Workspace::config_directory() {
        recovery::initialize(&dir);
    }
    let status = recovery::history();
    let safe = status.interrupted() || status.unavailable || matches!(initial, Some(Request::Safe));
    let _ = SAFE.set(safe);
    if safe {
        recovery::record(recovery::Code::SafeMode)
    }
}
pub(crate) fn safe_mode() -> bool {
    SAFE.get().copied().unwrap_or(false)
}

fn uri_request(input: &str) -> Request {
    parse_ssh(input).unwrap_or(Request::Invalid)
}

fn parse_ssh(input: &str) -> Option<Request> {
    if input.len() > 2048
        || input
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return None;
    }
    let (scheme, body) = input.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("ssh") {
        return None;
    }
    let raw = body.strip_suffix('/').unwrap_or(body);
    if raw.contains(['/', '\\', '?', '#', ';', '"', '\'']) {
        return None;
    }
    let (user, authority) = if let Some((s, authority)) = raw.split_once('@') {
        let user = percent_encoding::percent_decode_str(s).decode_utf8().ok()?;
        if user.is_empty()
            || user.len() > 256
            || !user
                .chars()
                .all(|c| c.is_alphanumeric() || "._-+".contains(c))
        {
            return None;
        }
        (user.into_owned(), authority)
    } else {
        (String::new(), raw)
    };
    if authority.contains(['@', '%']) {
        return None;
    }
    let (host, port) = if authority.starts_with('[') {
        let end = authority.find(']')? + 1;
        let rest = &authority[end..];
        (
            &authority[..end],
            if rest.is_empty() {
                None
            } else {
                Some(rest.strip_prefix(':')?)
            },
        )
    } else if let Some((h, p)) = authority.split_once(':') {
        (h, Some(p))
    } else {
        (authority, None)
    };
    let port = match port {
        None => 22,
        Some(s) if s.len() <= 5 && s.bytes().all(|b| b.is_ascii_digit()) => {
            s.parse::<u16>().ok().filter(|&v| v > 0)?
        }
        Some(_) => return None,
    };
    let host = match url::Host::parse(host).ok()? {
        url::Host::Ipv6(ip) => ip.to_string(),
        // Reject legacy integers, hex and octal spellings.
        url::Host::Ipv4(ip) if host == ip.to_string() => ip.to_string(),
        url::Host::Domain(name)
            if name.len() <= 254
                && !name.is_empty()
                && name
                    .strip_suffix('.')
                    .unwrap_or(&name)
                    .split('.')
                    .all(|label| {
                        !label.is_empty()
                            && label.len() <= 63
                            && !label.starts_with('-')
                            && !label.ends_with('-')
                            && label
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                    }) =>
        {
            name
        }
        _ => return None,
    };
    Some(Request::Prefill { host, port, user })
}

pub(crate) fn locate(book: &ProfileBook, key: &str) -> Option<ProfileId> {
    if let Ok(id) = ProfileId::parse_str(key) {
        return book.get(id).map(|p| p.id);
    }
    let mut entries = book.entries().iter().filter(|p| p.name == key);
    let result = entries.next()?.id;
    entries.next().is_none().then_some(result)
}

#[cfg(target_os = "macos")]
pub(crate) fn register(app: &gpui::Application) -> tokio::sync::mpsc::Receiver<Request> {
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    app.on_open_urls(move |urls| {
        let request = match urls.as_slice() {
            [url] => uri_request(url),
            _ => Request::Invalid,
        };
        let _ = sender.try_send(request);
    });
    receiver
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(a: &[&str]) -> Option<Request> {
        arguments(a.iter().map(OsString::from).collect())
    }
    #[test]
    fn links_are_only_scoped_form_data() {
        assert_eq!(parse(&[]), None);
        assert_eq!(
            parse(&["--session", "测试主机"]),
            Some(Request::Locate("测试主机".into()))
        );
        for (uri, host, port, user) in [
            ("ssh://guest@localhost", "localhost", 22, "guest"),
            ("SSH://[::1]:2222/", "::1", 2222, ""),
            ("ssh://127.0.0.1/", "127.0.0.1", 22, ""),
            (
                "ssh://%E7%AE%A1%E7%90%86@例子.测试:2022",
                "xn--fsqu00a.xn--0zwm56d",
                2022,
                "管理",
            ),
        ] {
            for args in [vec![uri], vec!["--uri", uri]] {
                assert_eq!(
                    parse(&args),
                    Some(Request::Prefill {
                        host: host.into(),
                        port,
                        user: user.into()
                    })
                );
            }
        }
    }
    #[test]
    fn reject_opaque_and_unsafe_input_without_echoing_arguments() {
        for uri in [
            "ssh://",
            "ssh://u:@host",
            "ssh://u:p@host",
            "ssh://a%3Ap@host",
            "ssh://x@y@h",
            "ssh://host/command",
            "ssh://h/.",
            "ssh://h/..",
            "ssh://h//",
            "ssh://h?",
            "ssh://h#",
            "ssh://h?command=id",
            "ssh://h#command",
            "ssh://u;fingerprint=x@h",
            "ssh://%00@h",
            "ssh://evil%40h",
            "ssh://user%253Asecret@h",
            "ssh://a\\b",
            "ssh://h\n",
            "ssh://u@h:",
            "ssh://h:0",
            "ssh://h:65536",
            "ssh://h:+22",
            "ssh://0127.0.0.1",
            "ssh://127.1",
            "ssh://0x7f000001",
            "ssh://::1",
            "ssh://[::1]garbage",
            "ssh://..",
            "ssh://@h",
            "ssh://u%20p@h",
            "ssh://u%0d%0a@h",
            "https://host",
            "file:///tmp",
            "--session",
            "-o",
            "ssh://-o",
            "ssh://h\" --session x",
        ] {
            assert_eq!(parse(&[uri]), Some(Request::Invalid), "{uri:?}");
        }
        assert_eq!(
            parse(&["--uri", "ssh://host", "run"]),
            Some(Request::Invalid)
        );
        assert_eq!(parse(&["--uri", "--session"]), Some(Request::Invalid));
        assert_eq!(parse(&["--session", "ssh://x:p@h"]), Some(Request::Invalid));
    }
}
