//! Compact binary cache (`ORSCN01`) for baked static world batches, referenced materials, and
//! sparse multi-layer collision grids (walkable height + vertical walls).
//!
//! Zero `unsafe`, zero extra dependencies. Quantizes unit normals to `i8` (`[-127, 127]`, error
//! `< 0.008`) and packs `u16` indices whenever a batch has `<= 65,535` vertices so repeated zone
//! loads on handheld SD cards skip thousands of mesh parses/transforms and triangle rasterizations.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use openrunic_formats::math::{Aabb, Vec3};
use openrunic_formats::ogre_material::{AddressMode, BlendMode, CullHardware};
use openrunic_world::collision::CollisionWorld;
use openrunic_world::scene::{SceneMaterial, StaticBatch, StaticVertex, WorldScene};

const MAGIC: &[u8; 8] = b"ORSCN02\0";
const VERSION: u32 = 2;
/// Skip writing gigantic caches so small handheld SD cards stay safe.
const MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;
/// Guard against corrupted cache files requesting unbounded allocations.
const MAX_ITEMS: usize = 16_000_000;

pub fn cache_file_path(
    cache_dir: &Path,
    layout_path: &str,
    static_count: usize,
    collision_count: usize,
    catalog_pieces: usize,
    pack_fingerprint: u64,
    weld_static: bool,
) -> PathBuf {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    mix(&VERSION.to_le_bytes());
    mix(layout_path.to_ascii_lowercase().as_bytes());
    mix(&(static_count as u64).to_le_bytes());
    mix(&(collision_count as u64).to_le_bytes());
    mix(&(catalog_pieces as u64).to_le_bytes());
    mix(&pack_fingerprint.to_le_bytes());
    mix(&[u8::from(weld_static)]);
    cache_dir.join(format!("{h:016x}.orscn"))
}

