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
use std::time::Instant;

use game_kit_gfx::{
    slice_as_bytes, upload_font_atlas_dirty, BackendKind, Bindings, BlendFactor, BlendOp,
    BlendState, BufferDesc, BufferId, BufferKind, BufferUsage, CullMode, DepthState, Filter,
    FrontFace, GfxDevice, IndexType, Pass, PassAction, PipelineDesc, PipelineId, PolygonOffset,
    RenderTargetDesc, RenderTargetId, SamplerDesc, ShaderId, TextureDesc, TextureFormat, TextureId,
    TextureMip, Wrap,
};
use game_kit_host::font::{FontAtlas, FontConfig};
use game_kit_pack::etc2::{decode_etc2_rgba, EncodedEtc2Texture, Etc2Format};
use openrunic_formats::imageset::ImagesetCatalog;
use openrunic_formats::math::{Aabb, Mat4, Vec3};
use openrunic_formats::normalize_path;
use openrunic_formats::ogre_material::{AddressMode, BlendMode, CullHardware};
use openrunic_formats::ogre_mesh::OgreVertex;
use openrunic_formats::ogre_skeleton::skin_vertices;
use openrunic_formats::texture::{self, DecodedTexture};
use openrunic_formats::vfs::Vfs;
use openrunic_pack::PackedDataset;
use openrunic_world::entity::Entity;
use openrunic_world::items::Rarity;
use openrunic_world::scene::{SceneMaterial, StaticBatch, StaticVertex};
use openrunic_world::skills::BuffKind;
use openrunic_world::{wardrobe_slot, GameWorld};

use crate::hud::{HudArt, HudBatch, NineSlice};
use crate::shader::{
    self, BlitUniforms, HudUniforms, QuadVertex, SkyUniforms, ViewProjUniforms, WorldDrawUniforms,
    WorldFrameUniforms, WorldVertex, HUD_VERTEX_LAYOUT, MAX_POINT_LIGHTS, QUAD_VERTEX_LAYOUT,
    WORLD_VERTEX_LAYOUT,
};
use crate::ui::{build_ui_frame, SpriteRef, UiArt, UiOverlay};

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
                96 * 1024 * 1024
            } else {
                160 * 1024 * 1024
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
    pub prep_ms: f32,
    pub pass_ms: f32,
    pub culled_batches: usize,
    pub opaque_tris: usize,
    pub alpha_test_tris: usize,
    pub alpha_blend_tris: usize,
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
    has_alpha: bool,
    last_used: u64,
}

struct GpuMesh {
    vbo: BufferId,
    ibo: BufferId,
    vbo_cap_bytes: usize,
    ibo_cap_bytes: usize,
    index_type: IndexType,
    index_count: u32,
    bytes: usize,
    last_used: u64,
}

#[derive(Clone, Copy)]
struct CachedStaticDraw {
    key: PipelineKey,
    tex: TextureId,
    tex_gen: u64,
    uniform: WorldDrawUniforms,
    scroll_anim: [f32; 2],
    has_scroll: bool,
    tex_has_alpha: bool,
    depth_write: bool,
    vertex_colour: bool,
    is_null_placeholder: bool,
}

#[derive(Clone, Copy)]
struct StreamBuf {
    id: BufferId,
    kind: BufferKind,
    cap: usize,
    label: &'static str,
}

struct PreparedDraw {
    key: PipelineKey,
    dist_bucket: u8,
    vbo: BufferId,
    ibo: BufferId,
    index_type: IndexType,
    index_count: u32,
    tex: TextureId,
    uniform: WorldDrawUniforms,
}

