//! Binary OGRE 3D `.MESH` parser (v1.40 / v1.41 / v1.80 / v1.100).
//!
//! Reads the OGRE chunk stream sequentially (matching `OgreMeshSerializerImpl`, because OgreMax
//! v1.40 exports can write truncated/overlapping container lengths on `M_MESH` and `M_SUBMESH`).
//! Decodes shared & per-submesh `GEOMETRY`, `SUBMESH` (16/32-bit, list/strip/fan),
//! `SUBMESH_TEXTURE_ALIAS`, `MESH_SKELETON_LINK`, `MESH_BONE_ASSIGNMENT` /
//! `SUBMESH_BONE_ASSIGNMENT` (normalized top-4 influences), `SUBMESH_NAME_TABLE`, and
//! `MESH_BOUNDS`.

use std::collections::HashMap;

use crate::math::{Aabb, Vec3};
use crate::{hex_preview, FormatError, Result};

const M_HEADER: u16 = 0x1000;
const M_MESH: u16 = 0x3000;
const M_SUBMESH: u16 = 0x4000;
const M_SUBMESH_OPERATION: u16 = 0x4010;
const M_SUBMESH_BONE_ASSIGNMENT: u16 = 0x4100;
const M_SUBMESH_TEXTURE_ALIAS: u16 = 0x4200;
const M_GEOMETRY: u16 = 0x5000;
const M_GEOMETRY_VERTEX_DECLARATION: u16 = 0x5100;
const M_GEOMETRY_VERTEX_ELEMENT: u16 = 0x5110;
const M_GEOMETRY_VERTEX_BUFFER: u16 = 0x5200;
const M_GEOMETRY_VERTEX_BUFFER_DATA: u16 = 0x5210;
const M_MESH_SKELETON_LINK: u16 = 0x6000;
const M_MESH_BONE_ASSIGNMENT: u16 = 0x7000;
const M_MESH_BOUNDS: u16 = 0x9000;
const M_SUBMESH_NAME_TABLE: u16 = 0xA000;
const M_SUBMESH_NAME_TABLE_ELEMENT: u16 = 0xA100;

/// Unified decoded vertex (bind-pose geometry + optional top-4 skinning weights).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OgreVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub color: [u8; 4],
    pub tangent: [f32; 4],
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

