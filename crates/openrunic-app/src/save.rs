//! Zero-dependency native multi-slot JSON save suite (`schema = 2`):
//! - `saves/slot_<0..5>.json` (with `.bak` backup & automatic atomic rename)
//! - `shared_stash.json` (cross-character gold & 16-slot stash tags)
//! - `settings.json` (language, audio volumes, telemetry visibility, last active slot)
//!
//! Also migrates legacy M1 single-file `openrunic_save.json` into slot 0 automatically.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SAVE_SCHEMA_VERSION: u32 = 3;
pub const MAX_SAVE_SLOTS: usize = 6;
const LEGACY_SAVE_FILENAME: &str = "openrunic_save.json";
const SETTINGS_FILENAME: &str = "settings.json";
const STASH_FILENAME: &str = "shared_stash.json";

#[derive(Clone, Debug, PartialEq)]
pub struct SaveData {
    pub schema: u32,
    pub slot: usize,
    pub name: String,
    pub class_id: u8,
    pub gender: u8,
    pub style_id: u8,
    pub pet_id: u8,
    pub pet_name: String,
    pub difficulty: u8,
    pub ng_plus: u8,
    pub hardcore: bool,
    pub dead: bool,
    pub layout: String,
    pub world_seed: u64,
    pub pos: [f32; 3],
    pub yaw: f32,
    pub hp: f32,
    pub max_hp: f32,
    pub mp: f32,
    pub max_mp: f32,
    pub level: u32,
    pub xp: u32,
    pub gold: u32,
    pub stat_points: u32,
    pub strength: u32,
    pub dexterity: u32,
    pub focus: u32,
    pub vitality: u32,
    pub potions_hp: u32,
    pub potions_mp: u32,
    pub playtime_secs: f32,
    pub visited_zones: Vec<String>,
    pub opened_props: Vec<u64>,
    pub active_quests: Vec<String>,
    pub completed_quests: Vec<String>,
    pub seen_tutorials: Vec<String>,
    pub equipped_items: Vec<String>,
    pub weapon_set_b: Vec<String>,
    pub using_weapon_set_b: bool,
    pub bag_items: Vec<String>,
    pub id_scrolls: u32,
    pub tp_scrolls: u32,
    pub skill_points: u32,
    pub learned_skills: Vec<String>,
    pub hotbar: Vec<String>,
    pub hero_spells: Vec<String>,
    pub pet_spells: Vec<String>,
    /// Active fish transform on the pet (`"{form_id}:perm"` or `"{form_id}:{rem_secs}"`).
    pub pet_transform: String,
    /// Persisted pet combat stance (`0 = Aggressive`, `1 = Defensive`, `2 = Passive`).
    pub pet_stance: u8,
    /// Active hero specialty fish buff (`"{form_id}:{rem_secs}"`).
    pub fish_buff: String,
    /// Active Mapworks scroll descriptor (`"{scroll_idx}:{ng_plus}"`).
    pub active_map: String,
    pub saved_epoch_secs: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UserSettings {
    pub lang: String, // "en" | "zh-CN"
    pub music_volume: f32,
    pub sfx_volume: f32,
    pub render_scale: Option<f32>,
    pub show_telemetry: bool,
    pub last_slot: Option<usize>,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            lang: "en".into(),
            music_volume: 0.35,
            sfx_volume: 0.55,
            render_scale: None,
            show_telemetry: true,
            last_slot: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SharedStash {
    pub gold: u32,
    pub items: Vec<String>,
}

fn atomic_write(path: &Path, content: &str, keep_backup: bool) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create save dir failed: {e}"))?;
    }
    if keep_backup && path.is_file() {
        let bak = path.with_extension("json.bak");
        let _ = fs::copy(path, bak);
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, content.as_bytes()).map_err(|e| format!("write save failed: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| format!("commit save failed: {e}"))?;
    Ok(())
}

impl SaveData {
    pub fn slot_path(save_dir: &Path, slot: usize) -> PathBuf {
        save_dir
            .join("saves")
            .join(format!("slot_{}.json", slot.min(MAX_SAVE_SLOTS - 1)))
    }

    pub fn now_epoch_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    /// Migrate legacy M1 `openrunic_save.json` into `saves/slot_0.json` if present and slot 0 is empty.
    pub fn migrate_legacy(save_dir: &Path) {
        let legacy = save_dir.join(LEGACY_SAVE_FILENAME);
        let slot0 = Self::slot_path(save_dir, 0);
        if legacy.is_file() && !slot0.is_file() {
            if let Ok(text) = fs::read_to_string(&legacy) {
                if let Ok(mut sd) = Self::from_json(&text) {
                    sd.slot = 0;
                    sd.schema = SAVE_SCHEMA_VERSION;
                    if sd.save_slot(save_dir, 0).is_ok() {
                        let _ = fs::rename(&legacy, save_dir.join("openrunic_save.v1.bak"));
                    }
                }
            }
        }
    }

    pub fn list_slots(save_dir: &Path) -> Vec<SaveData> {
        Self::migrate_legacy(save_dir);
        let mut out = Vec::new();
        for slot in 0..MAX_SAVE_SLOTS {
            if let Ok(mut sd) = Self::load_slot(save_dir, slot) {
                sd.slot = slot;
                out.push(sd);
            }
        }
        out.sort_by_key(|a| std::cmp::Reverse(a.saved_epoch_secs));
        out
    }

    pub fn first_free_slot(save_dir: &Path) -> usize {
        Self::migrate_legacy(save_dir);
        for slot in 0..MAX_SAVE_SLOTS {
            if !Self::slot_path(save_dir, slot).is_file() {
                return slot;
            }
        }
        // Overwrite oldest slot when full.
        Self::list_slots(save_dir)
            .last()
            .map(|s| s.slot)
            .unwrap_or(0)
    }

    pub fn save_slot(&self, save_dir: &Path, slot: usize) -> Result<PathBuf, String> {
        let path = Self::slot_path(save_dir, slot);
        let mut copy = self.clone();
        copy.slot = slot.min(MAX_SAVE_SLOTS - 1);
        copy.schema = SAVE_SCHEMA_VERSION;
        atomic_write(&path, &copy.to_json(), true)?;
        Ok(path)
    }

    pub fn load_slot(save_dir: &Path, slot: usize) -> Result<Self, String> {
        let path = Self::slot_path(save_dir, slot);
        let text = fs::read_to_string(&path).map_err(|e| format!("read save failed: {e}"))?;
        let mut sd = Self::from_json(&text)?;
        sd.slot = slot;
        Ok(sd)
    }

    pub fn delete_slot(save_dir: &Path, slot: usize) {
        let path = Self::slot_path(save_dir, slot);
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(path.with_extension("json.bak"));
    }

    pub fn to_json(&self) -> String {
        let mut s = String::with_capacity(1024);
        s.push_str("{\n");
        let mut field = |k: &str, v: String, comma: bool| {
            s.push_str("  \"");
            s.push_str(k);
            s.push_str("\": ");
            s.push_str(&v);
            if comma {
                s.push(',');
            }
            s.push('\n');
        };
        let str_arr = |xs: &[String]| {
            let items: Vec<String> = xs.iter().map(|z| json_str(z)).collect();
            format!("[{}]", items.join(", "))
        };
        let u64_arr = |xs: &[u64]| {
            let items: Vec<String> = xs.iter().map(|z| z.to_string()).collect();
            format!("[{}]", items.join(", "))
        };
        field("schema", self.schema.to_string(), true);
        field("slot", self.slot.to_string(), true);
        field("name", json_str(&self.name), true);
        field("class_id", self.class_id.to_string(), true);
        field("gender", self.gender.to_string(), true);
        field("style_id", self.style_id.to_string(), true);
        field("pet_id", self.pet_id.to_string(), true);
        field("pet_name", json_str(&self.pet_name), true);
        field("difficulty", self.difficulty.to_string(), true);
        field("ng_plus", self.ng_plus.to_string(), true);
        field("hardcore", self.hardcore.to_string(), true);
        field("dead", self.dead.to_string(), true);
        field("layout", json_str(&self.layout), true);
        field("world_seed", self.world_seed.to_string(), true);
        field(
            "pos",
            format!(
                "[{:.4}, {:.4}, {:.4}]",
                self.pos[0], self.pos[1], self.pos[2]
            ),
            true,
        );
        field("yaw", format!("{:.5}", self.yaw), true);
        field("hp", format!("{:.2}", self.hp), true);
        field("max_hp", format!("{:.2}", self.max_hp), true);
        field("mp", format!("{:.2}", self.mp), true);
        field("max_mp", format!("{:.2}", self.max_mp), true);
        field("level", self.level.to_string(), true);
        field("xp", self.xp.to_string(), true);
        field("gold", self.gold.to_string(), true);
        field("stat_points", self.stat_points.to_string(), true);
        field("strength", self.strength.to_string(), true);
        field("dexterity", self.dexterity.to_string(), true);
        field("focus", self.focus.to_string(), true);
        field("vitality", self.vitality.to_string(), true);
        field("potions_hp", self.potions_hp.to_string(), true);
        field("potions_mp", self.potions_mp.to_string(), true);
        field("playtime_secs", format!("{:.1}", self.playtime_secs), true);
        field("visited_zones", str_arr(&self.visited_zones), true);
        field("opened_props", u64_arr(&self.opened_props), true);
        field("active_quests", str_arr(&self.active_quests), true);
        field("completed_quests", str_arr(&self.completed_quests), true);
        field("seen_tutorials", str_arr(&self.seen_tutorials), true);
        field("equipped_items", str_arr(&self.equipped_items), true);
        field("weapon_set_b", str_arr(&self.weapon_set_b), true);
        field(
            "using_weapon_set_b",
            self.using_weapon_set_b.to_string(),
            true,
        );
        field("bag_items", str_arr(&self.bag_items), true);
        field("id_scrolls", self.id_scrolls.to_string(), true);
        field("tp_scrolls", self.tp_scrolls.to_string(), true);
        field("skill_points", self.skill_points.to_string(), true);
        field("learned_skills", str_arr(&self.learned_skills), true);
        field("hotbar", str_arr(&self.hotbar), true);
        field("hero_spells", str_arr(&self.hero_spells), true);
        field("pet_spells", str_arr(&self.pet_spells), true);
        field("pet_transform", json_str(&self.pet_transform), true);
        field("pet_stance", self.pet_stance.to_string(), true);
        field("fish_buff", json_str(&self.fish_buff), true);
        field("active_map", json_str(&self.active_map), true);
        field("saved_epoch_secs", self.saved_epoch_secs.to_string(), false);
        s.push_str("}\n");
        s
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        let map = parse_flat_json_object(text)?;
        let get = |k: &str| map.get(k).map(String::as_str);
        let schema: u32 = get("schema")
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| "missing or invalid save schema".to_string())?;
        if !(1..=SAVE_SCHEMA_VERSION).contains(&schema) {
            return Err(format!("unsupported save schema version {schema}"));
        }
        let pos_vals = get("pos")
            .and_then(parse_f32_array)
            .filter(|v| v.len() == 3)
            .ok_or_else(|| "invalid save pos".to_string())?;
        Ok(Self {
            schema,
            slot: get("slot").and_then(|v| v.parse().ok()).unwrap_or(0),
            name: map
                .get("name")
                .cloned()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Hero".into()),
            class_id: get("class_id").and_then(|v| v.parse().ok()).unwrap_or(3),
            gender: get("gender").and_then(|v| v.parse().ok()).unwrap_or(0),
            style_id: get("style_id").and_then(|v| v.parse().ok()).unwrap_or(0),
            pet_id: get("pet_id").and_then(|v| v.parse().ok()).unwrap_or(0),
            pet_name: map
                .get("pet_name")
                .cloned()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Fang".into()),
            difficulty: get("difficulty").and_then(|v| v.parse().ok()).unwrap_or(1),
            ng_plus: get("ng_plus").and_then(|v| v.parse().ok()).unwrap_or(0),
            hardcore: get("hardcore").is_some_and(|v| v == "true"),
            dead: get("dead").is_some_and(|v| v == "true"),
            layout: map.get("layout").cloned().unwrap_or_default(),
            world_seed: get("world_seed")
                .and_then(|v| v.parse().ok())
                .unwrap_or(2012),
            pos: [pos_vals[0], pos_vals[1], pos_vals[2]],
            yaw: get("yaw").and_then(|v| v.parse().ok()).unwrap_or(0.0),
            hp: get("hp").and_then(|v| v.parse().ok()).unwrap_or(100.0),
            max_hp: get("max_hp").and_then(|v| v.parse().ok()).unwrap_or(100.0),
            mp: get("mp").and_then(|v| v.parse().ok()).unwrap_or(50.0),
            max_mp: get("max_mp").and_then(|v| v.parse().ok()).unwrap_or(50.0),
            level: get("level").and_then(|v| v.parse().ok()).unwrap_or(1),
            xp: get("xp").and_then(|v| v.parse().ok()).unwrap_or(0),
            gold: get("gold").and_then(|v| v.parse().ok()).unwrap_or(0),
            stat_points: get("stat_points").and_then(|v| v.parse().ok()).unwrap_or(0),
            strength: get("strength").and_then(|v| v.parse().ok()).unwrap_or(10),
            dexterity: get("dexterity").and_then(|v| v.parse().ok()).unwrap_or(10),
            focus: get("focus").and_then(|v| v.parse().ok()).unwrap_or(10),
            vitality: get("vitality").and_then(|v| v.parse().ok()).unwrap_or(10),
            potions_hp: get("potions_hp").and_then(|v| v.parse().ok()).unwrap_or(3),
            potions_mp: get("potions_mp").and_then(|v| v.parse().ok()).unwrap_or(2),
            playtime_secs: get("playtime_secs")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0),
            visited_zones: get("visited_zones")
                .map(parse_str_array)
                .unwrap_or_default(),
            opened_props: get("opened_props").map(parse_u64_array).unwrap_or_default(),
            active_quests: get("active_quests")
                .map(parse_str_array)
                .unwrap_or_default(),
            completed_quests: get("completed_quests")
                .map(parse_str_array)
                .unwrap_or_default(),
            seen_tutorials: get("seen_tutorials")
                .map(parse_str_array)
                .unwrap_or_default(),
            equipped_items: get("equipped_items")
                .map(parse_str_array)
                .unwrap_or_default(),
            weapon_set_b: get("weapon_set_b").map(parse_str_array).unwrap_or_default(),
            using_weapon_set_b: get("using_weapon_set_b").is_some_and(|v| v == "true"),
            bag_items: get("bag_items").map(parse_str_array).unwrap_or_default(),
            id_scrolls: get("id_scrolls").and_then(|v| v.parse().ok()).unwrap_or(3),
            tp_scrolls: get("tp_scrolls").and_then(|v| v.parse().ok()).unwrap_or(3),
            skill_points: get("skill_points")
                .and_then(|v| v.parse().ok())
                .unwrap_or(1),
            learned_skills: get("learned_skills")
                .map(parse_str_array)
                .unwrap_or_default(),
            hotbar: get("hotbar").map(parse_str_array).unwrap_or_default(),
            hero_spells: get("hero_spells").map(parse_str_array).unwrap_or_default(),
            pet_spells: get("pet_spells").map(parse_str_array).unwrap_or_default(),
            pet_transform: map.get("pet_transform").cloned().unwrap_or_default(),
            pet_stance: get("pet_stance").and_then(|v| v.parse().ok()).unwrap_or(0),
            fish_buff: map.get("fish_buff").cloned().unwrap_or_default(),
            active_map: map.get("active_map").cloned().unwrap_or_default(),
            saved_epoch_secs: get("saved_epoch_secs")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
        })
    }
}

