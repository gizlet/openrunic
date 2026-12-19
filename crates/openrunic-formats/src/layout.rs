//! Runic `.LAYOUT` (text or binary `.LAYOUT.CMP`) parser into [`LayoutScene`], with
//! cycle-guarded recursive `Layout Link` expansion.

use std::collections::{HashMap, HashSet};

use crate::dat::{self, DatNode, HashDict};
use crate::math::{Mat3, Quat, Transform, Vec3};
use crate::vfs::Vfs;
use crate::{hex_preview, normalize_path, FormatError, Result};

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
    Triggerable,
    Spawner,
    TimeOfDay,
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
            "triggerable" => Self::Triggerable,
            "unit spawner" | "spawner" => Self::Spawner,
            "time of day" | "timeofday" | "environment" => Self::TimeOfDay,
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
    pub room_piece_guid: Option<i64>,
    pub room_piece_variant: usize,
    pub anim: Option<String>,
    pub is_shadow_decal: bool,
    pub music: Option<String>,
    pub collision_shape: Option<String>,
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
            room_piece_guid: None,
            room_piece_variant: 0,
            anim: None,
            is_shadow_decal: false,
            music: None,
            collision_shape: None,
            color: [1.0; 4],
            range: 8.0,
            intensity: 1.0,
            extents: Vec3::ONE,
            props: HashMap::new(),
            children: Vec::new(),
        }
    }
}

/// Environment lighting keyframe parsed from binary `0x59` `TimeOfDay` layout objects.
#[derive(Clone, Debug, Default)]
pub struct TimeOfDayEntry {
    pub name: String,
    pub hour: f32,
    pub fog_near: Option<f32>,
    pub fog_far: Option<f32>,
    pub sun_dir: Option<Vec3>,
    pub sun_intensity: Option<f32>,
    pub sun_color: Option<[f32; 3]>,
    pub key_color: Option<[f32; 3]>,
    pub ambient_color: Option<[f32; 3]>,
    pub fog_color: Option<[f32; 3]>,
    pub ground_color: Option<[f32; 3]>,
    pub shadow_color: Option<[f32; 3]>,
}

/// Directed event wire parsed from a binary `0x24 LogicGroup` `extra` payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutWire {
    pub source_guid: u64,
    pub output_event: String,
    pub target_guid: u64,
    pub input_event: String,
}

#[derive(Clone, Debug, Default)]
pub struct LayoutScene {
    pub source_path: String,
    pub ambient_color: Option<[f32; 3]>,
    pub fog_color: Option<[f32; 3]>,
    pub fog_near: Option<f32>,
    pub fog_far: Option<f32>,
    pub time_of_day: Vec<TimeOfDayEntry>,
    pub objects: Vec<LayoutObject>,
    pub wires: Vec<LayoutWire>,
    pub link_cycles_skipped: usize,
}

impl LayoutScene {
    /// Load a `.LAYOUT` from the VFS and recursively expand `Layout Link` children (cycle-guarded).
    pub fn load(vfs: &Vfs, path: &str, dict: Option<&HashDict>) -> Result<Self> {
        let mut visited = HashSet::new();
        load_recursive(vfs, path, dict, &mut visited, 0)
    }

    /// Pick a readable daytime `TimeOfDay` entry (preferring hours in `8..=19`, closest to 14:00).
    pub fn preferred_daytime_env(&self) -> Option<&TimeOfDayEntry> {
        let day = self
            .time_of_day
            .iter()
            .filter(|e| {
                (8.0..=19.0).contains(&e.hour) || e.name.to_ascii_lowercase().contains("day")
            })
            .min_by(|a, b| (a.hour - 14.0).abs().total_cmp(&(b.hour - 14.0).abs()));
        day.or_else(|| {
            self.time_of_day
                .iter()
                .min_by(|a, b| (a.hour - 14.0).abs().total_cmp(&(b.hour - 14.0).abs()))
        })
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

/// Parse raw `.LAYOUT` bytes — auto-detecting Torchlight II's compiled `0x0b` binary layout
/// format versus text / ADM-encoded `.LAYOUT` files.
pub fn parse_layout_bytes(
    bytes: &[u8],
    source_path: &str,
    dict: Option<&HashDict>,
) -> Result<LayoutScene> {
    if bytes.first() == Some(&0x0B) && bytes.len() >= 8 {
        parse_layout_binary(bytes, source_path)
    } else {
        let root = dat::parse_auto(bytes, dict)?;
        Ok(parse_layout_dat(&root, source_path))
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
    let mut scene = parse_layout_bytes(&bytes, &norm, dict)?;
    if depth >= 16 {
        return Ok(scene);
    }
    visited.insert(norm.clone());
    expand_links(
        vfs,
        &mut scene.objects,
        &mut scene.time_of_day,
        &mut scene.wires,
        dict,
        visited,
        depth + 1,
        &mut scene.link_cycles_skipped,
    );
    visited.remove(&norm);
    Ok(scene)
}

#[allow(clippy::too_many_arguments)]
fn expand_links(
    vfs: &Vfs,
    objects: &mut [LayoutObject],
    time_of_day: &mut Vec<TimeOfDayEntry>,
    wires: &mut Vec<LayoutWire>,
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
                    time_of_day.extend(linked.time_of_day);
                    wires.extend(linked.wires);
                    obj.children.extend(linked.objects);
                }
            }
        }
        if !obj.children.is_empty() && obj.kind != LayoutObjectKind::LayoutLink {
            expand_links(
                vfs,
                &mut obj.children,
                time_of_day,
                wires,
                dict,
                visited,
                depth,
                cycles,
            );
        }
    }
}

