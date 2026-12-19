//! Lazy parser for Torchlight II `[SKILL]` `.DAT` definitions under
//! `media/skills/{railman,wanderer,arbiter,berserker}/`.
//!
//! Only the primary `<skill>/<skill>.dat` files are parsed for a single hero class (~30 tiny
//! files) so startup stays fast and RAM stays minimal on RK3326 handhelds.

use std::collections::HashMap;

use crate::dat::{self, HashDict};
use crate::rpg_data::strip_tl2_color_codes;
use crate::vfs::Vfs;

#[derive(Clone, Debug, Default)]
pub struct SkillTemplate {
    pub id: String,
    pub display_name: String,
    pub description: String,
    pub icon: String,
    pub animation: String,
    pub range: f32,
    pub mana_cost: f32,
    pub cooldown: f32,
    pub max_level: u8,
}

impl SkillTemplate {
    pub fn parse_bytes(bytes: &[u8]) -> Option<Self> {
        let root = dat::parse_auto(bytes, Some(HashDict::builtin())).ok()?;
        let id = root.prop_str("NAME")?.trim().to_ascii_lowercase();
        if id.is_empty() {
            return None;
        }
        let display_name = root
            .prop_str("DISPLAYNAME")
            .filter(|s| !s.trim().is_empty())
            .map(|s| strip_tl2_color_codes(s.trim()))
            .unwrap_or_else(|| id.clone());
        let description = root
            .prop_str("DESCRIPTION")
            .or_else(|| root.prop_str("0x69A1DC40"))
            .filter(|s| !s.trim().is_empty())
            .map(|s| strip_tl2_color_codes(s.trim()))
            .unwrap_or_default();
        let icon = root
            .prop_str("SKILL_ICON")
            .or_else(|| root.prop_str("0x9DF7ACF5"))
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let animation = root.prop_str("ANIMATION").unwrap_or("").trim().to_string();
        let range = root.prop_f32("RANGE").unwrap_or(0.0).max(0.0);
        let mana_tag = root
            .prop_str("MANACOST")
            .or_else(|| root.prop_str("0x7BAC4803"))
            .unwrap_or("")
            .to_ascii_uppercase();
        let mana_cost = if mana_tag.contains("VERYHIGH") {
            34.0
        } else if mana_tag.contains("HIGH") {
            26.0
        } else if mana_tag.contains("LOW") {
            10.0
        } else if mana_tag.contains("NONE") || mana_tag.contains("ZERO") {
            0.0
        } else if !mana_tag.is_empty() {
            18.0
        } else {
            0.0
        };
        let cooldown = root
            .prop_f32("COOLDOWN")
            .or_else(|| root.prop_f32("0x8594F68F"))
            .unwrap_or(0.0)
            .clamp(0.0, 60.0);
        let max_level = root
            .prop_i64("MAXLEVEL")
            .or_else(|| root.prop_i64("0x6F432F94"))
            .unwrap_or(15)
            .clamp(1, 15) as u8;
        Some(Self {
            id,
            display_name,
            description,
            icon,
            animation,
            range,
            mana_cost,
            cooldown,
            max_level,
        })
    }
}

/// Directory name inside `media/skills/` for each `HeroClass::id`.
pub fn skill_dir_for_class(class_id: u8) -> &'static str {
    match class_id {
        0 => "railman",
        1 => "wanderer",
        2 => "arbiter",
        _ => "berserker",
    }
}

/// Load primary skill `.DAT` templates for a single hero class (`media/skills/<cls>/<dir>/<dir>.dat`).
pub fn load_class_skills(vfs: &Vfs, class_id: u8) -> HashMap<String, SkillTemplate> {
    let prefix = format!("media/skills/{}/", skill_dir_for_class(class_id));
    let mut out = HashMap::new();
    for path in vfs.filter_suffixes(&[".dat"]) {
        let Some(rest) = path.strip_prefix(&prefix) else {
            continue;
        };
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() != 2 {
            continue;
        }
        let dir = parts[0];
        let stem = parts[1].trim_end_matches(".dat");
        if dir != stem && dir != "passives" {
            continue;
        }
        if let Ok(raw) = vfs.read(&path) {
            if let Some(tpl) = SkillTemplate::parse_bytes(&raw) {
                let key = if dir == "passives" {
                    stem.to_string()
                } else {
                    dir.to_string()
                };
                out.entry(tpl.id.clone()).or_insert_with(|| tpl.clone());
                out.entry(key).or_insert(tpl);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_skill_dat_template() {
        let txt = "[SKILL]\n\
            \t<STRING>NAME:Eviscerate\n\
            \t<TRANSLATE>DISPLAYNAME:Eviscerate\n\
            \t<TRANSLATE>0x69A1DC40:Tear enemies in a |c00ff9933120 deg|u arc.\n\
            \t<STRING>0x9DF7ACF5:skillicon_eviscerate\n\
            \t<STRING>ANIMATION:special_slash\n\
            \t<FLOAT>RANGE:2.7\n\
            \t<STRING>0x7BAC4803:MANACOST_NORMAL\n\
            \t<FLOAT>0x8594F68F:1.1\n\
            \t<INTEGER>0x6F432F94:15\n\
            [/SKILL]\n";
        let tpl = SkillTemplate::parse_bytes(txt.as_bytes()).unwrap();
        assert_eq!(tpl.id, "eviscerate");
        assert_eq!(tpl.display_name, "Eviscerate");
        assert_eq!(tpl.description, "Tear enemies in a 120 deg arc.");
        assert_eq!(tpl.icon, "skillicon_eviscerate");
        assert!((tpl.range - 2.7).abs() < 1e-3);
        assert!((tpl.mana_cost - 18.0).abs() < 1e-3);
        assert!((tpl.cooldown - 1.1).abs() < 1e-3);
        assert_eq!(tpl.max_level, 15);
    }
}
