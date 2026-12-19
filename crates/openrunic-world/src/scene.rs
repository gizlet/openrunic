//! Static world geometry batching, lighting, environment state, and spawn/warp records.

use std::collections::HashMap;

use openrunic_formats::layout::{LayoutObjectKind, LayoutScene, TimeOfDayEntry};
use openrunic_formats::levelset::RoomPieceCatalog;
use openrunic_formats::math::{Aabb, Mat4, Transform, Vec3};
use openrunic_formats::ogre_material::{AddressMode, BlendMode, CullHardware, OgreMaterial};
use openrunic_formats::ogre_mesh::{OgreMesh, OgreVertex};

pub const CHUNK_SIZE: f32 = 24.0;

#[derive(Clone, Debug)]
pub struct SceneMaterial {
    pub name: String,
    pub texture: Option<String>,
    pub texture_dir: Option<String>,
    pub blend: BlendMode,
    pub alpha_rejection: f32,
    pub cull: CullHardware,
    pub depth_write: bool,
    pub depth_check: bool,
    pub unlit: bool,
    pub diffuse: [f32; 4],
    pub specular: [f32; 3],
    pub shininess: f32,
    pub emissive: [f32; 3],
    pub emissive_modulates_albedo: bool,
    pub rim_strength: f32,
    pub scroll_anim: [f32; 2],
    pub address_u: AddressMode,
    pub address_v: AddressMode,
    /// Whether per-vertex RGBA should multiply albedo/alpha (`true` for procedural/unlit/vertexcolour).
    pub vertex_colour: bool,
}

impl Default for SceneMaterial {
    fn default() -> Self {
        Self {
            name: "default".into(),
            texture: None,
            texture_dir: None,
            blend: BlendMode::Opaque,
            alpha_rejection: 0.0,
            cull: CullHardware::Clockwise,
            depth_write: true,
            depth_check: true,
            unlit: false,
            diffuse: [1.0; 4],
            specular: [0.0; 3],
            shininess: 0.0,
            emissive: [0.0; 3],
            emissive_modulates_albedo: false,
            rim_strength: 0.0,
            scroll_anim: [0.0; 2],
            address_u: AddressMode::Wrap,
            address_v: AddressMode::Wrap,
            vertex_colour: true,
        }
    }
}

impl From<&OgreMaterial> for SceneMaterial {
    fn from(m: &OgreMaterial) -> Self {
        let p = &m.pass;
        // 3ds Max / OgreMax writes `diffuse 0.588 0.588 0.588` as its default neutral tint.
        // Keep additive light overlays subdued (their stacked passes blow out to white at 1.0).
        let mut diffuse = p.diffuse;
        let mut emissive = p.emissive;
        let is_max_gray = (diffuse[0] - diffuse[1]).abs() < 0.02
            && (diffuse[1] - diffuse[2]).abs() < 0.02
            && (0.50..=0.66).contains(&diffuse[0]);
        if is_max_gray && p.blend != BlendMode::Additive {
            diffuse[0] = 1.0;
            diffuse[1] = 1.0;
            diffuse[2] = 1.0;
        }
        if p.blend == BlendMode::Additive && !p.depth_check && !p.lighting {
            diffuse[0] *= 0.42;
            diffuse[1] *= 0.42;
            diffuse[2] *= 0.42;
        }
        // Multi-unit scrolling fog blankets (`fogbanknolight`: `fogbank.png` * `fogbankmask.png`
        // with `emissive 1 1 1`) lack their 2nd-unit edge mask in single-texture shading and would
        // otherwise wash out dungeon rooms as solid bright white slabs.
        let lc_name = m.name.to_ascii_lowercase();
        if p.blend == BlendMode::AlphaBlend && !p.depth_write && lc_name.contains("fogbank") {
            emissive = [0.0; 3];
            diffuse[3] = diffuse[3].min(0.16);
        }
        Self {
            name: m.name.clone(),
            texture: p.texture.clone(),
            texture_dir: m.source_dir.clone(),
            blend: p.blend,
            alpha_rejection: p.alpha_rejection,
            cull: p.cull,
            depth_write: p.depth_write,
            depth_check: p.depth_check,
            unlit: !p.lighting,
            diffuse,
            specular: p.specular,
            shininess: p.shininess,
            emissive,
            emissive_modulates_albedo: true,
            rim_strength: 0.0,
            scroll_anim: p.scroll_anim,
            address_u: p.address_u,
            address_v: p.address_v,
            vertex_colour: p.vertex_colour || !p.lighting,
        }
    }
}

