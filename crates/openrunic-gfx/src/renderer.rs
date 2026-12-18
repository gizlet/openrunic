//! `game-kit-gfx` renderer for `openrunic` (zero raw GL/VK calls, zero `unsafe`).
//!
//! Features:
//! - Desktop (per-pixel, 8 point lights, rim) and handheld (per-vertex, 4 point lights, zero
//!   `discard` on opaque) shader pipelines selected automatically from `GfxCaps::is_gles`
//! - Runtime ETC2 (`gpu.caps().supports_etc2`) with `decode_etc2_rgba` fallback, plus optional
//!   `Rgb565` compaction for opaque textures
//! - LRU texture & static/dynamic mesh cache with VRAM caps (64 MiB Linux / 128 MiB desktop)
//! - Single tile-friendly `Pass` at `render_scale == 1.0`, or scaled 3D render target + native-res
//!   `blit` (honoring `gpu.caps().origin_top_left`) + HUD pass when `render_scale < 1.0`
//! - All dynamic/stream buffer and font-atlas uploads strictly outside `Pass`

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use game_kit_gfx::{
    slice_as_bytes, upload_font_atlas_dirty, BackendKind, Bindings, BlendFactor, BlendOp,
    BlendState, BufferDesc, BufferId, BufferKind, BufferUsage, CullMode, DepthState, Filter,
    FrontFace, GfxDevice, IndexType, Pass, PassAction, PipelineDesc, PipelineId, PolygonOffset,
    RenderTargetDesc, RenderTargetId, SamplerDesc, ShaderId, TextureDesc, TextureFormat, TextureId,
    TextureMip, Wrap,
};
use game_kit_host::font::{FontAtlas, FontConfig};
use game_kit_pack::etc2::{decode_etc2_rgba, EncodedEtc2Texture, Etc2Format};
use openrunic_formats::math::Mat4;
use openrunic_formats::normalize_path;
use openrunic_formats::ogre_material::{AddressMode, BlendMode, CullHardware};
use openrunic_formats::ogre_mesh::OgreVertex;
use openrunic_formats::ogre_skeleton::skin_vertices;
use openrunic_formats::texture::{self, DecodedTexture};
use openrunic_formats::vfs::Vfs;
use openrunic_pack::PackedDataset;
use openrunic_world::scene::{SceneMaterial, StaticBatch, StaticVertex};
use openrunic_world::GameWorld;

use crate::hud::{build_arpg_hud, HudBatch};
use crate::shader::{
    self, BlitUniforms, HudUniforms, QuadVertex, SkyUniforms, ViewProjUniforms, WorldDrawUniforms,
    WorldFrameUniforms, WorldVertex, HUD_VERTEX_LAYOUT, MAX_POINT_LIGHTS, QUAD_VERTEX_LAYOUT,
    WORLD_VERTEX_LAYOUT,
};

#[derive(Clone, Debug)]
pub struct RendererConfig {
    pub render_scale: f32,
    pub max_tex: u32,
    pub compact_textures: bool,
    pub force_handheld: bool,
    pub vram_budget_bytes: usize,
    /// Optional explicit TTF/OTF/TTC font path for the HUD.
    pub font_path: Option<PathBuf>,
    /// Auto-discover a system/CJK font via `fontdue`. Disabled by default because the M0 HUD is
    /// pure ASCII and `fontdue` eagerly parses full multi-megabyte CJK fonts (150–480 MiB RAM).
    pub use_system_font: bool,
}

