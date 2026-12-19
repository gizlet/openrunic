//! O(1) indexed binary mesh archive (`meshes.ormsh`) with welding and bone-seam-preserving QEM
//! decimation via `game_kit_pack::meshopt`.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

use game_kit_pack::binio::{BinReader, BinWriter};
use game_kit_pack::meshopt::{
    decimate_qem, decimate_qem_skinned, pack_bone_group_signature, weld_vertices, MeshVertex,
    QemConfig, WeldConfig,
};
use game_kit_pack::{PackError, Result};
use openrunic_formats::math::{Aabb, Vec3};
use openrunic_formats::normalize_path;
use openrunic_formats::ogre_mesh::{OgreMesh, OgreSubmesh, OgreVertex};

const MAGIC: &[u8; 8] = b"ORMSH01\0";
const VERSION: u32 = 1;
const HEADER_SIZE: usize = 24;

/// Weld & QEM-decimate each submesh of `mesh`, preserving skeletal joint boundaries when skinned.
/// Returns `(optimized_mesh, total_tris_in, total_tris_out)`.
pub fn optimize_mesh(mesh: &OgreMesh, lod_ratio: f32) -> (OgreMesh, usize, usize) {
    let ratio = lod_ratio.clamp(0.15, 1.0);
    let mut tris_in = 0usize;
    let mut tris_out = 0usize;
    let mut out_submeshes = Vec::with_capacity(mesh.submeshes.len());

    for (si, sm) in mesh.submeshes.iter().enumerate() {
        let src_verts = mesh.submesh_vertices(si);
        let in_t = sm.indices.len() / 3;
        tris_in += in_t;
        if src_verts.is_empty() || sm.indices.is_empty() {
            continue;
        }
        let mut mv: Vec<MeshVertex> = src_verts
            .iter()
            .map(|v| MeshVertex {
                pos: v.pos,
                normal: v.normal,
                uv: v.uv,
                color: v.color,
            })
            .collect();
        let mut indices = sm.indices.clone();

        // Compute submesh bounding-box diagonal so QEM thresholds scale accurately for TL2's
        // meter-scale meshes (rather than `QemConfig::default()`'s centimeter-scale constants).
        let mut smin = [f32::INFINITY; 3];
        let mut smax = [f32::NEG_INFINITY; 3];
        for v in src_verts {
            for k in 0..3 {
                smin[k] = smin[k].min(v.pos[k]);
                smax[k] = smax[k].max(v.pos[k]);
            }
        }
        let dx = (smax[0] - smin[0]) as f64;
        let dy = (smax[1] - smin[1]) as f64;
        let dz = (smax[2] - smin[2]) as f64;
        let diag = (dx * dx + dy * dy + dz * dz).sqrt().max(0.25);

        let (final_verts, final_indices) = if sm.has_skinning {
            let sigs: Vec<u64> = src_verts
                .iter()
                .map(|v| pack_bone_group_signature(v.joints, v.weights))
                .collect();
            let cfg = QemConfig {
                target_ratio: ratio,
                max_err_dist: (diag * 0.012).max(0.05),
                max_edge_len: (diag * 0.22).max(0.35),
                pos_quant_scale: 200.0,
                boundary_weight_mul: 10.0,
                min_normal_dot: 0.25,
                min_tri_area2: 1e-6,
                ..QemConfig::default()
            };
            if ratio < 0.999 {
                let (_, old_map) = decimate_qem_skinned(&mut mv, &mut indices, cfg, &sigs);
                let ov: Vec<OgreVertex> = mv
                    .iter()
                    .zip(old_map)
                    .map(|(m, oi)| {
                        let orig = src_verts[oi as usize];
                        OgreVertex {
                            pos: m.pos,
                            normal: m.normal,
                            uv: m.uv,
                            color: m.color,
                            tangent: orig.tangent,
                            joints: orig.joints,
                            weights: orig.weights,
                        }
                    })
                    .collect();
                (ov, indices)
            } else {
                (src_verts.to_vec(), indices)
            }
        } else {
            weld_vertices(
                &mut mv,
                &mut indices,
                WeldConfig {
                    pos_scale: 500.0,
                    normal_scale: 64.0,
                    uv_scale: 1024.0,
                },
            );
            if ratio < 0.999 && in_t > 24 {
                let cfg = QemConfig {
                    target_ratio: ratio,
                    max_err_dist: (diag * 0.008).max(0.025),
                    max_edge_len: (diag * 0.20).max(0.35),
                    pos_quant_scale: 200.0,
                    boundary_weight_mul: 40.0,
                    min_normal_dot: 0.45,
                    min_tri_area2: 1e-6,
                    ..QemConfig::default()
                };
                decimate_qem(&mut mv, &mut indices, cfg);
            }
            let ov: Vec<OgreVertex> = mv
                .into_iter()
                .map(|m| OgreVertex {
                    pos: m.pos,
                    normal: m.normal,
                    uv: m.uv,
                    color: m.color,
                    ..Default::default()
                })
                .collect();
            (ov, indices)
        };

        tris_out += final_indices.len() / 3;
        out_submeshes.push(OgreSubmesh {
            material: sm.material.clone(),
            texture_aliases: sm.texture_aliases.clone(),
            use_shared_vertices: false,
            vertices: final_verts,
            indices: final_indices,
            op: sm.op,
            has_skinning: sm.has_skinning,
        });
    }

    let mut out = OgreMesh {
        version: mesh.version.clone(),
        skeletally_animated: mesh.skeletally_animated,
        skeleton_name: mesh.skeleton_name.clone(),
        shared_vertices: Vec::new(),
        submeshes: out_submeshes,
        bounds: Aabb::EMPTY,
        bounding_radius: 0.0,
    };
    out.recompute_bounds();
    (out, tris_in, tris_out)
}

