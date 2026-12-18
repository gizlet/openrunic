//! Unit templates (`MEDIA/UNITS/*.DAT` with `BASEFILE` inheritance), `.ANIMATION` clip tables,
//! and soundbank `.DAT` definitions.

use std::collections::{HashMap, HashSet};

use crate::dat::{self, DatNode, HashDict};
use crate::vfs::Vfs;
use crate::{normalize_path, Result};

#[derive(Clone, Debug)]
pub struct UnitTemplate {
    pub path: String,
    pub base_file: Option<String>,
    pub name: String,
    pub display_name: String,
    pub unit_type: String,
    pub mesh: Option<String>,
    pub skeleton: Option<String>,
    pub animation_file: Option<String>,
    pub resource_dir: Option<String>,
    pub scale: f32,
    pub max_hp: f32,
    pub max_mp: f32,
    pub move_speed: f32,
    pub attack_range: f32,
    pub damage: f32,
    pub collision_radius: f32,
    pub alignment: String,
    pub props: HashMap<String, String>,
}

impl Default for UnitTemplate {
    fn default() -> Self {
        Self {
            path: String::new(),
            base_file: None,
            name: String::new(),
            display_name: String::new(),
            unit_type: String::new(),
            mesh: None,
            skeleton: None,
            animation_file: None,
            resource_dir: None,
            scale: 1.0,
            max_hp: 100.0,
            max_mp: 50.0,
            move_speed: 5.5,
            attack_range: 1.8,
            damage: 15.0,
            collision_radius: 0.55,
            alignment: "NEUTRAL".to_string(),
            props: HashMap::new(),
        }
    }
}

impl UnitTemplate {
    /// Load a unit template from `vfs`, resolving `BASEFILE` inheritance (cycle-guarded).
    pub fn load(vfs: &Vfs, path: &str, dict: Option<&HashDict>) -> Result<Self> {
        let mut visited = HashSet::new();
        load_unit_rec(vfs, path, dict, &mut visited, 0)
    }

    pub fn apply_dat(&mut self, node: &DatNode) {
        if let Some(v) = node.prop_str("NAME") {
            self.name = v.to_string();
        }
        if let Some(v) = node.prop_str("DISPLAYNAME") {
            self.display_name = v.to_string();
        }
        if let Some(v) = node.prop_str("UNITTYPE") {
            self.unit_type = v.to_string();
        }
        if let Some(v) = node.prop_str("RESOURCEDIRECTORY") {
            self.resource_dir = Some(normalize_path(v));
        }
        if let Some(v) = node.prop_str("MESHFILE").or_else(|| node.prop_str("MESH")) {
            self.mesh = Some(resolve_relative(self.resource_dir.as_deref(), v));
        }
        if let Some(v) = node.prop_str("SKELETONFILE") {
            self.skeleton = Some(resolve_relative(self.resource_dir.as_deref(), v));
        }
        if let Some(v) = node.prop_str("ANIMATIONFILE") {
            self.animation_file = Some(resolve_relative(self.resource_dir.as_deref(), v));
        }
        if let Some(v) = node.prop_f32("SCALE") {
            if v > 1e-4 {
                self.scale = v;
            }
        }
        if let Some(v) = node.prop_f32("HP").or_else(|| node.prop_f32("BASEHP")) {
            self.max_hp = v;
        }
        if let Some(v) = node.prop_f32("MANA").or_else(|| node.prop_f32("MP")) {
            self.max_mp = v;
        }
        if let Some(v) = node
            .prop_f32("RUNSPEED")
            .or_else(|| node.prop_f32("WALKSPEED"))
            .or_else(|| node.prop_f32("SPEED"))
        {
            self.move_speed = v;
        }
        if let Some(v) = node
            .prop_f32("ATTACKRANGE")
            .or_else(|| node.prop_f32("REACH"))
        {
            self.attack_range = v;
        }
        if let Some(v) = node
            .prop_f32("DAMAGE")
            .or_else(|| node.prop_f32("MINDAMAGE"))
        {
            self.damage = v;
        }
        if let Some(v) = node
            .prop_f32("COLLISIONRADIUS")
            .or_else(|| node.prop_f32("RADIUS"))
        {
            self.collision_radius = v;
        }
        if let Some(v) = node.prop_str("ALIGNMENT") {
            self.alignment = v.to_ascii_uppercase();
        }
        for p in &node.props {
            self.props
                .insert(p.key.to_ascii_uppercase(), p.value.to_string());
        }
    }
}

