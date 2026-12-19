//! Offline handheld asset optimizer for `openrunic`, built on `game_kit_pack`.
//!
//! Produces a `.openrunic/` directory containing:
//! - `pack.json`: JSON metadata & stats
//! - `textures.ortex`: O(1) pread mip-chained ETC2 RGB8/RGBA8 EAC texture archive (`game_kit_pack::texpack` layout, streamed during packing for low RAM)
//! - `meshes.ormsh`: O(1) pread welded + bone-seam-preserving QEM-decimated mesh archive
//! - `index.oridx`: prebuilt binary asset catalog (layouts, meshes, units, materials, skeletons)

pub mod meshpack;

use std::fs::{self, File};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use game_kit_pack::binio::{BinReader, BinWriter};
use game_kit_pack::etc2::{encode_etc2_mipchain, EncodedEtc2Texture};
use game_kit_pack::texpack::{TexPackSpec, TexturePack};
use game_kit_pack::{PackError, Result};
use openrunic_formats::normalize_path;
use openrunic_formats::ogre_mesh::{self, OgreMesh};
use openrunic_formats::texture;
use openrunic_formats::vfs::Vfs;

pub use meshpack::MeshPack;

pub const PACK_SCHEMA_VERSION: u32 = 1;
pub const INDEX_MAGIC: &[u8; 8] = b"ORIDX01\0";
pub const TEX_PACK_SPEC: TexPackSpec = TexPackSpec {
    magic: *b"ORTEX01\0",
    write_version: 1,
    min_read_version: 1,
    max_read_version: 1,
};

#[derive(Clone, Debug)]
pub struct PackConfig {
    pub max_tex: u32,
    /// Higher resolution cap for large ground/terrain surface textures in `/levelsets/` (non-props),
    /// encoded as 4 bpp hardware ETC2 RGB8 so oblique ground stays crisp at low VRAM cost.
    pub terrain_max_tex: u32,
    pub lod_ratio: f32,
    /// Preserve full geometry (`lod_ratio = 1.0`) for hero, wardrobe, weapon, pet, NPC & boss meshes.
    pub keep_hero_lod: bool,
    pub max_textures: Option<usize>,
    pub max_meshes: Option<usize>,
    /// Optional case-insensitive substring filter applied to texture and mesh VFS paths.
    pub filter: Option<String>,
    /// Worker threads for parallel ETC2 encoding & QEM mesh optimization (`0` = auto).
    pub jobs: usize,
}

impl Default for PackConfig {
    fn default() -> Self {
        Self {
            max_tex: 512,
            terrain_max_tex: 1024,
            lod_ratio: 0.60,
            keep_hero_lod: true,
            max_textures: None,
            max_meshes: None,
            filter: None,
            jobs: 0,
        }
    }
}

/// Returns `true` for large ground/floor/wall terrain textures under `/levelsets/` (excluding props)
/// that benefit from `terrain_max_tex` (up to `1024×1024` hardware ETC2).
pub fn is_terrain_surface_texture(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.contains("/levelsets/") && !p.contains("/props/")
}

/// Returns `true` for UI sprite sheets and HUD textures which should stay lossless `Rgba8` in VFS
/// rather than block-compressed ETC2.
pub fn is_ui_texture(path: &str) -> bool {
    path.to_ascii_lowercase().contains("/ui/")
}

/// Returns `true` for hero, wardrobe, weapon, pet, boss, or NPC meshes that should preserve
/// full original silhouette detail (`lod_ratio = 1.0`).
pub fn is_hero_or_actor_mesh(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.contains("/models/pcs/")
        || p.contains("/wardrobe/")
        || p.contains("/models/weapons/")
        || p.contains("/models/bosses/")
        || p.contains("/models/pets/")
        || p.contains("/models/npcs/")
}

#[derive(Clone, Debug, Default)]
pub struct PackStats {
    pub textures_packed: usize,
    pub textures_failed: usize,
    pub texture_bytes_in: u64,
    pub texture_bytes_out: u64,
    pub meshes_packed: usize,
    pub meshes_failed: usize,
    pub mesh_bytes_in: u64,
    pub mesh_tris_in: usize,
    pub mesh_tris_out: usize,
    pub mesh_bytes_out: u64,
    pub layouts_indexed: usize,
    pub units_indexed: usize,
    pub materials_indexed: usize,
    pub skeletons_indexed: usize,
}

