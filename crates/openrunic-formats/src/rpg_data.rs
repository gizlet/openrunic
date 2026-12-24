//! Lazy, low-RAM parsers for Torchlight II RPG `.DAT` databases:
//! - `media/units/items/**/*.dat` (with `BASEFILE` inheritance)
//! - `media/affixes/**/*.dat`
//! - `media/spawnclasses/*.dat`
//! - `media/sets/*.dat`
//! - `media/globals.dat`
//!
//! Only file paths are indexed upfront (`< 2 MiB` on handhelds); individual `.DAT` files are
//! parsed and cached strictly on demand so startup stays fast and RAM stays bounded on RK3326.

use std::collections::HashMap;

use crate::dat::{self, DatNode, HashDict};
use crate::normalize_path;
use crate::vfs::Vfs;

/// Strip Torchlight II inline color tags (`|cAARRGGBB` ... `|u`) and normalize `\n`.
pub fn strip_tl2_color_codes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'|' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'c' | b'C' if i + 10 <= bytes.len() => {
                    i += 10;
                    continue;
                }
                b'u' | b'U' => {
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        if let Some(ch) = s[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out.replace("\\n", "\n")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ItemSlotTag {
    #[default]
    MainHand,
    OffHand,
    Helm,
    Chest,
    Shoulders,
    Gloves,
    Belt,
    Boots,
    Amulet,
    Ring,
    Gem,
    Consumable,
}

impl ItemSlotTag {
    pub fn from_hint(path: &str, unit_type: &str) -> Option<Self> {
        let lc = format!(
            "{} {}",
            path.to_ascii_lowercase(),
            unit_type.to_ascii_lowercase()
        );
        if lc.contains("nospawn") || lc.contains("base_") || lc.contains("/base.") {
            return None;
        }
        if (lc.contains("gem")
            || lc.contains("ember")
            || lc.contains("skull")
            || lc.contains("eye"))
            && (lc.contains("/gems/") || lc.contains("socketable"))
        {
            return Some(Self::Gem);
        }
        if lc.contains("potion") || lc.contains("scroll") || lc.contains("fish") {
            return Some(Self::Consumable);
        }
        if lc.contains("shield") {
            Some(Self::OffHand)
        } else if lc.contains("helm") || lc.contains("hat") || lc.contains("hood") {
            Some(Self::Helm)
        } else if lc.contains("shoulder") || lc.contains("pauldron") {
            Some(Self::Shoulders)
        } else if lc.contains("glove") || lc.contains("gauntlet") {
            Some(Self::Gloves)
        } else if lc.contains("belt") || lc.contains("sash") {
            Some(Self::Belt)
        } else if lc.contains("boot") || lc.contains("greave") {
            Some(Self::Boots)
        } else if lc.contains("chest") || lc.contains("armor") || lc.contains("pants") {
            Some(Self::Chest)
        } else if lc.contains("amulet") || lc.contains("necklace") {
            Some(Self::Amulet)
        } else if lc.contains("ring") {
            Some(Self::Ring)
        } else if [
            "sword",
            "axe",
            "mace",
            "hammer",
            "claw",
            "polearm",
            "staff",
            "staves",
            "wand",
            "pistol",
            "bow",
            "crossbow",
            "cannon",
            "shotgonne",
            "dagger",
            "fist",
        ]
        .iter()
        .any(|k| lc.contains(k))
        {
            Some(Self::MainHand)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ItemTemplate {
    pub id: String,
    pub path: String,
    pub display_name: String,
    pub description: String,
    pub unit_type: String,
    pub slot: ItemSlotTag,
    pub mesh: Option<String>,
    pub wardrobe_mesh: Option<String>,
    pub icon: Option<String>,
    pub level: u32,
    pub rarity_hint: u8, // 0=normal, 1=magic, 2=rare, 3=unique, 4=set
    pub min_dmg: f32,
    pub max_dmg: f32,
    pub armor: f32,
    pub sockets: u8,
    pub value: u32,
    pub set_name: Option<String>,
}

impl ItemTemplate {
    /// Load and parse an item `.DAT` with `BASEFILE` inheritance (cycle-guarded to depth 8).
    pub fn load(vfs: &Vfs, path: &str) -> Option<Self> {
        let mut chain = Vec::new();
        let mut cur = normalize_path(path);
        let dict = HashDict::builtin();
        for _ in 0..8 {
            let resolved = vfs
                .resolve(&cur)
                .or_else(|| vfs.resolve_by_basename(&cur))?;
            let raw = vfs.read(&resolved).ok()?;
            let node = dat::parse_auto(&raw, Some(dict)).ok()?;
            let base = node
                .prop_str("BASEFILE")
                .filter(|s| !s.trim().is_empty())
                .map(normalize_path);
            chain.push((resolved, node));
            match base {
                Some(b) if b != cur => cur = b,
                _ => break,
            }
        }
        chain.reverse(); // base -> derived
        let mut tpl = Self::default();
        let mut res_dir = String::new();
        let mut mesh_name: Option<String> = None;
        for (p, node) in &chain {
            tpl.path = p.clone();
            if let Some(n) = node.prop_str("NAME").filter(|s| !s.trim().is_empty()) {
                tpl.id = n.trim().to_ascii_lowercase();
            }
            if let Some(d) = node
                .prop_str("DISPLAYNAME")
                .filter(|s| !s.trim().is_empty())
            {
                let clean = strip_tl2_color_codes(d.trim());
                if !clean.to_ascii_uppercase().starts_with("NOSPAWN") {
                    tpl.display_name = clean;
                }
            }
            if let Some(desc) = node
                .prop_str("DESCRIPTION")
                .filter(|s| !s.trim().is_empty())
            {
                tpl.description = strip_tl2_color_codes(desc.trim());
            }
            if let Some(ut) = node.prop_str("UNITTYPE").filter(|s| !s.trim().is_empty()) {
                tpl.unit_type = ut.trim().to_string();
            }
            if let Some(rd) = node
                .prop_str("RESOURCEDIRECTORY")
                .filter(|s| !s.trim().is_empty())
            {
                res_dir = normalize_path(rd).trim_end_matches('/').to_string();
            }
            if let Some(mf) = node.prop_str("MESHFILE").filter(|s| !s.trim().is_empty()) {
                mesh_name = Some(normalize_path(mf));
            }
            if let Some(ic) = node.prop_str("ICON").filter(|s| !s.trim().is_empty()) {
                tpl.icon = Some(ic.trim().to_ascii_lowercase());
            }
            if let Some(lv) = node.prop_i64("LEVEL").filter(|&v| v > 0) {
                tpl.level = lv as u32;
            }
            if let Some(md) = node
                .prop_i64("MINDAMAGE")
                .or_else(|| node.prop_f32("MINDAMAGE").map(|v| v as i64))
            {
                if md > 0 {
                    tpl.min_dmg = (md as f32 * 0.14).max(3.0);
                }
            }
            if let Some(xd) = node
                .prop_i64("MAXDAMAGE")
                .or_else(|| node.prop_f32("MAXDAMAGE").map(|v| v as i64))
            {
                if xd > 0 {
                    tpl.max_dmg = (xd as f32 * 0.18).max(tpl.min_dmg + 2.0);
                }
            }
            if let Some(arm) = node
                .prop_i64("ARMOR")
                .or_else(|| node.prop_f32("ARMOR").map(|v| v as i64))
            {
                if arm > 0 {
                    tpl.armor = arm as f32;
                }
            }
            if let Some(v) = node.prop_i64("VALUE").filter(|&v| v > 0) {
                tpl.value = v as u32;
            }
            if let Some(sn) = node.prop_str("SET").filter(|s| !s.trim().is_empty()) {
                tpl.set_name = Some(sn.trim().to_string());
                tpl.rarity_hint = 4;
            }
            let pl = p.to_ascii_lowercase();
            if pl.contains("unique") {
                tpl.rarity_hint = tpl.rarity_hint.max(3);
            } else if pl.contains("magic") || pl.contains("rare") {
                tpl.rarity_hint = tpl.rarity_hint.max(1);
            }
            // Check child wardrobe entries for `MESH` pointing at `media/wardrobe/...`
            for ch in &node.children {
                if let Some(wm) = ch
                    .prop_str("MESH")
                    .filter(|s| s.to_ascii_lowercase().contains("wardrobe"))
                {
                    tpl.wardrobe_mesh = Some(normalize_path(wm));
                    break;
                }
            }
        }
        if tpl.display_name.is_empty() {
            return None;
        }
        if let Some(mn) = mesh_name {
            let mut full = if mn.contains('/') || res_dir.is_empty() {
                mn
            } else {
                format!("{res_dir}/{mn}")
            };
            if !full.ends_with(".mesh") {
                full.push_str(".mesh");
            }
            tpl.mesh = Some(full);
        }
        tpl.slot =
            ItemSlotTag::from_hint(&tpl.path, &tpl.unit_type).unwrap_or(ItemSlotTag::MainHand);
        if tpl.level == 0 {
            tpl.level = 1;
        }
        if tpl.slot == ItemSlotTag::MainHand && tpl.min_dmg <= 0.1 {
            let base = 8.0 + tpl.level as f32 * 3.5;
            tpl.min_dmg = base;
            tpl.max_dmg = base * 1.35;
        } else if !matches!(
            tpl.slot,
            ItemSlotTag::MainHand
                | ItemSlotTag::Ring
                | ItemSlotTag::Amulet
                | ItemSlotTag::Gem
                | ItemSlotTag::Consumable
        ) && tpl.armor <= 0.1
        {
            tpl.armor = 6.0 + tpl.level as f32 * 3.0;
        }
        if tpl.value == 0 {
            tpl.value = (20 + tpl.level * 18) * (1 + tpl.rarity_hint as u32);
        }
        if tpl.id.is_empty() {
            tpl.id = tpl
                .path
                .rsplit('/')
                .next()
                .unwrap_or("item")
                .trim_end_matches(".dat")
                .to_string();
        }
        Some(tpl)
    }
}

#[derive(Clone, Debug)]
pub struct SpawnClassTemplate {
    pub name: String,
    pub entries: Vec<(String, u32)>,
}

impl SpawnClassTemplate {
    pub fn parse_bytes(bytes: &[u8]) -> Option<Self> {
        let root = dat::parse_auto(bytes, Some(HashDict::builtin())).ok()?;
        let name = root.prop_str("NAME").unwrap_or("").trim().to_string();
        let mut entries = Vec::new();
        for ch in &root.children {
            let weight = ch.prop_i64("WEIGHT").unwrap_or(1).max(1) as u32;
            let target = ch
                .prop_str("SPAWNCLASS")
                .or_else(|| ch.prop_str("0x58353C2E"))
                .or_else(|| ch.prop_str("UNIT"))
                .or_else(|| ch.prop_str("NAME"));
            if let Some(t) = target.filter(|s| !s.trim().is_empty()) {
                entries.push((t.trim().to_ascii_lowercase(), weight));
            }
        }
        if entries.is_empty() {
            return None;
        }
        Some(Self { name, entries })
    }

    pub fn pick(&self, seed: u64) -> Option<&str> {
        let total: u32 = self.entries.iter().map(|(_, w)| *w).sum();
        if total == 0 {
            return None;
        }
        let mut r = (seed as u32) % total;
        for (k, w) in &self.entries {
            if r < *w {
                return Some(k.as_str());
            }
            r -= *w;
        }
        self.entries.first().map(|(k, _)| k.as_str())
    }
}

#[derive(Clone, Debug)]
pub struct QuestDef {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub objective_hint: String,
    pub dialog_text: String,
    pub dungeon: Option<String>,
    pub start_dungeon: Option<String>,
    pub target_dungeon: Option<String>,
    pub prereq_quests: Vec<String>,
    pub is_main: bool,
    pub act_hint: u8,
    pub reward_xp: u32,
    pub reward_gold: u32,
}

impl QuestDef {
    pub fn parse_bytes(bytes: &[u8]) -> Option<Self> {
        let root = dat::parse_auto(bytes, Some(HashDict::builtin())).ok()?;
        let id = root.prop_str("NAME")?.trim().to_ascii_lowercase();
        if id.is_empty() {
            return None;
        }
        let raw_title = root.prop_str("DISPLAYNAME").unwrap_or(&id).trim();
        let title = strip_tl2_color_codes(raw_title.trim_start_matches('*'));
        let mut summary = String::new();
        let mut objective_hint = String::new();
        let mut dialog_text = String::new();
        let mut dungeon = None;
        let mut start_dungeon = None;
        let mut target_dungeon = None;
        let mut prereq_quests = Vec::new();
        #[allow(clippy::too_many_arguments)]
        fn walk(
            n: &DatNode,
            summary: &mut String,
            obj: &mut String,
            dlg: &mut String,
            dungeon: &mut Option<String>,
            start_dng: &mut Option<String>,
            target_dng: &mut Option<String>,
            prereqs: &mut Vec<String>,
        ) {
            let un = n.name.to_ascii_uppercase();
            if let Some(d) = n.prop_str("DUNGEON").filter(|s| !s.trim().is_empty()) {
                let ds = d.trim().to_string();
                if un == "0X1ED2EAC3" && start_dng.is_none() {
                    *start_dng = Some(ds.clone());
                } else if un == "0X19C5DCA1" && target_dng.is_none() {
                    *target_dng = Some(ds.clone());
                }
                if dungeon.is_none() {
                    *dungeon = Some(ds);
                }
            }
            if un == "0XB74CE8E0" {
                if let Some(pq) = n.prop_str("QUEST").filter(|s| !s.trim().is_empty()) {
                    prereqs.push(pq.trim().to_ascii_lowercase());
                }
            }
            if let Some(txt) = n
                .prop_str("TEXT")
                .or_else(|| n.prop_str("0x0CB1B9A6"))
                .filter(|s| !s.trim().is_empty())
            {
                let clean = strip_tl2_color_codes(txt.trim());
                if un == "0X8F40FAE2" && obj.is_empty() {
                    *obj = clean;
                } else if un == "0X8F61ADFA" && summary.is_empty() {
                    *summary = clean;
                } else if (un == "0X5F2714CE" || un == "0X207B5E0F" || un == "0X0EB65A0F")
                    && dlg.is_empty()
                {
                    *dlg = clean;
                }
            }
            for c in &n.children {
                walk(
                    c, summary, obj, dlg, dungeon, start_dng, target_dng, prereqs,
                );
            }
        }
        walk(
            &root,
            &mut summary,
            &mut objective_hint,
            &mut dialog_text,
            &mut dungeon,
            &mut start_dungeon,
            &mut target_dungeon,
            &mut prereq_quests,
        );
        // Extract explicit reward block `[0x207A8E05]` when present (`0x9E96E545` XP, `0x9EB642E0` Gold).
        let reward_block = root
            .children
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case("0x207A8E05"));
        let reward_xp = reward_block
            .and_then(|rb| rb.prop_i64("0x9E96E545"))
            .map(|v| (v / 25).clamp(40, 25_000) as u32)
            .unwrap_or_else(|| {
                root.prop_i64("REWARDXP")
                    .or_else(|| root.prop_i64("0xEF184DCC"))
                    .unwrap_or(80)
                    .clamp(20, 50_000) as u32
                    * 4
            });
        let reward_gold = reward_block
            .and_then(|rb| rb.prop_i64("0x9EB642E0"))
            .map(|v| v.clamp(25, 25_000) as u32)
            .unwrap_or_else(|| {
                root.prop_i64("REWARDGOLD")
                    .or_else(|| root.prop_i64("0xA7618841"))
                    .unwrap_or(100)
                    .clamp(15, 50_000) as u32
            });
        let act_hint = if id.starts_with("a4") || id.contains("act4") || id.contains("clockwork") {
            4
        } else if id.starts_with("a3") || id.contains("act3") || id.contains("bogs") {
            3
        } else if id.starts_with("a2") || id.contains("act2") || id.contains("desert") {
            2
        } else {
            1
        };
        let is_main = id.contains("main") || !prereq_quests.is_empty();
        Some(Self {
            id,
            title,
            summary,
            objective_hint,
            dialog_text,
            dungeon,
            start_dungeon,
            target_dungeon,
            prereq_quests,
            is_main,
            act_hint,
            reward_xp,
            reward_gold,
        })
    }
}

/// One parsed `[EFFECT]` block inside `MEDIA/AFFIXES/**/*.DAT` or `MEDIA/UNITS/ITEMS/FISH/*.DAT`.
#[derive(Clone, Debug, Default)]
pub struct AffixEffect {
    pub name: String,
    pub effect_type: String,
    pub damage_type: String,
    pub min: f32,
    pub max: f32,
    pub chance: f32,
    pub duration: f32,
}

/// Parsed Torchlight II affix definition (`MEDIA/AFFIXES/**/*.DAT`).
#[derive(Clone, Debug, Default)]
pub struct AffixDef {
    pub id: String,
    pub weight: u32,
    pub effects: Vec<AffixEffect>,
}

impl AffixDef {
    pub fn parse_bytes(bytes: &[u8]) -> Option<Self> {
        let root = dat::parse_auto(bytes, Some(HashDict::builtin())).ok()?;
        let id = root.prop_str("NAME")?.trim().to_ascii_lowercase();
        if id.is_empty() {
            return None;
        }
        let weight = root.prop_i64("WEIGHT").unwrap_or(0).max(0) as u32;
        let mut effects = Vec::new();
        for ch in &root.children {
            if !ch.name.eq_ignore_ascii_case("EFFECT") {
                continue;
            }
            let effect_type = ch
                .prop_str("TYPE")
                .unwrap_or("")
                .trim()
                .to_ascii_uppercase();
            if effect_type.is_empty() {
                continue;
            }
            let name = ch.prop_str("NAME").unwrap_or("").trim().to_string();
            let damage_type = ch
                .prop_str("0x4B43015C")
                .or_else(|| ch.prop_str("DAMAGETYPE"))
                .unwrap_or("")
                .trim()
                .to_ascii_uppercase();
            let min = ch
                .prop_f32("MIN")
                .or_else(|| ch.prop_i64("MIN").map(|v| v as f32))
                .unwrap_or(0.0);
            let max = ch
                .prop_f32("MAX")
                .or_else(|| ch.prop_i64("MAX").map(|v| v as f32))
                .unwrap_or(min);
            let chance = ch
                .prop_f32("CHANCE")
                .or_else(|| ch.prop_i64("CHANCE").map(|v| v as f32))
                .unwrap_or(100.0);
            let duration = ch
                .prop_f32("DURATION")
                .or_else(|| {
                    ch.prop_str("DURATION")
                        .and_then(|s| s.trim().parse::<f32>().ok())
                })
                .unwrap_or(0.0);
            effects.push(AffixEffect {
                name,
                effect_type,
                damage_type,
                min,
                max,
                chance,
                duration,
            });
        }
        Some(Self {
            id,
            weight,
            effects,
        })
    }
}

/// Parsed Torchlight II fish definition (`MEDIA/UNITS/ITEMS/FISH/*.DAT`).
#[derive(Clone, Debug, Default)]
pub struct FishDef {
    pub id: String,
    pub display_name: String,
    pub description: String,
    pub icon: String,
    pub min_level: u32,
    pub value: u32,
    /// Transform target unit name (`Pet_Crab`, `dog`, `cat`, `Pet_Spider`, etc.).
    pub transform_unit: Option<String>,
    pub permanent: bool,
    pub duration_secs: f32,
    /// True when feeding this fish returns the pet to a standard pet form (e.g. `dogfish`, `catfish`).
    pub is_return_fish: bool,
    /// Non-transform stat buffs granted by specialty fish `(effect_type, magnitude)`.
    pub stat_buffs: Vec<(String, f32)>,
}

impl FishDef {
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
            .map(|s| strip_tl2_color_codes(s.trim()))
            .unwrap_or_default();
        let icon = root
            .prop_str("ICON")
            .unwrap_or("fish_1")
            .trim()
            .to_ascii_lowercase();
        let min_level = root.prop_i64("MINLEVEL").unwrap_or(1).clamp(1, 100) as u32;
        let value = root.prop_i64("VALUE").unwrap_or(45).clamp(10, 50_000) as u32;
        let mut transform_unit = None;
        let mut permanent = false;
        let mut duration_secs = 120.0f32;
        let mut stat_buffs = Vec::new();
        for ch in &root.children {
            if !ch.name.eq_ignore_ascii_case("EFFECT") {
                continue;
            }
            let et = ch
                .prop_str("TYPE")
                .unwrap_or("")
                .trim()
                .to_ascii_uppercase();
            if et == "TRANSFORM" || et == "TRANSFORM PERMANENT" {
                permanent = et == "TRANSFORM PERMANENT";
                if let Some(u) = ch.prop_str("NAME").filter(|s| !s.trim().is_empty()) {
                    transform_unit = Some(u.trim().to_ascii_lowercase());
                }
                let dur = ch.prop_f32("MIN").unwrap_or(120.0);
                if !permanent && dur > 5.0 {
                    duration_secs = dur;
                }
            } else if !et.is_empty() {
                let mag = ch
                    .prop_f32("MIN")
                    .or_else(|| ch.prop_i64("MIN").map(|v| v as f32))
                    .unwrap_or(10.0);
                let dur = ch
                    .prop_str("DURATION")
                    .and_then(|s| s.trim().parse::<f32>().ok())
                    .or_else(|| ch.prop_f32("DURATION"))
                    .unwrap_or(180.0);
                if dur > 5.0 {
                    duration_secs = dur;
                }
                stat_buffs.push((et, mag));
            }
        }
        let is_return_fish = transform_unit.as_deref().is_some_and(|u| {
            matches!(
                u,
                "dog" | "cat" | "ferret" | "hawk" | "wolf" | "panther" | "bulldog" | "chakawary"
            )
        });
        Some(Self {
            id,
            display_name,
            description,
            icon,
            min_level,
            value,
            transform_unit,
            permanent,
            duration_secs,
            is_return_fish,
            stat_buffs,
        })
    }
}

/// Parsed monster unit profile (`MEDIA/UNITS/MONSTERS/**/*.DAT`) including AI archetype,
/// 4-element armor table, and SoundBank callout keys.
#[derive(Clone, Debug, Default)]
pub struct MonsterDef {
    pub id: String,
    pub display_name: String,
    pub description: String,
    pub unit_type: String,
    /// Raw AI archetype string (`0x06BB6E44`, e.g. `RANGEDCASTER`, `MELEE`, `CHARGER`).
    pub ai_archetype: String,
    pub armor: f32,
    /// Elemental armor table `[fire, ice, electric, poison]`.
    pub elem_armor: [f32; 4],
    pub min_damage: f32,
    pub max_damage: f32,
    pub scale: f32,
    pub sound_die: Option<String>,
    pub sound_roar: Option<String>,
    pub sound_hit: Option<String>,
    pub affixes: Vec<String>,
}

impl MonsterDef {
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
            .map(|s| strip_tl2_color_codes(s.trim()))
            .unwrap_or_default();
        let unit_type = root
            .prop_str("UNITTYPE")
            .unwrap_or("MONSTER")
            .trim()
            .to_ascii_uppercase();
        let ai_archetype = root
            .prop_str("0x06BB6E44")
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let armor = root
            .prop_i64("ARMOR")
            .or_else(|| root.prop_f32("ARMOR").map(|v| v as i64))
            .unwrap_or(0)
            .max(0) as f32;
        let elem_armor = [
            root.prop_i64("0x61F25E7E").unwrap_or(0).max(0) as f32,
            root.prop_i64("0xDB0FCFA6").unwrap_or(0).max(0) as f32,
            root.prop_i64("0x89AD5F5F").unwrap_or(0).max(0) as f32,
            root.prop_i64("0x85142829").unwrap_or(0).max(0) as f32,
        ];
        let min_damage = root
            .prop_i64("MINDAMAGE")
            .or_else(|| root.prop_f32("MINDAMAGE").map(|v| v as i64))
            .unwrap_or(10)
            .max(1) as f32;
        let max_damage = root
            .prop_i64("MAXDAMAGE")
            .or_else(|| root.prop_f32("MAXDAMAGE").map(|v| v as i64))
            .unwrap_or(min_damage as i64 + 4)
            .max(min_damage as i64) as f32;
        let scale = root.prop_f32("SCALE").unwrap_or(1.0).clamp(0.4, 3.0);
        let sound_die = root
            .prop_str("0xBF8E3E36")
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string());
        let sound_roar = root
            .prop_str("0x3B34D098")
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string());
        let sound_hit = root
            .prop_str("0x1EA7CA05")
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string());
        let mut affixes = Vec::new();
        for ch in &root.children {
            if ch.name.eq_ignore_ascii_case("AFFIXES") {
                for p in ch.props_named("AFFIX") {
                    if let Some(s) = p.as_str().filter(|s| !s.trim().is_empty()) {
                        affixes.push(s.trim().to_ascii_lowercase());
                    }
                }
            }
        }
        Some(Self {
            id,
            display_name,
            description,
            unit_type,
            ai_archetype,
            armor,
            elem_armor,
            min_damage,
            max_damage,
            scale,
            sound_die,
            sound_roar,
            sound_hit,
            affixes,
        })
    }
}