fn load_unit_rec(
    vfs: &Vfs,
    path: &str,
    dict: Option<&HashDict>,
    visited: &mut HashSet<String>,
    depth: usize,
) -> Result<UnitTemplate> {
    let norm = normalize_path(path);
    let bytes = vfs.read(&norm)?;
    let node = dat::parse_auto(&bytes, dict)?;
    let base_file = node
        .prop_str("BASEFILE")
        .filter(|s| !s.is_empty())
        .map(normalize_path);

    let mut tpl = if let Some(ref bf) = base_file {
        if depth < 16 && visited.insert(bf.clone()) {
            let parent = load_unit_rec(vfs, bf, dict, visited, depth + 1).unwrap_or_default();
            visited.remove(bf);
            parent
        } else {
            UnitTemplate::default()
        }
    } else {
        UnitTemplate::default()
    };
    tpl.path = norm;
    tpl.base_file = base_file;
    tpl.apply_dat(&node);
    if tpl.display_name.is_empty() {
        tpl.display_name = tpl.name.clone();
    }
    Ok(tpl)
}

fn resolve_relative(dir: Option<&str>, file: &str) -> String {
    let f = normalize_path(file);
    if f.contains('/') {
        f
    } else if let Some(d) = dir {
        normalize_path(&format!("{}/{}", d.trim_end_matches('/'), f))
    } else {
        f
    }
}

#[derive(Clone, Debug)]
pub struct AnimationClipDef {
    pub name: String,
    pub anim_type: String,
    pub file: String,
    pub looping: bool,
    pub speed: f32,
}

#[derive(Clone, Debug, Default)]
pub struct AnimationSet {
    pub clips: Vec<AnimationClipDef>,
}

impl AnimationSet {
    pub fn from_dat(root: &DatNode) -> Self {
        let mut set = Self::default();
        for c in &root.children {
            if c.name.eq_ignore_ascii_case("ANIMATION") {
                set.clips.push(AnimationClipDef {
                    name: c.prop_str("NAME").unwrap_or("").to_string(),
                    anim_type: c.prop_str("TYPE").unwrap_or("").to_ascii_uppercase(),
                    file: c.prop_str("FILE").map(normalize_path).unwrap_or_default(),
                    looping: c.prop_bool("LOOP").unwrap_or(true),
                    speed: c.prop_f32("SPEED").unwrap_or(1.0),
                });
            }
        }
        set
    }

    pub fn find_by_type(&self, anim_type: &str) -> Option<&AnimationClipDef> {
        let u = anim_type.to_ascii_uppercase();
        self.clips.iter().find(|c| c.anim_type == u)
    }
}

#[derive(Clone, Debug)]
pub struct SoundDef {
    pub name: String,
    pub files: Vec<String>,
    pub volume: f32,
    pub looping: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SoundBank {
    pub sounds: HashMap<String, SoundDef>,
}

impl SoundBank {
    pub fn from_dat(root: &DatNode) -> Self {
        let mut bank = Self::default();
        for c in &root.children {
            if c.name.eq_ignore_ascii_case("SOUND") {
                let name = c.prop_str("NAME").unwrap_or("").to_string();
                let files: Vec<String> = c
                    .props_named("FILE")
                    .filter_map(|v| v.as_str())
                    .map(normalize_path)
                    .collect();
                if !name.is_empty() && !files.is_empty() {
                    bank.sounds.insert(
                        name.to_ascii_lowercase(),
                        SoundDef {
                            name,
                            files,
                            volume: c.prop_f32("VOLUME").unwrap_or(1.0),
                            looping: c.prop_bool("LOOP").unwrap_or(false),
                        },
                    );
                }
            }
        }
        bank
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn unit_template_basefile_inheritance() {
        let dir = std::env::temp_dir().join(format!("openrunic_units_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("MEDIA/UNITS")).unwrap();
        fs::write(
            dir.join("MEDIA/UNITS/BASE.DAT"),
            "[UNIT]\n<STRING>RESOURCEDIRECTORY:MEDIA/MODELS/HERO\n<FLOAT>HP:120\n<FLOAT>RUNSPEED:6.0\n[/UNIT]\n",
        )
        .unwrap();
        fs::write(
            dir.join("MEDIA/UNITS/KNIGHT.DAT"),
            "[UNIT]\n<STRING>BASEFILE:MEDIA/UNITS/BASE.DAT\n<STRING>NAME:Knight\n<STRING>MESHFILE:knight.mesh\n<FLOAT>HP:200\n[/UNIT]\n",
        )
        .unwrap();

        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let u = UnitTemplate::load(&vfs, "MEDIA/UNITS/KNIGHT.DAT", None).unwrap();
        assert_eq!(u.name, "Knight");
        assert_eq!(u.max_hp, 200.0);
        assert_eq!(u.move_speed, 6.0);
        assert_eq!(u.mesh.as_deref(), Some("media/models/hero/knight.mesh"));
        let _ = fs::remove_dir_all(&dir);
    }
}