pub fn save(path: &Path, scene: &WorldScene, collision: &CollisionWorld) -> bool {
    let approx_verts: usize = scene.static_batches.iter().map(|b| b.vertices.len()).sum();
    let approx_idx: usize = scene
        .static_batches
        .iter()
        .map(|b| {
            b.indices.len()
                * if b.vertices.len() <= u16::MAX as usize {
                    2
                } else {
                    4
                }
        })
        .sum();
    let approx = approx_verts * 27 + approx_idx + collision.height_grid().len() * 14 + 4096;
    if approx > MAX_CACHE_BYTES {
        return false;
    }
    let Some(parent) = path.parent() else {
        return false;
    };
    if fs::create_dir_all(parent).is_err() {
        return false;
    }
    let tmp = path.with_extension("orscn.tmp");
    let ok = (|| -> std::io::Result<()> {
        let mut w = BufWriter::with_capacity(64 * 1024, File::create(&tmp)?);
        w.write_all(MAGIC)?;
        w.write_all(&VERSION.to_le_bytes())?;

        // Materials
        w.write_all(&(scene.materials.len() as u32).to_le_bytes())?;
        for m in scene.materials.values() {
            write_str(&mut w, &m.name)?;
            write_opt_str(&mut w, m.texture.as_deref())?;
            write_opt_str(&mut w, m.texture_dir.as_deref())?;
            w.write_all(&[blend_to_u8(m.blend), cull_to_u8(m.cull)])?;
            let flags = u8::from(m.depth_write)
                | (u8::from(m.depth_check) << 1)
                | (u8::from(m.unlit) << 2)
                | (u8::from(m.emissive_modulates_albedo) << 3)
                | (u8::from(m.vertex_colour) << 4);
            w.write_all(&[flags, addr_to_u8(m.address_u), addr_to_u8(m.address_v)])?;
            w.write_all(&m.alpha_rejection.to_le_bytes())?;
            for f in m.diffuse {
                w.write_all(&f.to_le_bytes())?;
            }
            for f in m.specular {
                w.write_all(&f.to_le_bytes())?;
            }
            w.write_all(&m.shininess.to_le_bytes())?;
            for f in m.emissive {
                w.write_all(&f.to_le_bytes())?;
            }
            w.write_all(&m.rim_strength.to_le_bytes())?;
            w.write_all(&m.scroll_anim[0].to_le_bytes())?;
            w.write_all(&m.scroll_anim[1].to_le_bytes())?;
        }

        // Static batches
        w.write_all(&(scene.static_batches.len() as u32).to_le_bytes())?;
        for b in &scene.static_batches {
            let use_u16 = b.vertices.len() <= u16::MAX as usize;
            let flags = u8::from(b.is_shadow_decal)
                | (u8::from(b.has_vertex_alpha) << 1)
                | (u8::from(use_u16) << 2);
            w.write_all(&b.id.to_le_bytes())?;
            w.write_all(&b.chunk[0].to_le_bytes())?;
            w.write_all(&b.chunk[1].to_le_bytes())?;
            write_str(&mut w, &b.material_key)?;
            w.write_all(&[flags])?;
            for f in [
                b.bounds.min.x,
                b.bounds.min.y,
                b.bounds.min.z,
                b.bounds.max.x,
                b.bounds.max.y,
                b.bounds.max.z,
            ] {
                w.write_all(&f.to_le_bytes())?;
            }
            w.write_all(&(b.vertices.len() as u32).to_le_bytes())?;
            for v in &b.vertices {
                w.write_all(&v.pos[0].to_le_bytes())?;
                w.write_all(&v.pos[1].to_le_bytes())?;
                w.write_all(&v.pos[2].to_le_bytes())?;
                let qn = [
                    (v.normal[0] * 127.0).round().clamp(-127.0, 127.0) as i8 as u8,
                    (v.normal[1] * 127.0).round().clamp(-127.0, 127.0) as i8 as u8,
                    (v.normal[2] * 127.0).round().clamp(-127.0, 127.0) as i8 as u8,
                ];
                w.write_all(&qn)?;
                w.write_all(&v.uv[0].to_le_bytes())?;
                w.write_all(&v.uv[1].to_le_bytes())?;
                w.write_all(&v.color)?;
            }
            w.write_all(&(b.indices.len() as u32).to_le_bytes())?;
            if use_u16 {
                for &i in &b.indices {
                    w.write_all(&(i as u16).to_le_bytes())?;
                }
            } else {
                for &i in &b.indices {
                    w.write_all(&i.to_le_bytes())?;
                }
            }
        }

        // Height grid
        let hg = collision.height_grid();
        w.write_all(&(hg.len() as u32).to_le_bytes())?;
        for (&(gx, gz), ys) in hg {
            let n = ys.len().min(u8::MAX as usize) as u8;
            w.write_all(&gx.to_le_bytes())?;
            w.write_all(&gz.to_le_bytes())?;
            w.write_all(&[n])?;
            for &y in &ys[..n as usize] {
                w.write_all(&y.to_le_bytes())?;
            }
        }

        // Wall grid
        let wg = collision.wall_grid();
        w.write_all(&(wg.len() as u32).to_le_bytes())?;
        for (&(gx, gz), spans) in wg {
            let n = spans.len().min(u8::MAX as usize) as u8;
            w.write_all(&gx.to_le_bytes())?;
            w.write_all(&gz.to_le_bytes())?;
            w.write_all(&[n])?;
            for &(lo, hi) in &spans[..n as usize] {
                w.write_all(&lo.to_le_bytes())?;
                w.write_all(&hi.to_le_bytes())?;
            }
        }

        w.flush()
    })()
    .is_ok();

    if ok {
        fs::rename(&tmp, path).is_ok()
    } else {
        let _ = fs::remove_file(&tmp);
        false
    }
}