/// One tier bonus in a Torchlight II item set (`MEDIA/SETS/*.DAT`).
#[derive(Clone, Debug)]
pub struct SetBonusTier {
    pub pieces_required: u8,
    pub affix_name: String,
    pub level: u32,
}

/// Parsed item set definition (`MEDIA/SETS/*.DAT`).
#[derive(Clone, Debug)]
pub struct SetDef {
    pub id: String,
    pub display_name: String,
    pub tiers: Vec<SetBonusTier>,
}

impl SetDef {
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
        let mut tiers = Vec::new();
        for ch in &root.children {
            if let Some(affix) = ch.prop_str("AFFIX").filter(|s| !s.trim().is_empty()) {
                let count = ch
                    .prop_i64("COUNT")
                    .or_else(|| ch.prop_i64("0x0E16DD94"))
                    .unwrap_or(2)
                    .clamp(2, 10) as u8;
                let level = ch
                    .prop_i64("LEVEL")
                    .or_else(|| ch.prop_i64("0xF4C3B4CE"))
                    .unwrap_or(1)
                    .clamp(1, 105) as u32;
                tiers.push(SetBonusTier {
                    pieces_required: count,
                    affix_name: affix.trim().to_ascii_lowercase(),
                    level,
                });
            }
        }
        tiers.sort_by_key(|t| t.pieces_required);
        Some(Self {
            id,
            display_name,
            tiers,
        })
    }
}