/// Compact 36-byte vertex for baked static batches (drops unused 40-byte tangent/skinning fields
/// of [`OgreVertex`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StaticVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub color: [u8; 4],
}

/// Chunked, material-batched static geometry ready for frustum culling and single-draw submission.
#[derive(Clone, Debug)]
pub struct StaticBatch {
    pub id: u64,
    pub chunk: [i32; 2],
    pub material_key: String,
    pub is_shadow_decal: bool,
    pub has_vertex_alpha: bool,
    pub vertices: Vec<StaticVertex>,
    pub indices: Vec<u32>,
    pub bounds: Aabb,
}

impl StaticBatch {
    /// Drop CPU-side vertex/index buffers after the renderer has uploaded them to immutable GPU
    /// buffers, freeing host RAM while preserving `bounds`, `id`, and `material_key`.
    pub fn release_cpu_geometry(&mut self) {
        self.vertices = Vec::new();
        self.indices = Vec::new();
    }
}

#[derive(Clone, Debug)]
pub struct PointLight {
    pub position: Vec3,
    pub color: [f32; 3],
    pub radius: f32,
    pub base_intensity: f32,
    pub intensity: f32,
    pub flicker_amp: f32,
    pub flicker_speed: f32,
    pub phase: f32,
}

impl PointLight {
    pub fn steady(position: Vec3, color: [f32; 3], radius: f32, intensity: f32) -> Self {
        Self {
            position,
            color,
            radius,
            base_intensity: intensity,
            intensity,
            flicker_amp: 0.0,
            flicker_speed: 0.0,
            phase: 0.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct EnvironmentState {
    pub sun_dir: Vec3,
    pub sun_color: [f32; 3],
    pub ambient_color: [f32; 3],
    pub sky_color: [f32; 3],
    pub ground_color: [f32; 3],
    pub sky_top: [f32; 3],
    pub sky_horizon: [f32; 3],
    pub fog_color: [f32; 3],
    pub fog_near: f32,
    pub fog_far: f32,
}

impl Default for EnvironmentState {
    fn default() -> Self {
        Self {
            sun_dir: Vec3::new(0.45, 0.78, 0.42).normalize_or(Vec3::Y),
            sun_color: [1.0, 0.90, 0.76],
            ambient_color: [0.58, 0.62, 0.78],
            sky_color: [0.52, 0.64, 0.92],
            ground_color: [0.34, 0.28, 0.26],
            sky_top: [0.06, 0.08, 0.16],
            sky_horizon: [0.16, 0.19, 0.30],
            fog_color: [0.12, 0.14, 0.22],
            fog_near: 26.0,
            fog_far: 64.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SpawnPoint {
    pub name: String,
    pub transform: Transform,
}

#[derive(Clone, Debug)]
pub struct WarpZone {
    pub name: String,
    pub position: Vec3,
    pub radius: f32,
    pub target_layout: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct WeldKey {
    pos: [i32; 3],
    norm: [i16; 3],
    uv: [i32; 2],
    color: [u8; 4],
}

impl WeldKey {
    #[inline]
    fn from_vert(v: &StaticVertex) -> Self {
        Self {
            pos: [
                (v.pos[0] * 500.0).round() as i32,
                (v.pos[1] * 500.0).round() as i32,
                (v.pos[2] * 500.0).round() as i32,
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
        }
    }
}

#[derive(Clone, Debug)]
pub struct Interactable {
    pub id: u64,
    pub label: String,
    pub action: String,
    pub target: String,
    pub position: Vec3,
    pub radius: f32,
    pub used: bool,
}

#[derive(Clone, Debug, Default)]
pub struct WorldScene {
    pub name: String,
    pub source_path: String,
    pub env: EnvironmentState,
    pub materials: HashMap<String, SceneMaterial>,
    pub static_batches: Vec<StaticBatch>,
    pub point_lights: Vec<PointLight>,
    pub spawns: Vec<SpawnPoint>,
    pub pet_spawn: Option<Transform>,
    pub camera_pos: Option<Vec3>,
    pub camera_target: Option<Vec3>,
    pub warps: Vec<WarpZone>,
    pub interactables: Vec<Interactable>,
    pub music_tracks: Vec<String>,
    pub bounds: Aabb,
    /// Opt-in cross-mesh vertex welding inside each chunk batch (disabled by default because OGRE
    /// meshes and `meshes.ormsh` are already indexed, and SipHash welding dominates load time on
    /// Cortex-A35 handhelds).
    pub weld_static: bool,
    batch_lookup: HashMap<([i32; 2], String, bool), usize>,
    batch_welds: Vec<HashMap<WeldKey, u32>>,
    scratch_remap: Vec<u32>,
    next_batch_id: u64,
}

/// Parsed interactive prop / portal sign (`0x04` Triggerable) from a `.LAYOUT`.
#[derive(Clone, Debug)]
pub struct LayoutTriggerable {
    pub id: u64,
    pub transform: Transform,
    pub action: String,
    pub display_name: String,
    pub target: String,
    pub unit: String,
}

/// Parsed monster/prop spawner (`0x05` Spawner) from a `.LAYOUT`.
#[derive(Clone, Debug)]
pub struct LayoutSpawner {
    pub id: u64,
    pub transform: Transform,
    pub spawn_class: String,
    pub extents: Vec3,
}

/// Extracted references from a `.LAYOUT` for deferred mesh/actor/collision loading.
#[derive(Clone, Debug, Default)]
pub struct LayoutIngest {
    pub static_meshes: Vec<(Transform, String, bool)>,
    pub collision_meshes: Vec<(Transform, String)>,
    pub unit_actors: Vec<(Transform, String, LayoutObjectKind)>,
    pub mesh_actors: Vec<(Transform, String, String, Option<String>, LayoutObjectKind)>,
    pub collision_boxes: Vec<(Vec3, Vec3)>,
    pub collision_circles: Vec<(Vec3, f32)>,
    pub particles: Vec<(Transform, String)>,
    pub triggers: Vec<(u64, String, Vec3, Vec3)>,
    pub logic_groups: Vec<(u64, String)>,
    pub triggerables: Vec<LayoutTriggerable>,
    pub spawners: Vec<LayoutSpawner>,
}

/// References extracted from a `.LAYOUT` for deferred mesh/unit loading.
pub type LayoutRefs = (
    Vec<(Transform, String)>,
    Vec<(Transform, String, LayoutObjectKind)>,
);

impl WorldScene {
    pub fn add_material(&mut self, mat: SceneMaterial) {
        self.materials.insert(mat.name.to_ascii_lowercase(), mat);
    }

    pub fn material(&self, key: &str) -> Option<&SceneMaterial> {
        self.materials.get(&key.to_ascii_lowercase())
    }

    /// Replace all static batches and update `bounds`/`next_batch_id` (used by `ORSCN01` cache load).
    pub fn restore_static_batches(&mut self, batches: Vec<StaticBatch>) {
        self.batch_lookup.clear();
        self.batch_welds.clear();
        self.next_batch_id = 0;
        self.bounds = Aabb::EMPTY;
        for b in &batches {
            self.next_batch_id = self.next_batch_id.max(b.id);
            self.bounds.expand(b.bounds.min);
            self.bounds.expand(b.bounds.max);
        }
        self.static_batches = batches;
    }

    /// Append a static triangle mesh transformed by `world` into chunked `(chunk_xz, material)` batches.
    ///
    /// Compacts and remaps only vertices actually referenced by `indices` so multi-submesh OGRE
    /// assets sharing a single large `shared_vertices` buffer do not duplicate unreferenced vertices.
    pub fn push_static_geometry(
        &mut self,
        material_key: &str,
        vertices: &[OgreVertex],
        indices: &[u32],
        world: &Mat4,
    ) {
        self.push_static_geometry_tagged(material_key, vertices, indices, world, false);
    }

    pub fn push_static_geometry_tagged(
        &mut self,
        material_key: &str,
        vertices: &[OgreVertex],
        indices: &[u32],
        world: &Mat4,
        is_shadow_decal: bool,
    ) {
        if vertices.is_empty() || indices.is_empty() {
            return;
        }
        let mkey = material_key.to_ascii_lowercase();
        let use_vcol = self.materials.get(&mkey).is_none_or(|m| m.vertex_colour);

        // Gather & remap only referenced vertices while computing the true referenced-geometry bounds.
        let mut local_verts: Vec<StaticVertex> =
            Vec::with_capacity(indices.len().min(vertices.len()));
        let mut local_indices: Vec<u32> = Vec::with_capacity(indices.len());
        let mut local_bounds = Aabb::EMPTY;
        let mut local_has_v_alpha = false;

        if vertices.len() <= 8192 {
            let vlen = vertices.len();
            if self.scratch_remap.len() < vlen {
                self.scratch_remap.resize(vlen, u32::MAX);
            }
            let remap = &mut self.scratch_remap[..vlen];
            let mut touched: Vec<usize> = Vec::with_capacity(indices.len().min(vlen));
            for &raw_idx in indices {
                let ui = raw_idx as usize;
                let Some(slot) = remap.get_mut(ui) else {
                    continue;
                };
                if *slot == u32::MAX {
                    let v = &vertices[ui];
                    let wp = world.transform_point(Vec3::from_array(v.pos));
                    let wn = world
                        .transform_vector(Vec3::from_array(v.normal))
                        .normalize_or(Vec3::Y);
                    let color = if use_vcol { v.color } else { [255; 4] };
                    if color[3] < 248 {
                        local_has_v_alpha = true;
                    }
                    local_bounds.expand(wp);
                    *slot = local_verts.len() as u32;
                    touched.push(ui);
                    local_verts.push(StaticVertex {
                        pos: wp.to_array(),
                        normal: wn.to_array(),
                        uv: v.uv,
                        color,
                    });
                }
                local_indices.push(*slot);
            }
            for ui in touched {
                remap[ui] = u32::MAX;
            }
        } else {
            let mut remap: HashMap<u32, u32> =
                HashMap::with_capacity(indices.len().min(vertices.len()));
            for &raw_idx in indices {
                let Some(v) = vertices.get(raw_idx as usize) else {
                    continue;
                };
                let ni = *remap.entry(raw_idx).or_insert_with(|| {
                    let wp = world.transform_point(Vec3::from_array(v.pos));
                    let wn = world
                        .transform_vector(Vec3::from_array(v.normal))
                        .normalize_or(Vec3::Y);
                    let color = if use_vcol { v.color } else { [255; 4] };
                    if color[3] < 248 {
                        local_has_v_alpha = true;
                    }
                    local_bounds.expand(wp);
                    let id = local_verts.len() as u32;
                    local_verts.push(StaticVertex {
                        pos: wp.to_array(),
                        normal: wn.to_array(),
                        uv: v.uv,
                        color,
                    });
                    id
                });
                local_indices.push(ni);
            }
        }
        if local_verts.is_empty() || local_indices.is_empty() {
            return;
        }

        let center = local_bounds.center();
        let chunk = [
            (center.x / CHUNK_SIZE).floor() as i32,
            (center.z / CHUNK_SIZE).floor() as i32,
        ];

        let idx = if let Some(&existing) =
            self.batch_lookup
                .get(&(chunk, mkey.clone(), is_shadow_decal))
        {
            existing
        } else {
            self.next_batch_id += 1;
            let id = self.next_batch_id;
            let bi = self.static_batches.len();
            self.static_batches.push(StaticBatch {
                id,
                chunk,
                material_key: mkey.clone(),
                is_shadow_decal,
                has_vertex_alpha: false,
                vertices: Vec::new(),
                indices: Vec::new(),
                bounds: Aabb::EMPTY,
            });
            self.batch_lookup.insert((chunk, mkey, is_shadow_decal), bi);
            if self.weld_static && self.batch_welds.len() == bi {
                self.batch_welds.push(HashMap::new());
            }
            bi
        };

        let batch = &mut self.static_batches[idx];
        batch.has_vertex_alpha |= local_has_v_alpha;
        batch.bounds.expand(local_bounds.min);
        batch.bounds.expand(local_bounds.max);
        self.bounds.expand(local_bounds.min);
        self.bounds.expand(local_bounds.max);
        batch.indices.reserve(local_indices.len());
        if self.weld_static {
            if let Some(weld_map) = self.batch_welds.get_mut(idx) {
                let mut local_to_batch = vec![0u32; local_verts.len()];
                for (li, v) in local_verts.iter().enumerate() {
                    let wk = WeldKey::from_vert(v);
                    let bi = *weld_map.entry(wk).or_insert_with(|| {
                        let ni = batch.vertices.len() as u32;
                        batch.vertices.push(*v);
                        ni
                    });
                    local_to_batch[li] = bi;
                }
                for i in local_indices {
                    batch.indices.push(local_to_batch[i as usize]);
                }
                return;
            }
        }
        let base = batch.vertices.len() as u32;
        batch.vertices.extend_from_slice(&local_verts);
        for i in local_indices {
            batch.indices.push(base + i);
        }
    }

    /// Release excess `Vec` growth capacity and temporary chunk/weld lookups after scene load.
    pub fn shrink_static_batches(&mut self) {
        for b in &mut self.static_batches {
            b.vertices.shrink_to_fit();
            b.indices.shrink_to_fit();
        }
        self.static_batches.shrink_to_fit();
        self.batch_lookup.clear();
        self.batch_lookup.shrink_to_fit();
        self.batch_welds.clear();
        self.batch_welds.shrink_to_fit();
        self.scratch_remap.clear();
        self.scratch_remap.shrink_to_fit();
    }

    pub fn push_static_ogre_mesh(&mut self, mesh: &OgreMesh, world: &Mat4) {
        self.push_static_ogre_mesh_tagged(mesh, world, false);
    }

    pub fn push_static_ogre_mesh_tagged(
        &mut self,
        mesh: &OgreMesh,
        world: &Mat4,
        is_shadow_decal: bool,
    ) {
        for (si, sm) in mesh.submeshes.iter().enumerate() {
            let verts = mesh.submesh_vertices(si);
            let mat = if sm.material.is_empty() {
                "default"
            } else {
                sm.material.as_str()
            };
            self.push_static_geometry_tagged(mat, verts, &sm.indices, world, is_shadow_decal);
        }
    }

    /// Return up to `max_count` nearest active point lights relative to `focus`.
    pub fn nearest_lights(&self, focus: Vec3, max_count: usize) -> Vec<&PointLight> {
        let mut ranked: Vec<(f32, &PointLight)> = self
            .point_lights
            .iter()
            .filter(|l| l.intensity > 1e-4 && l.radius > 1e-3)
            .map(|l| {
                let d2 = l.position.distance_sq(focus);
                let score = d2 / (l.radius * l.radius).max(1.0);
                (score, l)
            })
            .collect();
        ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
        ranked.into_iter().take(max_count).map(|(_, l)| l).collect()
    }

    /// Populate environment, lights, spawns, and warps from a parsed `.LAYOUT` scene.
    /// Static meshes are returned via `mesh_instances` so the caller can load them from VFS/pack.
    pub fn ingest_layout_metadata(&mut self, layout: &LayoutScene) -> LayoutRefs {
        let ing = self.ingest_layout_with_catalog(layout, None);
        let statics = ing
            .static_meshes
            .into_iter()
            .map(|(t, m, _)| (t, m))
            .collect();
        (statics, ing.unit_actors)
    }

    /// Gently apply a parsed `0x59` `TimeOfDay` preset onto `self.env`, keeping outdoor/dungeon
    /// readability intact (TL2 fog distances are target-relative and its ambient terms expect a
    /// full deferred/shadowed pipeline).
    pub fn apply_time_of_day(&mut self, tod: &TimeOfDayEntry, cam_distance: f32) {
        let lerp3 = |a: [f32; 3], b: [f32; 3], t: f32| {
            [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ]
        };
        if let Some(dir) = tod.sun_dir {
            self.env.sun_dir = dir;
        }
        if let Some(sc) = tod.sun_color {
            let boost = tod.sun_intensity.unwrap_or(1.0).clamp(0.75, 1.35);
            let tinted = [
                (sc[0] * boost).clamp(0.35, 1.25),
                (sc[1] * boost).clamp(0.35, 1.20),
                (sc[2] * boost).clamp(0.35, 1.20),
            ];
            self.env.sun_color = lerp3(self.env.sun_color, tinted, 0.45);
        }
        if let Some(amb) = tod.ambient_color {
            let lifted = [
                (amb[0] * 1.4 + 0.35).clamp(0.35, 0.95),
                (amb[1] * 1.4 + 0.35).clamp(0.35, 0.95),
                (amb[2] * 1.4 + 0.38).clamp(0.38, 1.00),
            ];
            self.env.ambient_color = lerp3(self.env.ambient_color, lifted, 0.30);
        }
        if let Some(gc) = tod.ground_color {
            let lifted = [
                (gc[0] + 0.22).clamp(0.20, 0.72),
                (gc[1] + 0.22).clamp(0.20, 0.72),
                (gc[2] + 0.24).clamp(0.20, 0.72),
            ];
            self.env.ground_color = lerp3(self.env.ground_color, lifted, 0.35);
        }
        if let Some(fc) = tod.fog_color {
            // Only blend saturated sky/fog tints modestly so warm golden dusk isn't murky brown.
            let lum = fc[0] * 0.3 + fc[1] * 0.59 + fc[2] * 0.11;
            if lum > 0.15 {
                let lifted = [
                    (fc[0] * 0.7 + 0.22).clamp(0.15, 0.85),
                    (fc[1] * 0.7 + 0.24).clamp(0.15, 0.85),
                    (fc[2] * 0.7 + 0.28).clamp(0.18, 0.90),
                ];
                self.env.fog_color = lerp3(self.env.fog_color, lifted, 0.25);
                self.env.sky_horizon = lerp3(self.env.sky_horizon, lifted, 0.20);
            }
        }
        if let Some(fn_) = tod.fog_near.filter(|v| *v > 2.0) {
            self.env.fog_near = (fn_ + cam_distance * 1.25).clamp(32.0, 68.0);
        }
        if let Some(ff) = tod.fog_far.filter(|v| *v > 10.0) {
            self.env.fog_far = (ff + cam_distance * 2.2).clamp(self.env.fog_near + 28.0, 118.0);
        }
    }

    /// Populate environment, lights, spawns, warps, and music from a parsed `.LAYOUT`, resolving
    /// binary `RoomPiece` GUIDs through `catalog` when provided.
    pub fn ingest_layout_with_catalog(
        &mut self,
        layout: &LayoutScene,
        catalog: Option<&RoomPieceCatalog>,
    ) -> LayoutIngest {
        self.name = layout.source_path.clone();
        self.source_path = layout.source_path.clone();
        if let Some(a) = layout.ambient_color {
            self.env.ambient_color = a;
        }
        if let Some(f) = layout.fog_color {
            self.env.fog_color = f;
        }
        if let Some(n) = layout.fog_near {
            self.env.fog_near = n;
        }
        if let Some(f) = layout.fog_far {
            self.env.fog_far = f;
        }

        let mut out = LayoutIngest::default();
        for (world, obj) in layout.flatten_enabled() {
            match obj.kind {
                LayoutObjectKind::RoomPiece => {
                    if let (Some(guid), Some(cat)) = (obj.room_piece_guid, catalog) {
                        if let Some(m) = cat.resolve_mesh(guid, obj.room_piece_variant) {
                            if m.ends_with(".mesh") {
                                out.static_meshes.push((world, m.to_string(), false));
                            }
                        }
                        if let Some(cm) = cat.resolve_collision(guid) {
                            if cm.ends_with(".mesh") {
                                out.collision_meshes.push((world, cm.to_string()));
                            }
                        }
                    } else if let Some(m) = obj.mesh.as_ref().or(obj.file.as_ref()) {
                        if m.ends_with(".mesh") {
                            out.static_meshes.push((world, m.clone(), false));
                        }
                    }
                }
                LayoutObjectKind::Model => {
                    if let Some(m) = obj.mesh.as_ref().or(obj.file.as_ref()) {
                        let ml = m.to_ascii_lowercase();
                        let hidden_marker = [
                            "invisible",
                            "collider",
                            "scale_dummy",
                            "placeholder",
                            "editor_marker",
                        ]
                        .iter()
                        .any(|k| ml.contains(k));
                        if m.ends_with(".mesh") && !hidden_marker {
                            if let Some(ref anim) = obj.anim {
                                out.mesh_actors.push((
                                    world,
                                    obj.name.clone(),
                                    m.clone(),
                                    Some(anim.clone()),
                                    LayoutObjectKind::Model,
                                ));
                            } else {
                                out.static_meshes
                                    .push((world, m.clone(), obj.is_shadow_decal));
                            }
                        }
                    }
                }
                LayoutObjectKind::Particle => {
                    if let Some(ref f) = obj.file {
                        out.particles.push((world, f.clone()));
                    }
                }
                LayoutObjectKind::TriggerBox => {
                    out.triggers
                        .push((obj.id, obj.name.clone(), world.position, obj.extents));
                }
                LayoutObjectKind::LogicGroup => {
                    out.logic_groups.push((obj.id, obj.name.clone()));
                }
                LayoutObjectKind::Triggerable => {
                    out.triggerables.push(LayoutTriggerable {
                        id: obj.id,
                        transform: world,
                        action: obj.props.get("ACTION").cloned().unwrap_or_default(),
                        display_name: obj
                            .props
                            .get("DISPLAYNAME")
                            .cloned()
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| obj.name.clone()),
                        target: obj.props.get("TARGET").cloned().unwrap_or_default(),
                        unit: obj
                            .props
                            .get("UNIT")
                            .cloned()
                            .or_else(|| obj.file.clone())
                            .unwrap_or_default(),
                    });
                }
                LayoutObjectKind::Spawner => {
                    let spawn_class = obj
                        .props
                        .get("SPAWNCLASS")
                        .cloned()
                        .or_else(|| obj.file.clone())
                        .unwrap_or_default();
                    if !spawn_class.is_empty() {
                        out.spawners.push(LayoutSpawner {
                            id: obj.id,
                            transform: world,
                            spawn_class,
                            extents: obj.extents,
                        });
                    }
                }
                LayoutObjectKind::PointLight => {
                    self.point_lights.push(PointLight {
                        position: world.position,
                        color: [obj.color[0], obj.color[1], obj.color[2]],
                        radius: obj.range.max(1.0),
                        base_intensity: obj.intensity.max(0.1),
                        intensity: obj.intensity.max(0.1),
                        flicker_amp: 0.0,
                        flicker_speed: 0.0,
                        phase: (obj.id & 0xFF) as f32 * 0.13,
                    });
                }
                LayoutObjectKind::DirectionalLight => {
                    let dir = world.rotation.rotate_vec3(Vec3::new(0.0, -1.0, -1.0));
                    self.env.sun_dir = (-dir).normalize_or(Vec3::Y);
                    self.env.sun_color = [
                        obj.color[0] * obj.intensity,
                        obj.color[1] * obj.intensity,
                        obj.color[2] * obj.intensity,
                    ];
                }
                LayoutObjectKind::Sound => {
                    if let Some(ref track) = obj.music {
                        if !self.music_tracks.contains(track) {
                            self.music_tracks.push(track.clone());
                        }
                    }
                }
                LayoutObjectKind::PlayerSpawn => {
                    self.spawns.push(SpawnPoint {
                        name: obj.name.clone(),
                        transform: world,
                    });
                }
                LayoutObjectKind::Warp => {
                    let target = obj.file.clone().unwrap_or_default();
                    let radius = if obj.range > 0.1 && (obj.range - 8.0).abs() > 1e-3 {
                        obj.range.min(4.0)
                    } else {
                        2.5
                    };
                    self.warps.push(WarpZone {
                        name: obj.name.clone(),
                        position: world.position,
                        radius,
                        target_layout: target.clone(),
                    });
                    if !target.is_empty() {
                        let label = if obj.name.trim().is_empty() {
                            target.clone()
                        } else {
                            obj.name.clone()
                        };
                        self.interactables.push(Interactable {
                            id: obj.id,
                            label,
                            action: "LeaveArea".into(),
                            target,
                            position: world.position,
                            radius: radius.max(2.6),
                            used: false,
                        });
                    }
                }
                LayoutObjectKind::Collision => {
                    let shape = obj
                        .collision_shape
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if shape == "camera position" || obj.name.eq_ignore_ascii_case("Camera") {
                        self.camera_pos = Some(world.position);
                    } else if shape == "camera target"
                        || obj.name.eq_ignore_ascii_case("Camera Target")
                    {
                        self.camera_target = Some(world.position);
                    } else if shape == "point of interest" && self.pet_spawn.is_none() {
                        self.pet_spawn = Some(world);
                    } else if shape.contains("circle") && obj.range > 0.05 && obj.range < 50.0 {
                        out.collision_circles.push((world.position, obj.range));
                    } else if shape.contains("box") {
                        let ex = obj.extents.x * 0.5;
                        let ez = obj.extents.z * 0.5;
                        if ex > 0.05 && ez > 0.05 && ex < 50.0 && ez < 50.0 {
                            out.collision_boxes
                                .push((world.position, Vec3::new(ex, obj.extents.y * 0.5, ez)));
                        }
                    }
                }
                LayoutObjectKind::Monster | LayoutObjectKind::Npc => {
                    if let Some(m) = &obj.mesh {
                        if m.ends_with(".mesh") {
                            let label = obj
                                .props
                                .get("UNITNAME")
                                .cloned()
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| obj.name.clone());
                            out.mesh_actors.push((
                                world,
                                label,
                                m.clone(),
                                obj.anim.clone(),
                                obj.kind.clone(),
                            ));
                        }
                    } else if let Some(f) = &obj.file {
                        out.unit_actors.push((world, f.clone(), obj.kind.clone()));
                    }
                }
                _ => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openrunic_formats::ogre_mesh::OgreSubmesh;

    #[test]
    fn shared_vertices_are_compacted_per_submesh() {
        let mut shared = vec![OgreVertex::default(); 5000];
        shared[10].pos = [1.0, 0.0, 0.0];
        shared[11].pos = [2.0, 0.0, 0.0];
        shared[12].pos = [1.0, 0.0, 1.0];
        shared[4000].pos = [50.0, 0.0, 50.0];
        shared[4001].pos = [51.0, 0.0, 50.0];
        shared[4002].pos = [50.0, 0.0, 51.0];
        let mesh = OgreMesh {
            shared_vertices: shared,
            submeshes: vec![
                OgreSubmesh {
                    material: "mat_a".into(),
                    use_shared_vertices: true,
                    indices: vec![10, 11, 12],
                    ..Default::default()
                },
                OgreSubmesh {
                    material: "mat_b".into(),
                    use_shared_vertices: true,
                    indices: vec![4000, 4001, 4002],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut scene = WorldScene::default();
        scene.push_static_ogre_mesh(&mesh, &Mat4::IDENTITY);
        scene.shrink_static_batches();
        assert_eq!(scene.static_batches.len(), 2);
        let total_verts: usize = scene.static_batches.iter().map(|b| b.vertices.len()).sum();
        assert_eq!(total_verts, 6);
        assert_eq!(scene.static_batches[0].indices, vec![0, 1, 2]);
        assert_eq!(scene.static_batches[1].indices, vec![0, 1, 2]);
        assert_ne!(scene.static_batches[0].chunk, scene.static_batches[1].chunk);
    }
}
