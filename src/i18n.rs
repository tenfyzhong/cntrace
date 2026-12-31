use std::collections::BTreeMap;
use std::sync::OnceLock;

const TERMINAL_LOCALES: &[&str] = &["LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"];

const EN: &str = include_str!("../locales/en.json");
const HANS: &str = include_str!("../locales/zh-Hans.json");
const HANT: &str = include_str!("../locales/zh-Hant.json");

type Catalog = BTreeMap<String, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    English,
    SimplifiedChinese,
    TraditionalChinese,
}

impl Lang {
    pub(crate) fn detect(explicit: Option<&str>) -> Self {
        select(explicit, |key| std::env::var(key).ok(), system_preference)
    }

    pub fn text(self, key: &str) -> &str {
        self.catalog()
            .get(key)
            .or_else(|| Self::English.catalog().get(key))
            .map_or(key, String::as_str)
    }

    fn from_tag(tag: &str) -> Self {
        let tag = tag.trim().split(['.', '@']).next().unwrap_or_default();
        let mut subtags = tag.split(['-', '_']);
        if !subtags
            .next()
            .is_some_and(|part| part.eq_ignore_ascii_case("zh"))
        {
            return Self::English;
        }

        let mut traditional_region = false;
        for subtag in subtags.take_while(|subtag| subtag.len() > 1) {
            match subtag.to_ascii_lowercase().as_str() {
                "hans" => return Self::SimplifiedChinese,
                "hant" => return Self::TraditionalChinese,
                "tw" | "hk" | "mo" => traditional_region = true,
                _ => {}
            }
        }
        if traditional_region {
            Self::TraditionalChinese
        } else {
            Self::SimplifiedChinese
        }
    }

    fn catalog(self) -> &'static Catalog {
        static ENGLISH: OnceLock<Catalog> = OnceLock::new();
        static SIMPLIFIED: OnceLock<Catalog> = OnceLock::new();
        static TRADITIONAL: OnceLock<Catalog> = OnceLock::new();

        let (catalog, translations) = match self {
            Self::English => (&ENGLISH, EN),
            Self::SimplifiedChinese => (&SIMPLIFIED, HANS),
            Self::TraditionalChinese => (&TRADITIONAL, HANT),
        };
        catalog.get_or_init(|| {
            serde_json::from_str(translations).expect("embedded locale catalog must be valid")
        })
    }
}

fn select(
    explicit: Option<&str>,
    terminal: impl Fn(&str) -> Option<String>,
    system: impl FnOnce() -> Option<String>,
) -> Lang {
    if let Some(value) = explicit.filter(|tag| !tag.eq_ignore_ascii_case("auto")) {
        return Lang::from_tag(value);
    }

    configured_locale(terminal)
        .or_else(system)
        .map_or(Lang::English, |tag| Lang::from_tag(&tag))
}

fn configured_locale(get: impl Fn(&str) -> Option<String>) -> Option<String> {
    TERMINAL_LOCALES.iter().find_map(|key| {
        let value = get(key)?;
        let candidate = if *key == "LANGUAGE" {
            value.split(':').find(|tag| !tag.trim().is_empty())?
        } else {
            value.as_str()
        };
        let candidate = candidate.trim();
        (!candidate.is_empty()).then(|| candidate.to_owned())
    })
}

#[cfg(not(target_os = "linux"))]
fn system_preference() -> Option<String> {
    sys_locale::get_locale()
}

#[cfg(target_os = "linux")]
fn system_preference() -> Option<String> {
    ["/etc/locale.conf", "/etc/default/locale"]
        .iter()
        .find_map(|path| {
            let file = std::fs::read_to_string(path).ok()?;
            configured_locale(|key| locale_file_value(&file, key))
        })
}