fn encode_mesh(mesh: &OgreMesh) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.write_bool(mesh.skeletally_animated);
    w.write_opt_str(mesh.skeleton_name.as_deref());
    w.write_aabb(&mesh.bounds.to_pack());
    w.write_f32(mesh.bounding_radius);
    w.write_u32(mesh.submeshes.len() as u32);
    for sm in &mesh.submeshes {
        w.write_str(&sm.material);
        w.write_u16(sm.op);
        w.write_bool(sm.has_skinning);
        w.write_u32(sm.texture_aliases.len() as u32);
        for (k, v) in &sm.texture_aliases {
            w.write_str(k);
            w.write_str(v);
        }
        w.write_u32(sm.vertices.len() as u32);
        for v in &sm.vertices {
            w.write_f32x3(v.pos);
            w.write_f32x3(v.normal);
            w.write_f32_array(v.uv);
            w.write_bytes(&v.color);
            if sm.has_skinning {
                for j in v.joints {
                    w.write_u16(j);
                }
                w.write_f32_array(v.weights);
            }
        }
        w.write_u32(sm.indices.len() as u32);
        for &idx in &sm.indices {
            w.write_u32(idx);
        }
    }
    w.into_bytes()
}

fn decode_mesh(bytes: &[u8]) -> Result<OgreMesh> {
    let mut r = BinReader::new(bytes);
    let skeletally_animated = r.read_bool()?;
    let skeleton_name = r.read_opt_str()?;
    let pa = r.read_aabb()?;
    let bounding_radius = r.read_f32()?;
    let sm_count = r.read_u32()? as usize;
    let mut submeshes = Vec::with_capacity(sm_count.min(256));
    for _ in 0..sm_count {
        let material = r.read_str()?;
        let op = r.read_u16()?;
        let has_skinning = r.read_bool()?;
        let alias_count = r.read_u32()? as usize;
        let mut texture_aliases = HashMap::with_capacity(alias_count.min(32));
        for _ in 0..alias_count {
            let k = r.read_str()?;
            let v = r.read_str()?;
            texture_aliases.insert(k, v);
        }
        let v_count = r.read_u32()? as usize;
        let mut vertices = Vec::with_capacity(v_count.min(500_000));
        for _ in 0..v_count {
            let pos = r.read_f32x3()?;
            let normal = r.read_f32x3()?;
            let uv = r.read_f32_array::<2>()?;
            let color = r.read_array::<4>()?;
            let (joints, weights) = if has_skinning {
                (
                    [r.read_u16()?, r.read_u16()?, r.read_u16()?, r.read_u16()?],
                    r.read_f32_array::<4>()?,
                )
            } else {
                ([0; 4], [0.0; 4])
            };
            vertices.push(OgreVertex {
                pos,
                normal,
                uv,
                color,
                joints,
                weights,
                ..Default::default()
            });
        }
        let i_count = r.read_u32()? as usize;
        let mut indices = Vec::with_capacity(i_count.min(1_500_000));
        for _ in 0..i_count {
            indices.push(r.read_u32()?);
        }
        submeshes.push(OgreSubmesh {
            material,
            texture_aliases,
            use_shared_vertices: false,
            vertices,
            indices,
            op,
            has_skinning,
        });
    }
    Ok(OgreMesh {
        version: "[ormsh_v1]".into(),
        skeletally_animated,
        skeleton_name,
        shared_vertices: Vec::new(),
        submeshes,
        bounds: Aabb::new(Vec3::from_array(pa.min), Vec3::from_array(pa.max)),
        bounding_radius,
    })
}