#[derive(Clone, Debug, Default)]
pub struct PackIndex {
    pub layouts: Vec<String>,
    pub meshes: Vec<String>,
    pub units: Vec<String>,
    pub materials: Vec<String>,
    pub skeletons: Vec<String>,
}

impl PackIndex {
    pub fn write(&self, path: &Path) -> Result<()> {
        let mut w = BinWriter::new();
        w.write_bytes(INDEX_MAGIC);
        w.write_u32(PACK_SCHEMA_VERSION);
        for list in [
            &self.layouts,
            &self.meshes,
            &self.units,
            &self.materials,
            &self.skeletons,
        ] {
            w.write_u32(list.len() as u32);
            for s in list {
                w.write_str(s);
            }
        }
        fs::write(path, w.as_bytes())?;
        Ok(())
    }

    pub fn open(path: &Path) -> Result<Self> {
        let bytes = fs::read(path)?;
        let mut r = BinReader::new(&bytes);
        let magic = r.read_array::<8>()?;
        if &magic != INDEX_MAGIC {
            return Err(PackError::InvalidData("bad ORIDX magic".into()));
        }
        let ver = r.read_u32()?;
        if ver != PACK_SCHEMA_VERSION {
            return Err(PackError::Unsupported(format!(
                "unsupported ORIDX version {ver}"
            )));
        }
        let mut read_list = || -> Result<Vec<String>> {
            let n = r.read_u32()? as usize;
            let mut out = Vec::with_capacity(n.min(65536));
            for _ in 0..n {
                out.push(r.read_str()?);
            }
            Ok(out)
        };
        Ok(Self {
            layouts: read_list()?,
            meshes: read_list()?,
            units: read_list()?,
            materials: read_list()?,
            skeletons: read_list()?,
        })
    }
}

/// Streaming writer for `textures.ortex` matching `game_kit_pack::texpack`'s exact binary format,
/// without holding every encoded texture in RAM at once.
pub struct StreamingTexWriter {
    file: File,
    cur_offset: u64,
    table: Vec<(String, u64, u32, u32, u32, u8, u8)>,
}

impl StreamingTexWriter {
    const HEADER_SIZE: usize = 24;

    pub fn create(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let mut file = File::create(path)?;
        file.write_all(&[0u8; Self::HEADER_SIZE])?;
        Ok(Self {
            file,
            cur_offset: Self::HEADER_SIZE as u64,
            table: Vec::new(),
        })
    }

    pub fn push(&mut self, key: &str, tex: &EncodedEtc2Texture) -> Result<()> {
        let pad = ((8 - (self.cur_offset % 8)) % 8) as usize;
        if pad > 0 {
            self.file.write_all(&[0u8; 8][..pad])?;
            self.cur_offset += pad as u64;
        }
        let off = self.cur_offset;
        let len = u32::try_from(tex.data.len())
            .map_err(|_| PackError::InvalidData(format!("texture exceeds 4 GiB: {key}")))?;
        self.file.write_all(&tex.data)?;
        self.cur_offset += tex.data.len() as u64;
        self.table.push((
            normalize_path(key),
            off,
            len,
            tex.width,
            tex.height,
            tex.mip_count,
            tex.format as u8,
        ));
        Ok(())
    }

    pub fn finish(mut self) -> Result<u64> {
        self.table.sort_by(|a, b| a.0.cmp(&b.0));
        self.table.dedup_by(|a, b| a.0 == b.0);
        let table_offset = self.cur_offset;
        let mut tw = BinWriter::with_capacity(self.table.len() * 64);
        for (k, off, len, w, h, mips, fmt) in &self.table {
            tw.write_str(k);
            tw.write_u64(*off);
            tw.write_u32(*len);
            tw.write_u32(*w);
            tw.write_u32(*h);
            tw.write_u8(*mips);
            tw.write_u8(*fmt);
        }
        self.file.write_all(tw.as_bytes())?;
        let total = table_offset + tw.len() as u64;

        let mut hdr = BinWriter::with_capacity(Self::HEADER_SIZE);
        hdr.write_bytes(&TEX_PACK_SPEC.magic);
        hdr.write_u32(TEX_PACK_SPEC.write_version);
        hdr.write_u32(self.table.len() as u32);
        hdr.write_u64(table_offset);
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(hdr.as_bytes())?;
        Ok(total)
    }
}

