//! Localization loader for Runic `media/translations/<lang>/translation.dat` tables.

use std::collections::HashMap;

use crate::dat::{self, DatNode, HashDict};
use crate::vfs::Vfs;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Language {
    #[default]
    English,
    SimplifiedChinese,
}

impl Language {
    pub fn from_tag(tag: &str) -> Self {
        let lower = tag.trim().to_ascii_lowercase();
        if lower.starts_with("zh") || lower.contains("mandarin") || lower.contains("chinese") {
            Self::SimplifiedChinese
        } else {
            Self::English
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::SimplifiedChinese => "zh-CN",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::SimplifiedChinese => "简体中文",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::English => Self::SimplifiedChinese,
            Self::SimplifiedChinese => Self::English,
        }
    }
}

/// String lookup table backed by `translation.dat` (`ORIGINAL -> TRANSLATION`, lowercase keyed).
#[derive(Clone, Debug, Default)]
pub struct StringTable {
    pub lang: Language,
    map: HashMap<String, String>,
}

impl StringTable {
    pub fn english() -> Self {
        Self {
            lang: Language::English,
            map: HashMap::new(),
        }
    }

    /// Load `media/translations/mandarin/translation.dat` (and optional `translations/translation.dat`
    /// loose override) when `lang == SimplifiedChinese`.
    pub fn load(vfs: &Vfs, lang: Language) -> Self {
        if lang == Language::English {
            return Self::english();
        }
        let mut table = Self {
            lang,
            map: HashMap::with_capacity(16_384),
        };
        let dict = HashDict::builtin();
        for path in [
            "media/translations/mandarin/translation.dat",
            "translations/translation.dat",
        ] {
            if let Ok(bytes) = vfs.read(path) {
                if let Ok(root) = dat::parse_auto(&bytes, Some(dict)) {
                    table.ingest_node(&root);
                }
            }
        }
        table
    }

    fn ingest_node(&mut self, node: &DatNode) {
        if node.name.eq_ignore_ascii_case("TRANSLATION") {
            if let (Some(orig), Some(tr)) =
                (node.prop_str("ORIGINAL"), node.prop_str("TRANSLATION"))
            {
                let k = orig.trim();
                let v = tr.trim();
                if !k.is_empty() && !v.is_empty() {
                    self.map.insert(k.to_ascii_lowercase(), v.to_string());
                }
            }
            return;
        }
        for c in &node.children {
            self.ingest_node(c);
        }
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Translate `english`, preferring the official `translation.dat` entry, then `zh_fallback`
    /// when `self.lang == SimplifiedChinese`, else returning `english`.
    pub fn tr<'a>(&'a self, english: &'a str, zh_fallback: &'a str) -> &'a str {
        if self.lang == Language::English {
            return english;
        }
        if let Some(hit) = self.map.get(&english.trim().to_ascii_lowercase()) {
            return hit.as_str();
        }
        if !zh_fallback.is_empty() {
            zh_fallback
        } else {
            english
        }
    }

    /// Look up an entry solely from `translation.dat` (returning `english` if absent).
    pub fn tr_or_self(&self, english: &str) -> String {
        if self.lang == Language::English {
            return english.to_string();
        }
        self.map
            .get(&english.trim().to_ascii_lowercase())
            .cloned()
            .unwrap_or_else(|| english.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_translation_dat_nodes() {
        let src = r#"
[TRANSLATIONS]
  [TRANSLATION]
    <STRING>ORIGINAL:Berserker
    <STRING>TRANSLATION:狂战士
  [/TRANSLATION]
  [TRANSLATION]
    <STRING>ORIGINAL:New Game
    <STRING>TRANSLATION:开始新游戏
  [/TRANSLATION]
[/TRANSLATIONS]
"#;
        let root = dat::parse_text(src).unwrap();
        let mut st = StringTable {
            lang: Language::SimplifiedChinese,
            map: HashMap::new(),
        };
        st.ingest_node(&root);
        assert_eq!(st.len(), 2);
        assert_eq!(st.tr("berserker", "fallback"), "狂战士");
        assert_eq!(st.tr("New Game", "新游戏"), "开始新游戏");
        assert_eq!(st.tr("Unknown", "默认"), "默认");
        let en = StringTable::english();
        assert_eq!(en.tr("New Game", "新游戏"), "New Game");
    }
}
