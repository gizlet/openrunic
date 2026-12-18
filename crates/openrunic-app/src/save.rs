//! Zero-dependency versioned JSON save/load stored under `$GIZLET_SAVE_DIR/openrunic_save.json`.
#![allow(dead_code)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SAVE_SCHEMA_VERSION: u32 = 1;
pub const SAVE_FILENAME: &str = "openrunic_save.json";

#[derive(Clone, Debug, PartialEq)]
pub struct SaveData {
    pub schema: u32,
    pub name: String,
    pub class_id: u8,
    pub layout: String,
    pub pos: [f32; 3],
    pub yaw: f32,
    pub hp: f32,
    pub max_hp: f32,
    pub mp: f32,
    pub max_mp: f32,
    pub level: u32,
    pub xp: u32,
    pub gold: u32,
    pub visited_zones: Vec<String>,
    pub saved_epoch_secs: u64,
}

impl SaveData {
    pub fn file_path(save_dir: &Path) -> PathBuf {
        save_dir.join(SAVE_FILENAME)
    }

    pub fn exists(save_dir: &Path) -> bool {
        Self::file_path(save_dir).is_file()
    }

    pub fn now_epoch_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    pub fn save(&self, save_dir: &Path) -> Result<PathBuf, String> {
        fs::create_dir_all(save_dir).map_err(|e| format!("create save dir failed: {e}"))?;
        let path = Self::file_path(save_dir);
        let tmp = save_dir.join(format!("{SAVE_FILENAME}.tmp"));
        let json = self.to_json();
        fs::write(&tmp, json.as_bytes()).map_err(|e| format!("write save failed: {e}"))?;
        fs::rename(&tmp, &path).map_err(|e| format!("commit save failed: {e}"))?;
        Ok(path)
    }

    pub fn load(save_dir: &Path) -> Result<Self, String> {
        let path = Self::file_path(save_dir);
        let text = fs::read_to_string(&path).map_err(|e| format!("read save failed: {e}"))?;
        Self::from_json(&text)
    }

    pub fn to_json(&self) -> String {
        let mut s = String::with_capacity(512);
        s.push_str("{\n");
        s.push_str(&format!("  \"schema\": {},\n", self.schema));
        s.push_str(&format!("  \"name\": {},\n", json_str(&self.name)));
        s.push_str(&format!("  \"class_id\": {},\n", self.class_id));
        s.push_str(&format!("  \"layout\": {},\n", json_str(&self.layout)));
        s.push_str(&format!(
            "  \"pos\": [{:.4}, {:.4}, {:.4}],\n",
            self.pos[0], self.pos[1], self.pos[2]
        ));
        s.push_str(&format!("  \"yaw\": {:.5},\n", self.yaw));
        s.push_str(&format!("  \"hp\": {:.2},\n", self.hp));
        s.push_str(&format!("  \"max_hp\": {:.2},\n", self.max_hp));
        s.push_str(&format!("  \"mp\": {:.2},\n", self.mp));
        s.push_str(&format!("  \"max_mp\": {:.2},\n", self.max_mp));
        s.push_str(&format!("  \"level\": {},\n", self.level));
        s.push_str(&format!("  \"xp\": {},\n", self.xp));
        s.push_str(&format!("  \"gold\": {},\n", self.gold));
        let zones: Vec<String> = self.visited_zones.iter().map(|z| json_str(z)).collect();
        s.push_str(&format!("  \"visited_zones\": [{}],\n", zones.join(", ")));
        s.push_str(&format!(
            "  \"saved_epoch_secs\": {}\n",
            self.saved_epoch_secs
        ));
        s.push_str("}\n");
        s
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        let map = parse_flat_json_object(text)?;
        let get = |k: &str| map.get(k).map(String::as_str);
        let schema: u32 = get("schema")
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| "missing or invalid save schema".to_string())?;
        if schema != SAVE_SCHEMA_VERSION {
            return Err(format!("unsupported save schema version {schema}"));
        }
        let pos_vals = get("pos")
            .and_then(parse_f32_array)
            .filter(|v| v.len() == 3)
            .ok_or_else(|| "invalid save pos".to_string())?;
        Ok(Self {
            schema,
            name: map
                .get("name")
                .cloned()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Hero".into()),
            class_id: get("class_id").and_then(|v| v.parse().ok()).unwrap_or(3),
            layout: map.get("layout").cloned().unwrap_or_default(),
            pos: [pos_vals[0], pos_vals[1], pos_vals[2]],
            yaw: get("yaw").and_then(|v| v.parse().ok()).unwrap_or(0.0),
            hp: get("hp").and_then(|v| v.parse().ok()).unwrap_or(100.0),
            max_hp: get("max_hp").and_then(|v| v.parse().ok()).unwrap_or(100.0),
            mp: get("mp").and_then(|v| v.parse().ok()).unwrap_or(50.0),
            max_mp: get("max_mp").and_then(|v| v.parse().ok()).unwrap_or(50.0),
            level: get("level").and_then(|v| v.parse().ok()).unwrap_or(1),
            xp: get("xp").and_then(|v| v.parse().ok()).unwrap_or(0),
            gold: get("gold").and_then(|v| v.parse().ok()).unwrap_or(0),
            visited_zones: get("visited_zones")
                .map(parse_str_array)
                .unwrap_or_default(),
            saved_epoch_secs: get("saved_epoch_secs")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
        })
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
        if t.is_empty() {
            continue;
        }
        out.push(t.parse::<f32>().ok()?);
    }
    Some(out)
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
    fn save_data_roundtrips_json_and_disk() {
        let dir = std::env::temp_dir().join(format!("openrunic_save_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let orig = SaveData {
            schema: SAVE_SCHEMA_VERSION,
            name: "Thor \"Iron\"".into(),
            class_id: 2,
            layout: "media/layouts/act1_town/1x1single_room_a/act1_town.layout".into(),
            pos: [28.9, 2.75, 46.7],
            yaw: -std::f32::consts::FRAC_PI_4,
            hp: 88.5,
            max_hp: 120.0,
            mp: 41.0,
            max_mp: 90.0,
            level: 3,
            xp: 145,
            gold: 310,
            visited_zones: vec!["act1_town.layout".into(), "pass2_lm_a.layout".into()],
            saved_epoch_secs: 1_766_000_000,
        };
        orig.save(&dir).unwrap();
        assert!(SaveData::exists(&dir));
        let loaded = SaveData::load(&dir).unwrap();
        assert_eq!(loaded.name, orig.name);
        assert_eq!(loaded.class_id, orig.class_id);
        assert_eq!(loaded.layout, orig.layout);
        assert!((loaded.pos[1] - orig.pos[1]).abs() < 1e-3);
        assert_eq!(loaded.gold, 310);
        assert_eq!(loaded.visited_zones, orig.visited_zones);
        let _ = fs::remove_dir_all(&dir);
    }
}