/// Pack all textures, meshes, and asset catalog indices from `vfs` into `out_dir`.
pub fn pack_dataset(vfs: &Vfs, out_dir: &Path, cfg: &PackConfig) -> Result<PackStats> {
    fs::create_dir_all(out_dir)?;
    let mut stats = PackStats::default();

    let filter_lc = cfg.filter.as_deref().map(str::to_ascii_lowercase);
    let mut all_textures = vfs.filter_suffixes(&[".dds", ".png", ".tga"]);
    // Keep UI sprite atlases lossless Rgba8 from VFS rather than block-compressed ETC2.
    all_textures.retain(|p| !is_ui_texture(p));
    if let Some(ref f) = filter_lc {
        all_textures.retain(|p| p.contains(f.as_str()));
    }
    let tex_paths = match cfg.max_textures {
        Some(limit) => &all_textures[..all_textures.len().min(limit)],
        None => &all_textures[..],
    };
    let workers = if cfg.jobs == 0 {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .clamp(1, 16)
    } else {
        cfg.jobs.clamp(1, 32)
    };
    const BATCH: usize = 64;

    let mut tex_writer = StreamingTexWriter::create(&out_dir.join("textures.ortex"))?;
    let tex_total = tex_paths.len();
    let mut tex_done = 0usize;
    let mut next_tex_log = 250usize;
    for chunk in tex_paths.chunks(BATCH) {
        let mut inputs: Vec<(&String, Option<Vec<u8>>)> = Vec::with_capacity(chunk.len());
        for path in chunk {
            inputs.push((path, vfs.read(path).ok()));
        }
        let terrain_max_tex = cfg.terrain_max_tex.max(cfg.max_tex);
        let encoded: Vec<Option<(u64, EncodedEtc2Texture)>> = if workers == 1 || inputs.len() < 4 {
            inputs
                .iter()
                .map(|(path, raw)| {
                    let cap = if is_terrain_surface_texture(path) {
                        terrain_max_tex
                    } else {
                        cfg.max_tex
                    };
                    encode_one_texture(path, raw.as_deref(), cap)
                })
                .collect()
        } else {
            let n = inputs.len();
            let slots: Vec<std::sync::Mutex<Option<(u64, EncodedEtc2Texture)>>> =
                (0..n).map(|_| std::sync::Mutex::new(None)).collect();
            let cursor = AtomicUsize::new(0);
            let inputs_ref = &inputs;
            let slots_ref = &slots;
            let cursor_ref = &cursor;
            let max_tex = cfg.max_tex;
            std::thread::scope(|s| {
                for _ in 0..workers.min(n) {
                    s.spawn(move || loop {
                        let i = cursor_ref.fetch_add(1, Ordering::Relaxed);
                        if i >= n {
                            break;
                        }
                        let (path, ref raw) = inputs_ref[i];
                        let cap = if is_terrain_surface_texture(path) {
                            terrain_max_tex
                        } else {
                            max_tex
                        };
                        if let Some(res) = encode_one_texture(path, raw.as_deref(), cap) {
                            if let Ok(mut g) = slots_ref[i].lock() {
                                *g = Some(res);
                            }
                        }
                    });
                }
            });
            slots
                .into_iter()
                .map(|m| m.into_inner().ok().flatten())
                .collect()
        };
        for ((path, _), item) in inputs.into_iter().zip(encoded) {
            if let Some((raw_len, etc2)) = item {
                tex_writer.push(path, &etc2)?;
                stats.textures_packed += 1;
                stats.texture_bytes_in += raw_len;
            } else {
                stats.textures_failed += 1;
            }
            tex_done += 1;
        }
        if tex_total > 100 && tex_done >= next_tex_log {
            eprintln!(
                "[pack] textures {tex_done}/{tex_total} ({} ok, {} failed)",
                stats.textures_packed, stats.textures_failed
            );
            next_tex_log = tex_done + 250;
        }
    }
    stats.texture_bytes_out = tex_writer.finish()?;

    let all_meshes_index = vfs.filter_suffixes(&[".mesh"]);
    let mut filtered_meshes = all_meshes_index.clone();
    if let Some(ref f) = filter_lc {
        filtered_meshes.retain(|p| p.contains(f.as_str()));
    }
    let mesh_paths = match cfg.max_meshes {
        Some(limit) => &filtered_meshes[..filtered_meshes.len().min(limit)],
        None => &filtered_meshes[..],
    };
    let mut mesh_writer = meshpack::StreamingMeshWriter::create(&out_dir.join("meshes.ormsh"))?;
    let mesh_total = mesh_paths.len();
    let mut mesh_done = 0usize;
    let mut next_mesh_log = 250usize;
    for chunk in mesh_paths.chunks(BATCH) {
        let mut inputs: Vec<(&String, Option<Vec<u8>>)> = Vec::with_capacity(chunk.len());
        for path in chunk {
            inputs.push((path, vfs.read(path).ok()));
        }
        type OptMesh = (u64, OgreMesh, usize, usize);
        let keep_hero_lod = cfg.keep_hero_lod;
        let optimized: Vec<Option<OptMesh>> = if workers == 1 || inputs.len() < 4 {
            inputs
                .iter()
                .map(|(path, raw)| {
                    let ratio = if keep_hero_lod && is_hero_or_actor_mesh(path) {
                        1.0
                    } else {
                        cfg.lod_ratio
                    };
                    optimize_one_mesh(raw.as_deref(), ratio)
                })
                .collect()
        } else {
            let n = inputs.len();
            let slots: Vec<std::sync::Mutex<Option<OptMesh>>> =
                (0..n).map(|_| std::sync::Mutex::new(None)).collect();
            let cursor = AtomicUsize::new(0);
            let inputs_ref = &inputs;
            let slots_ref = &slots;
            let cursor_ref = &cursor;
            let lod_ratio = cfg.lod_ratio;
            std::thread::scope(|s| {
                for _ in 0..workers.min(n) {
                    s.spawn(move || loop {
                        let i = cursor_ref.fetch_add(1, Ordering::Relaxed);
                        if i >= n {
                            break;
                        }
                        let (path, ref raw) = inputs_ref[i];
                        let ratio = if keep_hero_lod && is_hero_or_actor_mesh(path) {
                            1.0
                        } else {
                            lod_ratio
                        };
                        if let Some(res) = optimize_one_mesh(raw.as_deref(), ratio) {
                            if let Ok(mut g) = slots_ref[i].lock() {
                                *g = Some(res);
                            }
                        }
                    });
                }
            });
            slots
                .into_iter()
                .map(|m| m.into_inner().ok().flatten())
                .collect()
        };
        for ((path, _), item) in inputs.into_iter().zip(optimized) {
            if let Some((raw_len, opt, in_tris, out_tris)) = item {
                mesh_writer.push(path, &opt)?;
                stats.meshes_packed += 1;
                stats.mesh_bytes_in += raw_len;
                stats.mesh_tris_in += in_tris;
                stats.mesh_tris_out += out_tris;
            } else {
                stats.meshes_failed += 1;
            }
            mesh_done += 1;
        }
        if mesh_total > 100 && mesh_done >= next_mesh_log {
            eprintln!(
                "[pack] meshes {mesh_done}/{mesh_total} ({} ok, {} failed)",
                stats.meshes_packed, stats.meshes_failed
            );
            next_mesh_log = mesh_done + 250;
        }
    }
    stats.mesh_bytes_out = mesh_writer.finish()?;

    let index = PackIndex {
        layouts: vfs.filter_suffixes(&[".layout", ".layout.cmp"]),
        meshes: all_meshes_index,
        units: vfs
            .filter_suffixes(&[".dat", ".dat.adm"])
            .into_iter()
            .filter(|p| p.contains("/units/"))
            .collect(),
        materials: vfs.filter_suffixes(&[".material"]),
        skeletons: vfs.filter_suffixes(&[".skeleton"]),
    };
    stats.layouts_indexed = index.layouts.len();
    stats.units_indexed = index.units.len();
    stats.materials_indexed = index.materials.len();
    stats.skeletons_indexed = index.skeletons.len();
    index.write(&out_dir.join("index.oridx"))?;

    let json = format!(
        concat!(
            "{{\n",
            "  \"schema\": {},\n",
            "  \"max_tex\": {},\n",
            "  \"terrain_max_tex\": {},\n",
            "  \"lod_ratio\": {:.3},\n",
            "  \"textures_packed\": {},\n",
            "  \"textures_failed\": {},\n",
            "  \"texture_bytes_out\": {},\n",
            "  \"meshes_packed\": {},\n",
            "  \"meshes_failed\": {},\n",
            "  \"mesh_tris_in\": {},\n",
            "  \"mesh_tris_out\": {},\n",
            "  \"mesh_bytes_out\": {},\n",
            "  \"layouts_indexed\": {},\n",
            "  \"units_indexed\": {},\n",
            "  \"materials_indexed\": {},\n",
            "  \"skeletons_indexed\": {}\n",
            "}}\n"
        ),
        PACK_SCHEMA_VERSION,
        cfg.max_tex,
        cfg.terrain_max_tex.max(cfg.max_tex),
        cfg.lod_ratio,
        stats.textures_packed,
        stats.textures_failed,
        stats.texture_bytes_out,
        stats.meshes_packed,
        stats.meshes_failed,
        stats.mesh_tris_in,
        stats.mesh_tris_out,
        stats.mesh_bytes_out,
        stats.layouts_indexed,
        stats.units_indexed,
        stats.materials_indexed,
        stats.skeletons_indexed
    );
    fs::write(out_dir.join("pack.json"), json)?;
    Ok(stats)
}

