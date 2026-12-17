//! The interface in several languages.
//!
//! Every user-facing string goes through the `t!` macro, given its English
//! text, or `tf!` when the text has `{name}` placeholders to fill in. The
//! English text is the key; each language's `locales/<code>.toml` maps it to a
//! translation, and anything missing falls back to English. A test checks that
//! every locale translates every string the code uses, and nothing else.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The translation of an English interface string.
macro_rules! t {
    ($s:literal) => {
        $crate::i18n::t($s)
    };
}

/// `t!` with `{name}` placeholders filled in.
macro_rules! tf {
    ($s:literal $(, $k:ident = $v:expr)* $(,)?) => {
        $crate::i18n::fill($crate::i18n::t($s), &[$((stringify!($k), ($v).to_string())),*])
    };
}

pub struct Language {
    /// BCP 47, as gpui-component's own translations name it.
    pub code: &'static str,
    /// In the language itself, as the language menu shows it.
    pub name: &'static str,
    source: &'static str,
}

pub const LANGUAGES: &[Language] = &[
    Language {
        code: "en",
        name: "English",
        source: "",
    },
    Language {
        code: "zh-CN",
        name: "简体中文",
        source: include_str!("../locales/zh-CN.toml"),
    },
    Language {
        code: "zh-TW",
        name: "繁體中文",
        source: include_str!("../locales/zh-TW.toml"),
    },
    Language {
        code: "ja",
        name: "日本語",
        source: include_str!("../locales/ja.toml"),
    },
    Language {
        code: "de",
        name: "Deutsch",
        source: include_str!("../locales/de.toml"),
    },
    Language {
        code: "fr",
        name: "Français",
        source: include_str!("../locales/fr.toml"),
    },
    Language {
        code: "es",
        name: "Español",
        source: include_str!("../locales/es.toml"),
    },
];

/// Index into [`LANGUAGES`] of the language in use.
static CURRENT: AtomicUsize = AtomicUsize::new(0);
/// Bumped on every change, so views can refresh text they keep, such as
/// input placeholders.
static REVISION: AtomicUsize = AtomicUsize::new(0);

type Table = HashMap<String, &'static str>;

fn parse(source: &'static str) -> Table {
    let table: toml::Table = match toml::from_str(source) {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!("a translation file is unreadable: {e}");
            return Table::new();
        }
    };
    table
        .into_iter()
        .filter_map(|(k, v)| match v {
            toml::Value::String(s) => Some((k, &*Box::leak(s.into_boxed_str()))),
            _ => None,
        })
        .collect()
}

fn tables() -> &'static [Table] {
    static TABLES: OnceLock<Vec<Table>> = OnceLock::new();
    TABLES.get_or_init(|| LANGUAGES.iter().map(|l| parse(l.source)).collect())
}

pub fn t(key: &'static str) -> &'static str {
    lookup(key).unwrap_or(key)
}

/// The current language's translation, or `None` for English or a string it
/// lacks. The PDF viewer translates its own text through this.
pub fn lookup(key: &str) -> Option<&'static str> {
    match CURRENT.load(Ordering::Relaxed) {
        0 => None,
        i => tables()[i].get(key).copied(),
    }
}

