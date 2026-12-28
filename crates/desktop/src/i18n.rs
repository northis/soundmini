//! Interface languages. The texts are in `locales/<code>.json`. To add a
//! language, add its file and one line in `LANGUAGES`; a text that is missing
//! there falls back to English. Log lines are always English: do not use this
//! module for them.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::LazyLock;

pub struct Language {
    /// Primary subtag of the locale name: `ru` for `ru-RU`.
    pub code: &'static str,
    /// The name in the language itself.
    pub name: &'static str,
    json: &'static str,
}

/// The first language is the default one.
pub const LANGUAGES: [Language; 2] = [
    Language {
        code: "en",
        name: "English",
        json: include_str!("../locales/en.json"),
    },
    Language {
        code: "ru",
        name: "Русский",
        json: include_str!("../locales/ru.json"),
    },
];

/// Value of the setting that follows the language of Windows.
pub const SYSTEM: &str = "system";

type Texts = HashMap<String, String>;

static TEXTS: LazyLock<Vec<Texts>> = LazyLock::new(|| {
    let parse = |language: &Language| {
        serde_json::from_str(language.json).expect("the built-in locale files are valid")
    };
    LANGUAGES.iter().map(parse).collect()
});

/// Index in `LANGUAGES`.
static CURRENT: AtomicUsize = AtomicUsize::new(0);

pub fn is_known(setting: &str) -> bool {
    setting == SYSTEM || LANGUAGES.iter().any(|l| l.code == setting)
}

/// Switch the interface to the language of the *setting*.
pub fn apply(setting: &str) {
    CURRENT.store(resolve(setting, &system_locale()), Ordering::Relaxed);
}

pub fn current() -> &'static Language {
    &LANGUAGES[CURRENT.load(Ordering::Relaxed)]
}

fn resolve(setting: &str, system_locale: &str) -> usize {
    let code = if setting == SYSTEM {
        system_locale.split('-').next().unwrap_or_default()
    } else {
        setting
    };
    LANGUAGES.iter().position(|l| l.code == code).unwrap_or(0)
}

/// Locale name of the Windows display language, such as `ru-RU`.
fn system_locale() -> String {
    use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
    // LOCALE_NAME_MAX_LENGTH.
    let mut name = [0u16; 85];
    // SAFETY: the call writes at most the length of the slice.
    let len = unsafe {
        let language = u32::from(GetUserDefaultUILanguage());
        LCIDToLocaleName(language, Some(&mut name), 0)
    };
    // The length includes the trailing NUL; 0 is an error.
    String::from_utf16_lossy(&name[..(len.max(1) - 1) as usize])
}

/// The text of a *key* in the current language.
pub fn t(key: &'static str) -> &'static str {
    let find = |index: usize| TEXTS[index].get(key).map(String::as_str);
    find(CURRENT.load(Ordering::Relaxed))
        .or_else(|| find(0))
        .unwrap_or(key)
}

/// The text of a *key* with its `{name}` placeholders filled.
pub fn tf(key: &'static str, args: &[(&str, &dyn Display)]) -> String {
    let mut text = t(key).to_string();
    for (name, value) in args {
        text = text.replace(&format!("{{{name}}}"), &value.to_string());
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::Path;

    #[test]
    fn the_language_follows_windows_unless_the_user_chose_one() {
        let code = |setting, locale| LANGUAGES[resolve(setting, locale)].code;
        assert_eq!(code("system", "ru-RU"), "ru");
        assert_eq!(code("system", "en-US"), "en");
        assert_eq!(code("system", "de-DE"), "en");
        assert_eq!(code("system", ""), "en");
        assert_eq!(code("en", "ru-RU"), "en");
        assert_eq!(code("ru", "en-US"), "ru");
    }

    fn placeholders(text: &str) -> BTreeSet<&str> {
        let parts = text.split('{').skip(1);
        parts.filter_map(|part| part.split('}').next()).collect()
    }

    // Catches: a text or a placeholder that a translation lost.
    #[test]
    fn every_language_has_the_same_keys_and_placeholders() {
        for (language, texts) in LANGUAGES.iter().zip(TEXTS.iter()) {
            let code = language.code;
            assert_eq!(texts.len(), TEXTS[0].len(), "{code}");
            for (key, text) in &TEXTS[0] {
                let translated = texts.get(key).unwrap_or_else(|| panic!("{code}: {key}"));
                assert!(!translated.is_empty(), "{code}: {key}");
                assert_eq!(
                    placeholders(translated),
                    placeholders(text),
                    "{code}: {key}"
                );
            }
        }
    }

    fn read_sources(dir: &Path, sources: &mut String) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                read_sources(&path, sources);
            } else if !path.ends_with("i18n.rs") {
                sources.push_str(&std::fs::read_to_string(&path).unwrap());
            }
        }
    }

    // Catches: a misspelled key, which would show up as raw text in the window.
    #[test]
    fn the_code_uses_every_key_and_no_unknown_one() {
        let mut sources = String::new();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        read_sources(&root, &mut sources);
        let mut used = BTreeSet::new();
        for call in ["t(", "tf("] {
            for (at, _) in sources.match_indices(call) {
                let inside_a_name = sources[..at]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_');
                let argument = sources[at + call.len()..].trim_start();
                if let (false, Some(rest)) = (inside_a_name, argument.strip_prefix('"')) {
                    used.extend(rest.split('"').next());
                }
            }
        }
        let known: BTreeSet<&str> = TEXTS[0].keys().map(String::as_str).collect();
        assert_eq!(used, known);
    }
}