struct LayoutBin<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> LayoutBin<'a> {
    fn eof(&self, context: &'static str, need: usize, limit: usize) -> FormatError {
        FormatError::UnexpectedEof {
            context,
            offset: self.pos,
            need,
            len: limit,
        }
    }

    fn u8(&mut self, limit: usize) -> Result<u8> {
        if self.pos + 1 > limit {
            return Err(self.eof("layout u8", 1, limit));
        }
        let v = self.data[self.pos];
        self.pos += 1;
        Ok(v)
    }

    fn u16(&mut self, limit: usize) -> Result<u16> {
        if self.pos + 2 > limit {
            return Err(self.eof("layout u16", 2, limit));
        }
        let v = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        self.pos += 2;
        Ok(v)
    }

    fn u32(&mut self, limit: usize) -> Result<u32> {
        if self.pos + 4 > limit {
            return Err(self.eof("layout u32", 4, limit));
        }
        let v = u32::from_le_bytes(self.data[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        Ok(v)
    }

    fn i64(&mut self, limit: usize) -> Result<i64> {
        if self.pos + 8 > limit {
            return Err(self.eof("layout i64", 8, limit));
        }
        let v = i64::from_le_bytes(self.data[self.pos..self.pos + 8].try_into().unwrap());
        self.pos += 8;
        Ok(v)
    }

    fn slice(&mut self, n: usize, limit: usize) -> Result<&'a [u8]> {
        if self.pos.saturating_add(n) > limit {
            return Err(self.eof("layout slice", n, limit));
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn utf16le_u16len(&mut self, limit: usize) -> Result<String> {
        let chars = self.u16(limit)? as usize;
        let bytes = self.slice(chars.saturating_mul(2), limit)?;
        Ok(decode_utf16le(bytes))
    }
}

fn decode_utf16le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    String::from_utf16_lossy(&units)
}

fn prop_utf16le(payload: &[u8]) -> Option<String> {
    if payload.len() < 2 {
        return None;
    }
    let chars = u16::from_le_bytes([payload[0], payload[1]]) as usize;
    let need = 2 + chars.checked_mul(2)?;
    if need > payload.len() {
        return None;
    }
    let s = decode_utf16le(&payload[2..need]);
    Some(s.trim_end_matches('\0').to_string())
}

fn prop_f32(payload: &[u8]) -> Option<f32> {
    let b: [u8; 4] = payload.get(..4)?.try_into().ok()?;
    let v = f32::from_le_bytes(b);
    v.is_finite().then_some(v)
}

fn prop_vec3(payload: &[u8]) -> Option<Vec3> {
    if payload.len() < 12 {
        return None;
    }
    let x = f32::from_le_bytes(payload[0..4].try_into().ok()?);
    let y = f32::from_le_bytes(payload[4..8].try_into().ok()?);
    let z = f32::from_le_bytes(payload[8..12].try_into().ok()?);
    if x.is_finite() && y.is_finite() && z.is_finite() {
        Some(Vec3::new(x, y, z))
    } else {
        None
    }
}

fn prop_bool(payload: &[u8]) -> Option<bool> {
    payload.first().map(|&b| b != 0)
}

fn prop_rgba3(payload: &[u8]) -> Option<[f32; 3]> {
    if payload.len() < 4 {
        return None;
    }
    Some([
        payload[0] as f32 / 255.0,
        payload[1] as f32 / 255.0,
        payload[2] as f32 / 255.0,
    ])
}

fn prop_u32_or_i64(payload: &[u8]) -> Option<i64> {
    if payload.len() >= 8 {
        Some(i64::from_le_bytes(payload[0..8].try_into().ok()?))
    } else if payload.len() >= 4 {
        Some(i32::from_le_bytes(payload[0..4].try_into().ok()?) as i64)
    } else {
        None
    }
}

fn basis_to_quat(right: Option<Vec3>, up: Option<Vec3>, forward: Option<Vec3>) -> Quat {
    let un = up.unwrap_or(Vec3::Y).normalize_or(Vec3::Y);
    let (mut rn, fn_) = match (right, forward) {
        (Some(r), Some(f)) => (r.normalize_or(Vec3::X), f.normalize_or(Vec3::Z)),
        (Some(r), None) => {
            let rn = r.normalize_or(Vec3::X);
            (rn, rn.cross(un).normalize_or(Vec3::Z))
        }
        (None, Some(f)) => {
            let fn_ = f.normalize_or(Vec3::Z);
            (un.cross(fn_).normalize_or(Vec3::X), fn_)
        }
        (None, None) => return Quat::IDENTITY,
    };
    // Re-orthogonalize and ensure right-handed basis (det = +1).
    let un = fn_.cross(rn).normalize_or(un);
    rn = un.cross(fn_).normalize_or(rn);
    if rn.cross(un).dot(fn_) < 0.0 {
        rn = -rn;
    }
    Quat::from_mat3(&Mat3::from_cols(rn, un, fn_))
}

/// Parse Torchlight II's compiled `0x0b` binary `.LAYOUT` format.
pub fn parse_layout_binary(bytes: &[u8], source_path: &str) -> Result<LayoutScene> {
    let mut r = LayoutBin {
        data: bytes,
        pos: 0,
    };
    let len = bytes.len();
    let ver = r.u8(len)?;
    let sub = r.u8(len)?;
    if ver != 0x0B {
        return Err(FormatError::InvalidData(format!(
            "unexpected binary layout version 0x{ver:02x} (sub 0x{sub:02x}) in '{source_path}': {}",
            hex_preview(bytes, 0)
        )));
    }
    let logic_off = r.u32(len)? as usize;
    let root_count = r.u16(len)? as usize;
    let limit = if logic_off > 0 && logic_off <= len {
        logic_off
    } else {
        len
    };
    if limit < r.pos {
        return Err(FormatError::InvalidData(format!(
            "layout logic section offset 0x{logic_off:x} before header end in '{source_path}'"
        )));
    }
    let mut objects = Vec::with_capacity(root_count.min(4096));
    let mut time_of_day = Vec::new();
    let mut wires = Vec::new();
    for _ in 0..root_count {
        if r.pos >= limit {
            break;
        }
        objects.push(parse_bin_object(
            &mut r,
            limit,
            0,
            &mut time_of_day,
            &mut wires,
        )?);
    }
    Ok(LayoutScene {
        source_path: source_path.to_string(),
        time_of_day,
        objects,
        wires,
        ..Default::default()
    })
}

fn parse_bin_object(
    r: &mut LayoutBin<'_>,
    limit: usize,
    depth: usize,
    time_of_day: &mut Vec<TimeOfDayEntry>,
    wires: &mut Vec<LayoutWire>,
) -> Result<LayoutObject> {
    if depth > 64 {
        return Err(FormatError::InvalidData(
            "layout object nesting > 64".into(),
        ));
    }
    let start = r.pos;
    let obj_size = r.u32(limit)? as usize;
    let obj_end = start.saturating_add(obj_size).min(limit);
    if obj_size < 16 || obj_end < start + 16 {
        return Err(FormatError::InvalidData(format!(
            "invalid layout object size {obj_size} at 0x{start:x}"
        )));
    }
    let obj_type = r.u8(obj_end)?;
    let guid = r.i64(obj_end)?;
    let name = r.utf16le_u16len(obj_end)?;
    let prop_count = r.u8(obj_end)? as usize;

    let mut obj = LayoutObject {
        id: guid as u64,
        name,
        ..Default::default()
    };

    let mut pos = Vec3::ZERO;
    let mut forward: Option<Vec3> = None;
    let mut right: Option<Vec3> = None;
    let mut up: Option<Vec3> = None;
    let mut scale = Vec3::ONE;
    let mut link_yaw_deg: Option<f32> = None;
    let mut tod = if obj_type == 0x59 {
        Some(TimeOfDayEntry {
            name: obj.name.clone(),
            ..Default::default()
        })
    } else {
        None
    };

    for _ in 0..prop_count {
        if r.pos + 3 > obj_end {
            break;
        }
        let psz = r.u16(obj_end)? as usize;
        if psz == 0 || r.pos + psz > obj_end {
            return Err(FormatError::InvalidData(format!(
                "invalid layout prop size {psz} at 0x{:x}",
                r.pos
            )));
        }
        let pid = r.u8(obj_end)?;
        let payload = r.slice(psz - 1, obj_end)?;

        // Transform & common properties — strictly decoded by property ID.
        match pid {
            0x28 => forward = prop_vec3(payload),
            0x29 => right = prop_vec3(payload),
            0x2A => {
                if let Some(v) = prop_vec3(payload) {
                    pos = v;
                }
            }
            0x5F => up = prop_vec3(payload),
            _ => match (obj_type, pid) {
                // NPC / Monster
                (0x02, 0x61) => {
                    if let Some(s) = prop_utf16le(payload) {
                        if !s.is_empty() {
                            obj.props.insert("UNITNAME".into(), s);
                        }
                    }
                }
                (0x02, 0x62) => {
                    if let Some(s) = prop_utf16le(payload) {
                        let norm = normalize_path(&s);
                        if norm.ends_with(".mesh") {
                            obj.mesh = Some(norm);
                        } else if !norm.is_empty() {
                            obj.file = Some(norm);
                        }
                    }
                }
                // Triggerable / Prop / Portal sign
                (0x04, 0x62) => {
                    if let Some(s) = prop_utf16le(payload).filter(|s| !s.is_empty()) {
                        obj.props.insert("ACTION".into(), s);
                    }
                }
                (0x04, 0x69) => {
                    if let Some(s) = prop_utf16le(payload).filter(|s| !s.is_empty()) {
                        obj.props.insert("DISPLAYNAME".into(), s);
                    }
                }
                (0x04, 0x71) => {
                    if let Some(s) = prop_utf16le(payload).filter(|s| !s.is_empty()) {
                        obj.props.insert("TARGET".into(), s);
                    }
                }
                (0x04, 0x72) => {
                    if let Some(s) = prop_utf16le(payload).filter(|s| !s.is_empty()) {
                        obj.props.insert("UNIT".into(), s.clone());
                        obj.file = Some(normalize_path(&s));
                    }
                }
                // Unit Spawner
                (0x05, 0x72) => {
                    if let Some(s) = prop_utf16le(payload).filter(|s| !s.is_empty()) {
                        obj.props.insert("SPAWNCLASS".into(), s.clone());
                        obj.file = Some(normalize_path(&s));
                    }
                }
                (0x05, 0x7C) => {
                    if let Some(v) = prop_vec3(payload) {
                        obj.extents = Vec3::new(v.x.abs(), v.y.abs(), v.z.abs());
                    }
                }
                // LayoutLink / LayoutLink Particle
                (0x06 | 0x07, 0x62) => {
                    if let Some(s) = prop_utf16le(payload).filter(|s| !s.is_empty()) {
                        obj.file = Some(normalize_path(&s));
                    }
                }
                (0x06, 0x77) => link_yaw_deg = prop_f32(payload),
                // Model
                (0x0A, 0x61) => {
                    if let Some(s) = prop_utf16le(payload).filter(|s| !s.is_empty()) {
                        obj.mesh = Some(normalize_path(&s));
                    }
                }
                (0x0A, 0x65) => {
                    if let Some(s) = prop_f32(payload) {
                        if s.abs() > 1e-4 {
                            scale = Vec3::splat(s);
                        }
                    }
                }
                (0x0A, 0x67) => {
                    if let Some(s) = prop_utf16le(payload).filter(|s| !s.is_empty()) {
                        obj.anim = Some(s);
                    }
                }
                // RoomPiece
                (0x0B, 0x64) => {
                    if let Some(s) = prop_utf16le(payload) {
                        if let Ok(g) = s.trim().parse::<i64>() {
                            obj.room_piece_guid = Some(g);
                        }
                    } else if let Some(g) = prop_u32_or_i64(payload) {
                        obj.room_piece_guid = Some(g);
                    }
                }
                (0x0B, 0x66) => {
                    if let Some(s) = prop_utf16le(payload) {
                        if let Ok(v) = s.trim().parse::<usize>() {
                            obj.room_piece_variant = v;
                        }
                    } else if let Some(v) = prop_u32_or_i64(payload) {
                        obj.room_piece_variant = v.max(0) as usize;
                    }
                }
                (0x0B, 0x68) => {
                    if let Some(s) = prop_f32(payload).filter(|v| v.abs() > 1e-4) {
                        scale.x = s;
                    }
                }
                (0x0B, 0x69) => {
                    if let Some(s) = prop_f32(payload).filter(|v| v.abs() > 1e-4) {
                        scale.y = s;
                    }
                }
                (0x0B, 0x6A) => {
                    if let Some(s) = prop_f32(payload).filter(|v| v.abs() > 1e-4) {
                        scale.z = s;
                    }
                }
                // Light / Shadow decal mesh
                (0x0C, 0x61) => {
                    if let Some(s) = prop_utf16le(payload).filter(|s| !s.is_empty()) {
                        let norm = normalize_path(&s);
                        let is_light_decal = !norm.contains("shadow")
                            && (norm.contains("lightdapple")
                                || norm.contains("glow")
                                || norm.contains("torch")
                                || norm.contains("lantern"));
                        obj.is_shadow_decal = !is_light_decal;
                        if is_light_decal {
                            obj.props.insert("LIGHT_DECAL".into(), "1".into());
                        }
                        obj.mesh = Some(norm);
                    }
                }
                (0x0C, 0x63) => {
                    if let Some(s) = prop_f32(payload).filter(|v| v.abs() > 1e-4) {
                        scale.x = s.abs().clamp(0.05, 25.0);
                    }
                }
                (0x0C, 0x64) => {
                    if let Some(s) = prop_f32(payload).filter(|v| v.abs() > 1e-4) {
                        scale.z = s.abs().clamp(0.05, 25.0);
                    }
                }
                (0x0C, 0x65) => link_yaw_deg = prop_f32(payload),
                // Sound / Music
                (0x0D, 0x63) => {
                    if let Some(v) = prop_f32(payload) {
                        obj.range = v;
                    }
                }
                (0x0E, 0x61) => {
                    if let Some(s) = prop_utf16le(payload).filter(|s| !s.is_empty()) {
                        let cleaned = s.trim().replace('\\', "/");
                        let trimmed = cleaned.trim_start_matches("../").trim_start_matches("./");
                        obj.music = Some(normalize_path(trimmed));
                    }
                }
                // Sphere Trigger (0x25) & Box Trigger (0x26)
                (0x25, 0x61) => {
                    if let Some(v) = prop_f32(payload).filter(|v| *v > 0.0) {
                        obj.range = v;
                        obj.extents = Vec3::splat(v * 2.0);
                    }
                }
                (0x26, 0x61) => {
                    if let Some(v) = prop_vec3(payload) {
                        let e = Vec3::new(v.x.abs(), v.y.abs(), v.z.abs());
                        if e.x > 0.0 || e.y > 0.0 || e.z > 0.0 {
                            obj.extents = e;
                            obj.range = (e.length() * 0.5).max(0.5);
                        }
                    } else if let Some(v) = prop_f32(payload).filter(|v| *v > 0.0) {
                        obj.range = v;
                        obj.extents = Vec3::splat(v * 2.0);
                    }
                }
                // Warp target dungeon/layout name
                (0x29, 0x63) => {
                    if let Some(v) = prop_f32(payload).filter(|v| *v > 0.1) {
                        obj.range = v;
                    }
                }
                (0x29, 0x64) => {
                    if let Some(s) = prop_utf16le(payload).filter(|s| !s.trim().is_empty()) {
                        obj.file = Some(s.trim().to_string());
                    }
                }
                // TimeOfDay environment preset
                (0x59, 0x61) => {
                    if let Some(t) = tod.as_mut() {
                        t.fog_near = prop_f32(payload);
                    }
                }
                (0x59, 0x62) => {
                    if let Some(t) = tod.as_mut() {
                        t.fog_far = prop_f32(payload);
                    }
                }
                (0x59, 0x63) => {
                    if let Some(t) = tod.as_mut() {
                        t.fog_color = prop_rgba3(payload);
                    }
                }
                (0x59, 0x64) => {
                    if let Some(t) = tod.as_mut() {
                        t.sun_color = prop_rgba3(payload);
                    }
                }
                (0x59, 0x65) => {
                    if let Some(t) = tod.as_mut() {
                        t.sun_dir = prop_vec3(payload)
                            .filter(|v| v.length_sq() > 1e-4)
                            .map(|v| v.normalize_or(Vec3::Y));
                    }
                }
                (0x59, 0x66) => {
                    if let Some(t) = tod.as_mut() {
                        t.sun_intensity = prop_f32(payload);
                    }
                }
                (0x59, 0x67) => {
                    if let Some(t) = tod.as_mut() {
                        t.key_color = prop_rgba3(payload);
                    }
                }
                (0x59, 0x6A) => {
                    if let Some(t) = tod.as_mut() {
                        t.ambient_color = prop_rgba3(payload);
                    }
                }
                (0x59, 0x6B) => {
                    if let Some(t) = tod.as_mut() {
                        t.ground_color = prop_rgba3(payload);
                    }
                }
                (0x59, 0x6C) => {
                    if let Some(t) = tod.as_mut() {
                        t.shadow_color = prop_rgba3(payload);
                    }
                }
                (0x59, 0x76) => {
                    if let Some(t) = tod.as_mut() {
                        if let Some(h) = prop_f32(payload) {
                            t.hour = h;
                        }
                    }
                }
                // Collision / Property Node
                (0x2E, 0x61) => {
                    if let Some(s) = prop_utf16le(payload).filter(|s| !s.is_empty()) {
                        obj.collision_shape = Some(s);
                    }
                }
                (0x2E, 0x62) => {
                    if let Some(v) = prop_f32(payload).filter(|v| *v > 0.0) {
                        obj.extents.x = v;
                        obj.range = v;
                    }
                }
                (0x2E, 0x63) => {
                    if let Some(v) = prop_f32(payload).filter(|v| *v > 0.0) {
                        obj.extents.y = v;
                    }
                }
                (0x2E, 0x64) => {
                    if let Some(v) = prop_f32(payload).filter(|v| *v > 0.0) {
                        obj.extents.z = v;
                    }
                }
                // Disabled flag seen on some objects (0x1f/0x20/etc. ignored unless confirmed)
                (0x0A, 0x6C) => {
                    if let Some(b) = prop_bool(payload) {
                        let _ = b;
                    }
                }
                _ => {}
            },
        }
    }

    let rotation = if forward.is_some() || right.is_some() || up.is_some() {
        basis_to_quat(right, up, forward)
    } else if let Some(deg) = link_yaw_deg {
        Quat::from_rotation_y(deg.to_radians())
    } else {
        Quat::IDENTITY
    };
    obj.transform = Transform {
        position: pos,
        rotation,
        scale,
    };

    obj.kind = match obj_type {
        0x01 => LayoutObjectKind::Group,
        0x02 => {
            let m = obj.mesh.as_deref().unwrap_or("");
            if m.contains("/monsters/") || m.contains("/bosses/") {
                LayoutObjectKind::Monster
            } else if m.contains("/npcs/") || m.contains("/pcs/") || m.is_empty() {
                LayoutObjectKind::Npc
            } else {
                // Animated layout props (e.g. `StoneLamp01`) live under `levelsets/props/`.
                LayoutObjectKind::Model
            }
        }
        0x04 => LayoutObjectKind::Triggerable,
        0x05 => LayoutObjectKind::Spawner,
        0x06 => LayoutObjectKind::LayoutLink,
        0x07 => LayoutObjectKind::Particle,
        0x0A => LayoutObjectKind::Model,
        0x0B => LayoutObjectKind::RoomPiece,
        0x0C => LayoutObjectKind::Model,
        0x0D | 0x0E => LayoutObjectKind::Sound,
        0x24 => LayoutObjectKind::LogicGroup,
        0x25 | 0x26 => LayoutObjectKind::TriggerBox,
        0x29 => LayoutObjectKind::Warp,
        0x2E => {
            if obj.name.eq_ignore_ascii_case("PlayerStart")
                || obj.name.eq_ignore_ascii_case("Player Start")
                || obj.name.eq_ignore_ascii_case("PlayerSpawn")
            {
                LayoutObjectKind::PlayerSpawn
            } else {
                LayoutObjectKind::Collision
            }
        }
        0x59 => LayoutObjectKind::TimeOfDay,
        other => LayoutObjectKind::Unknown(format!("0x{other:02x}")),
    };
    if let Some(t) = tod {
        time_of_day.push(t);
    }

    if r.pos + 4 <= obj_end {
        let extra_size = r.u32(obj_end)? as usize;
        let extra = r.slice(extra_size.min(obj_end - r.pos), obj_end)?;
        if obj_type == 0x24 && !extra.is_empty() {
            parse_logic_group_extra(extra, wires);
        }
    }
    if r.pos + 2 <= obj_end {
        let child_count = r.u16(obj_end)? as usize;
        obj.children.reserve(child_count.min(1024));
        for _ in 0..child_count {
            if r.pos >= obj_end {
                break;
            }
            obj.children
                .push(parse_bin_object(r, obj_end, depth + 1, time_of_day, wires)?);
        }
    }
    r.pos = obj_end;
    Ok(obj)
}

/// Decode a TL2 `0x24 LogicGroup` `extra` payload into directed `(source_guid, out, target_guid, in)`
/// wires: `u8 node_count`, then per node `[u8 idx, i64 guid, f32 x, f32 y, u32 nid, u8 wc, wc * (u8 tgt_idx, utf16 out, utf16 in)]`.
pub fn parse_logic_group_extra(extra: &[u8], out: &mut Vec<LayoutWire>) {
    if extra.is_empty() {
        return;
    }
    let node_count = extra[0] as usize;
    let mut r = LayoutBin {
        data: extra,
        pos: 1,
    };
    let end = extra.len();
    let mut guids: HashMap<u8, u64> = HashMap::with_capacity(node_count);
    let mut raw_wires: Vec<(u64, u8, String, String)> = Vec::new();
    for _ in 0..node_count {
        let Ok(idx) = r.u8(end) else { return };
        let Ok(guid) = r.i64(end) else { return };
        let Ok(_) = r.slice(12, end) else { return }; // x, y, nid
        let Ok(wc) = r.u8(end) else { return };
        let src = guid as u64;
        guids.insert(idx, src);
        for _ in 0..wc {
            let Ok(tgt_idx) = r.u8(end) else { return };
            let Ok(output_event) = r.utf16le_u16len(end) else {
                return;
            };
            let Ok(input_event) = r.utf16le_u16len(end) else {
                return;
            };
            raw_wires.push((src, tgt_idx, output_event, input_event));
        }
    }
    for (source_guid, tgt_idx, output_event, input_event) in raw_wires {
        if let Some(&target_guid) = guids.get(&tgt_idx) {
            out.push(LayoutWire {
                source_guid,
                output_event,
                target_guid,
                input_event,
            });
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

    fn utf16_field(s: &str) -> Vec<u8> {
        let units: Vec<u16> = s.encode_utf16().collect();
        let mut out = Vec::with_capacity(2 + units.len() * 2);
        out.extend_from_slice(&(units.len() as u16).to_le_bytes());
        for u in units {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out
    }

    fn bin_prop(pid: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(3 + payload.len());
        out.extend_from_slice(&((1 + payload.len()) as u16).to_le_bytes());
        out.push(pid);
        out.extend_from_slice(payload);
        out
    }

    fn bin_obj(
        ot: u8,
        guid: i64,
        name: &str,
        props: &[Vec<u8>],
        extra: &[u8],
        children: &[Vec<u8>],
    ) -> Vec<u8> {
        let mut body = Vec::new();
        body.push(ot);
        body.extend_from_slice(&guid.to_le_bytes());
        body.extend(utf16_field(name));
        body.push(props.len() as u8);
        for p in props {
            body.extend_from_slice(p);
        }
        body.extend_from_slice(&(extra.len() as u32).to_le_bytes());
        body.extend_from_slice(extra);
        body.extend_from_slice(&(children.len() as u16).to_le_bytes());
        for c in children {
            body.extend_from_slice(c);
        }
        let mut out = Vec::with_capacity(4 + body.len());
        out.extend_from_slice(&((4 + body.len()) as u32).to_le_bytes());
        out.extend(body);
        out
    }

    #[test]
    fn parse_binary_0x0b_layout_with_extra_and_room_piece() {
        let mut pos = Vec::new();
        for f in [10.0f32, 2.5, -4.0] {
            pos.extend_from_slice(&f.to_le_bytes());
        }
        let mut fwd = Vec::new();
        for f in [0.0f32, 0.0, 1.0] {
            fwd.extend_from_slice(&f.to_le_bytes());
        }
        let piece = bin_obj(
            0x0B,
            7,
            "FloorTile",
            &[
                bin_prop(0x2A, &pos),
                bin_prop(0x28, &fwd),
                bin_prop(0x64, &utf16_field("-475797662591930220")),
                bin_prop(0x66, &utf16_field("1")),
            ],
            &[],
            &[],
        );
        let spawn = bin_obj(0x2E, 8, "PlayerStart", &[bin_prop(0x2A, &pos)], &[], &[]);
        let logic = bin_obj(
            0x24,
            9,
            "Logic",
            &[],
            &[0xDE, 0xAD, 0xBE, 0xEF],
            &[piece, spawn],
        );
        let mut raw = vec![0x0B, 0x04];
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(&1u16.to_le_bytes());
        raw.extend(logic);

        let scene = parse_layout_bytes(&raw, "media/layouts/test.layout", None).unwrap();
        assert_eq!(scene.objects.len(), 1);
        assert_eq!(scene.objects[0].kind, LayoutObjectKind::LogicGroup);
        assert_eq!(scene.objects[0].children.len(), 2);
        let rp = &scene.objects[0].children[0];
        assert_eq!(rp.kind, LayoutObjectKind::RoomPiece);
        assert_eq!(rp.room_piece_guid, Some(-475797662591930220));
        assert_eq!(rp.room_piece_variant, 1);
        assert!((rp.transform.position - Vec3::new(10.0, 2.5, -4.0)).length() < 1e-4);
        let sp = &scene.objects[0].children[1];
        assert_eq!(sp.kind, LayoutObjectKind::PlayerSpawn);
    }

    #[test]
    fn parse_binary_env_decal_trigger_warp_and_spawner() {
        let f32b = |v: f32| v.to_le_bytes().to_vec();
        let vec3b = |x: f32, y: f32, z: f32| {
            let mut b = Vec::with_capacity(12);
            b.extend_from_slice(&x.to_le_bytes());
            b.extend_from_slice(&y.to_le_bytes());
            b.extend_from_slice(&z.to_le_bytes());
            b
        };
        let decal = bin_obj(
            0x0C,
            1,
            "TreeShadow",
            &[
                bin_prop(0x61, &utf16_field("MEDIA/LIGHTS/OUTDOOR/SHADOW_TREE.MESH")),
                bin_prop(0x63, &f32b(1.8)),
                bin_prop(0x64, &f32b(2.4)),
                bin_prop(0x65, &f32b(90.0)),
            ],
            &[],
            &[],
        );
        let box_trig = bin_obj(
            0x26,
            2,
            "GateBox",
            &[bin_prop(0x61, &vec3b(4.0, 3.0, 6.0))],
            &[],
            &[],
        );
        let warp = bin_obj(
            0x29,
            3,
            "ExitWarp",
            &[bin_prop(0x64, &utf16_field("CrowsPass"))],
            &[],
            &[],
        );
        let trig = bin_obj(
            0x04,
            4,
            "",
            &[
                bin_prop(0x62, &utf16_field("LeaveArea")),
                bin_prop(0x69, &utf16_field("To Crows Pass")),
                bin_prop(0x71, &utf16_field("CROWSPASS")),
            ],
            &[],
            &[],
        );
        let spawner = bin_obj(
            0x05,
            5,
            "Spawn",
            &[
                bin_prop(0x72, &utf16_field("TUNDRA_GOBLINS")),
                bin_prop(0x7C, &vec3b(3.0, 1.0, 3.0)),
            ],
            &[],
            &[],
        );
        let tod_night = bin_obj(0x59, 6, "Night", &[bin_prop(0x76, &f32b(2.0))], &[], &[]);
        let tod_day = bin_obj(
            0x59,
            7,
            "Day",
            &[
                bin_prop(0x61, &f32b(14.0)),
                bin_prop(0x62, &f32b(48.0)),
                bin_prop(0x64, &[250, 240, 220, 255]),
                bin_prop(0x65, &vec3b(40.0, 150.0, -40.0)),
                bin_prop(0x76, &f32b(13.0)),
            ],
            &[],
            &[],
        );
        let objs = [decal, box_trig, warp, trig, spawner, tod_night, tod_day];
        let mut raw = vec![0x0B, 0x04];
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(&(objs.len() as u16).to_le_bytes());
        for o in objs {
            raw.extend(o);
        }
        let scene = parse_layout_bytes(&raw, "test.layout", None).unwrap();
        assert!(scene.objects[0].is_shadow_decal);
        assert!((scene.objects[0].transform.scale.x - 1.8).abs() < 1e-4);
        assert!((scene.objects[0].transform.scale.z - 2.4).abs() < 1e-4);
        assert!((scene.objects[1].extents - Vec3::new(4.0, 3.0, 6.0)).length() < 1e-4);
        assert_eq!(scene.objects[2].kind, LayoutObjectKind::Warp);
        assert_eq!(scene.objects[2].file.as_deref(), Some("CrowsPass"));
        assert_eq!(scene.objects[3].kind, LayoutObjectKind::Triggerable);
        assert_eq!(
            scene.objects[3].props.get("TARGET").map(String::as_str),
            Some("CROWSPASS")
        );
        assert_eq!(scene.objects[4].kind, LayoutObjectKind::Spawner);
        assert_eq!(
            scene.objects[4].props.get("SPAWNCLASS").map(String::as_str),
            Some("TUNDRA_GOBLINS")
        );
        let env = scene.preferred_daytime_env().unwrap();
        assert_eq!(env.name, "Day");
        assert_eq!(env.fog_far, Some(48.0));
        assert!(env.sun_dir.unwrap().y > 0.8);
    }

    #[test]
    fn parse_logic_group_extra_decodes_wires() {
        let mut ex = vec![2u8]; // 2 nodes
                                // Node 0: idx=0, guid=100, x/y/nid=0, wc=1 -> tgt=1, "Activated" -> "Open"
        ex.push(0);
        ex.extend_from_slice(&100i64.to_le_bytes());
        ex.extend_from_slice(&[0u8; 12]);
        ex.push(1);
        ex.push(1);
        let out_s = "Activated";
        ex.extend_from_slice(&(out_s.len() as u16).to_le_bytes());
        for u in out_s.encode_utf16() {
            ex.extend_from_slice(&u.to_le_bytes());
        }
        let in_s = "Open";
        ex.extend_from_slice(&(in_s.len() as u16).to_le_bytes());
        for u in in_s.encode_utf16() {
            ex.extend_from_slice(&u.to_le_bytes());
        }
        // Node 1: idx=1, guid=200, wc=0
        ex.push(1);
        ex.extend_from_slice(&200i64.to_le_bytes());
        ex.extend_from_slice(&[0u8; 12]);
        ex.push(0);

        let mut wires = Vec::new();
        parse_logic_group_extra(&ex, &mut wires);
        assert_eq!(wires.len(), 1);
        assert_eq!(wires[0].source_guid, 100);
        assert_eq!(wires[0].target_guid, 200);
        assert_eq!(wires[0].output_event, "Activated");
        assert_eq!(wires[0].input_event, "Open");
    }
}