fn encode_one_texture(
    path: &str,
    raw: Option<&[u8]>,
    max_tex: u32,
) -> Option<(u64, EncodedEtc2Texture)> {
    let raw = raw?;
    let decoded = texture::decode_texture(raw, path, max_tex).ok()?;
    // Treat alpha >= 248 as opaque so DXT3/DXT5 textures without real transparency encode to
    // half-size ETC2 RGB8 (4 bpp) instead of RGBA8 EAC (8 bpp).
    let has_alpha = decoded.has_alpha && decoded.rgba.as_chunks::<4>().0.iter().any(|p| p[3] < 248);
    let etc2 = encode_etc2_mipchain(&decoded.rgba, decoded.width, decoded.height, has_alpha);
    Some((raw.len() as u64, etc2))
}

fn optimize_one_mesh(raw: Option<&[u8]>, lod_ratio: f32) -> Option<(u64, OgreMesh, usize, usize)> {
    let raw = raw?;
    let mut mesh = ogre_mesh::parse_mesh(raw).ok()?;
    mesh.compact_shared_vertices();
    let (opt, in_tris, out_tris) = meshpack::optimize_mesh(&mesh, lod_ratio);
    Some((raw.len() as u64, opt, in_tris, out_tris))
}

/// Runtime reader for a pre-packed `.openrunic/` dataset.
pub struct PackedDataset {
    pub root: PathBuf,
    pub textures: TexturePack,
    pub meshes: MeshPack,
    pub index: PackIndex,
}