impl UserSettings {
    pub fn load(save_dir: &Path) -> Option<Self> {
        let text = fs::read_to_string(save_dir.join(SETTINGS_FILENAME)).ok()?;
        let map = parse_flat_json_object(&text).ok()?;
        Some(Self {
            lang: map
                .get("lang")
                .cloned()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "en".into()),
            music_volume: map
                .get("music_volume")
                .and_then(|v| v.parse::<f32>().ok())
                .unwrap_or(0.35)
                .clamp(0.0, 1.0),
            sfx_volume: map
                .get("sfx_volume")
                .and_then(|v| v.parse::<f32>().ok())
                .unwrap_or(0.55)
                .clamp(0.0, 1.0),
            render_scale: map
                .get("render_scale")
                .and_then(|v| v.parse::<f32>().ok())
                .map(|v| v.clamp(0.5, 1.0)),
            show_telemetry: map
                .get("show_telemetry")
                .map(|v| v != "false")
                .unwrap_or(true),
            last_slot: map
                .get("last_slot")
                .and_then(|v| v.parse::<usize>().ok())
                .filter(|&s| s < MAX_SAVE_SLOTS),
        })
    }

    pub fn save(&self, save_dir: &Path) -> Result<(), String> {
        let last = self
            .last_slot
            .map(|s| s.to_string())
            .unwrap_or_else(|| "null".into());
        let rscale = self
            .render_scale
            .map(|v| format!("{v:.2}"))
            .unwrap_or_else(|| "null".into());
        let json = format!(
            "{{\n  \"lang\": {},\n  \"music_volume\": {:.2},\n  \"sfx_volume\": {:.2},\n  \"render_scale\": {},\n  \"show_telemetry\": {},\n  \"last_slot\": {}\n}}\n",
            json_str(&self.lang),
            self.music_volume,
            self.sfx_volume,
            rscale,
            self.show_telemetry,
            last
        );
        atomic_write(&save_dir.join(SETTINGS_FILENAME), &json, false)
    }
}