/// Replaces each `{name}` in `text` with its value.
pub fn fill(text: &str, values: &[(&str, String)]) -> String {
    let mut out = text.to_string();
    for (name, value) in values {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

/// The language a preference names: a code from [`LANGUAGES`], or "system"
/// for the first of the system's preferred languages that Trellis has.
fn resolve(preference: &str) -> usize {
    let find = |code: &str| LANGUAGES.iter().position(|l| l.code == code);
    if let Some(i) = find(preference) {
        return i;
    }
    sys_locale::get_locales()
        .find_map(|locale| match_locale(&locale).and_then(find))
        .unwrap_or(0)
}

/// Maps a system locale such as "zh-Hant-HK" or "de_AT" to one of ours.
fn match_locale(locale: &str) -> Option<&'static str> {
    let l = locale.replace('_', "-").to_lowercase();
    if l.starts_with("zh") {
        let traditional = ["hant", "-tw", "-hk", "-mo"].iter().any(|s| l.contains(s));
        return Some(if traditional { "zh-TW" } else { "zh-CN" });
    }
    let language = l.split('-').next()?;
    LANGUAGES
        .iter()
        .find(|lang| lang.code == language)
        .map(|lang| lang.code)
}

/// Switches the interface language, ours and gpui-component's.
pub fn set(preference: &str) {
    let i = resolve(preference);
    CURRENT.store(i, Ordering::Relaxed);
    REVISION.fetch_add(1, Ordering::Relaxed);
    gpui_component::set_locale(LANGUAGES[i].code);
}

pub fn revision() -> usize {
    REVISION.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// Strings translated through `i18n::t` with a value that isn't a literal:
    /// labels that come from trellis-core.
    fn dynamic_keys() -> Vec<&'static str> {
        use trellis_core::model::{AnnotationKind, PaperType};
        use trellis_core::settings::OrganizeScheme;
        let mut keys: Vec<&'static str> = PaperType::ALL.iter().map(|t| t.label()).collect();
        keys.extend(OrganizeScheme::ALL.iter().map(|s| s.label()));
        keys.extend(AnnotationKind::ALL.iter().map(|k| k.label()));
        keys.extend(crate::highlights::COLORS.iter().map(|c| c.1));
        keys.extend(crate::menus::TAG_COLORS.iter().map(|c| c.0));
        keys.extend(trellis_reader::UI_STRINGS.iter().copied());
        keys
    }

    /// The literal of every `t!` and `tf!` call in the app's source.
    fn used_keys() -> BTreeSet<String> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut keys = BTreeSet::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            // This file only defines and tests the macros.
            if path.ends_with("i18n.rs") {
                continue;
            }
            let source = std::fs::read_to_string(path).unwrap();
            for opener in ["t!(", "tf!("] {
                let mut rest = source.as_str();
                while let Some(i) = rest.find(opener) {
                    let before = &rest[..i];
                    rest = &rest[i + opener.len()..];
                    // `tf!(` also ends in `t!(`; and skip `format!(` and the like.
                    if before.ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let Some(literal) = rest.trim_start().strip_prefix('"') else {
                        continue;
                    };
                    let end = literal_end(literal);
                    keys.insert(unescape(&literal[..end]));
                    rest = &literal[end..];
                }
            }
        }
        keys.extend(dynamic_keys().into_iter().map(str::to_string));
        keys
    }

    fn literal_end(s: &str) -> usize {
        let mut escaped = false;
        for (i, c) in s.char_indices() {
            match c {
                '\\' if !escaped => escaped = true,
                '"' if !escaped => return i,
                _ => escaped = false,
            }
        }
        s.len()
    }

    fn unescape(s: &str) -> String {
        s.replace("\\\"", "\"")
            .replace("\\n", "\n")
            .replace("\\\\", "\\")
    }

    #[test]
    fn every_language_translates_every_string() {
        let used = used_keys();
        assert!(used.len() > 300, "found only {} strings", used.len());
        for (lang, table) in LANGUAGES.iter().zip(tables()).skip(1) {
            let have: BTreeSet<String> = table.keys().cloned().collect();
            let missing: Vec<_> = used.difference(&have).collect();
            let unused: Vec<_> = have.difference(&used).collect();
            assert!(missing.is_empty(), "{} lacks {missing:#?}", lang.code);
            assert!(unused.is_empty(), "{} has unused {unused:#?}", lang.code);
            for key in &used {
                let value = table[key.as_str()];
                for placeholder in placeholders(key) {
                    assert!(
                        value.contains(&placeholder),
                        "{}: “{value}” drops {placeholder} from “{key}”",
                        lang.code
                    );
                }
            }
        }
    }

    fn placeholders(s: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = s;
        while let Some(i) = rest.find('{') {
            match rest[i..].find('}') {
                Some(j) => {
                    out.push(rest[i..i + j + 1].to_string());
                    rest = &rest[i + j + 1..];
                }
                None => break,
            }
        }
        out
    }

    #[test]
    fn matches_system_locales() {
        assert_eq!(match_locale("zh-Hans-CN"), Some("zh-CN"));
        assert_eq!(match_locale("zh-Hant-HK"), Some("zh-TW"));
        assert_eq!(match_locale("zh_TW"), Some("zh-TW"));
        assert_eq!(match_locale("de-AT"), Some("de"));
        assert_eq!(match_locale("ja-JP"), Some("ja"));
        assert_eq!(match_locale("pt-BR"), None);
        assert_eq!(
            fill(
                "{n} of {total}",
                &[("n", "3".into()), ("total", "9".into())]
            ),
            "3 of 9"
        );
    }
}