impl PackedDataset {
    /// Detect and open a `.openrunic/` pack inside `dir` (or `dir` itself).
    pub fn detect(dir: &Path) -> Option<Self> {
        let candidate = if dir.join("pack.json").is_file() {
            dir.to_path_buf()
        } else {
            dir.join(".openrunic")
        };
        if !candidate.join("pack.json").is_file() {
            return None;
        }
        Self::open(&candidate).ok()
    }

    pub fn open(dir: &Path) -> Result<Self> {
        let textures = TexturePack::open_with_spec(dir.join("textures.ortex"), TEX_PACK_SPEC)?;
        let meshes = MeshPack::open(&dir.join("meshes.ormsh"))?;
        let index = PackIndex::open(&dir.join("index.oridx"))?;
        Ok(Self {
            root: dir.to_path_buf(),
            textures,
            meshes,
            index,
        })
    }

    pub fn read_texture(&self, path: &str) -> Result<EncodedEtc2Texture> {
        let key = normalize_path(path);
        self.textures.read_exact(&key)
    }

    pub fn read_mesh(&self, path: &str) -> Result<OgreMesh> {
        let key = normalize_path(path);
        self.meshes.read_exact(&key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openrunic_formats::ogre_mesh::{OgreSubmesh, OgreVertex};

    fn make_tga(w: u16, h: u16) -> Vec<u8> {
        let mut tga = vec![0u8; 18 + (w as usize) * (h as usize) * 4];
        tga[2] = 2;
        tga[12..14].copy_from_slice(&w.to_le_bytes());
        tga[14..16].copy_from_slice(&h.to_le_bytes());
        tga[16] = 32;
        tga[17] = 0x28;
        for px in tga[18..].as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[50, 120, 220, 255]);
        }
        tga
    }

