//! The tree stores stable pane identities, not vector offsets or endpoint
//! strings. A group is a tab bar item. The flat entity list owns workers,
//! keeping queue traversal and transport lifetimes independent of layout.
use crate::tab::TabId;
use anyhow::{Result, ensure};
use nexterm_session::{profile::ProfileId, settings::Settings};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Axis {
    Across,
    Down,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase", tag = "kind", deny_unknown_fields)]
pub(crate) enum Tree<T> {
    Pane {
        value: T,
    },
    Split {
        axis: Axis,
        ratio: u16,
        first: Box<Tree<T>>,
        second: Box<Tree<T>>,
    },
}

impl<T> Tree<T> {
    pub fn leaf(value: T) -> Self {
        Self::Pane { value }
    }

    pub fn each(&self, f: &mut impl FnMut(&T)) {
        match self {
            Self::Pane { value } => f(value),
            Self::Split { first, second, .. } => {
                first.each(f);
                second.each(f);
            }
        }
    }

    pub fn map<U>(&self, f: &mut impl FnMut(&T) -> U) -> Tree<U> {
        match self {
            Self::Pane { value } => Tree::leaf(f(value)),
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => Tree::Split {
                axis: *axis,
                ratio: *ratio,
                first: Box::new(first.map(f)),
                second: Box::new(second.map(f)),
            },
        }
    }

    pub fn minimum(&self) -> (f32, f32) {
        match self {
            Self::Pane { .. } => (336., 165.),
            Self::Split {
                axis,
                first,
                second,
                ..
            } => {
                let (a, b) = first.minimum();
                let (c, d) = second.minimum();
                if *axis == Axis::Across {
                    (a + c + 5., b.max(d))
                } else {
                    (a.max(c), b + d + 5.)
                }
            }
        }
    }
}

impl Tree<TabId> {
    pub fn ids(&self) -> Vec<TabId> {
        let mut ids = Vec::new();
        self.each(&mut |id| ids.push(*id));
        ids
    }

    pub fn contains(&self, id: TabId) -> bool {
        match self {
            Self::Pane { value } => *value == id,
            Self::Split { first, second, .. } => first.contains(id) || second.contains(id),
        }
    }

    pub fn split(&mut self, target: TabId, id: TabId, axis: Axis) -> bool {
        match self {
            Self::Pane { value } if *value == target => {
                *self = Self::Split {
                    axis,
                    ratio: 500,
                    first: Box::new(Self::leaf(target)),
                    second: Box::new(Self::leaf(id)),
                };
                true
            }
            Self::Pane { .. } => false,
            Self::Split { first, second, .. } => {
                first.split(target, id, axis) || second.split(target, id, axis)
            }
        }
    }

    pub fn without(self, id: TabId) -> Option<Self> {
        match self {
            Self::Pane { value } => (value != id).then_some(Self::leaf(value)),
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => match (first.without(id), second.without(id)) {
                (Some(first), Some(second)) => Some(Self::Split {
                    axis,
                    ratio,
                    first: Box::new(first),
                    second: Box::new(second),
                }),
                (a, b) => a.or(b),
            },
        }
    }

    pub fn resize(&mut self, node: u64, target: u64, value: u16) {
        if let Self::Split {
            first,
            second,
            ratio,
            ..
        } = self
        {
            if node == target {
                *ratio = value.clamp(50, 950);
            } else {
                first.resize(node * 2, target, value);
                second.resize(node * 2 + 1, target, value);
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct Group {
    pub active: TabId,
    pub tree: Tree<TabId>,
    pub title: String,
    pub tint: Option<u32>,
    pub zoomed: bool,
}

impl Group {
    pub fn new(active: TabId) -> Self {
        Self {
            active,
            tree: Tree::leaf(active),
            title: String::new(),
            tint: None,
            zoomed: false,
        }
    }
}

/// Deliberately no host, username, key path, credentials, command, retry
/// flag, remote directory, tab history, or transfer information.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SavedPane {
    pub profile: ProfileId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_program: Option<String>,
    pub files_hidden: bool,
    pub files_width: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SavedGroup {
    pub tree: Tree<SavedPane>,
    pub focus: usize,
    pub title: String,
    pub tint: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Layout {
    pub groups: Vec<SavedGroup>,
    pub active: usize,
    pub bounds: [i32; 4],
    // A single window remains byte-compatible with the original format.
    // Only the first window may carry a (flat) list of other windows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<Layout>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Layouts {
    pub named: BTreeMap<String, Layout>,
    pub last: Option<Layout>,
    pub restore_on_start: bool,
}

impl Tree<SavedPane> {
    fn validate(&self, depth: usize) -> Result<usize> {
        ensure!(depth <= 9, i18n::t("布局层数过多"));
        match self {
            Self::Pane { value } => {
                ensure!(
                    !value.profile.is_nil()
                        && value
                            .local_program
                            .as_ref()
                            .is_none_or(|s| s.len() <= 256 && !s.contains(char::is_control))
                        && value.files_width.is_none_or(|w| (240..=960).contains(&w)),
                    i18n::t("无效的窗格设置")
                );
                Ok(1)
            }
            Self::Split {
                ratio,
                first,
                second,
                ..
            } => {
                ensure!((50..=950).contains(ratio), i18n::t("分屏比例无效"));
                Ok(first.validate(depth + 1)? + second.validate(depth + 1)?)
            }
        }
    }
}

impl Settings for Layouts {
    const FILE: &'static str = "workspaces.toml";
    fn validate(&self) -> Result<()> {
        ensure!(
            self.named.len() <= 64
                && self.named.keys().all(|k| !k.trim().is_empty()
                    && k.len() <= 128
                    && !k.contains(char::is_control)),
            i18n::t("请使用 1–128 字节的工作空间名，最多保存 64 个")
        );
        for root in self.named.values().chain(&self.last) {
            ensure!(
                root.windows.len() < 16
                    && root.windows.iter().all(|child| child.windows.is_empty()),
                i18n::t("工作空间最多包含 16 个窗口，不能嵌套")
            );
            let mut total = 0;
            for layout in std::iter::once(root).chain(&root.windows) {
                ensure!(layout.active < layout.groups.len(), i18n::t("活动标签无效"));
                for g in &layout.groups {
                    let len = g.tree.validate(0)?;
                    total += len;
                    ensure!(
                        len <= 8
                            && g.focus < len
                            && g.title.len() <= 128
                            && !g.title.contains(char::is_control)
                            && g.tint.is_none_or(|t| t <= 0xffffff),
                        i18n::t("标签布局无效")
                    );
                }
            }
            ensure!(total <= 256, i18n::t("工作空间过大"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexterm_session::settings::Store;
    #[test]
    fn nested_split_focus_resize_and_close_preserve_siblings() {
        let [a, b, c, d] = [TabId(1), TabId(2), TabId(3), TabId(4)];
        let mut tree = Tree::leaf(a);
        assert!(tree.split(a, b, Axis::Across));
        assert!(tree.split(b, c, Axis::Down));
        assert!(tree.split(a, d, Axis::Down));
        assert_eq!(tree.ids(), [a, d, b, c]);
        assert_eq!(tree.minimum(), (677., 335.));
        tree.resize(1, 3, 617);
        let tree = tree.without(a).unwrap();
        assert!(
            matches!(&tree,Tree::Split{second,..} if matches!(**second,Tree::Split{ratio:617,..}))
        );
        assert_eq!(tree.ids(), [d, b, c]);
        assert_eq!(tree.without(b).unwrap().without(c).unwrap(), Tree::leaf(d));
    }

    #[test]
    fn layout_is_references_only_and_validated_before_write() {
        let dir = tempfile::tempdir().unwrap();
        let id = ProfileId::new_v4();
        let leaf = Tree::leaf(SavedPane {
            profile: id,
            local_program: None,
            files_hidden: true,
            files_width: Some(303),
        });
        let mut book = Layouts {
            restore_on_start: true,
            last: Some(Layout {
                active: 0,
                windows: vec![],
                bounds: [-8000, 20, 900, 600],
                groups: vec![SavedGroup {
                    focus: 1,
                    title: "同名会话".into(),
                    tint: None,
                    tree: Tree::Split {
                        axis: Axis::Down,
                        ratio: 400,
                        first: Box::new(leaf.clone()),
                        second: Box::new(leaf),
                    },
                }],
            }),
            ..Default::default()
        };
        let saved = Store::default().save(dir.path(), book.clone()).unwrap();
        let loaded = Store::<Layouts>::load(dir.path()).unwrap();
        assert_eq!(loaded.data, book);
        let mut desktop = book.clone();
        let second = book.last.clone().unwrap();
        desktop.last.as_mut().unwrap().windows.push(second.clone());
        let old = std::fs::read_to_string(dir.path().join(Layouts::FILE)).unwrap();
        assert!(!old.contains("windows"));
        let current = loaded.save(dir.path(), desktop.clone()).unwrap();
        assert_eq!(Store::<Layouts>::load(dir.path()).unwrap().data, desktop);
        // A stale single-window writer cannot remove a second window.
        assert!(saved.save(dir.path(), book.clone()).is_err());
        desktop.last.as_mut().unwrap().windows[0]
            .windows
            .push(second.clone());
        assert!(desktop.validate().is_err());
        desktop.last.as_mut().unwrap().windows = vec![second; 16];
        assert!(desktop.validate().is_err());
        book.last.as_mut().unwrap().groups[0].focus = 2;
        assert!(current.save(dir.path(), book).is_err());
        assert_eq!(
            Store::<Layouts>::load(dir.path()).unwrap().data,
            current.data
        );
        let text = std::fs::read_to_string(dir.path().join(Layouts::FILE)).unwrap();
        assert!(text.contains(&id.to_string()) && !text.contains("host") && !text.contains("auth"));
    }
}
