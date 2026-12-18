//! Binary OGRE 3D `.MESH` parser (v1.40 / v1.41 / v1.80 / v1.100).
//!
//! Decodes shared & per-submesh `GEOMETRY` (`VERTEX_DECLARATION` + `VERTEX_BUFFER`),
//! `SUBMESH` (16/32-bit indices, `TriangleList`/`TriangleStrip`/`TriangleFan`),
//! `SUBMESH_TEXTURE_ALIAS`, `MESH_SKELETON_LINK`, `MESH_BONE_ASSIGNMENT` /
//! `SUBMESH_BONE_ASSIGNMENT` (normalized to top-4 influences per vertex), and `MESH_BOUNDS`.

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
    /// Triangulated indices (when `op` is a triangle type) or raw indices.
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
    /// Return the vertex slice belonging to submesh `idx` (shared or dedicated).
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

    fn take(&mut self, n: usize, limit: usize, ctx: &'static str) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| FormatError::InvalidData(format!("{ctx}: overflow")))?;
        if end > limit || end > self.data.len() {
            return Err(FormatError::UnexpectedEof {
                context: ctx,
                offset: self.pos,
                need: n,
                len: limit.min(self.data.len()),
            });
        }
        let s = &self.data[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn u8(&mut self, limit: usize, ctx: &'static str) -> Result<u8> {
        Ok(self.take(1, limit, ctx)?[0])
    }

    fn u16(&mut self, limit: usize, ctx: &'static str) -> Result<u16> {
        let b = self.take(2, limit, ctx)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self, limit: usize, ctx: &'static str) -> Result<u32> {
        let b = self.take(4, limit, ctx)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f32(&mut self, limit: usize, ctx: &'static str) -> Result<f32> {
        Ok(f32::from_bits(self.u32(limit, ctx)?))
    }

    fn read_chunk_header(&mut self, limit: usize) -> Result<Option<(u16, usize)>> {
        if self.pos + 6 > limit {
            return Ok(None);
        }
        let start = self.pos;
        let id = self.u16(limit, "chunk id")?;
        let len = self.u32(limit, "chunk len")? as usize;
        if len < 6 {
            return Err(FormatError::InvalidData(format!(
                "invalid OGRE chunk 0x{id:04x} length {len} at 0x{start:x}"
            )));
        }
        let end = start.saturating_add(len).min(limit);
        Ok(Some((id, end)))
    }

    fn read_string_nl(&mut self, limit: usize) -> Result<String> {
        let start = self.pos;
        while self.pos < limit && self.data[self.pos] != b'\n' {
            self.pos += 1;
        }
        let end = self.pos;
        if self.pos < limit && self.data[self.pos] == b'\n' {
            self.pos += 1;
        }
        let s = String::from_utf8_lossy(&self.data[start..end]);
        Ok(s.trim_end_matches('\r').to_string())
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
    let len = data.len();
    let magic = r.u16(len, "M_HEADER")?;
    if magic != M_HEADER {
        return Err(FormatError::InvalidData(format!(
            "bad OGRE .mesh header 0x{magic:04x} (expected 0x{M_HEADER:04x}); bytes: {}",
            hex_preview(data, 0)
        )));
    }
    let version = r.read_string_nl(len)?;
    let mut mesh = OgreMesh {
        version,
        ..Default::default()
    };
    let mut shared_weights: Vec<BoneAssignment> = Vec::new();
    let mut saw_bounds = false;

    while let Some((id, end)) = r.read_chunk_header(len)? {
        if id == M_MESH {
            mesh.skeletally_animated = r.u8(end, "skeletally_animated")? != 0;
            while let Some((cid, cend)) = r.read_chunk_header(end)? {
                match cid {
                    M_GEOMETRY => {
                        mesh.shared_vertices = parse_geometry(&mut r, cend)?;
                    }
                    M_SUBMESH => {
                        let sm = parse_submesh(&mut r, cend)?;
                        mesh.submeshes.push(sm);
                    }
                    M_MESH_SKELETON_LINK => {
                        let skel = r.read_string_nl(cend)?;
                        if !skel.is_empty() {
                            mesh.skeleton_name = Some(skel);
                        }
                    }
                    M_MESH_BONE_ASSIGNMENT => {
                        if r.pos + 10 <= cend {
                            let vertex = r.u32(cend, "bone vertex")?;
                            let bone = r.u16(cend, "bone index")?;
                            let weight = r.f32(cend, "bone weight")?;
                            shared_weights.push(BoneAssignment {
                                vertex,
                                bone,
                                weight,
                            });
                        }
                    }
                    M_MESH_BOUNDS if r.pos + 28 <= cend => {
                        let min = Vec3::new(
                            r.f32(cend, "bmin.x")?,
                            r.f32(cend, "bmin.y")?,
                            r.f32(cend, "bmin.z")?,
                        );
                        let max = Vec3::new(
                            r.f32(cend, "bmax.x")?,
                            r.f32(cend, "bmax.y")?,
                            r.f32(cend, "bmax.z")?,
                        );
                        let radius = r.f32(cend, "bradius")?;
                        mesh.bounds = Aabb::new(min, max);
                        mesh.bounding_radius = radius;
                        saw_bounds = true;
                    }
                    _ => {}
                }
                r.pos = cend;
            }
        }
        r.pos = end;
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

fn parse_submesh(r: &mut Reader<'_>, end: usize) -> Result<OgreSubmesh> {
    let material = r.read_string_nl(end)?;
    let use_shared_vertices = r.u8(end, "use_shared_vertices")? != 0;
    let index_count = r.u32(end, "index_count")? as usize;
    let indexes_32bit = r.u8(end, "indexes_32bit")? != 0;

    let mut raw_indices = Vec::with_capacity(index_count.min(4_000_000));
    if index_count > 0 {
        if indexes_32bit {
            let bytes = r.take(index_count.saturating_mul(4), end, "u32 indices")?;
            for c in bytes.as_chunks::<4>().0 {
                raw_indices.push(u32::from_le_bytes([c[0], c[1], c[2], c[3]]));
            }
        } else {
            let bytes = r.take(index_count.saturating_mul(2), end, "u16 indices")?;
            for c in bytes.as_chunks::<2>().0 {
                raw_indices.push(u16::from_le_bytes([c[0], c[1]]) as u32);
            }
        }
    }

    let mut vertices = Vec::new();
    let mut op = RenderOp::TriangleList as u16;
    let mut weights: Vec<BoneAssignment> = Vec::new();
    let mut texture_aliases = HashMap::new();

    while let Some((cid, cend)) = r.read_chunk_header(end)? {
        match cid {
            M_GEOMETRY => {
                vertices = parse_geometry(r, cend)?;
            }
            M_SUBMESH_OPERATION => {
                if r.pos + 2 <= cend {
                    op = r.u16(cend, "op_type")?;
                }
            }
            M_SUBMESH_BONE_ASSIGNMENT => {
                if r.pos + 10 <= cend {
                    let vertex = r.u32(cend, "sm bone vertex")?;
                    let bone = r.u16(cend, "sm bone index")?;
                    let weight = r.f32(cend, "sm bone weight")?;
                    weights.push(BoneAssignment {
                        vertex,
                        bone,
                        weight,
                    });
                }
            }
            M_SUBMESH_TEXTURE_ALIAS => {
                let alias = r.read_string_nl(cend)?;
                let tex = r.read_string_nl(cend)?;
                if !alias.is_empty() {
                    texture_aliases.insert(alias, tex);
                }
            }
            _ => {}
        }
        r.pos = cend;
    }

    let mut has_skinning = false;
    if !weights.is_empty() && !vertices.is_empty() {
        apply_bone_assignments(&mut vertices, &weights);
        has_skinning = true;
    } else if vertices.iter().any(|v| v.weights[0] > 0.0) {
        has_skinning = true;
    }

    let indices = triangulate(raw_indices, RenderOp::from_u16(op));
    Ok(OgreSubmesh {
        material,
        texture_aliases,
        use_shared_vertices,
        vertices,
        indices,
        op,
        has_skinning,
    })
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

fn parse_geometry(r: &mut Reader<'_>, end: usize) -> Result<Vec<OgreVertex>> {
    let vertex_count = r.u32(end, "vertex_count")? as usize;
    if vertex_count > 4_000_000 {
        return Err(FormatError::InvalidData(format!(
            "OGRE vertex_count {vertex_count} exceeds limit"
        )));
    }
    let mut elements: Vec<VertexElement> = Vec::new();
    let mut buffers: HashMap<u16, (usize, &[u8])> = HashMap::new();

    while let Some((cid, cend)) = r.read_chunk_header(end)? {
        match cid {
            M_GEOMETRY_VERTEX_DECLARATION => {
                while let Some((eid, eend)) = r.read_chunk_header(cend)? {
                    if eid == M_GEOMETRY_VERTEX_ELEMENT && r.pos + 10 <= eend {
                        elements.push(VertexElement {
                            source: r.u16(eend, "el source")?,
                            vtype: r.u16(eend, "el type")?,
                            semantic: r.u16(eend, "el semantic")?,
                            offset: r.u16(eend, "el offset")?,
                            index: r.u16(eend, "el index")?,
                        });
                    }
                    r.pos = eend;
                }
            }
            M_GEOMETRY_VERTEX_BUFFER => {
                let bind_index = r.u16(cend, "vb bind_index")?;
                let vertex_size = r.u16(cend, "vb vertex_size")? as usize;
                while let Some((did, dend)) = r.read_chunk_header(cend)? {
                    if did == M_GEOMETRY_VERTEX_BUFFER_DATA {
                        let need = vertex_count.saturating_mul(vertex_size);
                        let avail = dend.saturating_sub(r.pos);
                        let slice = r.take(need.min(avail), dend, "vb data")?;
                        buffers.insert(bind_index, (vertex_size, slice));
                    }
                    r.pos = dend;
                }
            }
            _ => {}
        }
        r.pos = cend;
    }

    let mut verts = vec![OgreVertex::default(); vertex_count];
    for el in &elements {
        let Some(&(stride, buf)) = buffers.get(&el.source) else {
            continue;
        };
        let off = el.offset as usize;
        for (vi, v) in verts.iter_mut().enumerate() {
            let base = vi * stride + off;
            match el.semantic {
                1 => {
                    // VES_POSITION
                    if let Some(f) = read_floats(buf, base, el.vtype) {
                        v.pos = [f[0], f[1], f[2]];
                    }
                }
                2 => {
                    // VES_BLEND_WEIGHTS
                    if let Some(f) = read_floats(buf, base, el.vtype) {
                        v.weights = f;
                    }
                }
                3 => {
                    // VES_BLEND_INDICES
                    if let Some(b) = read_u8x4(buf, base, el.vtype) {
                        v.joints = [b[0] as u16, b[1] as u16, b[2] as u16, b[3] as u16];
                    }
                }
                4 => {
                    // VES_NORMAL
                    if let Some(f) = read_floats(buf, base, el.vtype) {
                        v.normal = Vec3::new(f[0], f[1], f[2]).normalize_or(Vec3::Y).to_array();
                    }
                }
                5 => {
                    // VES_DIFFUSE
                    if let Some(c) = read_color(buf, base, el.vtype) {
                        v.color = c;
                    }
                }
                7 if el.index == 0 => {
                    // VES_TEXTURE_COORDINATES (UV0)
                    if let Some(f) = read_floats(buf, base, el.vtype) {
                        v.uv = [f[0], f[1]];
                    }
                }
                9 => {
                    // VES_TANGENT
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
        // VET_COLOUR (4) & VET_COLOUR_ARGB (10): D3D9 little-endian [B, G, R, A]
        4 | 10 => Some([buf[base + 2], buf[base + 1], buf[base], buf[base + 3]]),
        // VET_COLOUR_ABGR (11) & VET_UBYTE4 (9): GL little-endian [R, G, B, A]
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
    fn parse_synthetic_ogre_mesh_with_bone_weights() {
        // 3 vertices: pos (3f), normal (3f), uv (2f) = 32 bytes/vert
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
        decl_body.extend(mk_el(2, 1, 0)); // FLOAT3 POS
        decl_body.extend(mk_el(2, 4, 12)); // FLOAT3 NORMAL
        decl_body.extend(mk_el(1, 7, 24)); // FLOAT2 UV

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
        sm_body.push(0); // dedicated vertices
        sm_body.extend_from_slice(&3u32.to_le_bytes());
        sm_body.push(0); // 16-bit
        for idx in [0u16, 1, 2] {
            sm_body.extend_from_slice(&idx.to_le_bytes());
        }
        sm_body.extend(chunk(M_GEOMETRY, &geom_body));
        // 5 bone assignments on vertex 0 -> top 4 normalized
        for (b, w) in [(0u16, 0.4f32), (1, 0.3), (2, 0.2), (3, 0.1), (4, 0.05)] {
            let mut ba = Vec::new();
            ba.extend_from_slice(&0u32.to_le_bytes());
            ba.extend_from_slice(&b.to_le_bytes());
            ba.extend_from_slice(&w.to_le_bytes());
            sm_body.extend(chunk(M_SUBMESH_BONE_ASSIGNMENT, &ba));
        }

        let mut mesh_body = Vec::new();
        mesh_body.push(1); // skeletally_animated
        mesh_body.extend(chunk(M_SUBMESH, &sm_body));
        mesh_body.extend(chunk(M_MESH_SKELETON_LINK, b"hero.skeleton\n"));
        mesh_body.extend(chunk(0xDEAD, &[1, 2, 3, 4])); // unknown chunk skipped

        let mut file = Vec::new();
        file.extend_from_slice(&M_HEADER.to_le_bytes());
        file.extend_from_slice(b"[MeshSerializer_v1.41]\n");
        file.extend(chunk(M_MESH, &mesh_body));

        let parsed = parse_mesh(&file).unwrap();
        assert_eq!(parsed.version, "[MeshSerializer_v1.41]");
        assert_eq!(parsed.skeleton_name.as_deref(), Some("hero.skeleton"));
        assert_eq!(parsed.submeshes.len(), 1);
        let sm = &parsed.submeshes[0];
        assert_eq!(sm.material, "hero_mat");
        assert!(sm.has_skinning);
        let sum: f32 = sm.vertices[0].weights.iter().sum();
        assert!((sum - 1.0).abs() < 1e-5);
        assert_eq!(sm.vertices[0].joints, [0, 1, 2, 3]);
        assert!((parsed.bounds.max.y - 2.0).abs() < 1e-5);
    }
}