    #[test]
    fn pack_and_detect_roundtrip() {
        let root = std::env::temp_dir().join(format!("openrunic_pack_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let data = root.join("game");
        fs::create_dir_all(data.join("MEDIA/TEXTURES")).unwrap();
        fs::create_dir_all(data.join("MEDIA/LEVELS")).unwrap();
        fs::write(data.join("MEDIA/TEXTURES/STONE.TGA"), make_tga(8, 8)).unwrap();
        fs::write(data.join("MEDIA/LEVELS/TOWN.LAYOUT"), "[OBJECTS][/OBJECTS]").unwrap();

        let vfs = Vfs::open_game_dir(&data).unwrap();
        let out = data.join(".openrunic");
        let stats = pack_dataset(&vfs, &out, &PackConfig::default()).unwrap();
        assert_eq!(stats.textures_packed, 1);
        assert_eq!(stats.layouts_indexed, 1);

        let ds = PackedDataset::detect(&data).unwrap();
        let tex = ds.read_texture("media/textures/stone.tga").unwrap();
        assert_eq!((tex.width, tex.height), (8, 8));
        assert!(tex.mip_count >= 4);

        // Also test mesh optimization & round-trip directly.
        let mut verts = Vec::new();
        let mut indices = Vec::new();
        // 4x4 grid = 32 tris
        for z in 0..=4 {
            for x in 0..=4 {
                verts.push(OgreVertex {
                    pos: [x as f32, 0.0, z as f32],
                    normal: [0.0, 1.0, 0.0],
                    uv: [x as f32 * 0.25, z as f32 * 0.25],
                    color: [255; 4],
                    joints: [if x < 2 { 0 } else { 1 }, 0, 0, 0],
                    weights: [1.0, 0.0, 0.0, 0.0],
                    ..Default::default()
                });
            }
        }
        for z in 0..4 {
            for x in 0..4 {
                let i = (z * 5 + x) as u32;
                indices.extend_from_slice(&[i, i + 5, i + 1, i + 1, i + 5, i + 6]);
            }
        }
        let mesh = OgreMesh {
            version: "[test]".into(),
            skeletally_animated: true,
            skeleton_name: Some("hero.skeleton".into()),
            shared_vertices: Vec::new(),
            submeshes: vec![OgreSubmesh {
                material: "stone".into(),
                vertices: verts,
                indices,
                op: 4,
                has_skinning: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let (opt, in_t, out_t) = meshpack::optimize_mesh(&mesh, 0.5);
        assert_eq!(in_t, 32);
        assert!(out_t <= in_t && out_t > 0);
        let mp_path = root.join("meshes.ormsh");
        let mut mw = meshpack::StreamingMeshWriter::create(&mp_path).unwrap();
        mw.push("media/models/grid.mesh", &opt).unwrap();
        mw.finish().unwrap();
        let mp = MeshPack::open(&mp_path).unwrap();
        let loaded = mp.read_exact("media/models/grid.mesh").unwrap();
        assert_eq!(loaded.submeshes.len(), 1);
        assert!(loaded.submeshes[0].has_skinning);
        assert_eq!(loaded.skeleton_name.as_deref(), Some("hero.skeleton"));

        assert!(is_terrain_surface_texture(
            "media/levelsets/z1tundra/grass_ridge01.dds"
        ));
        assert!(!is_terrain_surface_texture(
            "media/levelsets/props/z1tundra_props/bush_03.dds"
        ));
        assert!(is_ui_texture("media/ui/hud/ingametexturesheets.dds"));
        assert!(is_hero_or_actor_mesh("media/models/pcs/hum_m/hum_m.mesh"));
        assert!(!is_hero_or_actor_mesh(
            "media/levelsets/props/z1tundra_props/tree_01.mesh"
        ));

        let _ = fs::remove_dir_all(&root);
    }
}