/// Parsed Transmuter recipe (`MEDIA/RECIPES/*.DAT`).
#[derive(Clone, Debug)]
pub struct RecipeDef {
    pub id: String,
    pub output_title: String,
    pub output_spawnclass: String,
    pub ingredient_type: String,
    pub ingredient_count: u8,
}

impl RecipeDef {
    pub fn parse_bytes(bytes: &[u8]) -> Option<Self> {
        let root = dat::parse_auto(bytes, Some(HashDict::builtin())).ok()?;
        let id = root.prop_str("NAME")?.trim().to_ascii_lowercase();
        if id.is_empty() {
            return None;
        }
        let output_title = root
            .prop_str("OUTPUT")
            .or_else(|| root.prop_str("0x2078DDD5"))
            .or_else(|| root.prop_str("DISPLAYNAME"))
            .map(|s| strip_tl2_color_codes(s.trim()))
            .unwrap_or_else(|| id.clone());
        let mut ingredient_type = String::new();
        let mut ingredient_count = 2u8;
        let mut output_spawnclass = String::new();
        for ch in &root.children {
            if let Some(ut) = ch.prop_str("UNITTYPE").filter(|s| !s.trim().is_empty()) {
                ingredient_type = ut.trim().to_ascii_lowercase();
                ingredient_count = ch
                    .prop_i64("COUNT")
                    .or_else(|| ch.prop_i64("0x0E16DD94"))
                    .unwrap_or(2)
                    .clamp(1, 6) as u8;
            }
            if let Some(sc) = ch
                .prop_str("SPAWNCLASS")
                .or_else(|| ch.prop_str("0x58353C2E"))
                .filter(|s| !s.trim().is_empty())
            {
                output_spawnclass = sc.trim().to_ascii_lowercase();
            }
        }
        Some(Self {
            id,
            output_title,
            output_spawnclass,
            ingredient_type,
            ingredient_count,
        })
    }
}