pub struct StreamingMeshWriter {
    file: File,
    cur_offset: u64,
    table: Vec<(String, u64, u32)>,
}

impl StreamingMeshWriter {
    pub fn create(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let mut file = File::create(path)?;
        file.write_all(&[0u8; HEADER_SIZE])?;
        Ok(Self {
            file,
            cur_offset: HEADER_SIZE as u64,
            table: Vec::new(),
        })
    }

    pub fn push(&mut self, key: &str, mesh: &OgreMesh) -> Result<()> {
        let payload = encode_mesh(mesh);
        let len = u32::try_from(payload.len())
            .map_err(|_| PackError::InvalidData(format!("mesh exceeds 4 GiB: {key}")))?;
        let off = self.cur_offset;
        self.file.write_all(&payload)?;
        self.cur_offset += payload.len() as u64;
        self.table.push((normalize_path(key), off, len));
        Ok(())
    }

    pub fn finish(mut self) -> Result<u64> {
        self.table.sort_by(|a, b| a.0.cmp(&b.0));
        self.table.dedup_by(|a, b| a.0 == b.0);
        let table_offset = self.cur_offset;
        let mut tw = BinWriter::with_capacity(self.table.len() * 48);
        for (k, off, len) in &self.table {
            tw.write_str(k);
            tw.write_u64(*off);
            tw.write_u32(*len);
        }
        self.file.write_all(tw.as_bytes())?;
        let total = table_offset + tw.len() as u64;

        let mut hdr = BinWriter::with_capacity(HEADER_SIZE);
        hdr.write_bytes(MAGIC);
        hdr.write_u32(VERSION);
        hdr.write_u32(self.table.len() as u32);
        hdr.write_u64(table_offset);
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(hdr.as_bytes())?;
        Ok(total)
    }
}

pub struct MeshPack {
    file: File,
    entries: HashMap<String, (u64, u32)>,
}

impl MeshPack {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let file_len = file.metadata()?.len();
        if file_len < HEADER_SIZE as u64 {
            return Err(PackError::InvalidData("truncated ORMSH header".into()));
        }
        let mut hdr = [0u8; HEADER_SIZE];
        read_exact_at(&file, 0, &mut hdr)?;
        let mut hr = BinReader::new(&hdr);
        if &hr.read_array::<8>()? != MAGIC {
            return Err(PackError::InvalidData("bad ORMSH magic".into()));
        }
        let ver = hr.read_u32()?;
        if ver != VERSION {
            return Err(PackError::Unsupported(format!(
                "unsupported ORMSH version {ver}"
            )));
        }
        let count = hr.read_u32()? as usize;
        let table_offset = hr.read_u64()?;
        if table_offset < HEADER_SIZE as u64 || table_offset > file_len {
            return Err(PackError::InvalidData("invalid ORMSH table offset".into()));
        }
        let mut tb = vec![0u8; (file_len - table_offset) as usize];
        read_exact_at(&file, table_offset, &mut tb)?;
        let mut tr = BinReader::new(&tb);
        let mut entries = HashMap::with_capacity(count.min(65536));
        for _ in 0..count {
            let k = tr.read_str()?;
            let off = tr.read_u64()?;
            let len = tr.read_u32()?;
            entries.insert(k, (off, len));
        }
        Ok(Self { file, entries })
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn read_exact(&self, key: &str) -> Result<OgreMesh> {
        let &(off, len) = self
            .entries
            .get(key)
            .ok_or_else(|| PackError::NotFound(format!("mesh not in pack: {key}")))?;
        let mut buf = vec![0u8; len as usize];
        read_exact_at(&self.file, off, &mut buf)?;
        decode_mesh(&buf)
    }
}

#[cfg(unix)]
fn read_exact_at(file: &File, mut offset: u64, mut buf: &mut [u8]) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    while !buf.is_empty() {
        let n = file.read_at(buf, offset)?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "unexpected EOF",
            ));
        }
        offset += n as u64;
        buf = &mut buf[n..];
    }
    Ok(())
}

#[cfg(not(unix))]
fn read_exact_at(file: &File, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
    use std::io::Read;
    let mut c = file.try_clone()?;
    c.seek(SeekFrom::Start(offset))?;
    c.read_exact(buf)
}
