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
        fn walk(
            n: &DatNode,
            summary: &mut String,
            obj: &mut String,
            dlg: &mut String,
            dungeon: &mut Option<String>,
        ) {
            if dungeon.is_none() {
                if let Some(d) = n.prop_str("DUNGEON").filter(|s| !s.trim().is_empty()) {
                    *dungeon = Some(d.trim().to_string());
                }
            }
            let un = n.name.to_ascii_uppercase();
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
                } else if (un == "0X5F2714CE" || un == "0X207B5E0F") && dlg.is_empty() {
                    *dlg = clean;
                }
            }
            for c in &n.children {
                walk(c, summary, obj, dlg, dungeon);
            }
        }
        walk(
            &root,
            &mut summary,
            &mut objective_hint,
            &mut dialog_text,
            &mut dungeon,
        );
        let reward_xp = root
            .prop_i64("REWARDXP")
            .or_else(|| root.prop_i64("0xEF184DCC"))
            .unwrap_or(80)
            .clamp(20, 50_000) as u32
            * 4;
        let reward_gold = root
            .prop_i64("REWARDGOLD")
            .or_else(|| root.prop_i64("0xA7618841"))
            .unwrap_or(100)
            .clamp(15, 50_000) as u32;
        Some(Self {
            id,
            title,
            summary,
            objective_hint,
            dialog_text,
            dungeon,
            reward_xp,
            reward_gold,
        })
    }
}

/// Lazy path index over `media/units/items/`, `media/spawnclasses/`, and `media/quests/`.
#[derive(Clone, Debug, Default)]
pub struct ItemDatabase {
    buckets: HashMap<ItemSlotTag, Vec<String>>,
    by_name: HashMap<String, String>,
    cache: HashMap<String, Option<ItemTemplate>>,
    pub spawnclasses: HashMap<String, String>,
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
            }
        }
        db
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

        let _ = fs::remove_dir_all(&dir);
    }
}