/// Piecewise linear scaling curve parsed from `MEDIA/GRAPHS/STATS/*.DAT`.
#[derive(Clone, Debug, Default)]
pub struct GraphCurve {
    pub name: String,
    pub points: Vec<(f32, f32)>,
}

impl GraphCurve {
    pub fn parse_bytes(bytes: &[u8]) -> Option<Self> {
        let root = dat::parse_auto(bytes, Some(HashDict::builtin())).ok()?;
        let name = root
            .prop_str("NAME")
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let mut points = Vec::new();
        for ch in &root.children {
            let x = ch.prop_f32("X").or_else(|| ch.prop_f32("0x00000078"));
            let y = ch.prop_f32("Y").or_else(|| ch.prop_f32("0x00000079"));
            if let (Some(xv), Some(yv)) = (x, y) {
                points.push((xv, yv));
            }
        }
        if points.is_empty() {
            return None;
        }
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        Some(Self { name, points })
    }

    /// Linearly interpolate `y(x)` clamped to curve endpoints.
    pub fn sample(&self, x: f32) -> f32 {
        if self.points.is_empty() {
            return 0.0;
        }
        if self.points.len() == 1 || x <= self.points[0].0 {
            return self.points[0].1;
        }
        let last = self.points.len() - 1;
        if x >= self.points[last].0 {
            return self.points[last].1;
        }
        let mut hi = 1;
        while hi < last && self.points[hi].0 < x {
            hi += 1;
        }
        let (x0, y0) = self.points[hi - 1];
        let (x1, y1) = self.points[hi];
        let t = ((x - x0) / (x1 - x0).max(1e-6)).clamp(0.0, 1.0);
        y0 + (y1 - y0) * t
    }
}