impl Default for OgreVertex {
    fn default() -> Self {
        Self {
            pos: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0; 2],
            color: [255, 255, 255, 255],
            tangent: [1.0, 0.0, 0.0, 1.0],
            joints: [0; 4],
            weights: [0.0; 4],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderOp {
    PointList = 1,
    LineList = 2,
    LineStrip = 3,
    TriangleList = 4,
    TriangleStrip = 5,
    TriangleFan = 6,
}

impl RenderOp {
    fn from_u16(v: u16) -> Self {
        match v {
            1 => Self::PointList,
            2 => Self::LineList,
            3 => Self::LineStrip,
            5 => Self::TriangleStrip,
            6 => Self::TriangleFan,
            _ => Self::TriangleList,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct OgreSubmesh {
    pub material: String,
    pub texture_aliases: HashMap<String, String>,
    pub use_shared_vertices: bool,
    pub vertices: Vec<OgreVertex>,
    pub indices: Vec<u32>,
    pub op: u16,
    pub has_skinning: bool,
}

#[derive(Clone, Debug, Default)]
pub struct OgreMesh {
    pub version: String,
    pub skeletally_animated: bool,
    pub skeleton_name: Option<String>,
    pub shared_vertices: Vec<OgreVertex>,
    pub submeshes: Vec<OgreSubmesh>,
    pub bounds: Aabb,
    pub bounding_radius: f32,
}

impl OgreMesh {
    pub fn submesh_vertices(&self, idx: usize) -> &[OgreVertex] {
        let sm = &self.submeshes[idx];
        if sm.use_shared_vertices {
            &self.shared_vertices
        } else {
            &sm.vertices
        }
    }

    pub fn recompute_bounds(&mut self) {
        let mut aabb = Aabb::EMPTY;
        for v in &self.shared_vertices {
            aabb.expand(Vec3::from_array(v.pos));
        }
        for sm in &self.submeshes {
            for v in &sm.vertices {
                aabb.expand(Vec3::from_array(v.pos));
            }
        }
        if aabb.is_valid() {
            self.bounds = aabb;
            self.bounding_radius = aabb.radius();
        }
    }

    pub fn total_triangles(&self) -> usize {
        self.submeshes.iter().map(|s| s.indices.len() / 3).sum()
    }

    /// Split `shared_vertices` into compact per-submesh vertex buffers containing only the
    /// vertices actually referenced by each submesh's index list, freeing `shared_vertices`.
    /// Prevents multi-submesh OGRE assets from duplicating thousands of unused vertices on CPU/GPU.
    pub fn compact_shared_vertices(&mut self) {
        if self.shared_vertices.is_empty() {
            return;
        }
        let shared = std::mem::take(&mut self.shared_vertices);
        for sm in &mut self.submeshes {
            if !sm.use_shared_vertices {
                continue;
            }
            let mut remap: HashMap<u32, u32> = HashMap::new();
            let mut compact_verts = Vec::new();
            let mut compact_indices = Vec::with_capacity(sm.indices.len());
            for &old_idx in &sm.indices {
                let Some(&v) = shared.get(old_idx as usize) else {
                    continue;
                };
                let new_idx = *remap.entry(old_idx).or_insert_with(|| {
                    let ni = compact_verts.len() as u32;
                    compact_verts.push(v);
                    ni
                });
                compact_indices.push(new_idx);
            }
            compact_verts.shrink_to_fit();
            compact_indices.shrink_to_fit();
            sm.vertices = compact_verts;
            sm.indices = compact_indices;
            sm.use_shared_vertices = false;
        }
    }

    /// Deduplicate identical local-space vertices within each non-skinned submesh so unindexed
    /// OgreMax triangle-soup `.mesh` assets stay compact (~3x fewer vertices) without requiring
    /// per-placement world-space welding during scene batching.
    pub fn weld_static_vertices(&mut self) {
        if self.skeletally_animated {
            return;
        }
        #[derive(Clone, Copy, PartialEq, Eq, Hash)]
        struct LocalKey {
            pos: [i32; 3],
            norm: [i16; 3],
            uv: [i32; 2],
            color: [u8; 4],
        }
        for sm in &mut self.submeshes {
            if sm.has_skinning
                || sm.use_shared_vertices
                || sm.vertices.len() < 4
                || sm.indices.is_empty()
                || sm.vertices.len() * 2 <= sm.indices.len()
            {
                continue;
            }
            let mut map: HashMap<LocalKey, u32> = HashMap::with_capacity(sm.vertices.len() / 2);
            let mut out_verts: Vec<OgreVertex> = Vec::with_capacity(sm.vertices.len() / 2);
            let mut out_idx: Vec<u32> = Vec::with_capacity(sm.indices.len());
            for &raw_i in &sm.indices {
                let Some(&v) = sm.vertices.get(raw_i as usize) else {
                    continue;
                };
                let key = LocalKey {
                    pos: [
                        (v.pos[0] * 1000.0).round() as i32,
                        (v.pos[1] * 1000.0).round() as i32,
                        (v.pos[2] * 1000.0).round() as i32,
                    ],
                    norm: [
                        (v.normal[0] * 127.0).round().clamp(-127.0, 127.0) as i16,
                        (v.normal[1] * 127.0).round().clamp(-127.0, 127.0) as i16,
                        (v.normal[2] * 127.0).round().clamp(-127.0, 127.0) as i16,
                    ],
                    uv: [
                        (v.uv[0] * 2048.0).round() as i32,
                        (v.uv[1] * 2048.0).round() as i32,
                    ],
                    color: v.color,
                };
                let ni = *map.entry(key).or_insert_with(|| {
                    let id = out_verts.len() as u32;
                    out_verts.push(v);
                    id
                });
                out_idx.push(ni);
            }
            out_verts.shrink_to_fit();
            out_idx.shrink_to_fit();
            sm.vertices = out_verts;
            sm.indices = out_idx;
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct VertexElement {
    source: u16,
    vtype: u16,
    semantic: u16,
    offset: u16,
    index: u16,
}

#[derive(Clone, Copy, Debug)]
struct BoneAssignment {
    vertex: u32,
    bone: u16,
    weight: f32,
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn take(&mut self, n: usize, ctx: &'static str) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| FormatError::InvalidData(format!("{ctx}: overflow")))?;
        if end > self.data.len() {
            return Err(FormatError::UnexpectedEof {
                context: ctx,
                offset: self.pos,
                need: n,
                len: self.data.len(),
            });
        }
        let s = &self.data[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn u8(&mut self, ctx: &'static str) -> Result<u8> {
        Ok(self.take(1, ctx)?[0])
    }

    fn u16(&mut self, ctx: &'static str) -> Result<u16> {
        let b = self.take(2, ctx)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self, ctx: &'static str) -> Result<u32> {
        let b = self.take(4, ctx)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f32(&mut self, ctx: &'static str) -> Result<f32> {
        Ok(f32::from_bits(self.u32(ctx)?))
    }

    fn peek_chunk(&self) -> Option<(u16, usize)> {
        if self.pos + 6 > self.data.len() {
            return None;
        }
        let id = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        let len = u32::from_le_bytes([
            self.data[self.pos + 2],
            self.data[self.pos + 3],
            self.data[self.pos + 4],
            self.data[self.pos + 5],
        ]) as usize;
        Some((id, len))
    }

    fn read_string_nl(&mut self) -> String {
        let start = self.pos;
        while self.pos < self.data.len() && self.data[self.pos] != b'\n' {
            self.pos += 1;
        }
        let end = self.pos;
        if self.pos < self.data.len() && self.data[self.pos] == b'\n' {
            self.pos += 1;
        }
        String::from_utf8_lossy(&self.data[start..end])
            .trim_end_matches('\r')
            .to_string()
    }
}

/// Parse a binary OGRE 3D `.MESH` (little-endian v1.40 / v1.41 / v1.80 / v1.100).
pub fn parse_mesh(data: &[u8]) -> Result<OgreMesh> {
    if data.len() < 8 {
        return Err(FormatError::InvalidData(format!(
            "OGRE .mesh too short ({} bytes): {}",
            data.len(),
            hex_preview(data, 0)
        )));
    }
    let mut r = Reader::new(data);
    let magic = r.u16("M_HEADER")?;
    if magic != M_HEADER {
        return Err(FormatError::InvalidData(format!(
            "bad OGRE .mesh header 0x{magic:04x} (expected 0x{M_HEADER:04x}); bytes: {}",
            hex_preview(data, 0)
        )));
    }
    let version = r.read_string_nl();
    let mut mesh = OgreMesh {
        version,
        ..Default::default()
    };
    let mut shared_weights: Vec<BoneAssignment> = Vec::new();
    let mut submesh_weights: Vec<Vec<BoneAssignment>> = Vec::new();
    let mut expecting_submesh_geom = false;
    let mut saw_bounds = false;

    while let Some((id, clen)) = r.peek_chunk() {
        let chunk_start = r.pos;
        r.pos += 6;
        match id {
            M_MESH => {
                mesh.skeletally_animated = r.u8("skeletally_animated")? != 0;
            }
            M_GEOMETRY => {
                let verts = parse_geometry_stream(&mut r)?;
                if expecting_submesh_geom {
                    if let Some(sm) = mesh.submeshes.last_mut() {
                        sm.vertices = verts;
                    }
                    expecting_submesh_geom = false;
                } else {
                    mesh.shared_vertices = verts;
                }
            }
            M_SUBMESH => {
                let material = r.read_string_nl();
                let use_shared_vertices = r.u8("use_shared_vertices")? != 0;
                let index_count = r.u32("index_count")? as usize;
                let indexes_32bit = r.u8("indexes_32bit")? != 0;
                let mut indices = Vec::with_capacity(index_count.min(4_000_000));
                if index_count > 0 {
                    if indexes_32bit {
                        let bytes = r.take(index_count.saturating_mul(4), "u32 indices")?;
                        for c in bytes.as_chunks::<4>().0 {
                            indices.push(u32::from_le_bytes(*c));
                        }
                    } else {
                        let bytes = r.take(index_count.saturating_mul(2), "u16 indices")?;
                        for c in bytes.as_chunks::<2>().0 {
                            indices.push(u16::from_le_bytes(*c) as u32);
                        }
                    }
                }
                mesh.submeshes.push(OgreSubmesh {
                    material,
                    texture_aliases: HashMap::new(),
                    use_shared_vertices,
                    vertices: Vec::new(),
                    indices,
                    op: RenderOp::TriangleList as u16,
                    has_skinning: false,
                });
                submesh_weights.push(Vec::new());
                expecting_submesh_geom = !use_shared_vertices;
            }
            M_SUBMESH_OPERATION => {
                let op = r.u16("op_type")?;
                if let Some(sm) = mesh.submeshes.last_mut() {
                    sm.op = op;
                }
            }
            M_SUBMESH_BONE_ASSIGNMENT => {
                let vertex = r.u32("sm bone vertex")?;
                let bone = r.u16("sm bone index")?;
                let weight = r.f32("sm bone weight")?;
                if let Some(list) = submesh_weights.last_mut() {
                    list.push(BoneAssignment {
                        vertex,
                        bone,
                        weight,
                    });
                }
            }
            M_SUBMESH_TEXTURE_ALIAS => {
                let alias = r.read_string_nl();
                let tex = r.read_string_nl();
                if let Some(sm) = mesh.submeshes.last_mut() {
                    if !alias.is_empty() {
                        sm.texture_aliases.insert(alias, tex);
                    }
                }
            }
            M_MESH_SKELETON_LINK => {
                let skel = r.read_string_nl();
                if !skel.is_empty() {
                    mesh.skeleton_name = Some(skel);
                }
                expecting_submesh_geom = false;
            }
            M_MESH_BONE_ASSIGNMENT => {
                let vertex = r.u32("bone vertex")?;
                let bone = r.u16("bone index")?;
                let weight = r.f32("bone weight")?;
                shared_weights.push(BoneAssignment {
                    vertex,
                    bone,
                    weight,
                });
            }
            M_MESH_BOUNDS => {
                let min = Vec3::new(r.f32("bmin.x")?, r.f32("bmin.y")?, r.f32("bmin.z")?);
                let max = Vec3::new(r.f32("bmax.x")?, r.f32("bmax.y")?, r.f32("bmax.z")?);
                let radius = r.f32("bradius")?;
                mesh.bounds = Aabb::new(min, max);
                mesh.bounding_radius = radius;
                saw_bounds = true;
            }
            M_SUBMESH_NAME_TABLE => {
                // Header-only container; children are 0xA100.
            }
            M_SUBMESH_NAME_TABLE_ELEMENT => {
                let _idx = r.u16("submesh name idx")?;
                let _name = r.read_string_nl();
            }
            _ => {
                // Unknown chunk (e.g. edge lists, poses, LOD): skip via header length.
                if clen < 6 || chunk_start.saturating_add(clen) > data.len() {
                    break;
                }
                r.pos = chunk_start + clen;
            }
        }
    }

    for (sm, weights) in mesh.submeshes.iter_mut().zip(submesh_weights) {
        let raw = std::mem::take(&mut sm.indices);
        sm.indices = triangulate(raw, RenderOp::from_u16(sm.op));
        if !weights.is_empty() && !sm.vertices.is_empty() {
            apply_bone_assignments(&mut sm.vertices, &weights);
            sm.has_skinning = true;
        } else if sm.vertices.iter().any(|v| v.weights[0] > 0.0) {
            sm.has_skinning = true;
        }
    }
    if !shared_weights.is_empty() && !mesh.shared_vertices.is_empty() {
        apply_bone_assignments(&mut mesh.shared_vertices, &shared_weights);
        for sm in &mut mesh.submeshes {
            if sm.use_shared_vertices {
                sm.has_skinning = true;
            }
        }
    }
    if !saw_bounds || !mesh.bounds.is_valid() {
        mesh.recompute_bounds();
    }
    Ok(mesh)
}

fn parse_geometry_stream(r: &mut Reader<'_>) -> Result<Vec<OgreVertex>> {
    let vertex_count = r.u32("vertex_count")? as usize;
    if vertex_count > 4_000_000 {
        return Err(FormatError::InvalidData(format!(
            "OGRE vertex_count {vertex_count} exceeds limit"
        )));
    }
    let mut elements: Vec<VertexElement> = Vec::new();
    let mut buffers: HashMap<u16, (usize, &[u8])> = HashMap::new();
    let mut cur_bind: Option<(u16, usize)> = None;

    while let Some((cid, clen)) = r.peek_chunk() {
        match cid {
            M_GEOMETRY_VERTEX_DECLARATION => {
                r.pos += 6;
            }
            M_GEOMETRY_VERTEX_ELEMENT => {
                r.pos += 6;
                elements.push(VertexElement {
                    source: r.u16("el source")?,
                    vtype: r.u16("el type")?,
                    semantic: r.u16("el semantic")?,
                    offset: r.u16("el offset")?,
                    index: r.u16("el index")?,
                });
            }
            M_GEOMETRY_VERTEX_BUFFER => {
                r.pos += 6;
                let bind_index = r.u16("vb bind_index")?;
                let vertex_size = r.u16("vb vertex_size")? as usize;
                cur_bind = Some((bind_index, vertex_size));
            }
            M_GEOMETRY_VERTEX_BUFFER_DATA => {
                let start = r.pos;
                r.pos += 6;
                let (bind_index, vertex_size) = cur_bind.unwrap_or((0, 0));
                let payload_len = clen.saturating_sub(6);
                let need = vertex_count.saturating_mul(vertex_size);
                let take_len = if need > 0 { need } else { payload_len };
                let slice = r.take(take_len, "vb data")?;
                buffers.insert(bind_index, (vertex_size, slice));
                if clen >= 6 && start + clen > r.pos && start + clen <= r.data.len() {
                    r.pos = start + clen;
                }
            }
            0x5300 | 0x5400 => {
                // M_GEOMETRY_VERTEX_BUFFER_BINDING / M_GEOMETRY_NORMALS etc.
                if clen < 6 || r.pos + clen > r.data.len() {
                    break;
                }
                r.pos += clen;
            }
            _ => break,
        }
    }

    let mut verts = vec![OgreVertex::default(); vertex_count];
    for el in &elements {
        let Some(&(stride, buf)) = buffers.get(&el.source) else {
            continue;
        };
        if stride == 0 {
            continue;
        }
        let off = el.offset as usize;
        for (vi, v) in verts.iter_mut().enumerate() {
            let base = vi * stride + off;
            match el.semantic {
                1 => {
                    if let Some(f) = read_floats(buf, base, el.vtype) {
                        v.pos = [f[0], f[1], f[2]];
                    }
                }
                2 => {
                    if let Some(f) = read_floats(buf, base, el.vtype) {
                        v.weights = f;
                    }
                }
                3 => {
                    if let Some(b) = read_u8x4(buf, base, el.vtype) {
                        v.joints = [b[0] as u16, b[1] as u16, b[2] as u16, b[3] as u16];
                    }
                }
                4 => {
                    if let Some(f) = read_floats(buf, base, el.vtype) {
                        v.normal = Vec3::new(f[0], f[1], f[2]).normalize_or(Vec3::Y).to_array();
                    }
                }
                5 => {
                    if let Some(c) = read_color(buf, base, el.vtype) {
                        v.color = c;
                    }
                }
                7 if el.index == 0 => {
                    if let Some(f) = read_floats(buf, base, el.vtype) {
                        v.uv = [f[0], f[1]];
                    }
                }
                9 => {
                    if let Some(f) = read_floats(buf, base, el.vtype) {
                        v.tangent = f;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(verts)
}

fn triangulate(raw: Vec<u32>, op: RenderOp) -> Vec<u32> {
    match op {
        RenderOp::TriangleList => raw,
        RenderOp::TriangleStrip if raw.len() >= 3 => {
            let mut out = Vec::with_capacity((raw.len() - 2) * 3);
            for i in 0..raw.len() - 2 {
                let (a, b, c) = if i % 2 == 0 {
                    (raw[i], raw[i + 1], raw[i + 2])
                } else {
                    (raw[i], raw[i + 2], raw[i + 1])
                };
                if a != b && b != c && c != a {
                    out.extend_from_slice(&[a, b, c]);
                }
            }
            out
        }
        RenderOp::TriangleFan if raw.len() >= 3 => {
            let mut out = Vec::with_capacity((raw.len() - 2) * 3);
            for i in 1..raw.len() - 1 {
                out.extend_from_slice(&[raw[0], raw[i], raw[i + 1]]);
            }
            out
        }
        _ => raw,
    }
}

fn rf32(buf: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn ri16(buf: &[u8], off: usize) -> i16 {
    i16::from_le_bytes([buf[off], buf[off + 1]])
}

fn read_floats(buf: &[u8], base: usize, vtype: u16) -> Option<[f32; 4]> {
    match vtype {
        0 if base + 4 <= buf.len() => Some([rf32(buf, base), 0.0, 0.0, 1.0]),
        1 if base + 8 <= buf.len() => Some([rf32(buf, base), rf32(buf, base + 4), 0.0, 1.0]),
        2 if base + 12 <= buf.len() => Some([
            rf32(buf, base),
            rf32(buf, base + 4),
            rf32(buf, base + 8),
            1.0,
        ]),
        3 if base + 16 <= buf.len() => Some([
            rf32(buf, base),
            rf32(buf, base + 4),
            rf32(buf, base + 8),
            rf32(buf, base + 12),
        ]),
        5 if base + 2 <= buf.len() => Some([ri16(buf, base) as f32, 0.0, 0.0, 1.0]),
        6 if base + 4 <= buf.len() => {
            Some([ri16(buf, base) as f32, ri16(buf, base + 2) as f32, 0.0, 1.0])
        }
        7 if base + 6 <= buf.len() => Some([
            ri16(buf, base) as f32,
            ri16(buf, base + 2) as f32,
            ri16(buf, base + 4) as f32,
            1.0,
        ]),
        8 if base + 8 <= buf.len() => Some([
            ri16(buf, base) as f32,
            ri16(buf, base + 2) as f32,
            ri16(buf, base + 4) as f32,
            ri16(buf, base + 6) as f32,
        ]),
        9 if base + 4 <= buf.len() => Some([
            buf[base] as f32 / 255.0,
            buf[base + 1] as f32 / 255.0,
            buf[base + 2] as f32 / 255.0,
            buf[base + 3] as f32 / 255.0,
        ]),
        _ => None,
    }
}

fn read_u8x4(buf: &[u8], base: usize, vtype: u16) -> Option<[u8; 4]> {
    match vtype {
        9 | 4 | 10 | 11 if base + 4 <= buf.len() => {
            Some([buf[base], buf[base + 1], buf[base + 2], buf[base + 3]])
        }
        8 if base + 8 <= buf.len() => Some([
            ri16(buf, base).clamp(0, 255) as u8,
            ri16(buf, base + 2).clamp(0, 255) as u8,
            ri16(buf, base + 4).clamp(0, 255) as u8,
            ri16(buf, base + 6).clamp(0, 255) as u8,
        ]),
        _ => None,
    }
}

fn read_color(buf: &[u8], base: usize, vtype: u16) -> Option<[u8; 4]> {
    if base + 4 > buf.len() {
        return None;
    }
    match vtype {
        4 | 10 => Some([buf[base + 2], buf[base + 1], buf[base], buf[base + 3]]),
        11 | 9 => Some([buf[base], buf[base + 1], buf[base + 2], buf[base + 3]]),
        3 if base + 16 <= buf.len() => Some([
            (rf32(buf, base).clamp(0.0, 1.0) * 255.0) as u8,
            (rf32(buf, base + 4).clamp(0.0, 1.0) * 255.0) as u8,
            (rf32(buf, base + 8).clamp(0.0, 1.0) * 255.0) as u8,
            (rf32(buf, base + 12).clamp(0.0, 1.0) * 255.0) as u8,
        ]),
        _ => None,
    }
}

fn apply_bone_assignments(verts: &mut [OgreVertex], assignments: &[BoneAssignment]) {
    let mut lists: Vec<Vec<(u16, f32)>> = vec![Vec::new(); verts.len()];
    for a in assignments {
        let vi = a.vertex as usize;
        if vi < lists.len() && a.weight > 0.0 && a.weight.is_finite() {
            lists[vi].push((a.bone, a.weight));
        }
    }
    for (v, mut list) in verts.iter_mut().zip(lists) {
        if list.is_empty() {
            continue;
        }
        list.sort_by(|a, b| b.1.total_cmp(&a.1));
        list.truncate(4);
        let sum: f32 = list.iter().map(|x| x.1).sum();
        if sum <= 1e-6 {
            continue;
        }
        v.joints = [0; 4];
        v.weights = [0.0; 4];
        for (i, (bone, w)) in list.into_iter().enumerate() {
            v.joints[i] = bone;
            v.weights[i] = w / sum;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(id: u16, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(6 + body.len());
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&((6 + body.len()) as u32).to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn parse_synthetic_ogre_mesh_with_bone_weights_and_truncated_container_len() {
        let mut vb_raw = Vec::new();
        for (p, uv) in [
            ([0.0f32, 0.0, 0.0], [0.0f32, 0.0]),
            ([1.0, 0.0, 0.0], [1.0, 0.0]),
            ([0.0, 2.0, 0.0], [0.0, 1.0]),
        ] {
            for f in p {
                vb_raw.extend_from_slice(&f.to_le_bytes());
            }
            for f in [0.0f32, 0.0, 1.0] {
                vb_raw.extend_from_slice(&f.to_le_bytes());
            }
            for f in uv {
                vb_raw.extend_from_slice(&f.to_le_bytes());
            }
        }
        let mk_el = |vtype: u16, sem: u16, off: u16| {
            let mut b = Vec::new();
            b.extend_from_slice(&0u16.to_le_bytes());
            b.extend_from_slice(&vtype.to_le_bytes());
            b.extend_from_slice(&sem.to_le_bytes());
            b.extend_from_slice(&off.to_le_bytes());
            b.extend_from_slice(&0u16.to_le_bytes());
            chunk(M_GEOMETRY_VERTEX_ELEMENT, &b)
        };
        let mut decl_body = Vec::new();
        decl_body.extend(mk_el(2, 1, 0));
        decl_body.extend(mk_el(2, 4, 12));
        decl_body.extend(mk_el(1, 7, 24));

        let mut vb_body = Vec::new();
        vb_body.extend_from_slice(&0u16.to_le_bytes());
        vb_body.extend_from_slice(&32u16.to_le_bytes());
        vb_body.extend(chunk(M_GEOMETRY_VERTEX_BUFFER_DATA, &vb_raw));

        let mut geom_body = Vec::new();
        geom_body.extend_from_slice(&3u32.to_le_bytes());
        geom_body.extend(chunk(M_GEOMETRY_VERTEX_DECLARATION, &decl_body));
        geom_body.extend(chunk(M_GEOMETRY_VERTEX_BUFFER, &vb_body));

        let mut sm_body = Vec::new();
        sm_body.extend_from_slice(b"hero_mat\n");
        sm_body.push(0);
        sm_body.extend_from_slice(&3u32.to_le_bytes());
        sm_body.push(0);
        for idx in [0u16, 1, 2] {
            sm_body.extend_from_slice(&idx.to_le_bytes());
        }
        sm_body.extend(chunk(M_GEOMETRY, &geom_body));
        for (b, w) in [(0u16, 0.4f32), (1, 0.3), (2, 0.2), (3, 0.1), (4, 0.05)] {
            let mut ba = Vec::new();
            ba.extend_from_slice(&0u32.to_le_bytes());
            ba.extend_from_slice(&b.to_le_bytes());
            ba.extend_from_slice(&w.to_le_bytes());
            sm_body.extend(chunk(M_SUBMESH_BONE_ASSIGNMENT, &ba));
        }

        let mut mesh_body = Vec::new();
        mesh_body.push(1);
        mesh_body.extend(chunk(M_SUBMESH, &sm_body));
        mesh_body.extend(chunk(M_MESH_SKELETON_LINK, b"hero.skeleton\n"));
        mesh_body.extend(chunk(0xDEAD, &[1, 2, 3, 4]));

        let mut file = Vec::new();
        file.extend_from_slice(&M_HEADER.to_le_bytes());
        file.extend_from_slice(b"[MeshSerializer_v1.40]\n");
        // Intentionally write an OgreMax-style truncated M_MESH chunk length (7 bytes).
        file.extend_from_slice(&M_MESH.to_le_bytes());
        file.extend_from_slice(&7u32.to_le_bytes());
        file.extend_from_slice(&mesh_body);

        let parsed = parse_mesh(&file).unwrap();
        assert_eq!(parsed.skeleton_name.as_deref(), Some("hero.skeleton"));
        assert_eq!(parsed.submeshes.len(), 1);
        let sm = &parsed.submeshes[0];
        assert!(sm.has_skinning);
        let sum: f32 = sm.vertices[0].weights.iter().sum();
        assert!((sum - 1.0).abs() < 1e-5);
        assert_eq!(sm.vertices[0].joints, [0, 1, 2, 3]);
    }
}