struct ShadowCasterDraw {
    alpha_test: bool,
    vbo: BufferId,
    ibo: BufferId,
    index_type: IndexType,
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
    handheld: bool,
    backend_tag: &'static str,
    frame_index: u64,
    vram_bytes: usize,
    base_vram_bytes: usize,
    texture_evict_gen: u64,
    shaders: Vec<ShaderId>,
    world_pipes: HashMap<PipelineKey, PipelineId>,
    pipe_shadow_map_opaque: PipelineId,
    pipe_shadow_map_alpha: PipelineId,
    pipe_sky: PipelineId,
    pipe_shadow: PipelineId,
    pipe_part_alpha: PipelineId,
    pipe_part_add: PipelineId,
    pipe_hud: PipelineId,
    pipe_blit: PipelineId,
    shadow_rt: RenderTargetId,
    shadow_res: u32,
    shadow_cache: Option<(Mat4, Vec3, u64)>,
    white_tex: TextureId,
    particle_tex: TextureId,
    font_atlas: FontAtlas,
    font_tex: TextureId,
    hud_batch: HudBatch,
    ui_textures: HashMap<String, (TextureId, u32, u32, usize)>,
    textures: HashMap<String, CachedTexture>,
    missing_textures: HashMap<String, u64>,
    static_meshes: HashMap<u64, GpuMesh>,
    static_draw_cache: HashMap<u64, CachedStaticDraw>,
    material_draw_cache: HashMap<(String, bool), CachedStaticDraw>,
    entity_meshes: HashMap<String, Vec<Option<GpuMesh>>>,
    skinned_meshes: HashMap<(u32, usize), GpuMesh>,
    skinned_pose_key: HashMap<u32, (String, u32)>,
    entity_bone_worlds: HashMap<u32, Vec<Mat4>>,
    shadow_vbo: StreamBuf,
    shadow_ibo: StreamBuf,
    part_alpha_vbo: StreamBuf,
    part_alpha_ibo: StreamBuf,
    part_add_vbo: StreamBuf,
    part_add_ibo: StreamBuf,
    hud_vbo: StreamBuf,
    hud_ibo: StreamBuf,
    scene_rt: Option<ScaledTarget>,
    offscreen_rt: Option<ScaledTarget>,
    scratch_world_verts: Vec<WorldVertex>,
    scratch_indices_u16: Vec<u16>,
    scratch_skinned: Vec<OgreVertex>,
    scratch_shadow_v: Vec<QuadVertex>,
    scratch_shadow_i: Vec<u32>,
    scratch_pa_v: Vec<QuadVertex>,
    scratch_pa_i: Vec<u32>,
    scratch_padd_v: Vec<QuadVertex>,
    scratch_padd_i: Vec<u32>,
    scratch_draws: Vec<PreparedDraw>,
    scratch_shadow_draws: Vec<ShadowCasterDraw>,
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
        let sh_shadow_map_opaque = gpu.create_shader(&shader::SHADOW_MAP_OPAQUE)?;
        let sh_shadow_map_alpha = gpu.create_shader(&shader::SHADOW_MAP_ALPHA)?;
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
                        sh_opaque,
                        DepthState::LEQUAL_READ,
                        Some(BlendState::ALPHA),
                        None,
                    ),
                    MaterialBucket::Additive => (
                        sh_opaque,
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

        let pipe_shadow_map_opaque = gpu.create_pipeline(&PipelineDesc {
            shader: sh_shadow_map_opaque,
            vertex_buffers: WORLD_VERTEX_LAYOUT,
            cull: CullMode::None,
            front_face: FrontFace::Ccw,
            depth: DepthState::LESS_WRITE,
            blend: None,
            polygon_offset: Some(PolygonOffset {
                factor: 1.5,
                units: 2.0,
            }),
            has_depth_attachment: true,
            label: "shadow_map_opaque",
            ..Default::default()
        })?;
        let pipe_shadow_map_alpha = gpu.create_pipeline(&PipelineDesc {
            shader: sh_shadow_map_alpha,
            vertex_buffers: WORLD_VERTEX_LAYOUT,
            cull: CullMode::None,
            front_face: FrontFace::Ccw,
            depth: DepthState::LESS_WRITE,
            blend: None,
            polygon_offset: Some(PolygonOffset {
                factor: 1.5,
                units: 2.0,
            }),
            has_depth_attachment: true,
            label: "shadow_map_alpha",
            ..Default::default()
        })?;
        let shadow_res = if handheld { 256u32 } else { 1024u32 };
        let shadow_rt = gpu.create_render_target(&RenderTargetDesc {
            width: shadow_res,
            height: shadow_res,
            with_depth: true,
            sampler: SamplerDesc::nearest_clamp(),
            label: "sun_shadow_rt",
        })?;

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
            // FontAtlas snaps every glyph quad 1:1 to integer screen pixels; nearest sampling
            // preserves ab_glyph's analytical anti-aliasing without GPU bilinear softening.
            sampler: SamplerDesc::nearest_clamp(),
            mips: &[TextureMip {
                width: fw as u32,
                height: fh as u32,
                data: &font_rgba,
            }],
            label: "font_atlas",
            ..Default::default()
        })?;
        let font_bytes = fw * fh * 4;

        let mk_stream = |gpu: &mut GfxDevice, kind: BufferKind, cap: usize, label: &'static str| {
            gpu.create_buffer(&BufferDesc {
                kind,
                usage: BufferUsage::Stream,
                size: cap,
                data: None,
                label,
            })
            .map(|id| StreamBuf {
                id,
                kind,
                cap,
                label,
            })
        };
        let shadow_vbo = mk_stream(gpu, BufferKind::Vertex, 32768, "shadow_vbo")?;
        let shadow_ibo = mk_stream(gpu, BufferKind::Index, 16384, "shadow_ibo")?;
        let part_alpha_vbo = mk_stream(gpu, BufferKind::Vertex, 16384, "pa_vbo")?;
        let part_alpha_ibo = mk_stream(gpu, BufferKind::Index, 8192, "pa_ibo")?;
        let part_add_vbo = mk_stream(gpu, BufferKind::Vertex, 65536, "padd_vbo")?;
        let part_add_ibo = mk_stream(gpu, BufferKind::Index, 32768, "padd_ibo")?;
        let hud_vbo = mk_stream(gpu, BufferKind::Vertex, 262144, "hud_vbo")?;
        let hud_ibo = mk_stream(gpu, BufferKind::Index, 131072, "hud_ibo")?;

        let shadow_rt_bytes = (shadow_res * shadow_res * 6) as usize;
        let base_vram_bytes = font_bytes + 64 * 64 * 4 + 4 + shadow_rt_bytes;
        Ok(Self {
            cfg,
            handheld,
            backend_tag,
            frame_index: 0,
            vram_bytes: base_vram_bytes,
            base_vram_bytes,
            texture_evict_gen: 0,
            shaders: vec![
                sh_opaque,
                sh_alpha,
                sh_shadow_map_opaque,
                sh_shadow_map_alpha,
                sh_shadow,
                sh_part,
                sh_sky,
                sh_hud,
                sh_blit,
            ],
            world_pipes,
            pipe_shadow_map_opaque,
            pipe_shadow_map_alpha,
            pipe_sky,
            pipe_shadow,
            pipe_part_alpha,
            pipe_part_add,
            pipe_hud,
            pipe_blit,
            shadow_rt,
            shadow_res,
            shadow_cache: None,
            white_tex,
            particle_tex,
            font_atlas,
            font_tex,
            hud_batch: HudBatch::default(),
            ui_textures: HashMap::new(),
            textures: HashMap::new(),
            missing_textures: HashMap::new(),
            static_meshes: HashMap::new(),
            static_draw_cache: HashMap::new(),
            material_draw_cache: HashMap::new(),
            entity_meshes: HashMap::new(),
            skinned_meshes: HashMap::new(),
            skinned_pose_key: HashMap::new(),
            entity_bone_worlds: HashMap::new(),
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
            scratch_indices_u16: Vec::new(),
            scratch_skinned: Vec::new(),
            scratch_shadow_v: Vec::new(),
            scratch_shadow_i: Vec::new(),
            scratch_pa_v: Vec::new(),
            scratch_pa_i: Vec::new(),
            scratch_padd_v: Vec::new(),
            scratch_padd_i: Vec::new(),
            scratch_draws: Vec::new(),
            scratch_shadow_draws: Vec::new(),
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

    /// Update the 3D render resolution scale at runtime (`0.5..=1.0`), releasing the scaled
    /// offscreen render target immediately when returning to native resolution (`>= 0.995`).
    pub fn set_render_scale(&mut self, gpu: &mut GfxDevice, scale: f32) {
        let clamped = scale.clamp(0.5, 1.0);
        self.cfg.render_scale = clamped;
        if clamped >= 0.995 {
            if let Some(rt) = self.scene_rt.take() {
                gpu.destroy_render_target(rt.rt);
            }
        }
    }

    /// Replace the active HUD/UI font atlas at runtime (e.g. when switching English ↔ Chinese).
    pub fn reload_font(
        &mut self,
        gpu: &mut GfxDevice,
        font_path: Option<PathBuf>,
    ) -> Result<(), String> {
        let old_dims = self.font_atlas.atlas_dims();
        let old_bytes = old_dims.0 * old_dims.1 * 4;
        let new_atlas = if font_path.is_some() || self.cfg.use_system_font {
            FontAtlas::from_config(&FontConfig {
                explicit_path: font_path.clone(),
                force_bitmap: false,
            })
        } else {
            FontAtlas::bitmap_only()
        };
        let (fw, fh) = new_atlas.atlas_dims();
        let rgba = new_atlas.initial_rgba();
        let new_tex = gpu.create_texture(&TextureDesc {
            width: fw as u32,
            height: fh as u32,
            format: TextureFormat::Rgba8,
            sampler: SamplerDesc::nearest_clamp(),
            mips: &[TextureMip {
                width: fw as u32,
                height: fh as u32,
                data: &rgba,
            }],
            label: "font_atlas",
            ..Default::default()
        })?;
        gpu.destroy_texture(self.font_tex);
        let new_bytes = fw * fh * 4;
        self.font_tex = new_tex;
        self.font_atlas = new_atlas;
        self.cfg.font_path = font_path;
        self.base_vram_bytes = self.base_vram_bytes.saturating_sub(old_bytes) + new_bytes;
        self.vram_bytes = self.vram_bytes.saturating_sub(old_bytes) + new_bytes;
        Ok(())
    }

    /// Load a persistent UI texture (preserved across `clear_scene` zone warps), returning
    /// `(TextureId, orig_width, orig_height)` so `.imageset` pixel rectangles map to exact UVs
    /// even when downscaled on handhelds.
    fn load_ui_texture(
        &mut self,
        gpu: &mut GfxDevice,
        vfs: &Vfs,
        raw_path: &str,
    ) -> Option<(TextureId, u32, u32)> {
        let key = normalize_path(raw_path);
        if let Some(&(id, ow, oh, _)) = self.ui_textures.get(&key) {
            return Some((id, ow, oh));
        }
        let resolved = vfs.resolve(&key)?;
        let raw = vfs.read(&resolved).ok()?;
        let (hdr_w, hdr_h) = peek_image_dims(&raw);
        // Keep official HUD & main menu .imageset atlases at full 1024x1024 Rgba8 on handheld so
        // HP/MP orb bezels, circular minimap, boss bar, and 9-slice brass borders stay razor-sharp,
        // while keeping full-screen loading backdrops & small 32px icon sheets at 512 on handheld
        // to hold total VRAM cleanly under 45 MiB on 1 GB RK3326 devices.
        let max_dim = if self.handheld && (key.contains("/loading/") || key.contains("/icons/")) {
            512
        } else {
            1024
        };
        let decoded = texture::decode_texture(&raw, &resolved, max_dim).ok()?;
        let ow = if hdr_w > 0 { hdr_w } else { decoded.width };
        let oh = if hdr_h > 0 { hdr_h } else { decoded.height };
        let is_loading_bg = self.handheld && key.contains("/loading/") && !decoded.has_alpha;
        let (id, bytes) = if is_loading_bg {
            let rgb565 = decoded.to_rgb565();
            let raw565 = slice_as_bytes(&rgb565);
            let tid = gpu
                .create_texture(&TextureDesc {
                    width: decoded.width,
                    height: decoded.height,
                    format: TextureFormat::Rgb565,
                    sampler: SamplerDesc::linear_clamp(),
                    mips: &[TextureMip {
                        width: decoded.width,
                        height: decoded.height,
                        data: raw565,
                    }],
                    generate_mipmaps: false,
                    label: "ui_tex_565",
                })
                .ok()?;
            (tid, (decoded.width * decoded.height * 2) as usize)
        } else {
            let tid = gpu
                .create_texture(&TextureDesc {
                    width: decoded.width,
                    height: decoded.height,
                    format: TextureFormat::Rgba8,
                    sampler: SamplerDesc::linear_clamp(),
                    mips: &[TextureMip {
                        width: decoded.width,
                        height: decoded.height,
                        data: &decoded.rgba,
                    }],
                    generate_mipmaps: false,
                    label: "ui_tex",
                })
                .ok()?;
            (tid, (decoded.width * decoded.height * 4) as usize)
        };
        self.ui_textures.insert(key, (id, ow, oh, bytes));
        self.base_vram_bytes += bytes;
        self.vram_bytes += bytes;
        Some((id, ow, oh))
    }

    fn sprite_from_catalog(
        &mut self,
        gpu: &mut GfxDevice,
        vfs: &Vfs,
        cat: &ImagesetCatalog,
        name: &str,
    ) -> Option<SpriteRef> {
        let (file, rect) = cat.get(name)?;
        let (tex, ow, oh) = self.load_ui_texture(gpu, vfs, file)?;
        let fw = ow.max(1) as f32;
        let fh = oh.max(1) as f32;
        Some(SpriteRef {
            tex,
            uv: [
                rect.x as f32 / fw,
                rect.y as f32 / fh,
                (rect.x + rect.width) as f32 / fw,
                (rect.y + rect.height) as f32 / fh,
            ],
            w: rect.width as f32,
            h: rect.height as f32,
        })
    }

    fn full_ui_sprite(&mut self, gpu: &mut GfxDevice, vfs: &Vfs, path: &str) -> Option<SpriteRef> {
        let (tex, ow, oh) = self.load_ui_texture(gpu, vfs, path)?;
        Some(SpriteRef {
            tex,
            uv: [0.0, 0.0, 1.0, 1.0],
            w: ow as f32,
            h: oh as f32,
        })
    }

    fn nine_slice_from_catalog(
        &mut self,
        gpu: &mut GfxDevice,
        vfs: &Vfs,
        cat: &ImagesetCatalog,
        names: [&str; 9],
    ) -> Option<NineSlice> {
        Some(NineSlice {
            tl: self.sprite_from_catalog(gpu, vfs, cat, names[0])?,
            t: self.sprite_from_catalog(gpu, vfs, cat, names[1])?,
            tr: self.sprite_from_catalog(gpu, vfs, cat, names[2])?,
            l: self.sprite_from_catalog(gpu, vfs, cat, names[3])?,
            c: self.sprite_from_catalog(gpu, vfs, cat, names[4])?,
            r: self.sprite_from_catalog(gpu, vfs, cat, names[5])?,
            bl: self.sprite_from_catalog(gpu, vfs, cat, names[6])?,
            b: self.sprite_from_catalog(gpu, vfs, cat, names[7])?,
            br: self.sprite_from_catalog(gpu, vfs, cat, names[8])?,
        })
    }

    /// Load curated official UI sprites & loading screens from the game VFS (graceful `None` on
    /// `--demo-scene` or if any sheet is absent).
    pub fn load_ui_art(&mut self, gpu: &mut GfxDevice, vfs: &Vfs) -> UiArt {
        let cat = ImagesetCatalog::load_paths(
            vfs,
            &[
                "media/ui/hud/mainmenutexturesheets.imageset",
                "media/ui/hud/ingametexturesheets.imageset",
                "media/ui/hud/ingametexturesheets1.imageset",
                "media/ui/hud/ingametexturesheets2.imageset",
                "media/ui/hud/ingametexturesheets3.imageset",
                "media/ui/hud/ingametexturesheets4.imageset",
                "media/ui/hud/ingametexturesheets5.imageset",
                "media/ui/hud/ingametexturesheets6.imageset",
                "media/ui/icons/characters/characters.imageset",
                "media/ui/icons/characters/characters1.imageset",
                "media/ui/icons/pets/pets.imageset",
                "media/ui/icons/pets/pets1.imageset",
                "media/ui/icons/potions/potions.imageset",
                "media/ui/icons/misc/misc.imageset",
                "media/ui/icons/gems/gems.imageset",
            ],
        );
        let class_keys = [
            (
                "engineericonmale",
                "engineericonfemale",
                "engineericonselectedmale",
                "engineericonselectedfemale",
            ),
            (
                "wanderericonmale",
                "wanderericonfemale",
                "wanderericonselectedmale",
                "wanderericonselectedfemale",
            ),
            (
                "arbitericonmale",
                "arbitericonfemale",
                "arbitericonselectedmale",
                "arbitericonselectedfemale",
            ),
            (
                "berserkericonmale",
                "berserkericonfemale",
                "berserkericonselectedmale",
                "berserkericonselectedfemale",
            ),
        ];
        let mut class_icons = [[None; 2]; 4];
        let mut class_icons_sel = [[None; 2]; 4];
        for (i, (m, f, ms, fs)) in class_keys.iter().enumerate() {
            class_icons[i][0] = self.sprite_from_catalog(gpu, vfs, &cat, m);
            class_icons[i][1] = self.sprite_from_catalog(gpu, vfs, &cat, f);
            class_icons_sel[i][0] = self.sprite_from_catalog(gpu, vfs, &cat, ms);
            class_icons_sel[i][1] = self.sprite_from_catalog(gpu, vfs, &cat, fs);
        }
        let pet_keys = [
            "dogiconselected",
            "lynxiconselected",
            "bulldogiconselected",
            "ferreticonselected",
            "hawkiconselected",
            "owliconselected",
            "pandaiconselected",
            "alpacaiconselected",
        ];
        let pet_icons = pet_keys
            .iter()
            .map(|k| self.sprite_from_catalog(gpu, vfs, &cat, k))
            .collect();
        let hud = HudArt {
            sphere_frame: self.sprite_from_catalog(gpu, vfs, &cat, "ig_hpmpsphere_base"),
            hp_well: self.sprite_from_catalog(gpu, vfs, &cat, "ig_hpsphere_base"),
            mp_well: self.sprite_from_catalog(gpu, vfs, &cat, "ig_mpsphere_base"),
            sphere_grey: self.sprite_from_catalog(gpu, vfs, &cat, "ig_hpmpsphere_health_grey"),
            hp_liquid: self.sprite_from_catalog(gpu, vfs, &cat, "ig_hpmpsphere_health"),
            mp_liquid: self.sprite_from_catalog(gpu, vfs, &cat, "ig_hpmpsphere_mana"),
            sphere_spec: self.sprite_from_catalog(gpu, vfs, &cat, "ig_sphere_spec"),
            hotkeys_bar: self.sprite_from_catalog(gpu, vfs, &cat, "ig_hotkeys"),
            skill_slot_frame: self.sprite_from_catalog(gpu, vfs, &cat, "ig_hud_skillframe"),
            xp_bar_base: self.sprite_from_catalog(gpu, vfs, &cat, "ig_experiencebar_base"),
            xp_bar_fill: self.sprite_from_catalog(gpu, vfs, &cat, "ig_experiencebar_bar"),
            charge_frame: [
                self.sprite_from_catalog(gpu, vfs, &cat, "ig_charge_engineer_frame"),
                self.sprite_from_catalog(gpu, vfs, &cat, "ig_charge_outlander_frame"),
                self.sprite_from_catalog(gpu, vfs, &cat, "ig_charge_embermage_frame"),
                self.sprite_from_catalog(gpu, vfs, &cat, "ig_charge_berserk_frame"),
            ],
            charge_bar: [
                self.sprite_from_catalog(gpu, vfs, &cat, "ig_charge_engineer_bar"),
                self.sprite_from_catalog(gpu, vfs, &cat, "ig_charge_outlander_bar"),
                self.sprite_from_catalog(gpu, vfs, &cat, "ig_charge_embermage_bar"),
                self.sprite_from_catalog(gpu, vfs, &cat, "ig_charge_berserk_bar"),
            ],
            charge_overlay: [
                None,
                self.sprite_from_catalog(gpu, vfs, &cat, "ig_charge_outlander_overlay"),
                self.sprite_from_catalog(gpu, vfs, &cat, "ig_charge_embermage_overlay"),
                self.sprite_from_catalog(gpu, vfs, &cat, "ig_charge_berserk_overlay"),
            ],
            pet_health_base: self.sprite_from_catalog(gpu, vfs, &cat, "ig_pet_health_base"),
            pet_health_bar: self.sprite_from_catalog(gpu, vfs, &cat, "ig_pet_health_bar"),
            automap_frame: self.sprite_from_catalog(gpu, vfs, &cat, "ig_automap"),
            boss_hp_base: self.sprite_from_catalog(gpu, vfs, &cat, "ig_boss_health_base"),
            boss_hp_bar: self.sprite_from_catalog(gpu, vfs, &cat, "ig_boss_health_bar"),
            champ_hp_base: self.sprite_from_catalog(gpu, vfs, &cat, "ig_champion_health_base"),
            champ_hp_bar: self.sprite_from_catalog(gpu, vfs, &cat, "ig_champion_health_bar"),
            panel_bold: self.nine_slice_from_catalog(
                gpu,
                vfs,
                &cat,
                [
                    "ig_menu_frame_bold_topleft",
                    "ig_menu_frame_bold_top",
                    "ig_menu_frame_bold_topright",
                    "ig_menu_frame_bold_left",
                    "ig_menu_frame_bold_middle",
                    "ig_menu_frame_bold_right",
                    "ig_menu_frame_bold_bottomleft",
                    "ig_menu_frame_bold_bottom",
                    "ig_menu_frame_bold_bottomright",
                ],
            ),
            panel_frame: self.nine_slice_from_catalog(
                gpu,
                vfs,
                &cat,
                [
                    "ig_frameb_topleft_corner",
                    "ig_frameb_top_tweener",
                    "ig_frameb_topright_corner",
                    "ig_frameb_left_tweener",
                    "ig_frameb_center",
                    "ig_frameb_right_tweener",
                    "ig_frameb_btmleft_corner",
                    "ig_frameb_btm_tweener",
                    "ig_frameb_btmright_corner",
                ],
            ),
            panel_trans: self.nine_slice_from_catalog(
                gpu,
                vfs,
                &cat,
                [
                    "ig_frameb_transparency_topleft_corner",
                    "ig_frameb_transparency_top_tweener",
                    "ig_frameb_transparency_topright_corner",
                    "ig_frameb_transparency_left_tweener",
                    "ig_frameb_transparency_center",
                    "ig_frameb_transparency_right_tweener",
                    "ig_frameb_transparency_btmleft_corner",
                    "ig_frameb_transparency_btm_tweener",
                    "ig_frameb_transparency_btmright_corner",
                ],
            ),
            tooltip_frame: self.nine_slice_from_catalog(
                gpu,
                vfs,
                &cat,
                [
                    "tooltip_top_topleft_corner",
                    "tooltip_top_top_tweener",
                    "tooltip_top_topright_corner",
                    "tooltip_top_left_tweener",
                    "tooltip_top_center",
                    "tooltip_top_right_tweener",
                    "tooltip_top_btmleft_corner",
                    "tooltip_top_btm_tweener",
                    "tooltip_top_btmright_corner",
                ],
            ),
            row_frame: self.nine_slice_from_catalog(
                gpu,
                vfs,
                &cat,
                [
                    "framee1_topleft_corner",
                    "framee1_top_tweener",
                    "framee1_topright_corner",
                    "framee1_left_tweener",
                    "framee1_center",
                    "framee1_right_tweener",
                    "framee1_btmleft_corner",
                    "framee1_btm_tweener",
                    "framee1_btmright_corner",
                ],
            ),
        };
        UiArt {
            hud,
            runic_logo: self.sprite_from_catalog(gpu, vfs, &cat, "runiclogolarge"),
            mainmenu_logo: self.sprite_from_catalog(gpu, vfs, &cat, "mainmenu_logo"),
            letterbox_top: self.sprite_from_catalog(
                gpu,
                vfs,
                &cat,
                "mainmenu_letterboxing_top_2x1_0",
            ),
            letterbox_bot: self.sprite_from_catalog(
                gpu,
                vfs,
                &cat,
                "mainmenu_letterboxing_bottom_2x1_0",
            ),
            class_icons,
            class_icons_sel,
            pet_icons,
            icon_hp_potion: self.sprite_from_catalog(gpu, vfs, &cat, "icons_potions_health_small"),
            icon_mp_potion: self.sprite_from_catalog(gpu, vfs, &cat, "icons_potions_mana_small"),
            icon_tp_scroll: self.sprite_from_catalog(gpu, vfs, &cat, "icons_scroll_portal"),
            icon_id_scroll: self.sprite_from_catalog(gpu, vfs, &cat, "icons_scroll_identify"),
            icon_ember: self.sprite_from_catalog(gpu, vfs, &cat, "icons_void_ember3"),
            icon_quest_sigil: self.sprite_from_catalog(gpu, vfs, &cat, "ig_question_sigil_main"),
            loading_intro: self.full_ui_sprite(gpu, vfs, "media/ui/loading/darkalchemist.dds"),
            loading_town: self.full_ui_sprite(gpu, vfs, "media/ui/loading/esterian/city.dds"),
            loading_pass: self.full_ui_sprite(gpu, vfs, "media/ui/loading/screens.dds"),
            loading_grell: self.full_ui_sprite(gpu, vfs, "media/ui/loading/grell/grell.dds"),
            icons: HashMap::new(),
            sheets_loaded: cat.sheets_loaded(),
            sprites_indexed: cat.len(),
        }
    }

    /// Index icon `.imageset` metadata (tiny text files only, no GPU texture uploads until requested).
    pub fn load_icon_catalog(vfs: &Vfs) -> ImagesetCatalog {
        let mut paths = Vec::new();
        for p in vfs.filter_suffixes(&[".imageset"]) {
            if p.starts_with("media/ui/icons/weapons/")
                || p.starts_with("media/ui/icons/armor/")
                || p.starts_with("media/ui/icons/jewelry/")
                || p.starts_with("media/ui/icons/gems/")
                || p.starts_with("media/ui/icons/skills/")
            {
                paths.push(p);
            }
        }
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        ImagesetCatalog::load_paths(vfs, &refs)
    }

    /// Lazily resolve & upload a named UI icon into `art.icons` (capped to avoid unbounded VRAM).
    pub fn ensure_ui_icon(
        &mut self,
        gpu: &mut GfxDevice,
        vfs: &Vfs,
        cat: &ImagesetCatalog,
        art: &mut UiArt,
        name: &str,
    ) {
        if name.is_empty() {
            return;
        }
        let key = name.to_ascii_lowercase();
        if art.icons.contains_key(&key) {
            return;
        }
        // Keep persistent UI texture count bounded on 1 GB handhelds.
        let max_sheets = if self.handheld { 36 } else { 96 };
        let sp = if self.ui_textures.len() < max_sheets {
            self.sprite_from_catalog(gpu, vfs, cat, &key)
        } else {
            None
        };
        art.icons.insert(key, sp);
    }

    /// Release CPU-side vertex/index vectors for static batches already uploaded to the GPU.
    pub fn release_uploaded_static(&self, scene: &mut openrunic_world::scene::WorldScene) {
        for batch in &mut scene.static_batches {
            if !batch.vertices.is_empty() && self.static_meshes.contains_key(&batch.id) {
                batch.release_cpu_geometry();
            }
        }
    }

    /// Destroy all per-scene GPU meshes, cached draw descriptors, and non-demo textures (call
    /// Free cached skinned GPU buffers for a single removed entity (e.g. live hero/pet swap).
    pub fn evict_entity(&mut self, gpu: &mut GfxDevice, entity_id: u32) {
        self.skinned_meshes.retain(|&(eid, _), m| {
            if eid == entity_id {
                gpu.destroy_buffer(m.vbo);
                gpu.destroy_buffer(m.ibo);
                false
            } else {
                true
            }
        });
        self.skinned_pose_key.remove(&entity_id);
        self.entity_bone_worlds.remove(&entity_id);
    }

    /// Release scene-specific GPU buffers/textures while preserving UI art & font atlas
    /// before swapping to a newly loaded layout/zone via a warp portal).
    pub fn clear_scene(&mut self, gpu: &mut GfxDevice) {
        self.shadow_cache = None;
        for (_, m) in self.static_meshes.drain() {
            gpu.destroy_buffer(m.vbo);
            gpu.destroy_buffer(m.ibo);
        }
        for (_, slots) in self.entity_meshes.drain() {
            for m in slots.into_iter().flatten() {
                gpu.destroy_buffer(m.vbo);
                gpu.destroy_buffer(m.ibo);
            }
        }
        for (_, m) in self.skinned_meshes.drain() {
            gpu.destroy_buffer(m.vbo);
            gpu.destroy_buffer(m.ibo);
        }
        self.static_draw_cache.clear();
        self.material_draw_cache.clear();
        self.skinned_pose_key.clear();
        self.entity_bone_worlds.clear();
        self.missing_textures.clear();
        let mut kept_tex_bytes = 0usize;
        self.textures.retain(|k, t| {
            if k.starts_with("demo://") {
                kept_tex_bytes += t.bytes;
                true
            } else {
                gpu.destroy_texture(t.id);
                false
            }
        });
        self.texture_evict_gen = self.texture_evict_gen.wrapping_add(1);
        self.vram_bytes = self.base_vram_bytes + kept_tex_bytes;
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
                has_alpha: tex.has_alpha,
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
    ) -> (TextureId, bool) {
        let Some(ref raw_name) = mat.texture else {
            return (self.white_tex, false);
        };
        // On-the-fly CPU alpha-composite (`composite://<base>+<overlay>`) for TL2 wardrobe body
        // skin overlays (`*_chest.png`, `*_glove.png`, `*_pant.png`, `*_boot.png`, `*_face_*.png`)
        // painted with alpha over `media/wardrobe/human/body.png`.
        if let Some(spec) = raw_name.strip_prefix("composite://") {
            let cache_key = raw_name.to_ascii_lowercase();
            if let Some(entry) = self.textures.get_mut(&cache_key) {
                entry.last_used = self.frame_index;
                return (entry.id, entry.has_alpha);
            }
            if let (Some((base_p, ov_p)), Some(v)) = (spec.split_once('+'), vfs) {
                let sampler = SamplerDesc {
                    min_filter: Filter::Linear,
                    mag_filter: Filter::Linear,
                    mip_filter: Some(if self.handheld {
                        Filter::Nearest
                    } else {
                        Filter::Linear
                    }),
                    wrap_u: map_wrap(mat.address_u),
                    wrap_v: map_wrap(mat.address_v),
                };
                if let Some(decoded) = composite_vfs_textures(v, base_p, ov_p, self.cfg.max_tex) {
                    if let Ok((id, bytes)) =
                        upload_decoded_texture(gpu, &decoded, sampler, false, &cache_key)
                    {
                        self.vram_bytes += bytes;
                        self.textures.insert(
                            cache_key,
                            CachedTexture {
                                id,
                                bytes,
                                has_alpha: false,
                                last_used: self.frame_index,
                            },
                        );
                        self.evict_textures_if_needed(gpu);
                        return (id, false);
                    }
                }
            }
            return (self.white_tex, false);
        }
        let key = normalize_path(raw_name);
        // Fast path for preloaded / synthetic keys (e.g. `demo://...`).
        if let Some(entry) = self.textures.get_mut(&key) {
            entry.last_used = self.frame_index;
            return (entry.id, entry.has_alpha);
        }
        let dir_str = mat.texture_dir.as_deref().unwrap_or("");
        let miss_key = if dir_str.is_empty() {
            key.clone()
        } else {
            format!("{dir_str}|{key}")
        };
        if self.missing_textures.contains_key(&miss_key) {
            return (self.white_tex, false);
        }

        let resolved_key = vfs
            .and_then(|v| v.resolve_texture(raw_name, mat.texture_dir.as_deref()))
            .unwrap_or_else(|| key.clone());
        if let Some(entry) = self.textures.get_mut(&resolved_key) {
            entry.last_used = self.frame_index;
            return (entry.id, entry.has_alpha);
        }

        let sampler = SamplerDesc {
            min_filter: Filter::Linear,
            mag_filter: Filter::Linear,
            // Bilinear mip selection doubles texture throughput on single-core Mali-G31.
            mip_filter: Some(if self.handheld {
                Filter::Nearest
            } else {
                Filter::Linear
            }),
            wrap_u: map_wrap(mat.address_u),
            wrap_v: map_wrap(mat.address_v),
        };

        // Try pre-packed ETC2 first, then VFS (DDS/PNG/TGA).
        // Keep characters, armor, weapons, bosses, NPCs, pets, and UI in crisp 32-bit Rgba8 at
        // full max_tex (512), while capping background terrain/foliage on handhelds to 256 so the
        // working set fits Mali-G31's L2 cache cleanly.
        let is_crisp = is_crisp_rgba8_texture(&resolved_key);
        let compact = self.cfg.compact_textures && !is_crisp;
        let tex_limit = if self.handheld && !is_crisp {
            self.cfg.max_tex.min(256)
        } else {
            self.cfg.max_tex
        };
        if let Some(pk) = pack {
            if let Ok(etc2) = pk.read_texture(&resolved_key) {
                let has_alpha = etc2.format.has_alpha();
                // On desktop, use trilinear mip filtering for ETC2; on single-pipe Mali-G31 MC1
                // handhelds, keep bilinear mip selection (`Filter::Nearest`) so fragment texture
                // throughput stays 2x faster while preserving 512/1024 ETC2 detail at native 640x480.
                let etc2_sampler = if gpu.caps().supports_etc2 && !self.handheld {
                    SamplerDesc {
                        mip_filter: Some(Filter::Linear),
                        ..sampler
                    }
                } else {
                    sampler
                };
                if let Ok((id, bytes)) =
                    upload_etc2_texture(gpu, &etc2, etc2_sampler, compact, &resolved_key)
                {
                    self.vram_bytes += bytes;
                    self.textures.insert(
                        resolved_key,
                        CachedTexture {
                            id,
                            bytes,
                            has_alpha,
                            last_used: self.frame_index,
                        },
                    );
                    self.evict_textures_if_needed(gpu);
                    return (id, has_alpha);
                }
            }
        }
        if let Some(v) = vfs {
            if let Ok(raw) = v.read(&resolved_key) {
                if let Ok(decoded) = texture::decode_texture(&raw, &resolved_key, tex_limit) {
                    let has_alpha = decoded.has_alpha
                        && decoded.rgba.as_chunks::<4>().0.iter().any(|p| p[3] < 248);
                    if let Ok((id, bytes)) =
                        upload_decoded_texture(gpu, &decoded, sampler, compact, &resolved_key)
                    {
                        self.vram_bytes += bytes;
                        self.textures.insert(
                            resolved_key,
                            CachedTexture {
                                id,
                                bytes,
                                has_alpha,
                                last_used: self.frame_index,
                            },
                        );
                        self.evict_textures_if_needed(gpu);
                        return (id, has_alpha);
                    }
                }
            }
        }

        self.missing_textures.insert(miss_key, self.frame_index);
        (self.white_tex, false)
    }

    fn evict_textures_if_needed(&mut self, gpu: &mut GfxDevice) {
        while self.vram_bytes > self.cfg.vram_budget_bytes && self.textures.len() > 8 {
            // Never evict textures used in the current or previous frame, preventing
            // infinite disk/decode thrashing when a zone's active working set peaks.
            let oldest = self
                .textures
                .iter()
                .filter(|(k, v)| !k.starts_with("demo://") && v.last_used + 2 < self.frame_index)
                .min_by_key(|(_, v)| v.last_used)
                .map(|(k, _)| k.clone());
            let Some(k) = oldest else { break };
            if let Some(entry) = self.textures.remove(&k) {
                gpu.destroy_texture(entry.id);
                self.vram_bytes = self.vram_bytes.saturating_sub(entry.bytes);
                self.texture_evict_gen = self.texture_evict_gen.wrapping_add(1);
            }
        }
    }

    fn ensure_static_batch(
        &mut self,
        gpu: &mut GfxDevice,
        batch: &StaticBatch,
    ) -> Result<(BufferId, BufferId, IndexType, u32), String> {
        if let Some(gm) = self.static_meshes.get_mut(&batch.id) {
            gm.last_used = self.frame_index;
            return Ok((gm.vbo, gm.ibo, gm.index_type, gm.index_count));
        }
        pack_static_verts(&batch.vertices, &mut self.scratch_world_verts);
        let vbytes = slice_as_bytes(&self.scratch_world_verts);
        let vbo = gpu.create_buffer(&BufferDesc {
            kind: BufferKind::Vertex,
            usage: BufferUsage::Immutable,
            size: vbytes.len(),
            data: Some(vbytes),
            label: "static_vbo",
        })?;
        let use_u16 = batch.vertices.len() <= u16::MAX as usize;
        let (ibo, ibo_len, index_type) = if use_u16 {
            self.scratch_indices_u16.clear();
            self.scratch_indices_u16.reserve(batch.indices.len());
            for &idx in &batch.indices {
                self.scratch_indices_u16.push(idx as u16);
            }
            let ib = slice_as_bytes(&self.scratch_indices_u16);
            let id = gpu.create_buffer(&BufferDesc {
                kind: BufferKind::Index,
                usage: BufferUsage::Immutable,
                size: ib.len(),
                data: Some(ib),
                label: "static_ibo16",
            })?;
            (id, ib.len(), IndexType::U16)
        } else {
            let ib = slice_as_bytes(&batch.indices);
            let id = gpu.create_buffer(&BufferDesc {
                kind: BufferKind::Index,
                usage: BufferUsage::Immutable,
                size: ib.len(),
                data: Some(ib),
                label: "static_ibo",
            })?;
            (id, ib.len(), IndexType::U32)
        };
        let bytes = vbytes.len() + ibo_len;
        let ic = batch.indices.len() as u32;
        self.vram_bytes += bytes;
        self.static_meshes.insert(
            batch.id,
            GpuMesh {
                vbo,
                ibo,
                vbo_cap_bytes: vbytes.len(),
                ibo_cap_bytes: ibo_len,
                index_type,
                index_count: ic,
                bytes,
                last_used: self.frame_index,
            },
        );
        Ok((vbo, ibo, index_type, ic))
    }

    fn upload_stream(gpu: &mut GfxDevice, buf: &mut StreamBuf, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() > buf.cap {
            let new_cap = bytes.len().next_power_of_two().max(buf.cap * 2);
            let new_id = gpu.create_buffer(&BufferDesc {
                kind: buf.kind,
                usage: BufferUsage::Stream,
                size: new_cap,
                data: None,
                label: buf.label,
            })?;
            gpu.destroy_buffer(buf.id);
            buf.id = new_id;
            buf.cap = new_cap;
        }
        gpu.update_buffer(buf.id, bytes);
        Ok(())
    }

    fn resolve_cached_material(
        &mut self,
        gpu: &mut GfxDevice,
        scene: &openrunic_world::scene::WorldScene,
        mat_key: &str,
        is_entity: bool,
        vfs: Option<&Vfs>,
        pack: Option<&PackedDataset>,
    ) -> CachedStaticDraw {
        let lower = mat_key.to_ascii_lowercase();
        let cache_key = (lower, is_entity);
        if let Some(&c) = self.material_draw_cache.get(&cache_key) {
            if c.tex_gen == self.texture_evict_gen {
                return c;
            }
        }
        let mat = scene
            .material(mat_key)
            .cloned()
            .unwrap_or_else(|| self.default_mat.clone());
        let (tex, tex_has_alpha) = self.resolve_texture(gpu, &mat, vfs, pack);
        let mut pkey = classify_material(&mat);
        let mut alpha_ref = mat.alpha_rejection;
        // OgreMax exports many solid props/characters with `alpha_rejection greater 5` (0.02)
        // even when their texture has no alpha channel; promote them to Opaque to keep Early-Z.
        if pkey.bucket == MaterialBucket::AlphaTest && !tex_has_alpha && alpha_ref <= 0.08 {
            pkey.bucket = MaterialBucket::Opaque;
            alpha_ref = 0.0;
        }
        let fog_mode = match pkey.bucket {
            MaterialBucket::Modulate => 1.0,
            MaterialBucket::Additive => 2.0,
            _ => 0.0,
        };
        let is_mod = pkey.bucket == MaterialBucket::Modulate;
        let has_scroll = mat.scroll_anim[0].abs() > 1e-5 || mat.scroll_anim[1].abs() > 1e-5;
        let rim = if is_entity {
            if is_mod {
                0.0
            } else {
                mat.rim_strength.max(0.38)
            }
        } else if is_mod {
            0.0
        } else {
            mat.rim_strength
        };
        let specular = if is_mod || mat.unlit {
            [0.0; 4]
        } else if mat.shininess > 0.5
            && mat.specular[0].max(mat.specular[1]).max(mat.specular[2]) > 0.01
        {
            [
                mat.specular[0].min(0.55),
                mat.specular[1].min(0.55),
                mat.specular[2].min(0.55),
                mat.shininess.clamp(6.0, 96.0),
            ]
        } else if is_entity {
            [0.24, 0.24, 0.28, 24.0]
        } else {
            [0.0; 4]
        };
        let is_null_placeholder = mat.texture.as_deref().is_some_and(|t| {
            let base = t
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(t)
                .to_ascii_lowercase();
            base.starts_with("null_01")
                || base == "null.png"
                || base == "null.dds"
                || (base == "face1.dds"
                    && (mat_key.to_ascii_lowercase().starts_with("hum_m/")
                        || mat_key.to_ascii_lowercase().starts_with("hum_f/")))
        });
        let entry = CachedStaticDraw {
            key: pkey,
            tex,
            tex_gen: self.texture_evict_gen,
            uniform: WorldDrawUniforms {
                model: Mat4::IDENTITY.to_cols_array(),
                params: [
                    alpha_ref,
                    if mat.unlit || is_mod { 1.0 } else { 0.0 },
                    rim,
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
                // w = 1.0 signals identity model matrix for the handheld vertex fast path.
                uv_scroll: [0.0, 0.0, 0.0, if is_entity { 0.0 } else { 1.0 }],
                specular,
            },
            scroll_anim: mat.scroll_anim,
            has_scroll,
            tex_has_alpha,
            depth_write: mat.depth_write,
            vertex_colour: mat.vertex_colour,
            is_null_placeholder,
        };
        self.material_draw_cache.insert(cache_key, entry);
        entry
    }

    fn ensure_static_entity_submesh(
        &mut self,
        gpu: &mut GfxDevice,
        mesh_key: &str,
        sub_idx: usize,
        verts: &[OgreVertex],
        indices: &[u32],
        use_vcol: bool,
    ) -> Result<(BufferId, BufferId, IndexType, u32), String> {
        if let Some(Some(gm)) = self
            .entity_meshes
            .get_mut(mesh_key)
            .and_then(|slots| slots.get_mut(sub_idx))
        {
            gm.last_used = self.frame_index;
            return Ok((gm.vbo, gm.ibo, gm.index_type, gm.index_count));
        }
        pack_world_verts(verts, use_vcol, &mut self.scratch_world_verts);
        let vbytes = slice_as_bytes(&self.scratch_world_verts);
        let vbo = gpu.create_buffer(&BufferDesc {
            kind: BufferKind::Vertex,
            usage: BufferUsage::Immutable,
            size: vbytes.len(),
            data: Some(vbytes),
            label: "ent_vbo",
        })?;
        let use_u16 = verts.len() <= u16::MAX as usize;
        let (ibo, ibo_len, index_type) = if use_u16 {
            self.scratch_indices_u16.clear();
            self.scratch_indices_u16
                .extend(indices.iter().map(|&i| i as u16));
            let ib = slice_as_bytes(&self.scratch_indices_u16);
            let id = gpu.create_buffer(&BufferDesc {
                kind: BufferKind::Index,
                usage: BufferUsage::Immutable,
                size: ib.len(),
                data: Some(ib),
                label: "ent_ibo16",
            })?;
            (id, ib.len(), IndexType::U16)
        } else {
            let ib = slice_as_bytes(indices);
            let id = gpu.create_buffer(&BufferDesc {
                kind: BufferKind::Index,
                usage: BufferUsage::Immutable,
                size: ib.len(),
                data: Some(ib),
                label: "ent_ibo",
            })?;
            (id, ib.len(), IndexType::U32)
        };
        let bytes = vbytes.len() + ibo_len;
        let ic = indices.len() as u32;
        self.vram_bytes += bytes;
        let slots = self.entity_meshes.entry(mesh_key.to_string()).or_default();
        if slots.len() <= sub_idx {
            slots.resize_with(sub_idx + 1, || None);
        }
        slots[sub_idx] = Some(GpuMesh {
            vbo,
            ibo,
            vbo_cap_bytes: vbytes.len(),
            ibo_cap_bytes: ibo_len,
            index_type,
            index_count: ic,
            bytes,
            last_used: self.frame_index,
        });
        Ok((vbo, ibo, index_type, ic))
    }

    fn upload_skinned_submesh(
        &mut self,
        gpu: &mut GfxDevice,
        entity_id: u32,
        sub_idx: usize,
        verts: &[OgreVertex],
        indices: &[u32],
        use_vcol: bool,
    ) -> Result<(BufferId, BufferId, IndexType, u32), String> {
        pack_world_verts(verts, use_vcol, &mut self.scratch_world_verts);
        let vbytes = slice_as_bytes(&self.scratch_world_verts);
        let use_u16 = verts.len() <= u16::MAX as usize;
        let k = (entity_id, sub_idx);

        if let Some(gm) = self.skinned_meshes.get_mut(&k) {
            let need_ib = if gm.index_type == IndexType::U16 {
                indices.len() * 2
            } else {
                indices.len() * 4
            };
            if vbytes.len() <= gm.vbo_cap_bytes && need_ib <= gm.ibo_cap_bytes {
                gpu.update_buffer(gm.vbo, vbytes);
                gm.last_used = self.frame_index;
                gm.index_count = indices.len() as u32;
                return Ok((gm.vbo, gm.ibo, gm.index_type, gm.index_count));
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
        let (ibo, ibo_len, index_type) = if use_u16 {
            self.scratch_indices_u16.clear();
            self.scratch_indices_u16
                .extend(indices.iter().map(|&i| i as u16));
            let ib = slice_as_bytes(&self.scratch_indices_u16);
            let id = gpu.create_buffer(&BufferDesc {
                kind: BufferKind::Index,
                usage: BufferUsage::Immutable,
                size: ib.len(),
                data: Some(ib),
                label: "skin_ibo16",
            })?;
            (id, ib.len(), IndexType::U16)
        } else {
            let ib = slice_as_bytes(indices);
            let id = gpu.create_buffer(&BufferDesc {
                kind: BufferKind::Index,
                usage: BufferUsage::Immutable,
                size: ib.len(),
                data: Some(ib),
                label: "skin_ibo",
            })?;
            (id, ib.len(), IndexType::U32)
        };
        let bytes = vbytes.len() + ibo_len;
        let ic = indices.len() as u32;
        self.vram_bytes += bytes;
        self.skinned_meshes.insert(
            k,
            GpuMesh {
                vbo,
                ibo,
                vbo_cap_bytes: vbytes.len(),
                ibo_cap_bytes: ibo_len,
                index_type,
                index_count: ic,
                bytes,
                last_used: self.frame_index,
            },
        );
        Ok((vbo, ibo, index_type, ic))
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
        self.render_to_target_with_ui(
            gpu, target, width, height, world, vfs, pack, fps, show_hud, None,
        )
    }

    /// Render one frame into `target` with an optional M1-D UI overlay (menus, overhead HP bars,
    /// floating damage numbers, interact prompts, and toasts).
    #[allow(clippy::too_many_arguments)]
    pub fn render_to_target_with_ui(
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
        ui: Option<&UiOverlay<'_>>,
    ) -> Result<FrameStats, String> {
        self.frame_index += 1;
        let t_prep = Instant::now();
        let w = width.max(1);
        let h = height.max(1);
        let aspect = w as f32 / h as f32;

        let cam_eye = world.camera.eye();
        let vp = world.camera.view_proj(aspect);
        let frustum = world.camera.frustum(aspect);
        let player_focus = world
            .player()
            .filter(|_| !world.camera.free_cam)
            .map(|p| p.transform.position + Vec3::new(0.0, 1.05, 0.0));
        let occlude_rel_rad = if let Some(pf) = player_focus {
            let rel = pf - cam_eye;
            [rel.x, rel.y, rel.z, 3.25]
        } else {
            [0.0, 0.0, 0.0, 0.0]
        };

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
        let origin_top_left = if gpu.caps().origin_top_left { 1.0 } else { 0.0 };
        let shadow_half_ext = if self.handheld { 11.5f32 } else { 22.0f32 };
        let shadow_focus = player_focus.unwrap_or(world.camera.target);
        let render_shadow_this_frame = if !self.handheld {
            true
        } else {
            match self.shadow_cache {
                None => true,
                Some((_, last_focus, last_frame)) => {
                    self.frame_index.saturating_sub(last_frame) >= 6
                        || last_focus.distance_sq(shadow_focus) > 0.64
                }
            }
        };
        let light_vp = if render_shadow_this_frame {
            let vp = compute_sun_light_vp(
                env.sun_dir,
                shadow_focus,
                shadow_half_ext,
                self.shadow_res,
                self.handheld,
            );
            self.shadow_cache = Some((vp, shadow_focus, self.frame_index));
            vp
        } else {
            self.shadow_cache.map(|(vp, _, _)| vp).unwrap_or_else(|| {
                compute_sun_light_vp(
                    env.sun_dir,
                    shadow_focus,
                    shadow_half_ext,
                    self.shadow_res,
                    self.handheld,
                )
            })
        };
        let shadow_vp_u = ViewProjUniforms {
            view_proj: light_vp.to_cols_array(),
        };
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
            occlude_rel_rad,
            light_vp: light_vp.to_cols_array(),
            shadow_params: [
                1.0 / self.shadow_res as f32,
                if self.handheld { 0.0024 } else { 0.0012 },
                0.62,
                origin_top_left,
            ],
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
        self.scratch_shadow_draws.clear();
        let time = world.time;
        let mut culled_batches = 0usize;
        let detail_dist = world.camera.distance + if self.handheld { 6.0 } else { 18.0 };
        let shadow_decal_dist = world.camera.distance + 16.0;
        let shadow_pad = shadow_half_ext + 3.0;

        for batch in &world.scene.static_batches {
            let in_frustum = frustum.intersects_aabb(&batch.bounds);
            let in_shadow_box = render_shadow_this_frame
                && !batch.is_shadow_decal
                && batch.bounds.min.x <= shadow_focus.x + shadow_pad
                && batch.bounds.max.x >= shadow_focus.x - shadow_pad
                && batch.bounds.min.z <= shadow_focus.z + shadow_pad
                && batch.bounds.max.z >= shadow_focus.z - shadow_pad
                && batch.bounds.max.y >= shadow_focus.y - 8.0;
            if !in_frustum && !in_shadow_box {
                continue;
            }
            let bcenter = batch.bounds.center();
            let dist = bcenter.distance(cam_eye);
            let mut draw_main = in_frustum;
            if draw_main && self.handheld {
                if batch.is_shadow_decal && dist > shadow_decal_dist - 8.0 {
                    culled_batches += 1;
                    draw_main = false;
                } else if dist > detail_dist {
                    let rad = batch.bounds.radius();
                    if rad < dist * 0.055 {
                        culled_batches += 1;
                        draw_main = false;
                    }
                }
            }
            if !draw_main && !in_shadow_box {
                continue;
            }
            let (vbo, ibo, index_type, ic) = self.ensure_static_batch(gpu, batch)?;
            if ic == 0 {
                continue;
            }
            let cached = match self.static_draw_cache.get(&batch.id) {
                Some(&c) if c.tex_gen == self.texture_evict_gen => c,
                _ => {
                    let entry = self.resolve_cached_material(
                        gpu,
                        &world.scene,
                        &batch.material_key,
                        false,
                        vfs,
                        pack,
                    );
                    self.static_draw_cache.insert(batch.id, entry);
                    entry
                }
            };
            let mut key = cached.key;
            let mut uniform = cached.uniform;
            if cached.has_scroll {
                uniform.uv_scroll[0] = (cached.scroll_anim[0] * time).fract();
                uniform.uv_scroll[1] = (cached.scroll_anim[1] * time).fract();
            }
            // Promote mathematically opaque `AlphaBlend` and `AlphaTest` terrain/props (opaque
            // ETC2 RGB8 texture and all vertex alphas >= 248) into `Opaque` so they keep full
            // hardware Early-Z / Forward Pixel Kill on Mali-G31.
            if matches!(
                key.bucket,
                MaterialBucket::AlphaBlend | MaterialBucket::AlphaTest
            ) && (key.bucket == MaterialBucket::AlphaTest || cached.depth_write)
                && !cached.tex_has_alpha
                && !batch.has_vertex_alpha
            {
                key.bucket = MaterialBucket::Opaque;
                uniform.params[0] = 0.0;
            }
            // Enqueue nearby solid static batches as real-time sun shadow casters.
            // On handheld, restrict static casters to opaque geometry (buildings, trunks, walls,
            // rocks) so thousands of alpha-tested foliage cards never stall the shadow pass.
            let cast_static_shadow = in_shadow_box
                && match key.bucket {
                    MaterialBucket::Opaque => true,
                    MaterialBucket::AlphaTest => !self.handheld,
                    _ => false,
                };
            if cast_static_shadow {
                self.scratch_shadow_draws.push(ShadowCasterDraw {
                    alpha_test: key.bucket == MaterialBucket::AlphaTest,
                    vbo,
                    ibo,
                    index_type,
                    index_count: ic,
                    tex: cached.tex,
                    uniform,
                });
            }
            if !draw_main {
                continue;
            }
            if self.handheld
                && key.bucket == MaterialBucket::AlphaBlend
                && !cached.depth_write
                && dist > world.camera.distance + 4.5
            {
                culled_batches += 1;
                continue;
            }
            // Route only tall occluder batches genuinely crossing the tight camera-to-hero ray
            // into the Bayer-dithered alpha-test pipeline so hillside/ground chunks keep Early-Z.
            if let Some(pf) = player_focus {
                let expand = if self.handheld { 0.40 } else { 0.85 };
                let min_occluder_y = if self.handheld {
                    pf.y + 1.85
                } else {
                    pf.y + 1.2
                };
                if !batch.is_shadow_decal
                    && matches!(
                        key.bucket,
                        MaterialBucket::Opaque | MaterialBucket::AlphaTest
                    )
                    && batch.bounds.max.y > min_occluder_y
                    && segment_intersects_aabb_expanded(cam_eye, pf, &batch.bounds, expand)
                {
                    key.bucket = MaterialBucket::AlphaTest;
                    uniform.uv_scroll[2] = 0.80;
                }
            }
            let dist_bucket = if matches!(
                key.bucket,
                MaterialBucket::Opaque | MaterialBucket::AlphaTest
            ) {
                (dist / 10.0).clamp(0.0, 255.0) as u8
            } else if key.bucket == MaterialBucket::AlphaBlend {
                // Coarse back-to-front ordering for overlapping translucent terrain/foliage skirts.
                255 - (dist / 8.0).clamp(0.0, 255.0) as u8
            } else {
                0
            };
            self.scratch_draws.push(PreparedDraw {
                key,
                dist_bucket,
                vbo,
                ibo,
                index_type,
                index_count: ic,
                tex: cached.tex,
                uniform,
            });
        }

        // Dynamic / skeletal entities
        for ent in &world.entities {
            if ent.hidden {
                continue;
            }
            let Some(mesh) = world.meshes.get(&ent.mesh_key) else {
                continue;
            };
            let model = ent.transform.to_mat4();
            let world_aabb = mesh.bounds.transformed(&model);
            if world_aabb.is_valid() && !frustum.intersects_aabb(&world_aabb) {
                continue;
            }
            let is_player = world.player_id == Some(ent.id);
            let ent_dist = ent.transform.position.distance(cam_eye);
            let ent_casts_shadow = render_shadow_this_frame
                && ent.transform.position.distance(shadow_focus) <= shadow_half_ext + 4.0;
            let has_any_skinned = mesh.submeshes.iter().any(|s| s.has_skinning);
            let pose_hz: f32 = if is_player {
                if self.handheld {
                    30.0
                } else {
                    60.0
                }
            } else if ent_dist > 18.0 {
                if self.handheld {
                    10.0
                } else {
                    15.0
                }
            } else if self.handheld {
                15.0
            } else {
                24.0
            };
            // Stagger non-player pose quantization across 4 phases so 30+ town NPCs never all
            // trigger CPU skinning cache misses on the exact same frame on ARM Cortex-A35.
            let phase_off = if is_player {
                0.0
            } else {
                (ent.id & 3) as f32 * 0.25
            };
            let quantized_t = (ent.anim.time * pose_hz + phase_off).floor() as u32;
            let has_attachments = !ent.attachments.is_empty();
            let has_modular = !ent.modular_parts.is_empty();
            let draw_base_mesh = !(ent.hide_base_mesh && has_modular);
            let skel_ref = ent
                .skeleton_key
                .as_ref()
                .and_then(|sk| world.skeletons.get(sk));
            let reuse_skin = if has_any_skinned && ent.anim.prev.is_none() {
                self.skinned_pose_key
                    .get(&ent.id)
                    .is_some_and(|(clip, qt)| *qt == quantized_t && clip == &ent.anim.current)
                    && (!draw_base_mesh
                        || (0..mesh.submeshes.len()).all(|si| {
                            !mesh.submeshes[si].has_skinning
                                || mesh.submeshes[si].indices.is_empty()
                                || self.skinned_meshes.contains_key(&(ent.id, si))
                        }))
            } else {
                false
            };
            let need_bone_worlds = has_attachments
                && skel_ref.is_some()
                && (!reuse_skin || !self.entity_bone_worlds.contains_key(&ent.id));
            let skin_mats = if reuse_skin && !need_bone_worlds && !has_modular {
                None
            } else {
                skel_ref.map(|skel| {
                    let pose = ent.anim.evaluate(skel);
                    if has_any_skinned {
                        self.skinned_pose_key
                            .insert(ent.id, (ent.anim.current.clone(), quantized_t));
                    }
                    if has_attachments {
                        self.entity_bone_worlds
                            .insert(ent.id, skel.compute_world_matrices(&pose));
                    }
                    skel.compute_skin_matrices(&pose)
                })
            };
            let flash = ent.hit_flash;

            if draw_base_mesh {
                for (si, sm) in mesh.submeshes.iter().enumerate() {
                    if sm.indices.is_empty() {
                        continue;
                    }
                    let cached = self.resolve_cached_material(
                        gpu,
                        &world.scene,
                        &sm.material,
                        true,
                        vfs,
                        pack,
                    );
                    let bind = mesh.submesh_vertices(si);
                    let (vbo, ibo, index_type, ic) = if sm.has_skinning {
                        if reuse_skin {
                            let gm = self.skinned_meshes.get_mut(&(ent.id, si)).unwrap();
                            gm.last_used = self.frame_index;
                            (gm.vbo, gm.ibo, gm.index_type, gm.index_count)
                        } else if let Some(ref mats) = skin_mats {
                            skin_vertices(bind, mats, &mut self.scratch_skinned);
                            let skinned_clone = std::mem::take(&mut self.scratch_skinned);
                            let res = self.upload_skinned_submesh(
                                gpu,
                                ent.id,
                                si,
                                &skinned_clone,
                                &sm.indices,
                                cached.vertex_colour,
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
                                cached.vertex_colour,
                            )?
                        }
                    } else {
                        self.ensure_static_entity_submesh(
                            gpu,
                            &ent.mesh_key,
                            si,
                            bind,
                            &sm.indices,
                            cached.vertex_colour,
                        )?
                    };
                    let mut uniform = cached.uniform;
                    uniform.model = model.to_cols_array();
                    uniform.tint[0] *= ent.tint[0];
                    uniform.tint[1] *= ent.tint[1];
                    uniform.tint[2] *= ent.tint[2];
                    if flash > 0.0 {
                        uniform.emissive[0] += flash * 0.9;
                        uniform.emissive[1] += flash * 0.45;
                        uniform.emissive[2] += flash * 0.35;
                    }
                    apply_entity_status_fx(ent, time, &mut uniform);
                    if cached.has_scroll {
                        uniform.uv_scroll[0] = (cached.scroll_anim[0] * time).fract();
                        uniform.uv_scroll[1] = (cached.scroll_anim[1] * time).fract();
                    }
                    if ent_casts_shadow
                        && matches!(
                            cached.key.bucket,
                            MaterialBucket::Opaque | MaterialBucket::AlphaTest
                        )
                    {
                        self.scratch_shadow_draws.push(ShadowCasterDraw {
                            alpha_test: cached.key.bucket == MaterialBucket::AlphaTest,
                            vbo,
                            ibo,
                            index_type,
                            index_count: ic,
                            tex: cached.tex,
                            uniform,
                        });
                    }
                    self.scratch_draws.push(PreparedDraw {
                        key: cached.key,
                        dist_bucket: (ent_dist / 10.0).clamp(0.0, 255.0) as u8,
                        vbo,
                        ibo,
                        index_type,
                        index_count: ic,
                        tex: cached.tex,
                        uniform,
                    });
                }
            }

            // Skinned modular wardrobe overlays (head, hair, and per-slot armor sets sharing pose).
            if has_modular {
                for (pi, part) in ent.modular_parts.iter().enumerate() {
                    if part.slot_mask == 0 {
                        continue;
                    }
                    let Some(pmesh) = world.meshes.get(&part.mesh_key) else {
                        continue;
                    };
                    for (si, sm) in pmesh.submeshes.iter().enumerate() {
                        if sm.indices.is_empty() {
                            continue;
                        }
                        let slot_bit = wardrobe_slot::from_material_name(&sm.material);
                        if (slot_bit & part.slot_mask) == 0 {
                            continue;
                        }
                        let mut cached = if part.force_override {
                            if let Some(override_mat) = part.material_for_slot(slot_bit) {
                                self.resolve_cached_material(
                                    gpu,
                                    &world.scene,
                                    override_mat,
                                    true,
                                    vfs,
                                    pack,
                                )
                            } else {
                                self.resolve_cached_material(
                                    gpu,
                                    &world.scene,
                                    &sm.material,
                                    true,
                                    vfs,
                                    pack,
                                )
                            }
                        } else {
                            self.resolve_cached_material(
                                gpu,
                                &world.scene,
                                &sm.material,
                                true,
                                vfs,
                                pack,
                            )
                        };
                        if cached.is_null_placeholder {
                            if let Some(override_mat) = part.material_for_slot(slot_bit) {
                                cached = self.resolve_cached_material(
                                    gpu,
                                    &world.scene,
                                    override_mat,
                                    true,
                                    vfs,
                                    pack,
                                );
                            }
                        }
                        if cached.is_null_placeholder {
                            continue;
                        }
                        let bind = pmesh.submesh_vertices(si);
                        let slot_id = 1024 + pi * 64 + si;
                        let (vbo, ibo, index_type, ic) = if sm.has_skinning {
                            if reuse_skin && self.skinned_meshes.contains_key(&(ent.id, slot_id)) {
                                let gm = self.skinned_meshes.get_mut(&(ent.id, slot_id)).unwrap();
                                gm.last_used = self.frame_index;
                                (gm.vbo, gm.ibo, gm.index_type, gm.index_count)
                            } else if let Some(ref mats) = skin_mats {
                                skin_vertices(bind, mats, &mut self.scratch_skinned);
                                let skinned_clone = std::mem::take(&mut self.scratch_skinned);
                                let res = self.upload_skinned_submesh(
                                    gpu,
                                    ent.id,
                                    slot_id,
                                    &skinned_clone,
                                    &sm.indices,
                                    cached.vertex_colour,
                                );
                                self.scratch_skinned = skinned_clone;
                                res?
                            } else {
                                self.ensure_static_entity_submesh(
                                    gpu,
                                    &part.mesh_key,
                                    si,
                                    bind,
                                    &sm.indices,
                                    cached.vertex_colour,
                                )?
                            }
                        } else {
                            self.ensure_static_entity_submesh(
                                gpu,
                                &part.mesh_key,
                                si,
                                bind,
                                &sm.indices,
                                cached.vertex_colour,
                            )?
                        };
                        let mut uniform = cached.uniform;
                        uniform.model = model.to_cols_array();
                        uniform.tint[0] *= ent.tint[0];
                        uniform.tint[1] *= ent.tint[1];
                        uniform.tint[2] *= ent.tint[2];
                        if flash > 0.0 {
                            uniform.emissive[0] += flash * 0.9;
                            uniform.emissive[1] += flash * 0.45;
                            uniform.emissive[2] += flash * 0.35;
                        }
                        apply_entity_status_fx(ent, time, &mut uniform);
                        if ent_casts_shadow
                            && matches!(
                                cached.key.bucket,
                                MaterialBucket::Opaque | MaterialBucket::AlphaTest
                            )
                        {
                            self.scratch_shadow_draws.push(ShadowCasterDraw {
                                alpha_test: cached.key.bucket == MaterialBucket::AlphaTest,
                                vbo,
                                ibo,
                                index_type,
                                index_count: ic,
                                tex: cached.tex,
                                uniform,
                            });
                        }
                        self.scratch_draws.push(PreparedDraw {
                            key: cached.key,
                            dist_bucket: (ent_dist / 10.0).clamp(0.0, 255.0) as u8,
                            vbo,
                            ibo,
                            index_type,
                            index_count: ic,
                            tex: cached.tex,
                            uniform,
                        });
                    }
                }
            }

            // Rigid bone-mounted attachments (weapons, shields, armor props).
            if has_attachments {
                if let Some(skel) = skel_ref {
                    for att in &ent.attachments {
                        let Some(att_mesh) = world.meshes.get(&att.mesh_key) else {
                            continue;
                        };
                        let Some(bone_idx) = skel.bone_index_by_name(&att.bone_name) else {
                            continue;
                        };
                        let Some(bone_mat) = self
                            .entity_bone_worlds
                            .get(&ent.id)
                            .and_then(|bw| bw.get(bone_idx))
                            .copied()
                        else {
                            continue;
                        };
                        let att_model = model * bone_mat * att.local_offset.to_mat4();
                        for (si, sm) in att_mesh.submeshes.iter().enumerate() {
                            if sm.indices.is_empty() {
                                continue;
                            }
                            let cached = self.resolve_cached_material(
                                gpu,
                                &world.scene,
                                &sm.material,
                                true,
                                vfs,
                                pack,
                            );
                            let bind = att_mesh.submesh_vertices(si);
                            let (vbo, ibo, index_type, ic) = self.ensure_static_entity_submesh(
                                gpu,
                                &att.mesh_key,
                                si,
                                bind,
                                &sm.indices,
                                cached.vertex_colour,
                            )?;
                            let mut uniform = cached.uniform;
                            uniform.model = att_model.to_cols_array();
                            if flash > 0.0 {
                                uniform.emissive[0] += flash * 0.6;
                                uniform.emissive[1] += flash * 0.3;
                                uniform.emissive[2] += flash * 0.2;
                            }
                            if cached.has_scroll {
                                uniform.uv_scroll[0] = (cached.scroll_anim[0] * time).fract();
                                uniform.uv_scroll[1] = (cached.scroll_anim[1] * time).fract();
                            }
                            if ent_casts_shadow
                                && matches!(
                                    cached.key.bucket,
                                    MaterialBucket::Opaque | MaterialBucket::AlphaTest
                                )
                            {
                                self.scratch_shadow_draws.push(ShadowCasterDraw {
                                    alpha_test: cached.key.bucket == MaterialBucket::AlphaTest,
                                    vbo,
                                    ibo,
                                    index_type,
                                    index_count: ic,
                                    tex: cached.tex,
                                    uniform,
                                });
                            }
                            self.scratch_draws.push(PreparedDraw {
                                key: cached.key,
                                dist_bucket: (ent_dist / 10.0).clamp(0.0, 255.0) as u8,
                                vbo,
                                ibo,
                                index_type,
                                index_count: ic,
                                tex: cached.tex,
                                uniform,
                            });
                        }
                    }
                }
            }
        }

        // Blob shadows under each visible entity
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
            let ep = ent.transform.position;
            let saabb = Aabb::new(
                Vec3::new(ep.x - r, ep.y - 0.5, ep.z - r),
                Vec3::new(ep.x + r, ep.y + 0.5, ep.z + r),
            );
            if !frustum.intersects_aabb(&saabb) {
                continue;
            }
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
            let col = [0.02, 0.02, 0.06, if ent.is_alive() { 0.28 } else { 0.16 }];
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
            Self::upload_stream(
                gpu,
                &mut self.shadow_vbo,
                slice_as_bytes(&self.scratch_shadow_v),
            )?;
            Self::upload_stream(
                gpu,
                &mut self.shadow_ibo,
                slice_as_bytes(&self.scratch_shadow_i),
            )?;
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

        // 3D Boss / Champion Telegraphed Ground AoE Danger Rings (batched into particle streams).
        for tg in &world.telegraphs {
            let gy = world
                .collision
                .sample_ground_y_near(tg.center.x, tg.center.z, tg.center.y)
                + 0.09;
            let prog = (tg.elapsed / tg.duration.max(0.05)).clamp(0.0, 1.0);
            let pulse = 0.72 + 0.28 * (time * 16.0).sin().abs();
            let c_ground = Vec3::new(tg.center.x, gy, tg.center.z);
            push_ground_ring(
                &mut self.scratch_padd_v,
                &mut self.scratch_padd_i,
                c_ground,
                (tg.radius - 0.24).max(0.1),
                tg.radius,
                24,
                [tg.color[0], tg.color[1], tg.color[2], 0.92 * pulse],
            );
            let fill_r = (tg.radius * prog).max(0.15);
            push_ground_ring(
                &mut self.scratch_pa_v,
                &mut self.scratch_pa_i,
                c_ground + Vec3::new(0.0, 0.02, 0.0),
                0.02,
                fill_r,
                20,
                [
                    tg.color[0],
                    tg.color[1] * 0.65,
                    tg.color[2] * 0.45,
                    0.22 + 0.36 * prog,
                ],
            );
        }

        // 3D Ground Loot Beams (vertical colored light pillars matching item rarity).
        for gl in &world.ground_loot {
            if gl.pos.distance(cam_eye) > 34.0 {
                continue;
            }
            let gy = world
                .collision
                .sample_ground_y_near(gl.pos.x, gl.pos.z, gl.pos.y)
                + 0.06;
            let base = Vec3::new(gl.pos.x, gy, gl.pos.z);
            let (height, width, alpha, ring_r) = match gl.item.as_ref().map(|it| it.rarity) {
                Some(Rarity::Set) => (4.8, 0.38, 0.96, 0.66),
                Some(Rarity::Unique) => (4.6, 0.36, 0.95, 0.62),
                Some(Rarity::Rare) => (3.6, 0.28, 0.85, 0.48),
                Some(Rarity::Magic) => (2.5, 0.22, 0.72, 0.36),
                Some(Rarity::Normal) => (1.35, 0.14, 0.44, 0.24),
                None => (0.95, 0.14, 0.50, 0.22),
            };
            let pulse = 0.84 + 0.16 * (time * 4.5 + gl.age * 2.0).sin();
            push_vertical_beam(
                &mut self.scratch_padd_v,
                &mut self.scratch_padd_i,
                base,
                cam_r,
                width,
                height,
                [gl.color[0], gl.color[1], gl.color[2], alpha * pulse],
                [gl.color[0], gl.color[1], gl.color[2], 0.0],
            );
            push_ground_ring(
                &mut self.scratch_padd_v,
                &mut self.scratch_padd_i,
                base + Vec3::new(0.0, 0.02, 0.0),
                ring_r * 0.45,
                ring_r,
                14,
                [gl.color[0], gl.color[1], gl.color[2], alpha * 0.75 * pulse],
            );
        }

        // 3D Bidirectional Town Portal Vortex (shimmering azure-cyan arcane pillar + ground runes).
        if let Some(ref tp) = world.town_portal {
            let gy = world
                .collision
                .sample_ground_y_near(tp.pos.x, tp.pos.z, tp.pos.y)
                + 0.08;
            let base = Vec3::new(tp.pos.x, gy, tp.pos.z);
            let pulse = 0.82 + 0.18 * (time * 5.2).sin();
            push_vertical_beam(
                &mut self.scratch_padd_v,
                &mut self.scratch_padd_i,
                base,
                cam_r,
                0.78,
                3.4,
                [0.24, 0.76, 1.0, 0.92 * pulse],
                [0.42, 0.92, 1.0, 0.06],
            );
            push_vertical_beam(
                &mut self.scratch_padd_v,
                &mut self.scratch_padd_i,
                base,
                cam_r,
                0.38,
                3.0,
                [0.86, 0.98, 1.0, 0.95],
                [0.30, 0.84, 1.0, 0.0],
            );
            push_ground_ring(
                &mut self.scratch_padd_v,
                &mut self.scratch_padd_i,
                base + Vec3::new(0.0, 0.03, 0.0),
                0.85,
                1.28,
                20,
                [0.28, 0.80, 1.0, 0.85 * pulse],
            );
        }

        // P5: Persistent Ground Hazards (Blazing Pillar, Thunder Locus, Firestorm, Permafrost, Pacts).
        for hz in &world.hazards {
            let gy = world
                .collision
                .sample_ground_y_near(hz.pos.x, hz.pos.z, hz.pos.y)
                + 0.09;
            let c_ground = Vec3::new(hz.pos.x, gy, hz.pos.z);
            let pulse = 0.78 + 0.22 * (time * 9.0).sin().abs();
            push_ground_ring(
                &mut self.scratch_padd_v,
                &mut self.scratch_padd_i,
                c_ground,
                (hz.radius - 0.22).max(0.2),
                hz.radius,
                22,
                [hz.color[0], hz.color[1], hz.color[2], 0.85 * pulse],
            );
            push_ground_ring(
                &mut self.scratch_pa_v,
                &mut self.scratch_pa_i,
                c_ground + Vec3::new(0.0, 0.02, 0.0),
                0.05,
                hz.radius * 0.92,
                18,
                [hz.color[0], hz.color[1], hz.color[2], 0.20 * pulse],
            );
            push_vertical_beam(
                &mut self.scratch_padd_v,
                &mut self.scratch_padd_i,
                c_ground,
                cam_r,
                0.45,
                2.8,
                [hz.color[0], hz.color[1], hz.color[2], 0.75 * pulse],
                [hz.color[0], hz.color[1], hz.color[2], 0.0],
            );
        }

        // P5: Environmental Dungeon Traps (amber warning ring -> vivid firing danger burst).
        for tr in &world.logic.traps {
            if !tr.enabled || tr.pos.distance(cam_eye) > 32.0 {
                continue;
            }
            let gy = world
                .collision
                .sample_ground_y_near(tr.pos.x, tr.pos.z, tr.pos.y)
                + 0.08;
            let base = Vec3::new(tr.pos.x, gy, tr.pos.z);
            let firing = tr.is_firing();
            let warning = tr.is_warning();
            let col = match tr.element {
                1 => [1.0, 0.42, 0.12, 1.0],
                4 => [0.32, 0.94, 0.34, 1.0],
                _ => [0.95, 0.26, 0.24, 1.0],
            };
            let alpha = if firing {
                0.92
            } else if warning {
                0.55 + 0.30 * (time * 18.0).sin().abs()
            } else {
                0.22
            };
            push_ground_ring(
                &mut self.scratch_padd_v,
                &mut self.scratch_padd_i,
                base,
                (tr.radius - 0.18).max(0.2),
                tr.radius,
                18,
                [col[0], col[1], col[2], alpha],
            );
            if firing {
                push_vertical_beam(
                    &mut self.scratch_padd_v,
                    &mut self.scratch_padd_i,
                    base,
                    cam_r,
                    tr.radius * 0.45,
                    2.1,
                    [col[0], col[1], col[2], 0.86],
                    [col[0], col[1], col[2], 0.0],
                );
            }
        }

        // P5: Unbroken Destructible Crates/Barrels subtle glint markers.
        for dp in &world.logic.destructibles {
            if dp.broken || dp.pos.distance(cam_eye) > 28.0 {
                continue;
            }
            let gy = world
                .collision
                .sample_ground_y_near(dp.pos.x, dp.pos.z, dp.pos.y)
                + 0.07;
            let base = Vec3::new(dp.pos.x, gy, dp.pos.z);
            let glint = 0.65 + 0.35 * (time * 3.4 + dp.id as f32).sin();
            push_ground_ring(
                &mut self.scratch_padd_v,
                &mut self.scratch_padd_i,
                base,
                0.42,
                0.68,
                12,
                [0.92, 0.68, 0.28, 0.46 * glint],
            );
            push_vertical_beam(
                &mut self.scratch_padd_v,
                &mut self.scratch_padd_i,
                base,
                cam_r,
                0.24,
                0.95,
                [0.95, 0.72, 0.32, 0.58 * glint],
                [0.95, 0.72, 0.32, 0.0],
            );
        }

        // P5: Phase Beast Portals (violet rift) & Fishing Holes (aqua ripple).
        for it in &world.scene.interactables {
            if it.used || it.position.distance(cam_eye) > 34.0 {
                continue;
            }
            if it.action.eq_ignore_ascii_case("PhasePortal") {
                let gy = world
                    .collision
                    .sample_ground_y_near(it.position.x, it.position.z, it.position.y)
                    + 0.08;
                let base = Vec3::new(it.position.x, gy, it.position.z);
                let pulse = 0.8 + 0.2 * (time * 6.0).sin();
                push_vertical_beam(
                    &mut self.scratch_padd_v,
                    &mut self.scratch_padd_i,
                    base,
                    cam_r,
                    0.75,
                    3.6,
                    [0.74, 0.28, 1.0, 0.92 * pulse],
                    [0.42, 0.16, 0.95, 0.0],
                );
                push_ground_ring(
                    &mut self.scratch_padd_v,
                    &mut self.scratch_padd_i,
                    base + Vec3::new(0.0, 0.02, 0.0),
                    0.75,
                    1.25,
                    18,
                    [0.82, 0.38, 1.0, 0.86 * pulse],
                );
            } else if it.action.eq_ignore_ascii_case("Fish") {
                let gy = world
                    .collision
                    .sample_ground_y_near(it.position.x, it.position.z, it.position.y)
                    + 0.06;
                let base = Vec3::new(it.position.x, gy, it.position.z);
                let ripple = (time * 1.1).fract();
                push_ground_ring(
                    &mut self.scratch_padd_v,
                    &mut self.scratch_padd_i,
                    base,
                    0.35 + ripple * 0.85,
                    0.50 + ripple * 0.95,
                    18,
                    [0.32, 0.84, 1.0, (1.0 - ripple) * 0.85],
                );
                push_ground_ring(
                    &mut self.scratch_padd_v,
                    &mut self.scratch_padd_i,
                    base + Vec3::new(0.0, 0.02, 0.0),
                    0.22,
                    0.45,
                    14,
                    [0.52, 0.92, 1.0, 0.62],
                );
            }
        }

        // P5: Projectile Luminous Trails + Smart Target Lock Ring & Melee Slash Arc!
        for pr in &world.projectiles {
            let speed = pr.vel.length();
            if speed > 0.5 {
                let tail = pr.pos - (pr.vel / speed) * 0.85;
                push_vertical_beam(
                    &mut self.scratch_padd_v,
                    &mut self.scratch_padd_i,
                    tail - Vec3::new(0.0, 0.18, 0.0),
                    cam_r,
                    pr.radius * 0.75,
                    0.42,
                    [pr.color[0], pr.color[1], pr.color[2], 0.65],
                    [pr.color[0], pr.color[1], pr.color[2], 0.0],
                );
            }
        }
        if !world.showcase_mode {
            if let Some(p) = world.player().filter(|p| p.is_alive()) {
                let ppos = p.transform.position;
                let pfwd = p.forward_xz();
                // Melee attack slash arc flash when swinging.
                if p.state == openrunic_world::EntityState::Attack && p.attack_timer < 0.28 {
                    let slash_pos = ppos + pfwd * 1.35 + Vec3::new(0.0, 0.12, 0.0);
                    let gy = world
                        .collision
                        .sample_ground_y_near(slash_pos.x, slash_pos.z, ppos.y)
                        + 0.14;
                    let fade = (1.0 - p.attack_timer / 0.28).clamp(0.0, 1.0);
                    let col = if world.combo_step == 2 || world.skills.is_frenzied() {
                        [1.0, 0.52, 0.18, 0.82 * fade]
                    } else {
                        [0.98, 0.88, 0.56, 0.68 * fade]
                    };
                    push_ground_ring(
                        &mut self.scratch_padd_v,
                        &mut self.scratch_padd_i,
                        Vec3::new(slash_pos.x, gy, slash_pos.z),
                        0.55,
                        1.45,
                        14,
                        col,
                    );
                }
                // Smart Target Lock Ring under nearest hostile monster within 9.5m.
                let locked = world
                    .entities
                    .iter()
                    .filter(|e| {
                        e.kind == openrunic_world::EntityKind::Monster
                            && e.faction == openrunic_world::Faction::Hostile
                            && e.is_alive()
                    })
                    .filter_map(|e| {
                        let d = e.transform.position.distance(ppos);
                        if d <= 9.5 {
                            let dir = (e.transform.position - ppos).normalize_or_zero();
                            let align = (dir.x * pfwd.x + dir.z * pfwd.z).max(-0.2);
                            let score = d - align * 2.4;
                            Some((score, e.transform.position, e.radius, e.tier))
                        } else {
                            None
                        }
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((_, tpos, trad, tier)) = locked {
                    let gy = world
                        .collision
                        .sample_ground_y_near(tpos.x, tpos.z, tpos.y)
                        + 0.08;
                    let r_in = (trad + 0.18).max(0.55);
                    let pulse = 0.78 + 0.22 * (time * 7.0).sin();
                    let col = match tier {
                        openrunic_world::MonsterTier::Boss => [1.0, 0.28, 0.20, 0.92 * pulse],
                        openrunic_world::MonsterTier::Champion => [1.0, 0.72, 0.22, 0.88 * pulse],
                        openrunic_world::MonsterTier::Normal => [0.98, 0.36, 0.28, 0.72 * pulse],
                    };
                    push_ground_ring(
                        &mut self.scratch_padd_v,
                        &mut self.scratch_padd_i,
                        Vec3::new(tpos.x, gy, tpos.z),
                        r_in,
                        r_in + 0.16,
                        18,
                        col,
                    );
                }
            }
        }
        if !self.scratch_pa_v.is_empty() {
            Self::upload_stream(
                gpu,
                &mut self.part_alpha_vbo,
                slice_as_bytes(&self.scratch_pa_v),
            )?;
            Self::upload_stream(
                gpu,
                &mut self.part_alpha_ibo,
                slice_as_bytes(&self.scratch_pa_i),
            )?;
        }
        if !self.scratch_padd_v.is_empty() {
            Self::upload_stream(
                gpu,
                &mut self.part_add_vbo,
                slice_as_bytes(&self.scratch_padd_v),
            )?;
            Self::upload_stream(
                gpu,
                &mut self.part_add_ibo,
                slice_as_bytes(&self.scratch_padd_i),
            )?;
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
        // Sort shadow casters (opaque first, then alpha-test by texture) to minimize pipeline churn.
        self.scratch_shadow_draws
            .sort_unstable_by_key(|d| (d.alpha_test, d.tex.raw(), d.vbo.raw()));
        // Sort by (bucket, coarse front-to-back distance, cull, texture, vbo) for Early-Z + low churn.
        self.scratch_draws.sort_unstable_by_key(|d| {
            (
                d.key.bucket as u8,
                d.dist_bucket,
                d.key.cull as u8,
                d.tex.raw(),
                d.vbo.raw(),
            )
        });
        let (mut opaque_tris, mut alpha_test_tris, mut alpha_blend_tris) = (0usize, 0usize, 0usize);
        for d in &self.scratch_draws {
            let t = d.index_count as usize / 3;
            match d.key.bucket {
                MaterialBucket::Opaque => opaque_tris += t,
                MaterialBucket::AlphaTest => alpha_test_tris += t,
                MaterialBucket::Modulate
                | MaterialBucket::AlphaBlend
                | MaterialBucket::Additive => alpha_blend_tris += t,
            }
        }
        let prep_ms = t_prep.elapsed().as_secs_f32() * 1000.0;
        let t_pass = Instant::now();

        let mut stats = FrameStats {
            backend_tag: self.backend_tag,
            fps,
            draw_calls,
            triangles,
            vram_bytes: self.vram_bytes,
            prep_ms,
            pass_ms: 0.0,
            culled_batches,
            opaque_tris,
            alpha_test_tris,
            alpha_blend_tris,
        };

        // Build HUD / UI overlays & upload dirty font-atlas rows BEFORE begin_pass!
        let draw_overlay = show_hud || ui.is_some();
        if draw_overlay {
            self.font_atlas.begin_frame();
            build_ui_frame(
                &mut self.hud_batch,
                &mut self.font_atlas,
                w as f32,
                h as f32,
                &vp,
                cam_eye,
                world,
                &stats,
                ui,
            );
            upload_font_atlas_dirty(gpu, &mut self.font_atlas, self.font_tex);
            if !self.hud_batch.vertices.is_empty() {
                Self::upload_stream(
                    gpu,
                    &mut self.hud_vbo,
                    slice_as_bytes(&self.hud_batch.vertices),
                )?;
                Self::upload_stream(
                    gpu,
                    &mut self.hud_ibo,
                    slice_as_bytes(&self.hud_batch.indices),
                )?;
            }
        }
        let hud_u = HudUniforms {
            screen: [w as f32, h as f32, 0.0, 0.0],
        };

        // 3. Submit directional sun shadow pass (every frame on desktop, 2-frame cadence on handheld).
        if render_shadow_this_frame {
            let mut pass = gpu.begin_pass(
                Some(self.shadow_rt),
                PassAction::clear([1.0, 1.0, 1.0, 1.0]),
            );
            pass.set_viewport(0, 0, self.shadow_res as i32, self.shadow_res as i32);
            pass.set_scissor(0, 0, self.shadow_res as i32, self.shadow_res as i32);
            self.record_shadow_pass(&mut pass, &shadow_vp_u);
        }
        let shadow_tex = gpu.render_target_texture(self.shadow_rt);

        let scale = self.cfg.render_scale.clamp(0.5, 1.0);
        let clear_col = [env.fog_color[0], env.fog_color[1], env.fog_color[2], 1.0];

        let draw_sky =
            !self.handheld || world.camera.free_cam || world.camera.pitch < 30.0f32.to_radians();
        if scale < 0.995 {
            let sw = ((w as f32) * scale).round().max(1.0) as u32;
            let sh = ((h as f32) * scale).round().max(1.0) as u32;
            let srt = Self::ensure_rt(&mut self.scene_rt, gpu, sw, sh, "scene_scaled_rt")?;
            {
                let mut pass = gpu.begin_pass(Some(srt), PassAction::clear(clear_col));
                pass.set_viewport(0, 0, sw as i32, sh as i32);
                pass.set_scissor(0, 0, sw as i32, sh as i32);
                self.record_scene_pass(&mut pass, draw_sky, &sky_u, &frame_u, &vp_u, shadow_tex);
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
                if draw_overlay {
                    self.record_hud(&mut pass, &hud_u);
                }
            }
        } else {
            let mut pass = gpu.begin_pass(target, PassAction::clear(clear_col));
            pass.set_viewport(0, 0, w as i32, h as i32);
            pass.set_scissor(0, 0, w as i32, h as i32);
            self.record_scene_pass(&mut pass, draw_sky, &sky_u, &frame_u, &vp_u, shadow_tex);
            if draw_overlay {
                self.record_hud(&mut pass, &hud_u);
            }
        }

        stats.pass_ms = t_pass.elapsed().as_secs_f32() * 1000.0;
        Ok(stats)
    }

    fn record_shadow_pass(&self, pass: &mut Pass<'_>, shadow_vp_u: &ViewProjUniforms) {
        let mut active_pipe: Option<PipelineId> = None;
        for d in &self.scratch_shadow_draws {
            let pid = if d.alpha_test {
                self.pipe_shadow_map_alpha
            } else {
                self.pipe_shadow_map_opaque
            };
            if active_pipe != Some(pid) {
                pass.set_pipeline(pid);
                pass.set_uniform(0, shadow_vp_u);
                active_pipe = Some(pid);
            }
            pass.set_uniform(1, &d.uniform);
            let tex = if d.alpha_test { d.tex } else { self.white_tex };
            pass.set_bindings(&Bindings {
                vertex_buffers: &[d.vbo],
                index_buffer: Some((d.ibo, d.index_type, 0)),
                textures: &[tex],
                ..Default::default()
            });
            pass.draw_indexed(0, d.index_count, 1);
        }
    }

    fn record_scene_pass(
        &self,
        pass: &mut Pass<'_>,
        draw_sky: bool,
        sky_u: &SkyUniforms,
        frame_u: &WorldFrameUniforms,
        vp_u: &ViewProjUniforms,
        shadow_tex: TextureId,
    ) {
        // Sky backdrop (skipped on steep isometric handheld views where `clear_col == fog_color`).
        if draw_sky {
            pass.set_pipeline(self.pipe_sky);
            pass.set_uniform(0, sky_u);
            pass.draw(0, 3, 1);
        }

        // `scratch_draws` is sorted by `MaterialBucket as u8`:
        // 0=Opaque, 1=AlphaTest, 2=Modulate, 3=AlphaBlend, 4=Additive.
        let split = self
            .scratch_draws
            .partition_point(|d| (d.key.bucket as u8) <= (MaterialBucket::AlphaTest as u8));

        // Opaque & alpha-test world geometry
        self.draw_sorted_slice(pass, &self.scratch_draws[..split], frame_u, shadow_tex);

        // Projected blob shadows
        if !self.scratch_shadow_i.is_empty() {
            pass.set_pipeline(self.pipe_shadow);
            pass.set_uniform(0, vp_u);
            pass.set_bindings(&Bindings {
                vertex_buffers: &[self.shadow_vbo.id],
                index_buffer: Some((self.shadow_ibo.id, IndexType::U32, 0)),
                ..Default::default()
            });
            pass.draw_indexed(0, self.scratch_shadow_i.len() as u32, 1);
        }

        // Multiplicative decals (e.g. baked shadow meshes), alpha-blend & additive world geometry
        self.draw_sorted_slice(pass, &self.scratch_draws[split..], frame_u, shadow_tex);

        // Particles (alpha, then additive)
        if !self.scratch_pa_i.is_empty() {
            pass.set_pipeline(self.pipe_part_alpha);
            pass.set_uniform(0, vp_u);
            pass.set_bindings(&Bindings {
                vertex_buffers: &[self.part_alpha_vbo.id],
                index_buffer: Some((self.part_alpha_ibo.id, IndexType::U32, 0)),
                textures: &[self.particle_tex],
                ..Default::default()
            });
            pass.draw_indexed(0, self.scratch_pa_i.len() as u32, 1);
        }
        if !self.scratch_padd_i.is_empty() {
            pass.set_pipeline(self.pipe_part_add);
            pass.set_uniform(0, vp_u);
            pass.set_bindings(&Bindings {
                vertex_buffers: &[self.part_add_vbo.id],
                index_buffer: Some((self.part_add_ibo.id, IndexType::U32, 0)),
                textures: &[self.particle_tex],
                ..Default::default()
            });
            pass.draw_indexed(0, self.scratch_padd_i.len() as u32, 1);
        }
    }

    fn draw_sorted_slice(
        &self,
        pass: &mut Pass<'_>,
        draws: &[PreparedDraw],
        frame_u: &WorldFrameUniforms,
        shadow_tex: TextureId,
    ) {
        let mut active_pipe: Option<PipelineId> = None;
        for d in draws {
            let pid = self.world_pipes[&d.key];
            if active_pipe != Some(pid) {
                pass.set_pipeline(pid);
                pass.set_uniform(0, frame_u);
                active_pipe = Some(pid);
            }
            pass.set_uniform(1, &d.uniform);
            let texs_both = [d.tex, shadow_tex];
            let texs_one = [d.tex];
            let textures: &[TextureId] = if self.handheld && d.key.bucket != MaterialBucket::Opaque
            {
                &texs_one
            } else {
                &texs_both
            };
            pass.set_bindings(&Bindings {
                vertex_buffers: &[d.vbo],
                index_buffer: Some((d.ibo, d.index_type, 0)),
                textures,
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
        if self.hud_batch.spans.is_empty() {
            pass.set_bindings(&Bindings {
                vertex_buffers: &[self.hud_vbo.id],
                index_buffer: Some((self.hud_ibo.id, IndexType::U32, 0)),
                textures: &[self.font_tex],
                ..Default::default()
            });
            pass.draw_indexed(0, self.hud_batch.indices.len() as u32, 1);
            return;
        }
        for span in &self.hud_batch.spans {
            if span.index_count == 0 {
                continue;
            }
            let tex = span.tex.unwrap_or(self.font_tex);
            pass.set_bindings(&Bindings {
                vertex_buffers: &[self.hud_vbo.id],
                index_buffer: Some((self.hud_ibo.id, IndexType::U32, 0)),
                textures: &[tex],
                ..Default::default()
            });
            pass.draw_indexed(span.index_start, span.index_count, 1);
        }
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
        self.render_to_ppm_with_ui(
            gpu, width, height, world, vfs, pack, fps, show_hud, None, out_path,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_to_ppm_with_ui<P: AsRef<Path>>(
        &mut self,
        gpu: &mut GfxDevice,
        width: u32,
        height: u32,
        world: &GameWorld,
        vfs: Option<&Vfs>,
        pack: Option<&PackedDataset>,
        fps: f32,
        show_hud: bool,
        ui: Option<&UiOverlay<'_>>,
        out_path: P,
    ) -> Result<FrameStats, String> {
        let rt = Self::ensure_rt(
            &mut self.offscreen_rt,
            gpu,
            width,
            height,
            "offscreen_ppm_rt",
        )?;
        let stats = self.render_to_target_with_ui(
            gpu,
            Some(rt),
            width,
            height,
            world,
            vfs,
            pack,
            fps,
            show_hud,
            ui,
        )?;
        gpu.commit();
        gpu.save_target_ppm(rt, width, height, out_path)?;
        Ok(stats)
    }

    pub fn destroy(self, gpu: &mut GfxDevice) {
        for (_, (id, _, _, _)) in self.ui_textures {
            gpu.destroy_texture(id);
        }
        for (_, t) in self.textures {
            gpu.destroy_texture(t.id);
        }
        for (_, m) in self.static_meshes {
            gpu.destroy_buffer(m.vbo);
            gpu.destroy_buffer(m.ibo);
        }
        for (_, slots) in self.entity_meshes {
            for m in slots.into_iter().flatten() {
                gpu.destroy_buffer(m.vbo);
                gpu.destroy_buffer(m.ibo);
            }
        }
        for (_, m) in self.skinned_meshes {
            gpu.destroy_buffer(m.vbo);
            gpu.destroy_buffer(m.ibo);
        }
        for b in [
            self.shadow_vbo.id,
            self.shadow_ibo.id,
            self.part_alpha_vbo.id,
            self.part_alpha_ibo.id,
            self.part_add_vbo.id,
            self.part_add_ibo.id,
            self.hud_vbo.id,
            self.hud_ibo.id,
        ] {
            gpu.destroy_buffer(b);
        }
        gpu.destroy_render_target(self.shadow_rt);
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
            self.pipe_shadow_map_opaque,
            self.pipe_shadow_map_alpha,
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

fn apply_entity_status_fx(ent: &Entity, time: f32, uniform: &mut WorldDrawUniforms) {
    if !ent.is_alive() {
        return;
    }
    let pulse = 0.55 + 0.45 * (time * 9.0).sin().abs();
    for b in &ent.buffs {
        match b.kind {
            BuffKind::Burn => {
                uniform.tint[0] *= 1.24;
                uniform.tint[1] *= 0.78;
                uniform.tint[2] *= 0.56;
                uniform.emissive[0] += 0.34 * pulse;
                uniform.emissive[1] += 0.12 * pulse;
            }
            BuffKind::Freeze => {
                uniform.tint[0] *= 0.64;
                uniform.tint[1] *= 0.90;
                uniform.tint[2] *= 1.32;
                uniform.emissive[1] += 0.14;
                uniform.emissive[2] += 0.28;
            }
            BuffKind::Shock => {
                uniform.emissive[0] += 0.16 * pulse;
                uniform.emissive[1] += 0.26 * pulse;
                uniform.emissive[2] += 0.42 * pulse;
            }
            BuffKind::Poison => {
                uniform.tint[0] *= 0.70;
                uniform.tint[1] *= 1.24;
                uniform.tint[2] *= 0.66;
                uniform.emissive[1] += 0.20 * pulse;
            }
            _ => {}
        }
    }
    if ent.boss_phase >= 1 {
        let rage = 0.45 + 0.55 * (time * 7.5).sin().abs();
        uniform.emissive[0] += 0.36 * rage;
        uniform.emissive[1] += 0.08 * rage;
        uniform.emissive[2] += 0.05 * rage;
    }
}

fn push_ground_ring(
    vv: &mut Vec<QuadVertex>,
    vi: &mut Vec<u32>,
    center: Vec3,
    r_inner: f32,
    r_outer: f32,
    segs: usize,
    col: [f32; 4],
) {
    let segs = segs.max(6);
    for i in 0..segs {
        let a0 = (i as f32 / segs as f32) * std::f32::consts::TAU;
        let a1 = ((i + 1) as f32 / segs as f32) * std::f32::consts::TAU;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let p0 = [center.x + c0 * r_inner, center.y, center.z + s0 * r_inner];
        let p1 = [center.x + c0 * r_outer, center.y, center.z + s0 * r_outer];
        let p2 = [center.x + c1 * r_outer, center.y, center.z + s1 * r_outer];
        let p3 = [center.x + c1 * r_inner, center.y, center.z + s1 * r_inner];
        let b = vv.len() as u32;
        vv.push(QuadVertex {
            pos: p0,
            uv: [0.5, 0.5],
            color: col,
        });
        vv.push(QuadVertex {
            pos: p1,
            uv: [0.5, 0.5],
            color: col,
        });
        vv.push(QuadVertex {
            pos: p2,
            uv: [0.5, 0.5],
            color: col,
        });
        vv.push(QuadVertex {
            pos: p3,
            uv: [0.5, 0.5],
            color: col,
        });
        vi.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
}

#[allow(clippy::too_many_arguments)]
fn push_vertical_beam(
    vv: &mut Vec<QuadVertex>,
    vi: &mut Vec<u32>,
    base: Vec3,
    cam_r: Vec3,
    half_w: f32,
    height: f32,
    col_bot: [f32; 4],
    col_top: [f32; 4],
) {
    let right = Vec3::new(cam_r.x, 0.0, cam_r.z).normalize_or(Vec3::X) * half_w;
    let p0 = base - right;
    let p1 = base + right;
    let p2 = base + right + Vec3::new(0.0, height, 0.0);
    let p3 = base - right + Vec3::new(0.0, height, 0.0);
    let b = vv.len() as u32;
    vv.push(QuadVertex {
        pos: p0.to_array(),
        uv: [0.5, 0.5],
        color: col_bot,
    });
    vv.push(QuadVertex {
        pos: p1.to_array(),
        uv: [0.5, 0.5],
        color: col_bot,
    });
    vv.push(QuadVertex {
        pos: p2.to_array(),
        uv: [0.5, 0.5],
        color: col_top,
    });
    vv.push(QuadVertex {
        pos: p3.to_array(),
        uv: [0.5, 0.5],
        color: col_top,
    });
    vi.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
}

/// Build a texel-snapped directional sun orthographic view-projection matrix (`z ∈ [0, 1]`).
fn compute_sun_light_vp(
    sun_dir: Vec3,
    focus: Vec3,
    half_ext: f32,
    shadow_res: u32,
    handheld: bool,
) -> Mat4 {
    let mut ldir = sun_dir.normalize_or(Vec3::new(0.45, 0.78, 0.42).normalize_or(Vec3::Y));
    if ldir.y < 0.34 {
        ldir = Vec3::new(ldir.x, 0.56, ldir.z).normalize_or(Vec3::Y);
    }
    let up_hint = if ldir.y.abs() > 0.96 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let (cam_dist, far_plane) = if handheld { (24.0, 52.0) } else { (42.0, 90.0) };
    let view = Mat4::look_at_rh(focus + ldir * cam_dist, focus, up_hint);
    let texel = (half_ext * 2.0) / (shadow_res.max(1) as f32);
    let origin_ls = view.transform_point(Vec3::ZERO);
    let snap_x = (origin_ls.x / texel).round() * texel - origin_ls.x;
    let snap_y = (origin_ls.y / texel).round() * texel - origin_ls.y;
    let mut proj =
        Mat4::orthographic_rh_zo(-half_ext, half_ext, -half_ext, half_ext, 1.0, far_plane);
    proj.cols[3][0] += snap_x / half_ext;
    proj.cols[3][1] += snap_y / half_ext;
    proj.mul_mat4(&view)
}

/// Alpha-composite a wardrobe overlay PNG/DDS over a base skin texture (`body.png`).
fn composite_vfs_textures(
    vfs: &Vfs,
    base_path: &str,
    overlay_path: &str,
    max_dim: u32,
) -> Option<DecodedTexture> {
    let base_res = vfs.resolve(base_path)?;
    let base_raw = vfs.read(&base_res).ok()?;
    let mut base = texture::decode_texture(&base_raw, &base_res, max_dim).ok()?;
    if let Some(ov_res) = vfs.resolve(overlay_path) {
        if let Ok(ov_raw) = vfs.read(&ov_res) {
            if let Ok(ov) = texture::decode_texture(&ov_raw, &ov_res, max_dim) {
                let bw = base.width.max(1);
                let bh = base.height.max(1);
                let ow = ov.width.max(1);
                let oh = ov.height.max(1);
                for y in 0..bh {
                    let oy = (y * oh / bh).min(oh - 1);
                    for x in 0..bw {
                        let ox = (x * ow / bw).min(ow - 1);
                        let bi = ((y * bw + x) * 4) as usize;
                        let oi = ((oy * ow + ox) * 4) as usize;
                        let a = ov.rgba[oi + 3] as u32;
                        if a == 0 {
                            continue;
                        }
                        let inv = 255 - a;
                        base.rgba[bi] =
                            ((base.rgba[bi] as u32 * inv + ov.rgba[oi] as u32 * a + 127) / 255)
                                as u8;
                        base.rgba[bi + 1] =
                            ((base.rgba[bi + 1] as u32 * inv + ov.rgba[oi + 1] as u32 * a + 127)
                                / 255) as u8;
                        base.rgba[bi + 2] =
                            ((base.rgba[bi + 2] as u32 * inv + ov.rgba[oi + 2] as u32 * a + 127)
                                / 255) as u8;
                        base.rgba[bi + 3] = 255;
                    }
                }
            }
        }
    }
    base.has_alpha = false;
    Some(base)
}

/// Keep characters, armor, weapons, bosses, NPCs, pets, and UI in crisp 32-bit `Rgba8`
/// instead of `Rgb565` compaction so faces and painted gear never suffer 5-6-5 color banding.
fn is_crisp_rgba8_texture(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.contains("/models/pcs/")
        || p.contains("/wardrobe/")
        || p.contains("/models/bosses/")
        || p.contains("/models/pets/")
        || p.contains("/models/weapons/")
        || p.contains("/models/npcs/")
        || p.contains("/ui/")
}

/// Slab test checking whether line segment `a..=b` passes through `aabb` inflated by `pad`.
fn segment_intersects_aabb_expanded(a: Vec3, b: Vec3, aabb: &Aabb, pad: f32) -> bool {
    let dir = b - a;
    let mut tmin = 0.0f32;
    let mut tmax = 0.96f32;
    for (o, d, lo, hi) in [
        (a.x, dir.x, aabb.min.x - pad, aabb.max.x + pad),
        (a.y, dir.y, aabb.min.y - pad, aabb.max.y + pad),
        (a.z, dir.z, aabb.min.z - pad, aabb.max.z + pad),
    ] {
        if d.abs() < 1e-6 {
            if o < lo || o > hi {
                return false;
            }
        } else {
            let inv = 1.0 / d;
            let mut t0 = (lo - o) * inv;
            let mut t1 = (hi - o) * inv;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            tmin = tmin.max(t0);
            tmax = tmax.min(t1);
            if tmin > tmax {
                return false;
            }
        }
    }
    true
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

fn pack_world_verts(src: &[OgreVertex], use_vcol: bool, dst: &mut Vec<WorldVertex>) {
    dst.clear();
    dst.reserve(src.len());
    for v in src {
        dst.push(WorldVertex {
            pos: v.pos,
            normal: v.normal,
            uv: v.uv,
            color: if use_vcol { v.color } else { [255; 4] },
        });
    }
}

fn peek_image_dims(raw: &[u8]) -> (u32, u32) {
    // DDS: magic "DDS ", header height @ 12, width @ 16 (little-endian).
    if raw.len() >= 20 && &raw[0..4] == b"DDS " {
        let h = u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]);
        let w = u32::from_le_bytes([raw[16], raw[17], raw[18], raw[19]]);
        return (w, h);
    }
    // PNG: 8-byte sig + IHDR len/type (8 bytes) + width @ 16, height @ 20 (big-endian).
    if raw.len() >= 24 && &raw[0..8] == b"\x89PNG\r\n\x1a\n" {
        let w = u32::from_be_bytes([raw[16], raw[17], raw[18], raw[19]]);
        let h = u32::from_be_bytes([raw[20], raw[21], raw[22], raw[23]]);
        return (w, h);
    }
    (0, 0)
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