/// Parsed dungeon metadata (`MEDIA/DUNGEONS/*.DAT`).
#[derive(Clone, Debug)]
pub struct DungeonDef {
    pub id: String,
    pub display_name: String,
    pub dungeon_type: String,
    pub region: String,
    pub parent_dungeon: String,
    pub town_dungeon: String,
    pub min_level: u32,
    pub max_level: u32,
    pub ruleset: Option<String>,
    /// Ordered floor rulesets (`LEVEL0`, `LEVEL1`, ...) for multi-floor dungeons.
    pub floors: Vec<String>,
}

impl DungeonDef {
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
        let dungeon_type = root
            .prop_str("TYPE")
            .unwrap_or("DUNGEON")
            .trim()
            .to_ascii_uppercase();
        let parent_dungeon = root
            .prop_str("0x96DF0863")
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let town_dungeon = root
            .prop_str("0x29134695")
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let region = root
            .prop_str("REGION")
            .map(|s| s.trim().to_ascii_uppercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| town_dungeon.clone());
        let min_level = root
            .prop_i64("MINLEVEL")
            .or_else(|| root.prop_i64("0x50EE2F20"))
            .unwrap_or(1)
            .clamp(1, 105) as u32;
        let max_level = root
            .prop_i64("MAXLEVEL")
            .or_else(|| root.prop_i64("0x50EE2E36"))
            .unwrap_or(min_level as i64 + 3)
            .clamp(min_level as i64, 120) as u32;
        let mut floors = Vec::new();
        for ch in &root.children {
            for p in &ch.props {
                if let Some(s) = p.value.as_str() {
                    let norm = normalize_path(s);
                    if (norm.ends_with(".template")
                        || norm.ends_with(".layout")
                        || norm.ends_with(".levelset"))
                        && !floors.contains(&norm)
                    {
                        floors.push(norm);
                        break;
                    }
                }
            }
        }
        let ruleset = floors.first().cloned();
        Some(Self {
            id,
            display_name,
            dungeon_type,
            region,
            parent_dungeon,
            town_dungeon,
            min_level,
            max_level,
            ruleset,
            floors,
        })
    }
}

