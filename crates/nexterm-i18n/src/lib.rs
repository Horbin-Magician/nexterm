//! UI strings shared by the desktop, session and terminal crates.
//! Only call t() with compiled application text. User and remote data
//! are interpolation arguments, never lookup keys.
mod catalog;

use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn set_english(enabled: bool) {
    ENGLISH.store(enabled, Ordering::Relaxed)
}

pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

fn translated(source: &'static str) -> &'static str {
    catalog::EN
        .binary_search_by_key(&source, |&(key, _)| key)
        .map(|index| catalog::EN[index].1)
        .unwrap_or(source)
}

/// Resolve a static label at display time, including existing form hints.
pub fn t(source: &'static str) -> &'static str {
    if english() {
        translated(source)
    } else {
        source
    }
}

/// Both templates are checked by the Rust compiler. Arguments are
/// evaluated exactly once, in the selected branch.
#[macro_export]
macro_rules! fmt {
    ($zh:literal, $en:literal $(, $($tail:tt)*)?) => {
        if $crate::english() {
            ::std::format!($en $(, $($tail)*)?)
        } else {
            ::std::format!($zh $(, $($tail)*)?)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_has_unique_ordered_keys_and_nonempty_labels() {
        let mut previous = "";
        for &(zh, en) in catalog::EN {
            assert!(previous < zh && !en.trim().is_empty(), "{zh}");
            assert_eq!(translated(zh), en);
            previous = zh;
        }
        assert_eq!(translated("Nexterm"), "Nexterm");
    }
}
