//! Application-wide language. Only built-in UI text is localized.
//! A damaged preferences file is left in place, with system fallback.
use crate::Workspace;
use nexterm_session::settings::{Settings, Store};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Language {
    #[default]
    System,
    ZhCn,
    En,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Preference {
    pub(crate) language: Language,
}

impl Settings for Preference {
    const FILE: &'static str = "language.toml";
    fn validate(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

fn locale() -> Option<String> {
    #[cfg(feature = "ui-smoke")]
    if let Some(dir) = crate::smoke::test_directory()
        && !std::env::args_os()
            .nth(1)
            .is_some_and(|s| s == "--quality-start" || s == "--quality-idle")
    {
        return Some(
            std::fs::read_to_string(dir.join("system-language.txt"))
                .unwrap_or_else(|_| "zh-CN".into()),
        );
    }
    sys_locale::get_locale()
}

impl Language {
    fn resolve(self, locale: Option<&str>) -> bool {
        match self {
            Self::System => !locale
                .and_then(|tag| tag.split(['-', '_', '.']).next())
                .is_some_and(|tag| tag.eq_ignore_ascii_case("zh")),
            Self::ZhCn => false,
            Self::En => true,
        }
    }
    pub(crate) fn activate(self) {
        i18n::set_english(self.resolve(locale().as_deref()));
    }
}

pub(crate) fn initialize() {
    let preference = Workspace::config_directory()
        .and_then(|dir| Store::<Preference>::load(&dir).ok())
        .unwrap_or_default();
    preference.data.language.activate();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_language_wins_and_other_languages_fall_back_to_english() {
        for tag in ["zh", "zh-Hans-CN", "ZH_CN.UTF-8", "zh-TW"] {
            assert!(!Language::System.resolve(Some(tag)));
            assert!(Language::En.resolve(Some(tag)));
        }
        for locale in [None, Some(""), Some("en-GB"), Some("zhx"), Some("pl-PL")] {
            assert!(Language::System.resolve(locale));
            assert!(!Language::ZhCn.resolve(locale));
        }
    }

    #[test]
    fn independent_windows_cannot_clobber_language_or_corrupt_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let stored = Store::<Preference>::load(dir.path()).unwrap();
        let en = Preference {
            language: Language::En,
        };
        let next = stored.save(dir.path(), en.clone()).unwrap();
        assert!(stored.save(dir.path(), Preference::default()).is_err());
        assert_eq!(
            Store::<Preference>::load(dir.path()).unwrap().data.language,
            en.language
        );
        std::fs::write(dir.path().join(Preference::FILE), "bad").unwrap();
        assert!(Store::<Preference>::load(dir.path()).is_err());
        assert!(next.save(dir.path(), en).is_err());
    }
}