/// Lazy path index over `media/units/items/`, `media/affixes/`, `media/units/monsters/`,
/// `media/spawnclasses/`, `media/sets/`, `media/recipes/`, `media/dungeons/`, `media/quests/`,
/// and `media/graphs/stats/`.
#[derive(Clone, Debug, Default)]
pub struct ItemDatabase {
    buckets: HashMap<ItemSlotTag, Vec<String>>,
    by_name: HashMap<String, String>,
    cache: HashMap<String, Option<ItemTemplate>>,
    set_cache: HashMap<String, Option<SetDef>>,
    affix_cache: HashMap<String, Option<AffixDef>>,
    pub spawnclasses: HashMap<String, String>,
    pub sets: HashMap<String, String>,
    pub affixes: HashMap<String, String>,
    pub monsters: HashMap<String, String>,
    pub recipes: HashMap<String, String>,
    pub dungeons: HashMap<String, String>,
    pub quests: HashMap<String, String>,
    pub fish_items: Vec<String>,
    pub spell_scrolls: Vec<String>,
    pub stat_graphs: HashMap<String, String>,
    pub total_indexed: usize,
}

impl ItemDatabase {
    pub fn index(vfs: &Vfs) -> Self {
        let mut db = Self::default();
        for path in vfs.filter_suffixes(&[".dat"]) {
            if path.starts_with("media/units/items/") {
                let stem = path
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .trim_end_matches(".dat")
                    .to_string();
                if stem.starts_with("base") || stem.contains("test") || stem.contains("nospawn") {
                    continue;
                }
                if path.starts_with("media/units/items/fish/") {
                    db.fish_items.push(path.clone());
                } else if path.contains("/spells/") || stem.contains("spell_") {
                    db.spell_scrolls.push(path.clone());
                }
                db.by_name.insert(stem, path.clone());
                if let Some(slot) = ItemSlotTag::from_hint(&path, "") {
                    db.buckets.entry(slot).or_default().push(path);
                    db.total_indexed += 1;
                }
            } else if path.starts_with("media/spawnclasses/") {
                let stem = path
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .trim_end_matches(".dat")
                    .to_string();
                db.spawnclasses.insert(stem, path);
            } else if path.starts_with("media/sets/") {
                let stem = path
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .trim_end_matches(".dat")
                    .to_string();
                db.sets.insert(stem, path);
            } else if path.starts_with("media/affixes/") {
                let stem = path
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .trim_end_matches(".dat")
                    .to_string();
                db.affixes.insert(stem, path);
            } else if path.starts_with("media/units/monsters/") {
                let stem = path
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .trim_end_matches(".dat")
                    .to_string();
                if !stem.starts_with("base") {
                    db.monsters.insert(stem, path);
                }
            } else if path.starts_with("media/recipes/") {
                let stem = path
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .trim_end_matches(".dat")
                    .to_string();
                db.recipes.insert(stem, path);
            } else if path.starts_with("media/dungeons/") {
                let stem = path
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .trim_end_matches(".dat")
                    .to_string();
                db.dungeons.insert(stem, path);
            } else if path.starts_with("media/quests/") {
                let stem = path
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .trim_end_matches(".dat")
                    .to_string();
                db.quests.insert(stem, path);
            } else if path.starts_with("media/graphs/stats/") {
                let stem = path
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .trim_end_matches(".dat")
                    .to_string();
                db.stat_graphs.insert(stem, path);
            }
        }
        db.fish_items.sort();
        db.spell_scrolls.sort();
        db
    }

