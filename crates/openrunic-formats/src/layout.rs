//! Runic `.LAYOUT` (text or binary `.LAYOUT.CMP`) parser into [`LayoutScene`], with
//! cycle-guarded recursive `Layout Link` expansion.

use std::collections::{HashMap, HashSet};

use crate::dat::{self, DatNode, HashDict};
use crate::math::{Mat3, Quat, Transform, Vec3};
use crate::vfs::Vfs;
use crate::{normalize_path, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutObjectKind {
    Group,
    RoomPiece,
    Model,
    Particle,
    PointLight,
    DirectionalLight,
    Sound,
    PlayerSpawn,
    Monster,
    Npc,
    TriggerBox,
    Warp,
    Collision,
    Timeline,
    LogicGroup,
    LayoutLink,
    Unknown(String),
}

impl LayoutObjectKind {
    pub fn from_descriptor(desc: &str) -> Self {
        let lower = desc.trim().to_ascii_lowercase();
        match lower.as_str() {
            "group" | "folder" => Self::Group,
            "room piece" | "roompiece" => Self::RoomPiece,
            "model" | "static model" | "mesh" => Self::Model,
            "particle" | "particle effect" => Self::Particle,
            "point light" | "light" => Self::PointLight,
            "directional light" | "sun light" => Self::DirectionalLight,
            "sound" | "ambient sound" => Self::Sound,
            "player spawn" | "player start" | "playerspawn" => Self::PlayerSpawn,
            "monster" | "monster spawner" => Self::Monster,
            "npc" => Self::Npc,
            "trigger box" | "trigger" => Self::TriggerBox,
            "warp" | "warper" | "portal" => Self::Warp,
            "collision" | "collision box" | "blocker" => Self::Collision,
            "timeline" => Self::Timeline,
            "logic group" | "logic" => Self::LogicGroup,
            "layout link" | "layoutlink" | "layout link piece" => Self::LayoutLink,
            _ => Self::Unknown(desc.trim().to_string()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct LayoutObject {
    pub id: u64,
    pub name: String,
    pub kind: LayoutObjectKind,
    pub enabled: bool,
    pub transform: Transform,
    pub mesh: Option<String>,
    pub file: Option<String>,
    pub color: [f32; 4],
    pub range: f32,
    pub intensity: f32,
    pub extents: Vec3,
    pub props: HashMap<String, String>,
    pub children: Vec<LayoutObject>,
}

impl Default for LayoutObject {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            kind: LayoutObjectKind::Group,
            enabled: true,
            transform: Transform::IDENTITY,
            mesh: None,
            file: None,
            color: [1.0; 4],
            range: 8.0,
            intensity: 1.0,
            extents: Vec3::ONE,
            props: HashMap::new(),
            children: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct LayoutScene {
    pub source_path: String,
    pub ambient_color: Option<[f32; 3]>,
    pub fog_color: Option<[f32; 3]>,
    pub fog_near: Option<f32>,
    pub fog_far: Option<f32>,
    pub objects: Vec<LayoutObject>,
    pub link_cycles_skipped: usize,
}

impl LayoutScene {
    /// Load a `.LAYOUT` from the VFS and recursively expand `Layout Link` children (cycle-guarded).
    pub fn load(vfs: &Vfs, path: &str, dict: Option<&HashDict>) -> Result<Self> {
        let mut visited = HashSet::new();
        load_recursive(vfs, path, dict, &mut visited, 0)
    }

    /// Flatten all enabled objects with composed world transforms.
    pub fn flatten_enabled(&self) -> Vec<(Transform, &LayoutObject)> {
        let mut out = Vec::new();
        fn walk<'a>(
            parent: Transform,
            objs: &'a [LayoutObject],
            out: &mut Vec<(Transform, &'a LayoutObject)>,
        ) {
            for o in objs {
                if !o.enabled {
                    continue;
                }
                let world = parent.mul_transform(&o.transform);
                out.push((world, o));
                walk(world, &o.children, out);
            }
        }
        walk(Transform::IDENTITY, &self.objects, &mut out);
        out
    }
}

fn load_recursive(
    vfs: &Vfs,
    path: &str,
    dict: Option<&HashDict>,
    visited: &mut HashSet<String>,
    depth: usize,
) -> Result<LayoutScene> {
    let norm = normalize_path(path);
    let bytes = vfs.read(&norm)?;
    let root = dat::parse_auto(&bytes, dict)?;
    let mut scene = parse_layout_dat(&root, &norm);
    if depth >= 16 {
        return Ok(scene);
    }
    visited.insert(norm.clone());
    expand_links(
        vfs,
        &mut scene.objects,
        dict,
        visited,
        depth + 1,
        &mut scene.link_cycles_skipped,
    );
    visited.remove(&norm);
    Ok(scene)
}

fn expand_links(
    vfs: &Vfs,
    objects: &mut [LayoutObject],
    dict: Option<&HashDict>,
    visited: &mut HashSet<String>,
    depth: usize,
    cycles: &mut usize,
) {
    for obj in objects {
        if obj.kind == LayoutObjectKind::LayoutLink {
            if let Some(target) = obj.file.clone() {
                let norm = normalize_path(&target);
                if visited.contains(&norm) {
                    *cycles += 1;
                } else if let Ok(linked) = load_recursive(vfs, &norm, dict, visited, depth) {
                    *cycles += linked.link_cycles_skipped;
                    obj.children.extend(linked.objects);
                }
            }
        } else {
            expand_links(vfs, &mut obj.children, dict, visited, depth, cycles);
        }
    }
}

/// Convert a parsed `.LAYOUT` [`DatNode`] into a [`LayoutScene`].
pub fn parse_layout_dat(root: &DatNode, source_path: &str) -> LayoutScene {
    let mut scene = LayoutScene {
        source_path: source_path.to_string(),
        ..Default::default()
    };
    let mut objects = Vec::new();
    collect_objects(root, &mut objects, &mut scene);
    scene.objects = objects;
    scene
}

fn collect_objects(node: &DatNode, out: &mut Vec<LayoutObject>, scene: &mut LayoutScene) {
    let upper = node.name.to_ascii_uppercase();
    if upper == "BASEOBJECT" {
        out.push(parse_base_object(node, scene));
        return;
    }
    if upper == "PROPERTIES" {
        if let Some(c) = read_vec3_any(node, "AMBIENT", "AMBIENTCOLOR") {
            scene.ambient_color = Some(c.to_array());
        }
        if let Some(c) = read_vec3_any(node, "FOGCOLOR", "FOG COLOR") {
            scene.fog_color = Some(c.to_array());
        }
        if let Some(n) = node.prop_f32("FOGNEAR") {
            scene.fog_near = Some(n);
        }
        if let Some(f) = node.prop_f32("FOGFAR") {
            scene.fog_far = Some(f);
        }
    }
    for child in &node.children {
        collect_objects(child, out, scene);
    }
}

fn parse_base_object(node: &DatNode, scene: &mut LayoutScene) -> LayoutObject {
    let mut obj = LayoutObject::default();
    let props_node = node.child("PROPERTIES").unwrap_or(node);

    let desc = props_node
        .prop_str("DESCRIPTOR")
        .or_else(|| props_node.prop_str("TYPE"))
        .or_else(|| node.prop_str("DESCRIPTOR"))
        .unwrap_or("Group");
    obj.kind = LayoutObjectKind::from_descriptor(desc);
    obj.id = props_node
        .prop_i64("ID")
        .or_else(|| props_node.prop_i64("GUID"))
        .unwrap_or(0) as u64;
    obj.name = props_node
        .prop_str("NAME")
        .or_else(|| node.prop_str("NAME"))
        .unwrap_or("")
        .to_string();
    obj.enabled = props_node.prop_bool("ENABLED").unwrap_or(true);

    // Position: either POSITION (x, y, z) or X/Y/Z
    let pos = read_vec3_prop(props_node, "POSITION").unwrap_or_else(|| {
        Vec3::new(
            props_node.prop_f32("X").unwrap_or(0.0),
            props_node.prop_f32("Y").unwrap_or(0.0),
            props_node.prop_f32("Z").unwrap_or(0.0),
        )
    });

    // Rotation: ORIENTATION quaternion (x,y,z,w), or RIGHT/UP/FORWARD basis vectors, or ANGLE/YAW
    let rot = if let Some(q) = read_quat_prop(props_node, "ORIENTATION") {
        q
    } else if let (Some(r), Some(u), Some(f)) = (
        read_vec3_prop(props_node, "RIGHT"),
        read_vec3_prop(props_node, "UP"),
        read_vec3_prop(props_node, "FORWARD"),
    ) {
        let mut rn = r.normalize_or(Vec3::X);
        let un = u.normalize_or(Vec3::Y);
        let fn_ = f.normalize_or(Vec3::Z);
        // Ensure right-handed basis determinant > 0
        if rn.cross(un).dot(fn_) < 0.0 {
            rn = -rn;
        }
        Quat::from_mat3(&Mat3::from_cols(rn, un, fn_))
    } else if let Some(deg) = props_node
        .prop_f32("ANGLE")
        .or_else(|| props_node.prop_f32("YAW"))
    {
        Quat::from_rotation_y(deg.to_radians())
    } else {
        Quat::IDENTITY
    };

    // Scale: uniform float SCALE or vector SCALE / SCALEX,SCALEY,SCALEZ
    let scale = if let Some(s) = props_node.prop_str("SCALE").and_then(parse_vec3_str) {
        s
    } else if let Some(s) = props_node.prop_f32("SCALE") {
        Vec3::splat(if s.abs() < 1e-6 { 1.0 } else { s })
    } else {
        Vec3::new(
            props_node.prop_f32("SCALEX").unwrap_or(1.0),
            props_node.prop_f32("SCALEY").unwrap_or(1.0),
            props_node.prop_f32("SCALEZ").unwrap_or(1.0),
        )
    };
    obj.transform = Transform {
        position: pos,
        rotation: rot,
        scale,
    };

    obj.mesh = props_node
        .prop_str("MESH")
        .or_else(|| props_node.prop_str("MESHFILE"))
        .filter(|s| !s.is_empty())
        .map(normalize_path);
    obj.file = props_node
        .prop_str("FILE")
        .or_else(|| props_node.prop_str("UNIT"))
        .or_else(|| props_node.prop_str("LAYOUT"))
        .or_else(|| props_node.prop_str("PARTICLE"))
        .filter(|s| !s.is_empty())
        .map(normalize_path);

    if let Some(c) = read_vec4_prop(props_node, "COLOR")
        .or_else(|| read_vec4_prop(props_node, "DIFFUSE"))
        .or_else(|| read_vec4_prop(props_node, "COLORDIFFUSE"))
    {
        obj.color = c;
    } else if let (Some(r), Some(g), Some(b)) = (
        props_node
            .prop_f32("RED")
            .or_else(|| props_node.prop_f32("COLORR")),
        props_node
            .prop_f32("GREEN")
            .or_else(|| props_node.prop_f32("COLORG")),
        props_node
            .prop_f32("BLUE")
            .or_else(|| props_node.prop_f32("COLORB")),
    ) {
        let norm = if r > 1.0 || g > 1.0 || b > 1.0 {
            1.0 / 255.0
        } else {
            1.0
        };
        obj.color = [r * norm, g * norm, b * norm, 1.0];
    }

    obj.range = props_node
        .prop_f32("RANGE")
        .or_else(|| props_node.prop_f32("RADIUS"))
        .or_else(|| props_node.prop_f32("ATTENUATIONRANGE"))
        .unwrap_or(8.0);
    obj.intensity = props_node
        .prop_f32("INTENSITY")
        .or_else(|| props_node.prop_f32("POWER"))
        .unwrap_or(1.0);
    if let (Some(w), Some(h), Some(d)) = (
        props_node.prop_f32("WIDTH"),
        props_node.prop_f32("HEIGHT"),
        props_node
            .prop_f32("DEPTH")
            .or_else(|| props_node.prop_f32("LENGTH")),
    ) {
        obj.extents = Vec3::new(w, h, d);
    }

    for p in &props_node.props {
        obj.props
            .insert(p.key.to_ascii_uppercase(), p.value.to_string());
    }

    for child in &node.children {
        if child.name.eq_ignore_ascii_case("CHILDREN")
            || child.name.eq_ignore_ascii_case("BASEOBJECT")
        {
            collect_objects(child, &mut obj.children, scene);
        }
    }
    obj
}

fn read_vec3_any(node: &DatNode, a: &str, b: &str) -> Option<Vec3> {
    read_vec3_prop(node, a).or_else(|| read_vec3_prop(node, b))
}

fn read_vec3_prop(node: &DatNode, key: &str) -> Option<Vec3> {
    if let Some(s) = node.prop_str(key) {
        return parse_vec3_str(s);
    }
    if let Some(child) = node.child(key) {
        let x = child.prop_f32("X")?;
        let y = child.prop_f32("Y")?;
        let z = child.prop_f32("Z")?;
        return Some(Vec3::new(x, y, z));
    }
    None
}

fn read_vec4_prop(node: &DatNode, key: &str) -> Option<[f32; 4]> {
    let s = node.prop_str(key)?;
    let nums: Vec<f32> = s
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .filter_map(|t| t.parse().ok())
        .collect();
    if nums.len() >= 3 {
        let norm = if nums[..3].iter().any(|&v| v > 1.0) {
            1.0 / 255.0
        } else {
            1.0
        };
        let a = nums.get(3).copied().unwrap_or(1.0 / norm) * norm;
        Some([
            nums[0] * norm,
            nums[1] * norm,
            nums[2] * norm,
            a.clamp(0.0, 1.0),
        ])
    } else {
        None
    }
}

fn read_quat_prop(node: &DatNode, key: &str) -> Option<Quat> {
    let s = node.prop_str(key)?;
    let nums: Vec<f32> = s
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .filter_map(|t| t.parse().ok())
        .collect();
    if nums.len() == 4 {
        Some(Quat::from_xyzw(nums[0], nums[1], nums[2], nums[3]).normalize())
    } else {
        None
    }
}

fn parse_vec3_str(s: &str) -> Option<Vec3> {
    let nums: Vec<f32> = s
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .filter_map(|t| t.parse().ok())
        .collect();
    if nums.len() >= 3 {
        Some(Vec3::new(nums[0], nums[1], nums[2]))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn layout_recursive_link_and_cycle_guard() {
        let dir =
            std::env::temp_dir().join(format!("openrunic_layout_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("MEDIA/LEVELS")).unwrap();

        let main = r#"
[OBJECTS]
[BASEOBJECT]
[PROPERTIES]
<STRING>DESCRIPTOR:Layout Link
<STRING>NAME:SubRoom
<STRING>POSITION:10, 0, 5
<STRING>FILE:MEDIA/LEVELS/SUB.LAYOUT
[/PROPERTIES]
[/BASEOBJECT]
[/OBJECTS]
"#;
        let sub = r#"
[OBJECTS]
[BASEOBJECT]
[PROPERTIES]
<STRING>DESCRIPTOR:Point Light
<STRING>NAME:Torch
<STRING>POSITION:2, 3, 0
<STRING>COLOR:255, 128, 0
<FLOAT>RANGE:12.0
[/PROPERTIES]
[/BASEOBJECT]
[BASEOBJECT]
[PROPERTIES]
<STRING>DESCRIPTOR:Layout Link
<STRING>FILE:MEDIA/LEVELS/MAIN.LAYOUT
[/PROPERTIES]
[/BASEOBJECT]
[/OBJECTS]
"#;
        fs::write(dir.join("MEDIA/LEVELS/MAIN.LAYOUT"), main).unwrap();
        fs::write(dir.join("MEDIA/LEVELS/SUB.LAYOUT"), sub).unwrap();

        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let scene = LayoutScene::load(&vfs, "MEDIA/LEVELS/MAIN.LAYOUT", None).unwrap();
        assert_eq!(scene.link_cycles_skipped, 1);
        let flat = scene.flatten_enabled();
        let torch = flat
            .iter()
            .find(|(_, o)| o.kind == LayoutObjectKind::PointLight)
            .unwrap();
        assert!((torch.0.position - Vec3::new(12.0, 3.0, 5.0)).length() < 1e-4);
        let _ = fs::remove_dir_all(&dir);
    }
}
