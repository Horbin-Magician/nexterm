//! Only confirmed, canonical remote paths enter history. A slow or failed
//! lookup must never replace the last usable directory or move the cursor.
use anyhow::{Result, ensure};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Route {
    pub path: String,
    index: Option<usize>,
}

impl Route {
    pub fn visit(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            index: None,
        }
    }
}

struct Visit {
    path: String,
    scroll_y: f32,
}

#[derive(Default)]
pub(super) struct History {
    items: Vec<Visit>,
    at: usize,
    pending: Option<(u64, Route)>,
    pub latest_request: u64,
    pub failed: Option<Route>,
}

impl History {
    pub fn offset(&self, delta: isize) -> Option<Route> {
        let base = self
            .pending
            .as_ref()
            .and_then(|(_, route)| route.index)
            .unwrap_or(self.at);
        let index = base.checked_add_signed(delta)?;
        Some(Route {
            path: self.items.get(index)?.path.clone(),
            index: Some(index),
        })
    }

    pub fn begin(&mut self, id: u64, route: Route) {
        self.latest_request = id;
        self.pending = Some((id, route));
        self.failed = None;
    }

    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }

    fn take(&mut self, id: u64) -> Option<Route> {
        if self.pending.as_ref()?.0 != id {
            return None;
        }
        self.pending.take().map(|(_, r)| r)
    }

    pub fn reject(&mut self, id: u64) -> bool {
        if let Some(route) = self.take(id) {
            self.failed = Some(route);
            return true;
        }
        false
    }

    pub fn unavailable(&mut self, route: Route) {
        self.pending = None;
        self.failed = Some(route);
    }

    pub fn remember_scroll(&mut self, offset: f32) {
        if let Some(visit) = self.items.get_mut(self.at) {
            visit.scroll_y = offset;
        }
    }

    pub fn scroll(&self) -> f32 {
        self.items.get(self.at).map_or(0., |visit| visit.scroll_y)
    }

    pub fn confirm(&mut self, id: u64, path: &str) -> bool {
        let Some(route) = self.take(id) else {
            return false;
        };
        if let Some(index) = route.index {
            self.at = index;
            if self.items[index].path != path {
                self.items[index] = Visit {
                    path: path.to_owned(),
                    scroll_y: 0.,
                };
            }
        } else if self.items.get(self.at).is_none_or(|item| item.path != path) {
            self.items.truncate(self.at + 1);
            if self.items.len() == 100 {
                self.items.remove(0);
            }
            self.at = self.items.len();
            self.items.push(Visit {
                path: path.to_owned(),
                scroll_y: 0.,
            });
        }
        true
    }
}

pub(super) fn parent(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit_once('/')
        .map(|(s, _)| s)
        .filter(|s| !s.is_empty())
        .unwrap_or("/")
}

/// The server resolves symlinks and '..'. In particular, '~' means the
/// SFTP subsystem's starting directory, independent of the PTY's cwd.
pub(super) fn address(base: &str, value: &str) -> Result<String> {
    ensure!(
        !value.is_empty() && !value.contains(char::is_control) && !value.contains('\\'),
        i18n::t("请输入有效的远程路径，使用 / 分隔目录")
    );
    Ok(if value == "~" {
        ".".to_string()
    } else if let Some(rest) = value.strip_prefix("~/") {
        format!("./{}", rest.trim_start_matches('/'))
    } else if value.starts_with('/') {
        value.to_owned()
    } else {
        format!("{}/{value}", base.trim_end_matches('/'))
    })
}

/// Always expose root, then the closest ancestors that fit in the sidebar.
/// The ellipsis opens the complete, editable address.
pub(super) fn crumbs(path: &str) -> Vec<(&str, Option<&str>)> {
    let mut tail = Vec::new();
    let mut cursor = path.trim_end_matches('/');
    while !cursor.is_empty() && tail.len() < 3 {
        let Some((previous, label)) = cursor.rsplit_once('/') else {
            break;
        };
        if !label.is_empty() {
            tail.push((label, Some(cursor)));
        }
        cursor = previous;
    }
    let mut result = vec![("/", Some("/"))];
    if !cursor.is_empty() {
        result.push(("…", None));
        tail.truncate(2);
    }
    result.extend(tail.into_iter().rev());
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmed_history_ignores_late_responses_and_failed_visits() {
        let mut h = History::default();
        h.begin(1, Route::visit("."));
        h.begin(2, Route::visit("/b"));
        assert!(!h.confirm(1, "/a"));
        assert!(!h.reject(1));
        assert!(h.confirm(2, "/b"));
        assert!(h.offset(-1).is_none());
        h.begin(3, Route::visit("/no-access"));
        assert!(h.reject(3));
        assert_eq!(h.failed.unwrap().path, "/no-access");
    }

    #[test]
    fn repeated_back_branches_only_on_a_new_visit() {
        let mut h = History::default();
        for (i, path) in ["/", "/home", "/home/demo", "/home/demo"]
            .into_iter()
            .enumerate()
        {
            h.begin(i as u64, Route::visit(path));
            assert!(h.confirm(i as u64, path));
        }
        h.begin(10, h.offset(-1).unwrap());
        h.begin(11, h.offset(-1).unwrap());
        assert!(!h.confirm(10, "/home"));
        assert!(h.confirm(11, "/"));
        h.begin(12, Route::visit("/"));
        assert!(h.confirm(12, "/"));
        assert_eq!(h.offset(1).unwrap().path, "/home");
        h.begin(13, Route::visit("/tmp"));
        assert!(h.confirm(13, "/tmp"));
        assert!(h.offset(1).is_none());
        assert_eq!(h.offset(-1).unwrap().path, "/");
    }

    #[test]
    fn posix_paths_and_clickable_ancestors() {
        assert_eq!(address("/a b", "中文/示例").unwrap(), "/a b/中文/示例");
        assert_eq!(address("/a b", "~/文 档").unwrap(), "./文 档");
        assert_eq!(address("/", "foo").unwrap(), "/foo");
        assert_eq!(address("/d", "/").unwrap(), "/");
        assert!(address("/", "a\nb").is_err());
        assert_eq!(parent("/sub/"), "/");
        assert_eq!(parent("/"), "/");
        assert_eq!(
            crumbs("/one/two/三/四"),
            [
                ("/", Some("/")),
                ("…", None),
                ("三", Some("/one/two/三")),
                ("四", Some("/one/two/三/四"))
            ]
        );
    }
}