    pub fn get_set(&mut self, vfs: &Vfs, set_id: &str) -> Option<SetDef> {
        let key = set_id.to_ascii_lowercase();
        if let Some(hit) = self.set_cache.get(&key) {
            return hit.clone();
        }
        let path = self.sets.get(&key)?.clone();
        let parsed = vfs.read(&path).ok().and_then(|b| SetDef::parse_bytes(&b));
        if self.set_cache.len() > 128 {
            self.set_cache.clear();
        }
        self.set_cache.insert(key, parsed.clone());
        parsed
    }

    pub fn get_affix(&mut self, vfs: &Vfs, affix_name: &str) -> Option<AffixDef> {
        let key = affix_name.to_ascii_lowercase();
        if let Some(hit) = self.affix_cache.get(&key) {
            return hit.clone();
        }
        let path = self.affixes.get(&key)?.clone();
        let parsed = vfs.read(&path).ok().and_then(|b| AffixDef::parse_bytes(&b));
        if self.affix_cache.len() > 256 {
            self.affix_cache.clear();
        }
        self.affix_cache.insert(key, parsed.clone());
        parsed
    }

    pub fn load_fish_at(&self, vfs: &Vfs, index: usize) -> Option<FishDef> {
        let path = self.fish_items.get(index)?;
        let raw = vfs.read(path).ok()?;
        FishDef::parse_bytes(&raw)
    }

    pub fn load_all_sets(&self, vfs: &Vfs) -> Vec<SetDef> {
        let mut keys: Vec<&String> = self.sets.keys().collect();
        keys.sort();
        keys.into_iter()
            .filter_map(|k| {
                let p = self.sets.get(k)?;
                vfs.read(p).ok().and_then(|b| SetDef::parse_bytes(&b))
            })
            .collect()
    }

    pub fn load_all_fish(&self, vfs: &Vfs) -> Vec<FishDef> {
        self.fish_items
            .iter()
            .filter_map(|p| vfs.read(p).ok().and_then(|b| FishDef::parse_bytes(&b)))
            .collect()
    }

    pub fn load_monster(&self, vfs: &Vfs, name: &str) -> Option<MonsterDef> {
        let path = self.monsters.get(&name.to_ascii_lowercase())?;
        let raw = vfs.read(path).ok()?;
        MonsterDef::parse_bytes(&raw)
    }

    pub fn load_all_dungeons(&self, vfs: &Vfs) -> Vec<DungeonDef> {
        let mut keys: Vec<&String> = self.dungeons.keys().collect();
        keys.sort();
        keys.into_iter()
            .filter_map(|k| {
                let p = self.dungeons.get(k)?;
                vfs.read(p).ok().and_then(|b| DungeonDef::parse_bytes(&b))
            })
            .collect()
    }

    pub fn load_all_quests(&self, vfs: &Vfs) -> Vec<QuestDef> {
        let mut keys: Vec<&String> = self.quests.keys().collect();
        keys.sort();
        keys.into_iter()
            .filter_map(|k| {
                let p = self.quests.get(k)?;
                vfs.read(p).ok().and_then(|b| QuestDef::parse_bytes(&b))
            })
            .collect()
    }

    pub fn load_graph(&self, vfs: &Vfs, name: &str) -> Option<GraphCurve> {
        let path = self.stat_graphs.get(&name.to_ascii_lowercase())?;
        let raw = vfs.read(path).ok()?;
        GraphCurve::parse_bytes(&raw)
    }

    pub fn load_dungeon(&self, vfs: &Vfs, name: &str) -> Option<DungeonDef> {
        let path = self.dungeons.get(&name.to_ascii_lowercase())?;
        let raw = vfs.read(path).ok()?;
        DungeonDef::parse_bytes(&raw)
    }

    pub fn load_recipe(&self, vfs: &Vfs, name: &str) -> Option<RecipeDef> {
        let path = self.recipes.get(&name.to_ascii_lowercase())?;
        let raw = vfs.read(path).ok()?;
        RecipeDef::parse_bytes(&raw)
    }

    pub fn get_by_path(&mut self, vfs: &Vfs, path: &str) -> Option<ItemTemplate> {
        let norm = normalize_path(path);
        if let Some(hit) = self.cache.get(&norm) {
            return hit.clone();
        }
        let parsed = ItemTemplate::load(vfs, &norm);
        if self.cache.len() > 256 {
            self.cache.clear();
        }
        self.cache.insert(norm, parsed.clone());
        parsed
    }

    pub fn get_by_name(&mut self, vfs: &Vfs, name: &str) -> Option<ItemTemplate> {
        let p = self.by_name.get(&name.to_ascii_lowercase())?.clone();
        self.get_by_path(vfs, &p)
    }