pub fn load(path: &Path, scene: &mut WorldScene, collision: &mut CollisionWorld) -> bool {
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    let mut r = Cursor(&bytes);
    let Some(magic) = r.take(8) else {
        return false;
    };
    if magic != MAGIC {
        return false;
    }
    if r.u32() != Some(VERSION) {
        return false;
    }

    let Some(mat_n) = r.u32().map(|v| v as usize).filter(|&n| n <= 65_536) else {
        return false;
    };
    let mut mats = Vec::with_capacity(mat_n);
    for _ in 0..mat_n {
        let Some(name) = r.str() else { return false };
        let Some(texture) = r.opt_str() else {
            return false;
        };
        let Some(texture_dir) = r.opt_str() else {
            return false;
        };
        let Some(hdr) = r.take(5) else { return false };
        let blend = u8_to_blend(hdr[0]);
        let cull = u8_to_cull(hdr[1]);
        let flags = hdr[2];
        let address_u = u8_to_addr(hdr[3]);
        let address_v = u8_to_addr(hdr[4]);
        let Some(alpha_rejection) = r.f32() else {
            return false;
        };
        let Some(diffuse) = r.f32x4() else {
            return false;
        };
        let Some(specular) = r.f32x3() else {
            return false;
        };
        let Some(shininess) = r.f32() else {
            return false;
        };
        let Some(emissive) = r.f32x3() else {
            return false;
        };
        let Some(rim_strength) = r.f32() else {
            return false;
        };
        let Some(scroll_u) = r.f32() else {
            return false;
        };
        let Some(scroll_v) = r.f32() else {
            return false;
        };
        mats.push(SceneMaterial {
            name,
            texture,
            texture_dir,
            blend,
            alpha_rejection,
            cull,
            depth_write: (flags & 1) != 0,
            depth_check: (flags & 2) != 0,
            unlit: (flags & 4) != 0,
            emissive_modulates_albedo: (flags & 8) != 0,
            vertex_colour: (flags & 16) != 0,
            diffuse,
            specular,
            shininess,
            emissive,
            rim_strength,
            scroll_anim: [scroll_u, scroll_v],
            address_u,
            address_v,
        });
    }

    let Some(batch_n) = r.u32().map(|v| v as usize).filter(|&n| n <= 65_536) else {
        return false;
    };
    let mut batches = Vec::with_capacity(batch_n);
    for _ in 0..batch_n {
        let Some(id) = r.u64() else { return false };
        let (Some(cx), Some(cz)) = (r.i32(), r.i32()) else {
            return false;
        };
        let Some(material_key) = r.str() else {
            return false;
        };
        let Some(flags) = r.u8() else { return false };
        let Some(bmin) = r.f32x3() else { return false };
        let Some(bmax) = r.f32x3() else { return false };
        let Some(vn) = r.u32().map(|v| v as usize).filter(|&n| n <= MAX_ITEMS) else {
            return false;
        };
        let Some(vbytes) = r.take(vn.saturating_mul(27)) else {
            return false;
        };
        let mut vertices = Vec::with_capacity(vn);
        for chunk in vbytes.as_chunks::<27>().0 {
            let pos = [
                f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]),
                f32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]),
                f32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]),
            ];
            let normal = [
                (chunk[12] as i8) as f32 / 127.0,
                (chunk[13] as i8) as f32 / 127.0,
                (chunk[14] as i8) as f32 / 127.0,
            ];
            let uv = [
                f32::from_le_bytes([chunk[15], chunk[16], chunk[17], chunk[18]]),
                f32::from_le_bytes([chunk[19], chunk[20], chunk[21], chunk[22]]),
            ];
            let color = [chunk[23], chunk[24], chunk[25], chunk[26]];
            vertices.push(StaticVertex {
                pos,
                normal,
                uv,
                color,
            });
        }
        let Some(in_) = r.u32().map(|v| v as usize).filter(|&n| n <= MAX_ITEMS) else {
            return false;
        };
        let use_u16 = (flags & 4) != 0;
        let mut indices = Vec::with_capacity(in_);
        if use_u16 {
            let Some(ib) = r.take(in_.saturating_mul(2)) else {
                return false;
            };
            for c in ib.as_chunks::<2>().0 {
                indices.push(u16::from_le_bytes([c[0], c[1]]) as u32);
            }
        } else {
            let Some(ib) = r.take(in_.saturating_mul(4)) else {
                return false;
            };
            for c in ib.as_chunks::<4>().0 {
                indices.push(u32::from_le_bytes([c[0], c[1], c[2], c[3]]));
            }
        }
        batches.push(StaticBatch {
            id,
            chunk: [cx, cz],
            material_key,
            is_shadow_decal: (flags & 1) != 0,
            has_vertex_alpha: (flags & 2) != 0,
            vertices,
            indices,
            bounds: Aabb::new(Vec3::from_array(bmin), Vec3::from_array(bmax)),
        });
    }

    let Some(hn) = r.u32().map(|v| v as usize).filter(|&n| n <= MAX_ITEMS) else {
        return false;
    };
    let mut height_grid = HashMap::with_capacity(hn);
    for _ in 0..hn {
        let (Some(gx), Some(gz), Some(n)) = (r.i32(), r.i32(), r.u8()) else {
            return false;
        };
        let mut ys = Vec::with_capacity(n as usize);
        for _ in 0..n {
            let Some(y) = r.f32() else { return false };
            ys.push(y);
        }
        height_grid.insert((gx, gz), ys);
    }

    let Some(wn) = r.u32().map(|v| v as usize).filter(|&n| n <= MAX_ITEMS) else {
        return false;
    };
    let mut wall_grid = HashMap::with_capacity(wn);
    for _ in 0..wn {
        let (Some(gx), Some(gz), Some(n)) = (r.i32(), r.i32(), r.u8()) else {
            return false;
        };
        let mut spans = Vec::with_capacity(n as usize);
        for _ in 0..n {
            let (Some(lo), Some(hi)) = (r.f32(), r.f32()) else {
                return false;
            };
            spans.push((lo, hi));
        }
        wall_grid.insert((gx, gz), spans);
    }

    for m in mats {
        scene.add_material(m);
    }
    scene.restore_static_batches(batches);
    collision.restore_grids(height_grid, wall_grid);
    true
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.0.len() {
            return None;
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Some(head)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i32(&mut self) -> Option<i32> {
        self.take(4)
            .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Option<u64> {
        self.take(8)
            .map(|b| u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    }
    fn f32(&mut self) -> Option<f32> {
        self.u32().map(f32::from_bits)
    }
    fn f32x3(&mut self) -> Option<[f32; 3]> {
        Some([self.f32()?, self.f32()?, self.f32()?])
    }
    fn f32x4(&mut self) -> Option<[f32; 4]> {
        Some([self.f32()?, self.f32()?, self.f32()?, self.f32()?])
    }
    fn str(&mut self) -> Option<String> {
        let len = self.u32()? as usize;
        if len > 4096 {
            return None;
        }
        let b = self.take(len)?;
        std::str::from_utf8(b).ok().map(str::to_string)
    }
    fn opt_str(&mut self) -> Option<Option<String>> {
        match self.u8()? {
            0 => Some(None),
            1 => self.str().map(Some),
            _ => None,
        }
    }
}

fn write_str<W: Write>(w: &mut W, s: &str) -> std::io::Result<()> {
    let b = s.as_bytes();
    w.write_all(&(b.len() as u32).to_le_bytes())?;
    w.write_all(b)
}

fn write_opt_str<W: Write>(w: &mut W, s: Option<&str>) -> std::io::Result<()> {
    match s {
        Some(v) => {
            w.write_all(&[1])?;
            write_str(w, v)
        }
        None => w.write_all(&[0]),
    }
}

fn blend_to_u8(b: BlendMode) -> u8 {
    match b {
        BlendMode::Opaque => 0,
        BlendMode::AlphaBlend => 1,
        BlendMode::Additive => 2,
        BlendMode::Modulate => 3,
    }
}
fn u8_to_blend(v: u8) -> BlendMode {
    match v {
        1 => BlendMode::AlphaBlend,
        2 => BlendMode::Additive,
        3 => BlendMode::Modulate,
        _ => BlendMode::Opaque,
    }
}
fn cull_to_u8(c: CullHardware) -> u8 {
    match c {
        CullHardware::Clockwise => 0,
        CullHardware::Anticlockwise => 1,
        CullHardware::None => 2,
    }
}
fn u8_to_cull(v: u8) -> CullHardware {
    match v {
        1 => CullHardware::Anticlockwise,
        2 => CullHardware::None,
        _ => CullHardware::Clockwise,
    }
}
fn addr_to_u8(a: AddressMode) -> u8 {
    match a {
        AddressMode::Wrap => 0,
        AddressMode::Clamp => 1,
        AddressMode::Mirror => 2,
    }
}
fn u8_to_addr(v: u8) -> AddressMode {
    match v {
        1 => AddressMode::Clamp,
        2 => AddressMode::Mirror,
        _ => AddressMode::Wrap,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openrunic_formats::math::Mat4;
    use openrunic_formats::ogre_mesh::OgreVertex;

    #[test]
    fn scene_cache_roundtrip() {
        let dir = std::env::temp_dir().join(format!("openrunic_scncache_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut scene = WorldScene::default();
        let mat = SceneMaterial {
            name: "stone".into(),
            texture: Some("stone.dds".into()),
            specular: [0.3, 0.3, 0.35],
            shininess: 24.0,
            vertex_colour: false,
            ..Default::default()
        };
        scene.add_material(mat);
        let verts = [
            OgreVertex {
                pos: [0.0, 1.0, 0.0],
                normal: [0.0, 1.0, 0.0],
                uv: [0.0, 0.0],
                color: [10, 20, 30, 0],
                ..Default::default()
            },
            OgreVertex {
                pos: [2.0, 1.0, 0.0],
                normal: [0.0, 1.0, 0.0],
                uv: [1.0, 0.0],
                color: [10, 20, 30, 0],
                ..Default::default()
            },
            OgreVertex {
                pos: [0.0, 1.0, 2.0],
                normal: [0.0, 1.0, 0.0],
                uv: [0.0, 1.0],
                color: [10, 20, 30, 0],
                ..Default::default()
            },
        ];
        scene.push_static_geometry("stone", &verts, &[0, 2, 1], &Mat4::IDENTITY);
        assert_eq!(scene.static_batches[0].vertices[0].color, [255; 4]);

        let mut col = CollisionWorld::new(4.0);
        col.ingest_walkable_mesh(&verts, &[0, 2, 1], &Mat4::IDENTITY);
        let path = cache_file_path(&dir, "test.layout", 1, 1, 10, 0, false);
        assert!(save(&path, &scene, &col));

        let mut scene2 = WorldScene::default();
        let mut col2 = CollisionWorld::new(4.0);
        assert!(load(&path, &mut scene2, &mut col2));
        assert_eq!(scene2.static_batches.len(), 1);
        assert_eq!(scene2.static_batches[0].vertices.len(), 3);
        assert_eq!(scene2.static_batches[0].indices, vec![0, 1, 2]);
        assert_eq!(scene2.static_batches[0].vertices[1].pos, [0.0, 1.0, 2.0]);
        assert!(!scene2.material("stone").unwrap().vertex_colour);
        assert!((scene2.material("stone").unwrap().shininess - 24.0).abs() < 1e-4);
        assert_eq!(col2.walkable_cell_count(), col.walkable_cell_count());
        let _ = fs::remove_dir_all(&dir);
    }
}