#[cfg(any(target_os = "linux", test))]
fn locale_file_value(file: &str, key: &str) -> Option<String> {
    file.lines().rev().find_map(|line| {
        let line = line.trim();
        if line.starts_with('#') {
            return None;
        }
        let (name, value) = line.split_once('=')?;
        if name.trim() != key {
            return None;
        }
        let value = value.trim();
        let value = match value.as_bytes().first() {
            Some(b'\'' | b'"') => {
                let delim = char::from(value.as_bytes()[0]);
                let (value, tail) = value[1..].split_once(delim)?;
                if !tail.trim().is_empty() && !tail.trim_start().starts_with('#') {
                    return None;
                }
                value
            }
            _ => value.split('#').next().unwrap_or_default().trim(),
        };
        Some(value.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_preferences_and_explicit_override_win_in_order() {
        let terminal = |key: &str| {
            Some(
                match key {
                    "LC_ALL" => "",
                    "LC_MESSAGES" => "  zh_Hans_TW.utf-8@locale  ",
                    "LANGUAGE" => "zh-TW:en",
                    "LANG" => "ja",
                    _ => return None,
                }
                .to_owned(),
            )
        };
        let system = || Some("zh_TW".to_owned());
        assert_eq!(
            select(Some("auto"), terminal, system),
            Lang::SimplifiedChinese
        );
        assert_eq!(
            select(Some("zh-TW"), terminal, system),
            Lang::TraditionalChinese
        );
        assert_eq!(select(None, |_| None, system), Lang::TraditionalChinese);
        assert_eq!(select(None, |_| None, || None), Lang::English);
    }

    #[test]
    fn posix_and_bcp47_tags_choose_language_by_primary_subtag() {
        for tag in ["ZH_cn.UTF-8", "zh", "zh-SG", "zh-Hans-HK", "zh-x-Hant"] {
            assert_eq!(Lang::from_tag(tag), Lang::SimplifiedChinese);
        }
        for tag in ["zh-TW.big5", "zh-hk", "zh-MO", "zh-Hant-CN", "zh_Hant"] {
            assert_eq!(Lang::from_tag(tag), Lang::TraditionalChinese);
        }
        for tag in ["en-GB", "fr", "en-x-zh-Hant", "C.UTF-8", "POSIX", ""] {
            assert_eq!(Lang::from_tag(tag), Lang::English);
        }
    }

    #[test]
    fn first_language_preference_controls_the_fallback() {
        let terminal = |key: &str| (key == "LANGUAGE").then(|| " :fr_FR:zh_TW".to_owned());
        assert_eq!(
            select(None, terminal, || Some("zh_TW".to_owned())),
            Lang::English
        );
    }

    #[test]
    fn locale_configuration_is_parsed_as_data() {
        let text =
            "# Example configuration\nLANG=\"en_US.UTF-8\"\nLC_MESSAGES='zh_TW.UTF-8' # comment\n";
        let configured = configured_locale(|key| locale_file_value(text, key));
        assert_eq!(configured.as_deref(), Some("zh_TW.UTF-8"));
        assert_eq!(
            locale_file_value("LANG=$(command)", "LANG").as_deref(),
            Some("$(command)")
        );
    }

    #[test]
    fn catalog_languages_have_the_same_keys_and_placeholders() {
        let english = Lang::English.catalog();
        for language in [Lang::SimplifiedChinese, Lang::TraditionalChinese] {
            let translation = language.catalog();
            assert!(english.keys().eq(translation.keys()));
            for (key, message) in english {
                assert!(!translation[key].trim().is_empty(), "{key} is empty");
                assert_eq!(
                    placeholders(message),
                    placeholders(&translation[key]),
                    "{key}"
                );
            }
        }
    }

    fn placeholders(message: &str) -> Vec<&str> {
        let mut fields: Vec<_> = message
            .split('{')
            .skip(1)
            .filter_map(|part| part.split_once('}'))
            .map(|(field, _)| field)
            .collect();
        fields.sort_unstable();
        fields
    }
}