    /// Deterministically pick and lazily parse a real item template in `slot` (trying up to 6
    /// candidates so `NOSPAWN` stubs are skipped).
    pub fn pick_slot(&mut self, vfs: &Vfs, slot: ItemSlotTag, seed: u64) -> Option<ItemTemplate> {
        let len = self.buckets.get(&slot)?.len();
        if len == 0 {
            return None;
        }
        for attempt in 0..6u64 {
            let idx = (seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(attempt * 17 + 1)
                >> 16) as usize
                % len;
            let path = self.buckets.get(&slot)?[idx].clone();
            if let Some(tpl) = self.get_by_path(vfs, &path) {
                if !tpl.display_name.is_empty() {
                    return Some(tpl);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn strips_tl2_color_tags() {
        assert_eq!(
            strip_tl2_color_codes("Speak to |cFFFFBA00Destroyer|u now.\\nGo!"),
            "Speak to Destroyer now.\nGo!"
        );
    }

    #[test]
    fn item_template_inherits_basefile_and_quest_parses() {
        let dir = std::env::temp_dir().join(format!("openrunic_rpg_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("media/units/items/2haxe")).unwrap();
        fs::write(
            dir.join("media/units/items/2haxe/base_2haxe.dat"),
            "[UNIT]\n<STRING>UNITTYPE:NORMAL 2HAXE\n<INTEGER>MINDAMAGE:100\n<INTEGER>MAXDAMAGE:150\n[/UNIT]\n",
        )
        .unwrap();
        fs::write(
            dir.join("media/units/items/2haxe/axe_01.dat"),
            "[UNIT]\n<STRING>BASEFILE:media/units/items/2haxe/base_2haxe.dat\n<STRING>NAME:axe_01\n<TRANSLATE>DISPLAYNAME:Iron Cleaver\n<INTEGER>LEVEL:3\n<STRING>ICON:icon_weapon_ax\n<STRING>RESOURCEDIRECTORY:media/models/weapons/_Greataxes\n<STRING>MESHFILE:greataxe01\n[/UNIT]\n",
        )
        .unwrap();
        let mut vfs = Vfs::new();
        vfs.mount_dir(&dir.join("media"), "media").unwrap();
        let mut db = ItemDatabase::index(&vfs);
        assert_eq!(db.total_indexed, 1);
        let tpl = db.get_by_name(&vfs, "axe_01").unwrap();
        assert_eq!(tpl.display_name, "Iron Cleaver");
        assert_eq!(tpl.slot, ItemSlotTag::MainHand);
        assert_eq!(
            tpl.mesh.as_deref(),
            Some("media/models/weapons/_greataxes/greataxe01.mesh")
        );
        assert!(tpl.min_dmg >= 10.0);

        let sc = SpawnClassTemplate::parse_bytes(
            b"[SC]\n<STRING>NAME:ARMOR\n[E]\n<STRING>SPAWNCLASS:CHEST\n<INTEGER>WEIGHT:3\n[/E]\n[/SC]",
        )
        .unwrap();
        assert_eq!(sc.pick(0), Some("chest"));

        let q = QuestDef::parse_bytes(
            b"[0x0F3B9E34]\n<STRING>NAME:q_test\n<TRANSLATE>DISPLAYNAME:*Hunt |cFFFF0000Grell|u\n<INTEGER>0xEF184DCC:30\n<INTEGER>0xA7618841:75\n[/0x0F3B9E34]",
        )
        .unwrap();
        assert_eq!(q.title, "Hunt Grell");
        assert_eq!(q.reward_gold, 75);

        let set = SetDef::parse_bytes(
            b"[SET]\n<STRING>NAME:BLOOD_TEST\n<TRANSLATE>DISPLAYNAME:Blood Leather\n[AFFIX]\n<INTEGER>COUNT:2\n<INTEGER>LEVEL:25\n<STRING>AFFIX:UNIQUE_CRIT_CHANCE3\n[/AFFIX]\n[/SET]",
        )
        .unwrap();
        assert_eq!(set.display_name, "Blood Leather");
        assert_eq!(set.tiers.len(), 1);
        assert_eq!(set.tiers[0].pieces_required, 2);

        let curve = GraphCurve::parse_bytes(
            b"[GRAPH]\n<STRING>NAME:armor_test\n[POINT]\n<FLOAT>X:1\n<FLOAT>Y:10\n[/POINT]\n[POINT]\n<FLOAT>X:5\n<FLOAT>Y:50\n[/POINT]\n[/GRAPH]",
        )
        .unwrap();
        assert!((curve.sample(3.0) - 30.0).abs() < 1e-3);

        let dng = DungeonDef::parse_bytes(
            b"[DUNGEON]\n<STRING>NAME:Mapworks\n<TRANSLATE>DISPLAYNAME:The Mapworks\n<STRING>TYPE:TOWN\n<INTEGER>MINLEVEL:51\n<INTEGER>MAXLEVEL:100\n[0x6D01D83C]\n<STRING>RULESET:media/layouts/maproom/rules.template\n[/0x6D01D83C]\n[/DUNGEON]",
        )
        .unwrap();
        assert_eq!(dng.display_name, "The Mapworks");
        assert_eq!(dng.min_level, 51);
        assert_eq!(dng.floors.len(), 1);

        let aff = AffixDef::parse_bytes(
            b"[AFFIX]\n<STRING>NAME:UNIQUE_CRIT_CHANCE3\n[EFFECT]\n<STRING>TYPE:CRITICAL CHANCE\n<FLOAT>MIN:6\n<FLOAT>MAX:6\n[/EFFECT]\n[/AFFIX]",
        )
        .unwrap();
        assert_eq!(aff.effects.len(), 1);
        assert_eq!(aff.effects[0].effect_type, "CRITICAL CHANCE");
        assert!((aff.effects[0].min - 6.0).abs() < 1e-4);

        let fish = FishDef::parse_bytes(
            b"[UNIT]\n<STRING>NAME:fish_dog_return\n<TRANSLATE>DISPLAYNAME:Dogfish\n<INTEGER>VALUE:500\n[EFFECT]\n<STRING>NAME:dog\n<STRING>TYPE:TRANSFORM PERMANENT\n[/EFFECT]\n[/UNIT]",
        )
        .unwrap();
        assert!(fish.permanent);
        assert!(fish.is_return_fish);

        let mob = MonsterDef::parse_bytes(
            b"[UNIT]\n<STRING>NAME:C_Sturm_Caster01\n<TRANSLATE>DISPLAYNAME:Runecaller\n<STRING>0x06BB6E44:RANGEDCASTER\n<INTEGER>ARMOR:120\n<INTEGER>0x61F25E7E:100\n<INTEGER>0xDB0FCFA6:50\n<INTEGER>0x89AD5F5F:80\n<INTEGER>0x85142829:150\n[/UNIT]",
        )
        .unwrap();
        assert_eq!(mob.ai_archetype, "RANGEDCASTER");
        assert_eq!(mob.elem_armor, [100.0, 50.0, 80.0, 150.0]);

        let _ = fs::remove_dir_all(&dir);
    }
}