impl SharedStash {
    pub fn load(save_dir: &Path) -> Self {
        let Ok(text) = fs::read_to_string(save_dir.join(STASH_FILENAME)) else {
            return Self::default();
        };
        let Ok(map) = parse_flat_json_object(&text) else {
            return Self::default();
        };
        Self {
            gold: map.get("gold").and_then(|v| v.parse().ok()).unwrap_or(0),
            items: map
                .get("items")
                .map(|s| parse_str_array(s))
                .unwrap_or_default(),
        }
    }

    pub fn save(&self, save_dir: &Path) -> Result<(), String> {
        let items: Vec<String> = self.items.iter().map(|i| json_str(i)).collect();
        let json = format!(
            "{{\n  \"gold\": {},\n  \"items\": [{}]\n}}\n",
            self.gold,
            items.join(", ")
        );
        atomic_write(&save_dir.join(STASH_FILENAME), &json, true)
    }

    pub const MAX_ITEMS: usize = 80;

    pub fn deposit_gold(&mut self, amount: u32, player_gold: &mut u32) -> u32 {
        let moved = amount.min(*player_gold);
        *player_gold -= moved;
        self.gold = self.gold.saturating_add(moved);
        moved
    }

    pub fn withdraw_gold(&mut self, amount: u32, player_gold: &mut u32) -> u32 {
        let moved = amount.min(self.gold);
        self.gold -= moved;
        *player_gold = player_gold.saturating_add(moved);
        moved
    }