impl Default for RendererConfig {
    fn default() -> Self {
        Self {
            render_scale: 1.0,
            max_tex: 512,
            compact_textures: true,
            force_handheld: false,
            vram_budget_bytes: if cfg!(target_os = "linux") {
                48 * 1024 * 1024
            } else {
                128 * 1024 * 1024
            },
            font_path: None,
            use_system_font: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FrameStats {
    pub backend_tag: &'static str,
    pub fps: f32,
    pub draw_calls: usize,
    pub triangles: usize,
    pub vram_bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaterialBucket {
    Opaque,
    AlphaTest,
    Modulate,
    AlphaBlend,
    Additive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PipelineKey {
    pub bucket: MaterialBucket,
    pub cull: CullMode,
}

pub fn classify_material(mat: &SceneMaterial) -> PipelineKey {
    let bucket = match mat.blend {
        BlendMode::Modulate => MaterialBucket::Modulate,
        BlendMode::Additive => MaterialBucket::Additive,
        _ if mat.alpha_rejection > 0.0 && mat.depth_write => MaterialBucket::AlphaTest,
        BlendMode::AlphaBlend => MaterialBucket::AlphaBlend,
        BlendMode::Opaque => {
            if mat.alpha_rejection > 0.0 {
                MaterialBucket::AlphaTest
            } else {
                MaterialBucket::Opaque
            }
        }
    };
    let cull = match mat.cull {
        CullHardware::None => CullMode::None,
        CullHardware::Anticlockwise => CullMode::Front,
        CullHardware::Clockwise => CullMode::Back,
    };
    PipelineKey { bucket, cull }
}

struct CachedTexture {
    id: TextureId,
    bytes: usize,
    last_used: u64,
}

struct GpuMesh {
    vbo: BufferId,
    ibo: BufferId,
    vbo_cap_bytes: usize,
    ibo_cap_bytes: usize,
    index_count: u32,
    bytes: usize,
    last_used: u64,
}

struct PreparedDraw {
    key: PipelineKey,
    vbo: BufferId,
    ibo: BufferId,
    index_count: u32,
    tex: TextureId,
    uniform: WorldDrawUniforms,
}

struct ScaledTarget {
    rt: RenderTargetId,
    width: u32,
    height: u32,
}

pub struct Renderer {
    cfg: RendererConfig,
    backend_tag: &'static str,
    frame_index: u64,
    vram_bytes: usize,
    shaders: Vec<ShaderId>,
    world_pipes: HashMap<PipelineKey, PipelineId>,
    pipe_sky: PipelineId,
    pipe_shadow: PipelineId,
    pipe_part_alpha: PipelineId,
    pipe_part_add: PipelineId,
    pipe_hud: PipelineId,
    pipe_blit: PipelineId,
    white_tex: TextureId,
    particle_tex: TextureId,
    font_atlas: FontAtlas,
    font_tex: TextureId,
    hud_batch: HudBatch,
    textures: HashMap<String, CachedTexture>,
    missing_textures: HashMap<String, u64>,
    static_meshes: HashMap<u64, GpuMesh>,
    entity_meshes: HashMap<(String, usize), GpuMesh>,
    skinned_meshes: HashMap<(u32, usize), GpuMesh>,
    shadow_vbo: BufferId,
    shadow_ibo: BufferId,
    part_alpha_vbo: BufferId,
    part_alpha_ibo: BufferId,
    part_add_vbo: BufferId,
    part_add_ibo: BufferId,
    hud_vbo: BufferId,
    hud_ibo: BufferId,
    scene_rt: Option<ScaledTarget>,
    offscreen_rt: Option<ScaledTarget>,
    scratch_world_verts: Vec<WorldVertex>,
    scratch_skinned: Vec<OgreVertex>,
    scratch_shadow_v: Vec<QuadVertex>,
    scratch_shadow_i: Vec<u32>,
    scratch_pa_v: Vec<QuadVertex>,
    scratch_pa_i: Vec<u32>,
    scratch_padd_v: Vec<QuadVertex>,
    scratch_padd_i: Vec<u32>,
    scratch_draws: Vec<PreparedDraw>,
    default_mat: SceneMaterial,
}

impl Renderer {
    pub fn new(gpu: &mut GfxDevice, cfg: RendererConfig) -> Result<Self, String> {
        let caps = gpu.caps().clone();
        let backend_tag = match (caps.backend, caps.is_gles) {
            (BackendKind::Vulkan, _) => "VK1.3",
            (BackendKind::Gl, true) => "GLES3",
            (BackendKind::Gl, false) => "GL3.3",
        };
        let handheld = cfg.force_handheld || caps.is_gles;

        let sh_opaque = gpu.create_shader(if handheld {
            &shader::WORLD_HANDHELD_OPAQUE
        } else {
            &shader::WORLD_DESKTOP_OPAQUE
        })?;
        let sh_alpha = gpu.create_shader(if handheld {
            &shader::WORLD_HANDHELD_ALPHA
        } else {
            &shader::WORLD_DESKTOP_ALPHA
        })?;
        let sh_shadow = gpu.create_shader(&shader::SHADOW)?;
        let sh_part = gpu.create_shader(&shader::PARTICLE)?;
        let sh_sky = gpu.create_shader(&shader::SKY)?;
        let sh_hud = gpu.create_shader(&shader::HUD)?;
        let sh_blit = gpu.create_shader(&shader::BLIT)?;

        let mut world_pipes = HashMap::new();
        let modulate_blend = BlendState {
            src_rgb: BlendFactor::DstColor,
            dst_rgb: BlendFactor::Zero,
            op_rgb: BlendOp::Add,
            src_alpha: BlendFactor::One,
            dst_alpha: BlendFactor::Zero,
            op_alpha: BlendOp::Add,
        };
        for bucket in [
            MaterialBucket::Opaque,
            MaterialBucket::AlphaTest,
            MaterialBucket::Modulate,
            MaterialBucket::AlphaBlend,
            MaterialBucket::Additive,
        ] {
            for cull in [CullMode::Back, CullMode::Front, CullMode::None] {
                let (sh, depth, blend, polygon_offset) = match bucket {
                    MaterialBucket::Opaque => (sh_opaque, DepthState::LESS_WRITE, None, None),
                    MaterialBucket::AlphaTest => (sh_alpha, DepthState::LESS_WRITE, None, None),
                    MaterialBucket::Modulate => (
                        sh_alpha,
                        DepthState::LEQUAL_READ,
                        Some(modulate_blend),
                        Some(PolygonOffset {
                            factor: -1.0,
                            units: -2.0,
                        }),
                    ),
                    MaterialBucket::AlphaBlend => (
                        sh_alpha,
                        DepthState::LEQUAL_READ,
                        Some(BlendState::ALPHA),
                        None,
                    ),
                    MaterialBucket::Additive => (
                        sh_alpha,
                        DepthState::LEQUAL_READ,
                        Some(BlendState::ADDITIVE),
                        None,
                    ),
                };
                let pid = gpu.create_pipeline(&PipelineDesc {
                    shader: sh,
                    vertex_buffers: WORLD_VERTEX_LAYOUT,
                    cull,
                    front_face: FrontFace::Ccw,
                    depth,
                    blend,
                    polygon_offset,
                    has_depth_attachment: true,
                    label: "world",
                    ..Default::default()
                })?;
                world_pipes.insert(PipelineKey { bucket, cull }, pid);
            }
        }

        let pipe_sky = gpu.create_pipeline(&PipelineDesc {
            shader: sh_sky,
            vertex_buffers: &[],
            depth: DepthState::DISABLED,
            has_depth_attachment: true,
            label: "sky",
            ..Default::default()
        })?;
        let pipe_shadow = gpu.create_pipeline(&PipelineDesc {
            shader: sh_shadow,
            vertex_buffers: QUAD_VERTEX_LAYOUT,
            cull: CullMode::None,
            depth: DepthState::LEQUAL_READ,
            blend: Some(BlendState::ALPHA),
            polygon_offset: Some(PolygonOffset {
                factor: -1.0,
                units: -2.0,
            }),
            has_depth_attachment: true,
            label: "shadow",
            ..Default::default()
        })?;
        let pipe_part_alpha = gpu.create_pipeline(&PipelineDesc {
            shader: sh_part,
            vertex_buffers: QUAD_VERTEX_LAYOUT,
            cull: CullMode::None,
            depth: DepthState::LEQUAL_READ,
            blend: Some(BlendState::ALPHA),
            has_depth_attachment: true,
            label: "particle_alpha",
            ..Default::default()
        })?;
        let pipe_part_add = gpu.create_pipeline(&PipelineDesc {
            shader: sh_part,
            vertex_buffers: QUAD_VERTEX_LAYOUT,
            cull: CullMode::None,
            depth: DepthState::LEQUAL_READ,
            blend: Some(BlendState {
                src_rgb: BlendFactor::SrcAlpha,
                dst_rgb: BlendFactor::One,
                op_rgb: BlendOp::Add,
                src_alpha: BlendFactor::One,
                dst_alpha: BlendFactor::One,
                op_alpha: BlendOp::Add,
            }),
            has_depth_attachment: true,
            label: "particle_add",
            ..Default::default()
        })?;
        let pipe_hud = gpu.create_pipeline(&PipelineDesc {
            shader: sh_hud,
            vertex_buffers: HUD_VERTEX_LAYOUT,
            cull: CullMode::None,
            depth: DepthState::DISABLED,
            blend: Some(BlendState::ALPHA),
            has_depth_attachment: true,
            label: "hud",
            ..Default::default()
        })?;
        let pipe_blit = gpu.create_pipeline(&PipelineDesc {
            shader: sh_blit,
            vertex_buffers: &[],
            cull: CullMode::None,
            depth: DepthState::DISABLED,
            has_depth_attachment: true,
            label: "blit",
            ..Default::default()
        })?;

        let white = [255u8; 4];
        let white_tex = gpu.create_texture(&TextureDesc {
            width: 1,
            height: 1,
            format: TextureFormat::Rgba8,
            sampler: SamplerDesc::nearest_clamp(),
            mips: &[TextureMip {
                width: 1,
                height: 1,
                data: &white,
            }],
            label: "white",
            ..Default::default()
        })?;

        let ptex_rgba = make_soft_particle_tex(64);
        let particle_tex = gpu.create_texture(&TextureDesc {
            width: 64,
            height: 64,
            format: TextureFormat::Rgba8,
            sampler: SamplerDesc::linear_clamp(),
            mips: &[TextureMip {
                width: 64,
                height: 64,
                data: &ptex_rgba,
            }],
            label: "particle",
            ..Default::default()
        })?;

        let font_atlas = if cfg.font_path.is_some() || cfg.use_system_font {
            FontAtlas::from_config(&FontConfig {
                explicit_path: cfg.font_path.clone(),
                force_bitmap: false,
            })
        } else {
            FontAtlas::bitmap_only()
        };
        let (fw, fh) = font_atlas.atlas_dims();
        let font_rgba = font_atlas.initial_rgba();
        let font_tex = gpu.create_texture(&TextureDesc {
            width: fw as u32,
            height: fh as u32,
            format: TextureFormat::Rgba8,
            sampler: if font_atlas.is_ttf() {
                SamplerDesc::linear_clamp()
            } else {
                SamplerDesc::nearest_clamp()
            },
            mips: &[TextureMip {
                width: fw as u32,
                height: fh as u32,
                data: &font_rgba,
            }],
            label: "font_atlas",
            ..Default::default()
        })?;
        let font_bytes = fw * fh * 4;

        let mk_stream = |gpu: &mut GfxDevice, kind: BufferKind, cap: usize, label: &str| {
            gpu.create_buffer(&BufferDesc {
                kind,
                usage: BufferUsage::Stream,
                size: cap,
                data: None,
                label,
            })
        };
        let shadow_vbo = mk_stream(gpu, BufferKind::Vertex, 32768, "shadow_vbo")?;
        let shadow_ibo = mk_stream(gpu, BufferKind::Index, 16384, "shadow_ibo")?;
        let part_alpha_vbo = mk_stream(gpu, BufferKind::Vertex, 16384, "pa_vbo")?;
        let part_alpha_ibo = mk_stream(gpu, BufferKind::Index, 8192, "pa_ibo")?;
        let part_add_vbo = mk_stream(gpu, BufferKind::Vertex, 65536, "padd_vbo")?;
        let part_add_ibo = mk_stream(gpu, BufferKind::Index, 32768, "padd_ibo")?;
        let hud_vbo = mk_stream(gpu, BufferKind::Vertex, 65536, "hud_vbo")?;
        let hud_ibo = mk_stream(gpu, BufferKind::Index, 32768, "hud_ibo")?;

        Ok(Self {
            cfg,
            backend_tag,
            frame_index: 0,
            vram_bytes: font_bytes + 64 * 64 * 4 + 4,
            shaders: vec![
                sh_opaque, sh_alpha, sh_shadow, sh_part, sh_sky, sh_hud, sh_blit,
            ],
            world_pipes,
            pipe_sky,
            pipe_shadow,
            pipe_part_alpha,
            pipe_part_add,
            pipe_hud,
            pipe_blit,
            white_tex,
            particle_tex,
            font_atlas,
            font_tex,
            hud_batch: HudBatch::default(),
            textures: HashMap::new(),
            missing_textures: HashMap::new(),
            static_meshes: HashMap::new(),
            entity_meshes: HashMap::new(),
            skinned_meshes: HashMap::new(),
            shadow_vbo,
            shadow_ibo,
            part_alpha_vbo,
            part_alpha_ibo,
            part_add_vbo,
            part_add_ibo,
            hud_vbo,
            hud_ibo,
            scene_rt: None,
            offscreen_rt: None,
            scratch_world_verts: Vec::new(),
            scratch_skinned: Vec::new(),
            scratch_shadow_v: Vec::new(),
            scratch_shadow_i: Vec::new(),
            scratch_pa_v: Vec::new(),
            scratch_pa_i: Vec::new(),
            scratch_padd_v: Vec::new(),
            scratch_padd_i: Vec::new(),
            scratch_draws: Vec::new(),
            default_mat: SceneMaterial::default(),
        })
    }

    pub fn backend_tag(&self) -> &'static str {
        self.backend_tag
    }

    pub fn font_name(&self) -> &str {
        self.font_atlas.font_name()
    }

    pub fn missing_texture_count(&self) -> usize {
        self.missing_textures.len()
    }

    pub fn preload_texture(
        &mut self,
        gpu: &mut GfxDevice,
        key: &str,
        tex: &DecodedTexture,
        sampler: SamplerDesc,
    ) -> Result<(), String> {
        let norm = normalize_path(key);
        if let Some(old) = self.textures.remove(&norm) {
            gpu.destroy_texture(old.id);
            self.vram_bytes = self.vram_bytes.saturating_sub(old.bytes);
        }
        let (id, bytes) =
            upload_decoded_texture(gpu, tex, sampler, self.cfg.compact_textures, &norm)?;
        self.vram_bytes += bytes;
        self.textures.insert(
            norm,
            CachedTexture {
                id,
                bytes,
                last_used: self.frame_index,
            },
        );
        Ok(())
    }

    fn resolve_texture(
        &mut self,
        gpu: &mut GfxDevice,
        mat: &SceneMaterial,
        vfs: Option<&Vfs>,
        pack: Option<&PackedDataset>,
    ) -> TextureId {
        let Some(ref raw_name) = mat.texture else {
            return self.white_tex;
        };
        let key = normalize_path(raw_name);
        // Fast path for preloaded / synthetic keys (e.g. `demo://...`).
        if let Some(entry) = self.textures.get_mut(&key) {
            entry.last_used = self.frame_index;
            return entry.id;
        }
        let dir_str = mat.texture_dir.as_deref().unwrap_or("");
        let miss_key = if dir_str.is_empty() {
            key.clone()
        } else {
            format!("{dir_str}|{key}")
        };
        if self.missing_textures.contains_key(&miss_key) {
            return self.white_tex;
        }

        let resolved_key = vfs
            .and_then(|v| v.resolve_texture(raw_name, mat.texture_dir.as_deref()))
            .unwrap_or_else(|| key.clone());
        if let Some(entry) = self.textures.get_mut(&resolved_key) {
            entry.last_used = self.frame_index;
            return entry.id;
        }

        let sampler = SamplerDesc {
            min_filter: Filter::Linear,
            mag_filter: Filter::Linear,
            mip_filter: Some(Filter::Linear),
            wrap_u: map_wrap(mat.address_u),
            wrap_v: map_wrap(mat.address_v),
        };

        // Try pre-packed ETC2 first, then VFS (DDS/PNG/TGA).
        if let Some(pk) = pack {
            if let Ok(etc2) = pk.read_texture(&resolved_key) {
                if let Ok((id, bytes)) = upload_etc2_texture(
                    gpu,
                    &etc2,
                    sampler,
                    self.cfg.compact_textures,
                    &resolved_key,
                ) {
                    self.vram_bytes += bytes;
                    self.textures.insert(
                        resolved_key,
                        CachedTexture {
                            id,
                            bytes,
                            last_used: self.frame_index,
                        },
                    );
                    self.evict_textures_if_needed(gpu);
                    return id;
                }
            }
        }
        if let Some(v) = vfs {
            if let Ok(raw) = v.read(&resolved_key) {
                if let Ok(decoded) = texture::decode_texture(&raw, &resolved_key, self.cfg.max_tex)
                {
                    if let Ok((id, bytes)) = upload_decoded_texture(
                        gpu,
                        &decoded,
                        sampler,
                        self.cfg.compact_textures,
                        &resolved_key,
                    ) {
                        self.vram_bytes += bytes;
                        self.textures.insert(
                            resolved_key,
                            CachedTexture {
                                id,
                                bytes,
                                last_used: self.frame_index,
                            },
                        );
                        self.evict_textures_if_needed(gpu);
                        return id;
                    }
                }
            }
        }

        self.missing_textures.insert(miss_key, self.frame_index);
        self.white_tex
    }

    fn evict_textures_if_needed(&mut self, gpu: &mut GfxDevice) {
        while self.vram_bytes > self.cfg.vram_budget_bytes && self.textures.len() > 8 {
            let oldest = self
                .textures
                .iter()
                .filter(|(k, _)| !k.starts_with("demo://"))
                .min_by_key(|(_, v)| v.last_used)
                .map(|(k, _)| k.clone());
            let Some(k) = oldest else { break };
            if let Some(entry) = self.textures.remove(&k) {
                gpu.destroy_texture(entry.id);
                self.vram_bytes = self.vram_bytes.saturating_sub(entry.bytes);
            }
        }
    }

    fn ensure_static_batch(
        &mut self,
        gpu: &mut GfxDevice,
        batch: &StaticBatch,
    ) -> Result<(BufferId, BufferId, u32), String> {
        if let Some(gm) = self.static_meshes.get_mut(&batch.id) {
            gm.last_used = self.frame_index;
            return Ok((gm.vbo, gm.ibo, gm.index_count));
        }
        pack_static_verts(&batch.vertices, &mut self.scratch_world_verts);
        let vbytes = slice_as_bytes(&self.scratch_world_verts);
        let ibytes = slice_as_bytes(&batch.indices);
        let vbo = gpu.create_buffer(&BufferDesc {
            kind: BufferKind::Vertex,
            usage: BufferUsage::Immutable,
            size: vbytes.len(),
            data: Some(vbytes),
            label: "static_vbo",
        })?;
        let ibo = gpu.create_buffer(&BufferDesc {
            kind: BufferKind::Index,
            usage: BufferUsage::Immutable,
            size: ibytes.len(),
            data: Some(ibytes),
            label: "static_ibo",
        })?;
        let bytes = vbytes.len() + ibytes.len();
        let ic = batch.indices.len() as u32;
        self.vram_bytes += bytes;
        self.static_meshes.insert(
            batch.id,
            GpuMesh {
                vbo,
                ibo,
                vbo_cap_bytes: vbytes.len(),
                ibo_cap_bytes: ibytes.len(),
                index_count: ic,
                bytes,
                last_used: self.frame_index,
            },
        );
        Ok((vbo, ibo, ic))
    }

    fn ensure_static_entity_submesh(
        &mut self,
        gpu: &mut GfxDevice,
        mesh_key: &str,
        sub_idx: usize,
        verts: &[OgreVertex],
        indices: &[u32],
    ) -> Result<(BufferId, BufferId, u32), String> {
        let k = (mesh_key.to_string(), sub_idx);
        if let Some(gm) = self.entity_meshes.get_mut(&k) {
            gm.last_used = self.frame_index;
            return Ok((gm.vbo, gm.ibo, gm.index_count));
        }
        pack_world_verts(verts, &mut self.scratch_world_verts);
        let vbytes = slice_as_bytes(&self.scratch_world_verts);
        let ibytes = slice_as_bytes(indices);
        let vbo = gpu.create_buffer(&BufferDesc {
            kind: BufferKind::Vertex,
            usage: BufferUsage::Immutable,
            size: vbytes.len(),
            data: Some(vbytes),
            label: "ent_vbo",
        })?;
        let ibo = gpu.create_buffer(&BufferDesc {
            kind: BufferKind::Index,
            usage: BufferUsage::Immutable,
            size: ibytes.len(),
            data: Some(ibytes),
            label: "ent_ibo",
        })?;
        let bytes = vbytes.len() + ibytes.len();
        let ic = indices.len() as u32;
        self.vram_bytes += bytes;
        self.entity_meshes.insert(
            k,
            GpuMesh {
                vbo,
                ibo,
                vbo_cap_bytes: vbytes.len(),
                ibo_cap_bytes: ibytes.len(),
                index_count: ic,
                bytes,
                last_used: self.frame_index,
            },
        );
        Ok((vbo, ibo, ic))
    }

    fn upload_skinned_submesh(
        &mut self,
        gpu: &mut GfxDevice,
        entity_id: u32,
        sub_idx: usize,
        verts: &[OgreVertex],
        indices: &[u32],
    ) -> Result<(BufferId, BufferId, u32), String> {
        pack_world_verts(verts, &mut self.scratch_world_verts);
        let vbytes = slice_as_bytes(&self.scratch_world_verts);
        let ibytes = slice_as_bytes(indices);
        let k = (entity_id, sub_idx);

        if let Some(gm) = self.skinned_meshes.get_mut(&k) {
            if vbytes.len() <= gm.vbo_cap_bytes && ibytes.len() <= gm.ibo_cap_bytes {
                gpu.update_buffer(gm.vbo, vbytes);
                gm.last_used = self.frame_index;
                gm.index_count = indices.len() as u32;
                return Ok((gm.vbo, gm.ibo, gm.index_count));
            }
            let old = self.skinned_meshes.remove(&k).unwrap();
            gpu.destroy_buffer(old.vbo);
            gpu.destroy_buffer(old.ibo);
            self.vram_bytes = self.vram_bytes.saturating_sub(old.bytes);
        }

        let vbo = gpu.create_buffer(&BufferDesc {
            kind: BufferKind::Vertex,
            usage: BufferUsage::Dynamic,
            size: vbytes.len(),
            data: Some(vbytes),
            label: "skin_vbo",
        })?;
        let ibo = gpu.create_buffer(&BufferDesc {
            kind: BufferKind::Index,
            usage: BufferUsage::Immutable,
            size: ibytes.len(),
            data: Some(ibytes),
            label: "skin_ibo",
        })?;
        let bytes = vbytes.len() + ibytes.len();
        let ic = indices.len() as u32;
        self.vram_bytes += bytes;
        self.skinned_meshes.insert(
            k,
            GpuMesh {
                vbo,
                ibo,
                vbo_cap_bytes: vbytes.len(),
                ibo_cap_bytes: ibytes.len(),
                index_count: ic,
                bytes,
                last_used: self.frame_index,
            },
        );
        Ok((vbo, ibo, ic))
    }

    fn ensure_rt(
        slot: &mut Option<ScaledTarget>,
        gpu: &mut GfxDevice,
        w: u32,
        h: u32,
        label: &str,
    ) -> Result<RenderTargetId, String> {
        let w = w.max(1);
        let h = h.max(1);
        if let Some(cur) = slot.as_ref() {
            if cur.width == w && cur.height == h {
                return Ok(cur.rt);
            }
            gpu.destroy_render_target(cur.rt);
        }
        let rt = gpu.create_render_target(&RenderTargetDesc {
            width: w,
            height: h,
            with_depth: true,
            sampler: SamplerDesc::linear_clamp(),
            label,
        })?;
        *slot = Some(ScaledTarget {
            rt,
            width: w,
            height: h,
        });
        Ok(rt)
    }

    /// Render one frame into `target` (`None` = window swapchain, `Some(rt)` = offscreen target).
    #[allow(clippy::too_many_arguments)]
    pub fn render_to_target(
        &mut self,
        gpu: &mut GfxDevice,
        target: Option<RenderTargetId>,
        width: u32,
        height: u32,
        world: &GameWorld,
        vfs: Option<&Vfs>,
        pack: Option<&PackedDataset>,
        fps: f32,
        show_hud: bool,
    ) -> Result<FrameStats, String> {
        self.frame_index += 1;
        let w = width.max(1);
        let h = height.max(1);
        let aspect = w as f32 / h as f32;

        let cam_eye = world.camera.eye();
        let vp = world.camera.view_proj(aspect);
        let frustum = world.camera.frustum(aspect);

        // 1. Frame uniforms (up to 8 nearest point lights around camera target)
        let lights = world
            .scene
            .nearest_lights(world.camera.target, MAX_POINT_LIGHTS);
        let mut light_rel_rad = [[0.0f32; 4]; MAX_POINT_LIGHTS];
        let mut light_col_int = [[0.0f32; 4]; MAX_POINT_LIGHTS];
        for (i, l) in lights.iter().enumerate() {
            let rel = l.position - cam_eye;
            light_rel_rad[i] = [rel.x, rel.y, rel.z, l.radius];
            light_col_int[i] = [l.color[0], l.color[1], l.color[2], l.intensity];
        }
        let env = &world.scene.env;
        let frame_u = WorldFrameUniforms {
            view_proj: vp.to_cols_array(),
            cam_pos: [cam_eye.x, cam_eye.y, cam_eye.z, 1.0],
            sun_dir: [env.sun_dir.x, env.sun_dir.y, env.sun_dir.z, 0.0],
            sun_color: [env.sun_color[0], env.sun_color[1], env.sun_color[2], 1.0],
            ambient_color: [
                env.ambient_color[0],
                env.ambient_color[1],
                env.ambient_color[2],
                1.0,
            ],
            sky_color: [env.sky_color[0], env.sky_color[1], env.sky_color[2], 1.0],
            ground_color: [
                env.ground_color[0],
                env.ground_color[1],
                env.ground_color[2],
                1.0,
            ],
            fog_color: [env.fog_color[0], env.fog_color[1], env.fog_color[2], 1.0],
            fog_params: [env.fog_near, env.fog_far, lights.len() as f32, 0.0],
            light_rel_rad,
            light_col_int,
        };
        let sky_u = SkyUniforms {
            sky_top: [env.sky_top[0], env.sky_top[1], env.sky_top[2], 1.0],
            sky_horizon: [
                env.sky_horizon[0],
                env.sky_horizon[1],
                env.sky_horizon[2],
                1.0,
            ],
            fog_color: [env.fog_color[0], env.fog_color[1], env.fog_color[2], 1.0],
        };
        let vp_u = ViewProjUniforms {
            view_proj: vp.to_cols_array(),
        };

        // 2. Prepare draws & perform ALL GPU buffer/texture uploads strictly BEFORE begin_pass!
        self.scratch_draws.clear();
        let time = world.time;

        for batch in &world.scene.static_batches {
            if !frustum.intersects_aabb(&batch.bounds) {
                continue;
            }
            let mat = world
                .scene
                .material(&batch.material_key)
                .cloned()
                .unwrap_or_else(|| self.default_mat.clone());
            let (vbo, ibo, ic) = self.ensure_static_batch(gpu, batch)?;
            let tex = self.resolve_texture(gpu, &mat, vfs, pack);
            let pkey = classify_material(&mat);
            let fog_mode = match pkey.bucket {
                MaterialBucket::Modulate => 1.0,
                MaterialBucket::Additive => 2.0,
                _ => 0.0,
            };
            let is_mod = pkey.bucket == MaterialBucket::Modulate;
            self.scratch_draws.push(PreparedDraw {
                key: pkey,
                vbo,
                ibo,
                index_count: ic,
                tex,
                uniform: WorldDrawUniforms {
                    model: Mat4::IDENTITY.to_cols_array(),
                    params: [
                        mat.alpha_rejection,
                        if mat.unlit || is_mod { 1.0 } else { 0.0 },
                        if is_mod { 0.0 } else { mat.rim_strength },
                        fog_mode,
                    ],
                    tint: if is_mod { [1.0; 4] } else { mat.diffuse },
                    emissive: if is_mod {
                        [0.0; 4]
                    } else {
                        [
                            mat.emissive[0],
                            mat.emissive[1],
                            mat.emissive[2],
                            if mat.emissive_modulates_albedo {
                                1.0
                            } else {
                                0.0
                            },
                        ]
                    },
                    uv_scroll: [
                        (mat.scroll_anim[0] * time).fract(),
                        (mat.scroll_anim[1] * time).fract(),
                        0.0,
                        0.0,
                    ],
                },
            });
        }

        // Dynamic / skeletal entities
        for ent in &world.entities {
            let Some(mesh) = world.meshes.get(&ent.mesh_key) else {
                continue;
            };
            let model = ent.transform.to_mat4();
            let world_aabb = mesh.bounds.transformed(&model);
            if world_aabb.is_valid() && !frustum.intersects_aabb(&world_aabb) {
                continue;
            }
            let skin_mats = ent
                .skeleton_key
                .as_ref()
                .and_then(|sk| world.skeletons.get(sk))
                .map(|skel| {
                    let pose = ent.anim.evaluate(skel);
                    skel.compute_skin_matrices(&pose)
                });
            let flash = ent.hit_flash;

            for (si, sm) in mesh.submeshes.iter().enumerate() {
                if sm.indices.is_empty() {
                    continue;
                }
                let mat = world
                    .scene
                    .material(&sm.material)
                    .cloned()
                    .unwrap_or_else(|| self.default_mat.clone());
                let tex = self.resolve_texture(gpu, &mat, vfs, pack);
                let bind = mesh.submesh_vertices(si);
                let (vbo, ibo, ic) = if sm.has_skinning {
                    if let Some(ref mats) = skin_mats {
                        skin_vertices(bind, mats, &mut self.scratch_skinned);
                        let skinned_clone = std::mem::take(&mut self.scratch_skinned);
                        let res = self.upload_skinned_submesh(
                            gpu,
                            ent.id,
                            si,
                            &skinned_clone,
                            &sm.indices,
                        );
                        self.scratch_skinned = skinned_clone;
                        res?
                    } else {
                        self.ensure_static_entity_submesh(
                            gpu,
                            &ent.mesh_key,
                            si,
                            bind,
                            &sm.indices,
                        )?
                    }
                } else {
                    self.ensure_static_entity_submesh(gpu, &ent.mesh_key, si, bind, &sm.indices)?
                };
                let pkey = classify_material(&mat);
                let fog_mode = match pkey.bucket {
                    MaterialBucket::Modulate => 1.0,
                    MaterialBucket::Additive => 2.0,
                    _ => 0.0,
                };
                self.scratch_draws.push(PreparedDraw {
                    key: pkey,
                    vbo,
                    ibo,
                    index_count: ic,
                    tex,
                    uniform: WorldDrawUniforms {
                        model: model.to_cols_array(),
                        params: [
                            mat.alpha_rejection,
                            if mat.unlit { 1.0 } else { 0.0 },
                            mat.rim_strength.max(0.32),
                            fog_mode,
                        ],
                        tint: mat.diffuse,
                        emissive: [
                            mat.emissive[0] + flash * 0.9,
                            mat.emissive[1] + flash * 0.45,
                            mat.emissive[2] + flash * 0.35,
                            if mat.emissive_modulates_albedo {
                                1.0
                            } else {
                                0.0
                            },
                        ],
                        uv_scroll: [
                            (mat.scroll_anim[0] * time).fract(),
                            (mat.scroll_anim[1] * time).fract(),
                            0.0,
                            0.0,
                        ],
                    },
                });
            }
        }

        // Blob shadows under each entity
        self.scratch_shadow_v.clear();
        self.scratch_shadow_i.clear();
        for ent in &world.entities {
            if ent.shadow_radius <= 0.01 {
                continue;
            }
            if self.scratch_shadow_v.len() >= 900 {
                break;
            }
            let r = ent.shadow_radius;
            let sampled_gy = world.collision.sample_ground_y_near(
                ent.transform.position.x,
                ent.transform.position.z,
                ent.transform.position.y,
            );
            let gy = if (sampled_gy - ent.transform.position.y).abs() <= 0.25 {
                sampled_gy
            } else {
                ent.transform.position.y
            } + 0.03;
            let cx = ent.transform.position.x;
            let cz = ent.transform.position.z;
            let col = [0.02, 0.02, 0.06, if ent.is_alive() { 0.62 } else { 0.32 }];
            let b = self.scratch_shadow_v.len() as u32;
            self.scratch_shadow_v.push(QuadVertex {
                pos: [cx - r, gy, cz - r],
                uv: [0.0, 0.0],
                color: col,
            });
            self.scratch_shadow_v.push(QuadVertex {
                pos: [cx - r, gy, cz + r],
                uv: [0.0, 1.0],
                color: col,
            });
            self.scratch_shadow_v.push(QuadVertex {
                pos: [cx + r, gy, cz + r],
                uv: [1.0, 1.0],
                color: col,
            });
            self.scratch_shadow_v.push(QuadVertex {
                pos: [cx + r, gy, cz - r],
                uv: [1.0, 0.0],
                color: col,
            });
            self.scratch_shadow_i
                .extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
        }
        if !self.scratch_shadow_v.is_empty() {
            gpu.update_buffer(self.shadow_vbo, slice_as_bytes(&self.scratch_shadow_v));
            gpu.update_buffer(self.shadow_ibo, slice_as_bytes(&self.scratch_shadow_i));
        }

        // Billboard particles (alpha & additive)
        self.scratch_pa_v.clear();
        self.scratch_pa_i.clear();
        self.scratch_padd_v.clear();
        self.scratch_padd_i.clear();
        let cam_r = world.camera.right();
        let cam_u = world.camera.up();
        for p in world.particles.particles() {
            let hs = p.current_size() * 0.5;
            if hs <= 0.001 {
                continue;
            }
            let col = p.current_color();
            let (vv, vi) = if p.additive {
                (&mut self.scratch_padd_v, &mut self.scratch_padd_i)
            } else {
                (&mut self.scratch_pa_v, &mut self.scratch_pa_i)
            };
            let b = vv.len() as u32;
            let c0 = p.pos - cam_r * hs - cam_u * hs;
            let c1 = p.pos + cam_r * hs - cam_u * hs;
            let c2 = p.pos + cam_r * hs + cam_u * hs;
            let c3 = p.pos - cam_r * hs + cam_u * hs;
            vv.push(QuadVertex {
                pos: c0.to_array(),
                uv: [0.0, 1.0],
                color: col,
            });
            vv.push(QuadVertex {
                pos: c1.to_array(),
                uv: [1.0, 1.0],
                color: col,
            });
            vv.push(QuadVertex {
                pos: c2.to_array(),
                uv: [1.0, 0.0],
                color: col,
            });
            vv.push(QuadVertex {
                pos: c3.to_array(),
                uv: [0.0, 0.0],
                color: col,
            });
            vi.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
        }
        if !self.scratch_pa_v.is_empty() {
            gpu.update_buffer(self.part_alpha_vbo, slice_as_bytes(&self.scratch_pa_v));
            gpu.update_buffer(self.part_alpha_ibo, slice_as_bytes(&self.scratch_pa_i));
        }
        if !self.scratch_padd_v.is_empty() {
            gpu.update_buffer(self.part_add_vbo, slice_as_bytes(&self.scratch_padd_v));
            gpu.update_buffer(self.part_add_ibo, slice_as_bytes(&self.scratch_padd_i));
        }

        // Compute draw counts before building HUD so telemetry shows current frame!
        let mut draw_calls = 1 + self.scratch_draws.len(); // sky + world
        let mut triangles: usize = 1 + self
            .scratch_draws
            .iter()
            .map(|d| d.index_count as usize / 3)
            .sum::<usize>();
        if !self.scratch_shadow_i.is_empty() {
            draw_calls += 1;
            triangles += self.scratch_shadow_i.len() / 3;
        }
        if !self.scratch_pa_i.is_empty() {
            draw_calls += 1;
            triangles += self.scratch_pa_i.len() / 3;
        }
        if !self.scratch_padd_i.is_empty() {
            draw_calls += 1;
            triangles += self.scratch_padd_i.len() / 3;
        }
        if show_hud {
            draw_calls += 1;
        }
        let stats = FrameStats {
            backend_tag: self.backend_tag,
            fps,
            draw_calls,
            triangles,
            vram_bytes: self.vram_bytes,
        };

        // Build HUD & upload dirty font-atlas rows BEFORE begin_pass!
        if show_hud {
            self.font_atlas.begin_frame();
            build_arpg_hud(
                &mut self.hud_batch,
                &mut self.font_atlas,
                w as f32,
                h as f32,
                world,
                &stats,
            );
            upload_font_atlas_dirty(gpu, &mut self.font_atlas, self.font_tex);
            if !self.hud_batch.vertices.is_empty() {
                gpu.update_buffer(self.hud_vbo, slice_as_bytes(&self.hud_batch.vertices));
                gpu.update_buffer(self.hud_ibo, slice_as_bytes(&self.hud_batch.indices));
            }
        }
        let hud_u = HudUniforms {
            screen: [w as f32, h as f32, 0.0, 0.0],
        };

        // 3. Submit render passes (single tile-friendly pass when render_scale == 1.0)
        let scale = self.cfg.render_scale.clamp(0.5, 1.0);
        let clear_col = [env.fog_color[0], env.fog_color[1], env.fog_color[2], 1.0];
        let origin_top_left = if gpu.caps().origin_top_left { 1.0 } else { 0.0 };

        if scale < 0.995 {
            let sw = ((w as f32) * scale).round().max(1.0) as u32;
            let sh = ((h as f32) * scale).round().max(1.0) as u32;
            let srt = Self::ensure_rt(&mut self.scene_rt, gpu, sw, sh, "scene_scaled_rt")?;
            {
                let mut pass = gpu.begin_pass(Some(srt), PassAction::clear(clear_col));
                pass.set_viewport(0, 0, sw as i32, sh as i32);
                pass.set_scissor(0, 0, sw as i32, sh as i32);
                self.record_scene_pass(&mut pass, &sky_u, &frame_u, &vp_u);
            }
            let srt_tex = gpu.render_target_texture(srt);
            let blit_u = BlitUniforms {
                flags: [origin_top_left, 0.0, 0.0, 0.0],
            };
            {
                let mut pass = gpu.begin_pass(target, PassAction::clear(clear_col));
                pass.set_viewport(0, 0, w as i32, h as i32);
                pass.set_scissor(0, 0, w as i32, h as i32);
                pass.set_pipeline(self.pipe_blit);
                pass.set_uniform(0, &blit_u);
                pass.set_bindings(&Bindings {
                    textures: &[srt_tex],
                    ..Default::default()
                });
                pass.draw(0, 3, 1);
                if show_hud {
                    self.record_hud(&mut pass, &hud_u);
                }
            }
        } else {
            let mut pass = gpu.begin_pass(target, PassAction::clear(clear_col));
            pass.set_viewport(0, 0, w as i32, h as i32);
            pass.set_scissor(0, 0, w as i32, h as i32);
            self.record_scene_pass(&mut pass, &sky_u, &frame_u, &vp_u);
            if show_hud {
                self.record_hud(&mut pass, &hud_u);
            }
        }

        Ok(stats)
    }

    fn record_scene_pass(
        &self,
        pass: &mut Pass<'_>,
        sky_u: &SkyUniforms,
        frame_u: &WorldFrameUniforms,
        vp_u: &ViewProjUniforms,
    ) {
        // Sky backdrop
        pass.set_pipeline(self.pipe_sky);
        pass.set_uniform(0, sky_u);
        pass.draw(0, 3, 1);

        // Opaque & alpha-test world geometry
        for bucket in [MaterialBucket::Opaque, MaterialBucket::AlphaTest] {
            self.draw_bucket(pass, bucket, frame_u);
        }

        // Projected blob shadows
        if !self.scratch_shadow_i.is_empty() {
            pass.set_pipeline(self.pipe_shadow);
            pass.set_uniform(0, vp_u);
            pass.set_bindings(&Bindings {
                vertex_buffers: &[self.shadow_vbo],
                index_buffer: Some((self.shadow_ibo, IndexType::U32, 0)),
                ..Default::default()
            });
            pass.draw_indexed(0, self.scratch_shadow_i.len() as u32, 1);
        }

        // Multiplicative decals (e.g. baked shadow meshes), alpha-blend & additive world geometry
        for bucket in [
            MaterialBucket::Modulate,
            MaterialBucket::AlphaBlend,
            MaterialBucket::Additive,
        ] {
            self.draw_bucket(pass, bucket, frame_u);
        }

        // Particles (alpha, then additive)
        if !self.scratch_pa_i.is_empty() {
            pass.set_pipeline(self.pipe_part_alpha);
            pass.set_uniform(0, vp_u);
            pass.set_bindings(&Bindings {
                vertex_buffers: &[self.part_alpha_vbo],
                index_buffer: Some((self.part_alpha_ibo, IndexType::U32, 0)),
                textures: &[self.particle_tex],
                ..Default::default()
            });
            pass.draw_indexed(0, self.scratch_pa_i.len() as u32, 1);
        }
        if !self.scratch_padd_i.is_empty() {
            pass.set_pipeline(self.pipe_part_add);
            pass.set_uniform(0, vp_u);
            pass.set_bindings(&Bindings {
                vertex_buffers: &[self.part_add_vbo],
                index_buffer: Some((self.part_add_ibo, IndexType::U32, 0)),
                textures: &[self.particle_tex],
                ..Default::default()
            });
            pass.draw_indexed(0, self.scratch_padd_i.len() as u32, 1);
        }
    }

    fn draw_bucket(
        &self,
        pass: &mut Pass<'_>,
        bucket: MaterialBucket,
        frame_u: &WorldFrameUniforms,
    ) {
        let mut active_pipe: Option<PipelineId> = None;
        for d in &self.scratch_draws {
            if d.key.bucket != bucket {
                continue;
            }
            let pid = self.world_pipes[&d.key];
            if active_pipe != Some(pid) {
                pass.set_pipeline(pid);
                pass.set_uniform(0, frame_u);
                active_pipe = Some(pid);
            }
            pass.set_uniform(1, &d.uniform);
            pass.set_bindings(&Bindings {
                vertex_buffers: &[d.vbo],
                index_buffer: Some((d.ibo, IndexType::U32, 0)),
                textures: &[d.tex],
                ..Default::default()
            });
            pass.draw_indexed(0, d.index_count, 1);
        }
    }

    fn record_hud(&self, pass: &mut Pass<'_>, hud_u: &HudUniforms) {
        if self.hud_batch.indices.is_empty() {
            return;
        }
        pass.set_pipeline(self.pipe_hud);
        pass.set_uniform(0, hud_u);
        pass.set_bindings(&Bindings {
            vertex_buffers: &[self.hud_vbo],
            index_buffer: Some((self.hud_ibo, IndexType::U32, 0)),
            textures: &[self.font_tex],
            ..Default::default()
        });
        pass.draw_indexed(0, self.hud_batch.indices.len() as u32, 1);
    }

    /// Render offscreen and save as a binary `P6` PPM image.
    #[allow(clippy::too_many_arguments)]
    pub fn render_to_ppm<P: AsRef<Path>>(
        &mut self,
        gpu: &mut GfxDevice,
        width: u32,
        height: u32,
        world: &GameWorld,
        vfs: Option<&Vfs>,
        pack: Option<&PackedDataset>,
        fps: f32,
        show_hud: bool,
        out_path: P,
    ) -> Result<FrameStats, String> {
        let rt = Self::ensure_rt(
            &mut self.offscreen_rt,
            gpu,
            width,
            height,
            "offscreen_ppm_rt",
        )?;
        let stats = self.render_to_target(
            gpu,
            Some(rt),
            width,
            height,
            world,
            vfs,
            pack,
            fps,
            show_hud,
        )?;
        gpu.commit();
        gpu.save_target_ppm(rt, width, height, out_path)?;
        Ok(stats)
    }

    pub fn destroy(self, gpu: &mut GfxDevice) {
        for (_, t) in self.textures {
            gpu.destroy_texture(t.id);
        }
        for (_, m) in self.static_meshes {
            gpu.destroy_buffer(m.vbo);
            gpu.destroy_buffer(m.ibo);
        }
        for (_, m) in self.entity_meshes {
            gpu.destroy_buffer(m.vbo);
            gpu.destroy_buffer(m.ibo);
        }
        for (_, m) in self.skinned_meshes {
            gpu.destroy_buffer(m.vbo);
            gpu.destroy_buffer(m.ibo);
        }
        for b in [
            self.shadow_vbo,
            self.shadow_ibo,
            self.part_alpha_vbo,
            self.part_alpha_ibo,
            self.part_add_vbo,
            self.part_add_ibo,
            self.hud_vbo,
            self.hud_ibo,
        ] {
            gpu.destroy_buffer(b);
        }
        if let Some(rt) = self.scene_rt {
            gpu.destroy_render_target(rt.rt);
        }
        if let Some(rt) = self.offscreen_rt {
            gpu.destroy_render_target(rt.rt);
        }
        gpu.destroy_texture(self.white_tex);
        gpu.destroy_texture(self.particle_tex);
        gpu.destroy_texture(self.font_tex);
        for (_, p) in self.world_pipes {
            gpu.destroy_pipeline(p);
        }
        for p in [
            self.pipe_sky,
            self.pipe_shadow,
            self.pipe_part_alpha,
            self.pipe_part_add,
            self.pipe_hud,
            self.pipe_blit,
        ] {
            gpu.destroy_pipeline(p);
        }
        for s in self.shaders {
            gpu.destroy_shader(s);
        }
    }
}

fn pack_static_verts(src: &[StaticVertex], dst: &mut Vec<WorldVertex>) {
    dst.clear();
    dst.reserve(src.len());
    for v in src {
        dst.push(WorldVertex {
            pos: v.pos,
            normal: v.normal,
            uv: v.uv,
            color: v.color,
        });
    }
}

fn pack_world_verts(src: &[OgreVertex], dst: &mut Vec<WorldVertex>) {
    dst.clear();
    dst.reserve(src.len());
    for v in src {
        dst.push(WorldVertex {
            pos: v.pos,
            normal: v.normal,
            uv: v.uv,
            color: v.color,
        });
    }
}

fn map_wrap(mode: AddressMode) -> Wrap {
    match mode {
        AddressMode::Wrap => Wrap::Repeat,
        AddressMode::Clamp => Wrap::ClampToEdge,
        AddressMode::Mirror => Wrap::MirroredRepeat,
    }
}

fn upload_decoded_texture(
    gpu: &mut GfxDevice,
    tex: &DecodedTexture,
    sampler: SamplerDesc,
    compact: bool,
    label: &str,
) -> Result<(TextureId, usize), String> {
    if compact && !tex.has_alpha {
        let rgb565 = tex.to_rgb565();
        let bytes = slice_as_bytes(&rgb565);
        let id = gpu.create_texture(&TextureDesc {
            width: tex.width,
            height: tex.height,
            format: TextureFormat::Rgb565,
            sampler,
            mips: &[TextureMip {
                width: tex.width,
                height: tex.height,
                data: bytes,
            }],
            generate_mipmaps: true,
            label,
        })?;
        Ok((id, tex.estimated_gpu_bytes(true, true)))
    } else {
        let id = gpu.create_texture(&TextureDesc {
            width: tex.width,
            height: tex.height,
            format: TextureFormat::Rgba8,
            sampler,
            mips: &[TextureMip {
                width: tex.width,
                height: tex.height,
                data: &tex.rgba,
            }],
            generate_mipmaps: true,
            label,
        })?;
        Ok((id, tex.estimated_gpu_bytes(false, true)))
    }
}

fn upload_etc2_texture(
    gpu: &mut GfxDevice,
    etc2: &EncodedEtc2Texture,
    sampler: SamplerDesc,
    compact: bool,
    label: &str,
) -> Result<(TextureId, usize), String> {
    if gpu.caps().supports_etc2 {
        let fmt = match etc2.format {
            Etc2Format::Rgb8 => TextureFormat::Etc2Rgb8,
            Etc2Format::Rgba8Eac => TextureFormat::Etc2Rgba8,
        };
        let mut mips = Vec::with_capacity(etc2.mip_count as usize);
        for level in 0..etc2.mip_count {
            if let Some((mw, mh, data)) = etc2.mip_slice(level) {
                mips.push(TextureMip {
                    width: mw,
                    height: mh,
                    data,
                });
            }
        }
        let id = gpu.create_texture(&TextureDesc {
            width: etc2.width,
            height: etc2.height,
            format: fmt,
            sampler,
            mips: &mips,
            generate_mipmaps: false,
            label,
        })?;
        Ok((id, etc2.data.len()))
    } else {
        let Some((mw, mh, m0)) = etc2.mip_slice(0) else {
            return Err("empty ETC2 mip chain".into());
        };
        let rgba = decode_etc2_rgba(m0, mw, mh, etc2.format);
        let decoded = DecodedTexture {
            width: mw,
            height: mh,
            has_alpha: etc2.format.has_alpha(),
            rgba,
        };
        upload_decoded_texture(gpu, &decoded, sampler, compact, label)
    }
}

fn make_soft_particle_tex(sz: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (sz * sz * 4) as usize];
    let c = sz as f32 * 0.5;
    for y in 0..sz {
        for x in 0..sz {
            let dx = (x as f32 + 0.5 - c) / c;
            let dy = (y as f32 + 0.5 - c) / c;
            let d = (dx * dx + dy * dy).sqrt().min(1.0);
            let a = (1.0 - d * d).powf(2.2);
            let core = (1.0 - d).powf(3.0);
            let v = (210.0 + 45.0 * core).min(255.0) as u8;
            let o = ((y * sz + x) * 4) as usize;
            rgba[o..o + 4].copy_from_slice(&[v, v, v, (a * 255.0) as u8]);
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_to_pipeline_mapping() {
        let mut m = SceneMaterial::default();
        assert_eq!(
            classify_material(&m),
            PipelineKey {
                bucket: MaterialBucket::Opaque,
                cull: CullMode::Back
            }
        );
        m.alpha_rejection = 0.5;
        m.cull = CullHardware::None;
        assert_eq!(
            classify_material(&m),
            PipelineKey {
                bucket: MaterialBucket::AlphaTest,
                cull: CullMode::None
            }
        );
        m.blend = BlendMode::Additive;
        assert_eq!(classify_material(&m).bucket, MaterialBucket::Additive);
    }
}