    pub fn deposit_item(&mut self, item: String) -> bool {
        if self.items.len() >= Self::MAX_ITEMS {
            return false;
        }
        self.items.push(item);
        true
    }

    pub fn withdraw_item(&mut self, idx: usize) -> Option<String> {
        if idx < self.items.len() {
            Some(self.items.remove(idx))
        } else {
            None
        }
    }
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn parse_quoted(chars: &[char], i: &mut usize) -> Option<String> {
    if *i >= chars.len() || chars[*i] != '"' {
        return None;
    }
    *i += 1;
    let mut out = String::new();
    while *i < chars.len() {
        let c = chars[*i];
        *i += 1;
        if c == '"' {
            return Some(out);
        }
        if c == '\\' && *i < chars.len() {
            let esc = chars[*i];
            *i += 1;
            match esc {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            }
        } else {
            out.push(c);
        }
    }
    None
}

fn skip_ws(chars: &[char], i: &mut usize) {
    while *i < chars.len() && chars[*i].is_whitespace() {
        *i += 1;
    }
}

fn parse_flat_json_object(text: &str) -> Result<HashMap<String, String>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    skip_ws(&chars, &mut i);
    if i >= chars.len() || chars[i] != '{' {
        return Err("expected '{'".into());
    }
    i += 1;
    let mut map = HashMap::new();
    loop {
        skip_ws(&chars, &mut i);
        if i >= chars.len() {
            return Err("unterminated object".into());
        }
        if chars[i] == '}' {
            break;
        }
        let key = parse_quoted(&chars, &mut i).ok_or_else(|| "expected string key".to_string())?;
        skip_ws(&chars, &mut i);
        if i >= chars.len() || chars[i] != ':' {
            return Err("expected ':'".into());
        }
        i += 1;
        skip_ws(&chars, &mut i);
        if i >= chars.len() {
            return Err("expected value".into());
        }
        let val = if chars[i] == '"' {
            parse_quoted(&chars, &mut i).ok_or_else(|| "unterminated string".to_string())?
        } else if chars[i] == '[' {
            let start = i;
            let mut depth = 0usize;
            let mut in_str = false;
            while i < chars.len() {
                let c = chars[i];
                if in_str {
                    if c == '\\' {
                        i += 2;
                        continue;
                    }
                    if c == '"' {
                        in_str = false;
                    }
                } else if c == '"' {
                    in_str = true;
                } else if c == '[' {
                    depth += 1;
                } else if c == ']' {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                i += 1;
            }
            chars[start..i].iter().collect()
        } else {
            let start = i;
            while i < chars.len() && chars[i] != ',' && chars[i] != '}' && !chars[i].is_whitespace()
            {
                i += 1;
            }
            chars[start..i].iter().collect()
        };
        map.insert(key, val);
        skip_ws(&chars, &mut i);
        if i < chars.len() && chars[i] == ',' {
            i += 1;
        }
    }
    Ok(map)
}

fn parse_f32_array(s: &str) -> Option<Vec<f32>> {
    let inner = s.trim().strip_prefix('[')?.strip_suffix(']')?;
    let mut out = Vec::new();
    for part in inner.split(',') {
        let t = part.trim();
        if !t.is_empty() {
            out.push(t.parse::<f32>().ok()?);
        }
    }
    Some(out)
}

fn parse_u64_array(s: &str) -> Vec<u64> {
    let Some(inner) = s.trim().strip_prefix('[').and_then(|v| v.strip_suffix(']')) else {
        return Vec::new();
    };
    inner
        .split(',')
        .filter_map(|p| p.trim().parse::<u64>().ok())
        .collect()
}

fn parse_str_array(s: &str) -> Vec<String> {
    let Some(inner) = s.trim().strip_prefix('[').and_then(|v| v.strip_suffix(']')) else {
        return Vec::new();
    };
    let chars: Vec<char> = inner.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < chars.len() {
        skip_ws(&chars, &mut i);
        if let Some(item) = parse_quoted(&chars, &mut i) {
            out.push(item);
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_slot_v2_and_legacy_v1_migration() {
        let dir = std::env::temp_dir().join(format!("openrunic_save_v2_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // Legacy v1 file migrates to slot 0.
        let v1 = r#"{"schema": 1, "name": "OldHero", "class_id": 1, "layout": "act1_town.layout", "pos": [1.0, 2.0, 3.0], "yaw": 0.5, "hp": 90, "max_hp": 100, "mp": 40, "max_mp": 50, "level": 2, "xp": 10, "gold": 75, "visited_zones": [], "saved_epoch_secs": 100}"#;
        fs::write(dir.join(LEGACY_SAVE_FILENAME), v1).unwrap();
        let list = SaveData::list_slots(&dir);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "OldHero");
        assert_eq!(list[0].slot, 0);

        let mut s2 = list[0].clone();
        s2.name = "狼牙战士".into();
        s2.pet_name = "灰狼".into();
        s2.hardcore = true;
        s2.difficulty = 2;
        s2.active_quests = vec!["q_echo_pass:slay_foes=2".into()];
        s2.seen_tutorials = vec!["tut_move".into()];
        s2.equipped_items = vec!["v1|axe|Iron Axe|E0|0|1||||10.0|15.0|0.0|1|1|0|25|;".into()];
        s2.weapon_set_b =
            vec!["v1|hammer|Upgraded Hammer|E0|2|5||||22.0|30.0|0.0|1|1|2|90|;".into()];
        s2.using_weapon_set_b = true;
        s2.bag_items = vec!["v1|gem|Void Ember|G6:40|1|1||||0.0|0.0|0.0|0|1|0|30|;".into()];
        s2.id_scrolls = 4;
        s2.tp_scrolls = 2;
        s2.skill_points = 3;
        s2.learned_skills = vec!["eviscerate:2".into()];
        s2.hotbar = vec!["eviscerate".into(), "".into(), "".into()];
        s2.pet_transform = "5:perm".into();
        s2.pet_stance = 1;
        s2.fish_buff = "12:145.5".into();
        s2.active_map = "2:1".into();
        s2.saved_epoch_secs = 200;
        s2.save_slot(&dir, 1).unwrap();
        let loaded = SaveData::load_slot(&dir, 1).unwrap();
        assert_eq!(loaded.schema, SAVE_SCHEMA_VERSION);
        assert_eq!(loaded.name, "狼牙战士");
        assert_eq!(loaded.pet_name, "灰狼");
        assert!(loaded.hardcore);
        assert_eq!(loaded.active_quests, vec!["q_echo_pass:slay_foes=2"]);
        assert_eq!(loaded.equipped_items.len(), 1);
        assert_eq!(loaded.weapon_set_b.len(), 1);
        assert!(loaded.using_weapon_set_b);
        assert_eq!(loaded.bag_items.len(), 1);
        assert_eq!(
            (loaded.id_scrolls, loaded.tp_scrolls, loaded.skill_points),
            (4, 2, 3)
        );
        assert_eq!(loaded.learned_skills, vec!["eviscerate:2"]);
        assert_eq!(loaded.hotbar[0], "eviscerate");
        assert_eq!(loaded.pet_transform, "5:perm");
        assert_eq!(loaded.pet_stance, 1);
        assert_eq!(loaded.fish_buff, "12:145.5");
        assert_eq!(loaded.active_map, "2:1");
        let all = SaveData::list_slots(&dir);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].slot, 1);

        let cfg = UserSettings {
            lang: "zh-CN".into(),
            music_volume: 0.4,
            sfx_volume: 0.7,
            render_scale: Some(0.85),
            show_telemetry: false,
            last_slot: Some(1),
        };
        cfg.save(&dir).unwrap();
        assert_eq!(UserSettings::load(&dir).unwrap(), cfg);

        let mut stash = SharedStash {
            gold: 250,
            items: vec!["icons_void_ember3".into()],
        };
        let mut pgold = 80;
        assert_eq!(stash.deposit_gold(50, &mut pgold), 50);
        assert_eq!((stash.gold, pgold), (300, 30));
        assert_eq!(stash.withdraw_gold(100, &mut pgold), 100);
        assert_eq!((stash.gold, pgold), (200, 130));
        assert!(stash.deposit_item("iron_sword".into()));
        assert_eq!(stash.withdraw_item(1).as_deref(), Some("iron_sword"));
        stash.save(&dir).unwrap();
        assert_eq!(SharedStash::load(&dir), stash);

        let _ = fs::remove_dir_all(&dir);
    }
}
