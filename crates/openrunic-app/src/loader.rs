//! Asset & scene loader bridging `openrunic-formats` / `openrunic-pack` into `openrunic-world`.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use openrunic_formats::dat::{self, HashDict};
use openrunic_formats::layout::{LayoutObjectKind, LayoutScene};
use openrunic_formats::levelset::{LevelSet, RoomPieceCatalog};
use openrunic_formats::math::{Aabb, Mat4, Transform, Vec3};
use openrunic_formats::normalize_path;
use openrunic_formats::ogre_material::MaterialLibrary;
use openrunic_formats::ogre_mesh::{self, OgreMesh, OgreVertex};
use openrunic_formats::ogre_skeleton::{self, OgreSkeleton};
use openrunic_formats::units::UnitTemplate;
use openrunic_formats::vfs::Vfs;
use openrunic_pack::PackedDataset;
use openrunic_world::entity::{BoneAttachment, Entity, EntityKind, Faction};
use openrunic_world::logic::{LogicGroup, LogicOp, TriggerBox};
use openrunic_world::particles::{ParticleEmitter, ParticleSystem};
use openrunic_world::scene::{EnvironmentState, Interactable, PointLight, SceneMaterial};
use openrunic_world::GameWorld;

use crate::cli::RunArgs;

const PREFERRED_STARTER_LAYOUTS: &[&str] = &[
    "media/layouts/act1_town/1x1single_room_a/act1_town.layout",
    "media/layouts/act2_town/1x1single_room_a/act2_town_pb_a.layout",
    "media/layouts/act3_town/1x1single_room/act3_town_bb_a.layout",
    "media/layouts/act4_town/1x1single_room_a/act4_town_lm_a.layout",
];

const HERO_MESH_CANDIDATES: &[&str] = &[
    "media/models/bosses/alric/alric.mesh",
    "media/models/npcs/vanquishers/vanquisher/vanquisher_tl1.mesh",
    "media/models/npcs/vanquishers/hum_vanquisher_01.mesh",
    "media/models/pcs/hum_m/hum_m.mesh",
    "media/models/npcs/est_m/grand_regent/grand_regent.mesh",
];

const SIBLING_ANIM_FILES: &[(&str, &str)] = &[
    ("idle.skeleton", "Idle"),
    ("idle_unarmed.skeleton", "Idle"),
    ("idle1.skeleton", "Idle"),
    ("idle_town.skeleton", "Idle"),
    ("run.skeleton", "Run"),
    ("run_unarmed.skeleton", "Run"),
    ("run_town.skeleton", "Run"),
    ("walk.skeleton", "Walk"),
    ("walk_unarmed.skeleton", "Walk"),
    ("attack1.skeleton", "Attack"),
    ("attack1_unarmed.skeleton", "Attack"),
    ("attack.skeleton", "Attack"),
    ("special_bolt1.skeleton", "Attack"),
    ("die1.skeleton", "Die"),
    ("die.skeleton", "Die"),
];

pub struct LoaderState {
    pub mat_lib: MaterialLibrary,
    pub loaded_mat_dirs: HashSet<String>,
    pub mesh_cache: HashMap<String, Option<OgreMesh>>,
}

impl LoaderState {
    pub fn new(vfs: &Vfs) -> Self {
        let mut st = Self {
            mat_lib: MaterialLibrary::new(),
            loaded_mat_dirs: HashSet::new(),
            mesh_cache: HashMap::new(),
        };
        // Preload only tiny shared base material directories if present.
        st.ensure_dir_materials(vfs, "media/materials");
        st
    }

    pub fn ensure_dir_materials(&mut self, vfs: &Vfs, dir: &str) {
        let norm = normalize_path(dir);
        if norm.is_empty() || !self.loaded_mat_dirs.insert(norm.clone()) {
            return;
        }
        for path in vfs.files_in_dir(&norm, ".material") {
            if let Ok(bytes) = vfs.read(&path) {
                let text = dat::decode_text(&bytes);
                self.mat_lib.parse_script_with_dir(&text, Some(&norm));
            }
        }
    }

    pub fn register_mesh_materials(
        &mut self,
        vfs: &Vfs,
        world: &mut GameWorld,
        mesh_dir: &str,
        mesh: &OgreMesh,
    ) {
        if !mesh_dir.is_empty() {
            if let Some((parent, _)) = mesh_dir.rsplit_once('/') {
                self.ensure_dir_materials(vfs, parent);
            }
            self.ensure_dir_materials(vfs, mesh_dir);
        }
        for sm in &mesh.submeshes {
            if sm.material.is_empty() || world.scene.material(&sm.material).is_some() {
                continue;
            }
            if let Some(resolved) = self
                .mat_lib
                .resolve(&sm.material, Some(&sm.texture_aliases))
            {
                let mut smat = SceneMaterial::from(&resolved);
                if smat.texture_dir.is_none() && !mesh_dir.is_empty() {
                    smat.texture_dir = Some(normalize_path(mesh_dir));
                }
                world.scene.add_material(smat);
            }
        }
    }

    pub fn get_mesh(
        &mut self,
        vfs: &Vfs,
        pack: Option<&PackedDataset>,
        path: &str,
    ) -> Option<&OgreMesh> {
        let norm = normalize_path(path);
        self.mesh_cache
            .entry(norm.clone())
            .or_insert_with(|| load_mesh(vfs, pack, &norm).ok())
            .as_ref()
    }
}

/// Starter class archetype for character creation and M1-D UI.
#[derive(Clone, Copy, Debug)]
pub struct HeroClass {
    pub id: u8,
    pub name: &'static str,
    pub role: &'static str,
    pub accent: [f32; 4],
    pub max_hp: f32,
    pub max_mp: f32,
    pub damage: f32,
    pub move_speed: f32,
    pub meshes: &'static [&'static str],
    pub weapon_mesh: &'static str,
    pub weapon_name: &'static str,
}

pub const HERO_CLASSES: [HeroClass; 4] = [
    HeroClass {
        id: 0,
        name: "Engineer",
        role: "Heavy melee / high HP",
        accent: [0.92, 0.62, 0.24, 1.0],
        max_hp: 140.0,
        max_mp: 60.0,
        damage: 28.0,
        move_speed: 6.9,
        meshes: &[
            "media/models/npcs/destroyer/destroyer.mesh",
            "media/models/pcs/hum_m/hum_m.mesh",
            "media/models/bosses/alric/alric.mesh",
        ],
        weapon_mesh: "media/models/weapons/_greathammers/greathammer01.mesh",
        weapon_name: "Iron Greathammer",
    },
    HeroClass {
        id: 1,
        name: "Outlander",
        role: "Agile skirmisher / fast",
        accent: [0.36, 0.86, 0.48, 1.0],
        max_hp: 105.0,
        max_mp: 75.0,
        damage: 26.0,
        move_speed: 7.8,
        meshes: &[
            "media/models/npcs/vanquishers/vanquisher/vanquisher_tl1.mesh",
            "media/models/npcs/vanquishers/hum_vanquisher_01.mesh",
            "media/models/pcs/hum_f/hum_f.mesh",
        ],
        weapon_mesh: "media/models/weapons/_pistols/pistol01.mesh",
        weapon_name: "Flintlock Pistol",
    },
    HeroClass {
        id: 2,
        name: "Embermage",
        role: "Arcane caster / high MP",
        accent: [0.36, 0.74, 1.0, 1.0],
        max_hp: 95.0,
        max_mp: 120.0,
        damage: 30.0,
        move_speed: 7.2,
        meshes: &[
            "media/models/bosses/alric/alric.mesh",
            "media/models/pcs/hum_m/embermageavatar/embermageavatar.mesh",
            "media/models/pcs/hum_m/hum_m.mesh",
        ],
        weapon_mesh: "media/models/weapons/_staves/staff01.mesh",
        weapon_name: "Ember Staff",
    },
    HeroClass {
        id: 3,
        name: "Berserker",
        role: "Fierce striker / high DMG",
        accent: [0.96, 0.34, 0.30, 1.0],
        max_hp: 115.0,
        max_mp: 65.0,
        damage: 34.0,
        move_speed: 7.6,
        meshes: &[
            "media/models/bosses/alric/alric.mesh",
            "media/models/npcs/destroyer/destroyer.mesh",
            "media/models/pcs/hum_m/hum_m.mesh",
        ],
        weapon_mesh: "media/models/weapons/_axes/axe01.mesh",
        weapon_name: "Iron Axe",
    },
];

pub fn hero_class(id: u8) -> &'static HeroClass {
    HERO_CLASSES
        .iter()
        .find(|c| c.id == id)
        .unwrap_or(&HERO_CLASSES[3])
}

/// Curated quick-jump destinations for testing and M1-D zone selector.
pub const QUICK_ZONES: &[(&str, &str)] = &[
    (
        "Estherian Enclave (Act 1 Town)",
        "media/layouts/act1_town/1x1single_room_a/act1_town.layout",
    ),
    (
        "Path of the Honored Dead",
        "media/layouts/act1_pass1/1x1single_room_a/pass1_lm_a.layout",
    ),
    (
        "Temple Steppes (Act 1 Pass)",
        "media/layouts/act1_pass2/1x1single_room_b/pass2_lm_a.layout",
    ),
    (
        "Crows' Pass",
        "media/layouts/act1_pass3/1x1single_room_b/pass3_lm_a.layout",
    ),
    (
        "Zeryphesh (Act 2 Town)",
        "media/layouts/act2_town/1x1single_room_a/act2_town_pb_a.layout",
    ),
];

/// Resolve a `.LAYOUT` warp/dungeon target name (e.g. `CrowsPass`, `Zeryphesh`, `EstherianCity`)
/// into `(layout_vfs_path, optional_bgm_vfs_path)` by reading `media/dungeons/<name>.dat` and its
/// linked `rules.template`.
pub fn resolve_dungeon_target(vfs: &Vfs, target: &str) -> Option<(String, Option<String>)> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return None;
    }
    let norm = normalize_path(trimmed);
    if norm.ends_with(".layout") && vfs.exists(&norm) {
        return Some((norm, None));
    }
    let lower = trimmed.to_ascii_lowercase();
    let dat_cand = format!("media/dungeons/{lower}.dat");
    if let Ok(raw) = vfs.read(&dat_cand) {
        if let Ok(root) = dat::parse_auto(&raw, Some(HashDict::builtin())) {
            let mut template_path: Option<String> = None;
            fn find_tpl(n: &dat::DatNode, out: &mut Option<String>) {
                if out.is_some() {
                    return;
                }
                for p in &n.props {
                    if let Some(s) = p.value.as_str() {
                        let ln = normalize_path(s);
                        if ln.ends_with(".template") || ln.ends_with(".layout") {
                            *out = Some(ln);
                            return;
                        }
                    }
                }
                for c in &n.children {
                    find_tpl(c, out);
                }
            }
            find_tpl(&root, &mut template_path);
            if let Some(tp) = template_path {
                if tp.ends_with(".layout") && vfs.exists(&tp) {
                    return Some((tp, None));
                }
                let mut bgm = None;
                if let Ok(traw) = vfs.read(&tp) {
                    if let Ok(tnode) = dat::parse_auto(&traw, Some(HashDict::builtin())) {
                        if let Some(m) = tnode.prop_str("MUSIC") {
                            let cleaned = m
                                .trim()
                                .replace('\\', "/")
                                .trim_start_matches("../")
                                .trim_start_matches("./")
                                .to_string();
                            bgm = Some(normalize_path(&cleaned));
                        }
                    }
                }
                if let Some((parent, _)) = tp.rsplit_once('/') {
                    let prefix = format!("{parent}/");
                    let mut cands: Vec<String> = vfs
                        .filter_suffixes(&[".layout"])
                        .into_iter()
                        .filter(|p| {
                            p.starts_with(&prefix)
                                && !p.contains("environment")
                                && !p.contains("env.layout")
                        })
                        .collect();
                    cands.sort();
                    if let Some(hit) = cands
                        .iter()
                        .find(|p| p.contains("_lm_a") || p.contains("single_room"))
                        .or_else(|| cands.first())
                    {
                        return Some((hit.clone(), bgm));
                    }
                }
            }
        }
    }
    let fallback = match lower.as_str() {
        "estheriancity" | "estherianenclave" | "act1_town" => Some((
            "media/layouts/act1_town/1x1single_room_a/act1_town.layout",
            Some("music/1day.ogg"),
        )),
        "pathofthehonoredead" | "act1_pass1" | "pass1" => Some((
            "media/layouts/act1_pass1/1x1single_room_a/pass1_lm_a.layout",
            Some("music/1day.ogg"),
        )),
        "templesteppes" | "act1_pass2" | "pass2" => Some((
            "media/layouts/act1_pass2/1x1single_room_b/pass2_lm_a.layout",
            Some("music/1day.ogg"),
        )),
        "crowspass" | "act1_pass3" | "pass3" => Some((
            "media/layouts/act1_pass3/1x1single_room_b/pass3_lm_a.layout",
            Some("music/1snow.ogg"),
        )),
        "zeryphesh" | "act2_town" => Some((
            "media/layouts/act2_town/1x1single_room_a/act2_town_pb_a.layout",
            Some("music/2day.ogg"),
        )),
        _ => None,
    };
    fallback.and_then(|(lp, m)| {
        vfs.exists(lp)
            .then(|| (lp.to_string(), m.map(str::to_string)))
    })
}

pub fn load_world_from_data(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    args: &RunArgs,
) -> Result<GameWorld, String> {
    load_world_with_class(vfs, pack, args, 3)
}

pub fn load_world_with_class(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    args: &RunArgs,
    class_id: u8,
) -> Result<GameWorld, String> {
    let t0 = Instant::now();
    let mut world = GameWorld::new();
    let handheld = args.handheld || cfg!(target_os = "linux");
    world.particles = ParticleSystem::new(if handheld { 256 } else { 768 });
    let mut st = LoaderState::new(vfs);
    let dict = HashDict::builtin();

    if let Some(ref mesh_path) = args.mesh {
        load_mesh_preview(
            vfs,
            pack,
            &mut st,
            &mut world,
            mesh_path,
            None,
            args.anim.as_deref(),
        )?;
        eprintln!(
            "[load] mesh '{}' in {:.0} ms",
            world.scene.name,
            t0.elapsed().as_secs_f32() * 1000.0
        );
        return Ok(world);
    }
    if let Some(ref unit_path) = args.unit {
        let tpl = UnitTemplate::load(vfs, unit_path, Some(dict)).map_err(|e| e.to_string())?;
        let mesh_path = tpl
            .mesh
            .clone()
            .ok_or_else(|| format!("unit '{unit_path}' specifies no MESHFILE"))?;
        load_mesh_preview(
            vfs,
            pack,
            &mut st,
            &mut world,
            &mesh_path,
            tpl.skeleton.as_deref(),
            args.anim.as_deref(),
        )?;
        world.scene.name = if tpl.display_name.is_empty() {
            unit_path.clone()
        } else {
            tpl.display_name
        };
        return Ok(world);
    }
    if let Some(ref ls_path) = args.levelset {
        let raw = vfs.read(ls_path).map_err(|e| e.to_string())?;
        let node = dat::parse_auto(&raw, Some(dict)).map_err(|e| e.to_string())?;
        let ls = LevelSet::from_dat(&node);
        let placed = ls.stitch(args.seed);
        let catalog = RoomPieceCatalog::load(vfs);
        world.scene.name = format!("{} (seed={}, {} pcs)", ls.name, args.seed, placed.len());
        apply_default_environment(&mut world, ls_path);
        for p in placed {
            if let Ok(layout) = LayoutScene::load(vfs, &p.layout, Some(dict)) {
                append_layout(
                    vfs,
                    pack,
                    &mut st,
                    Some(&catalog),
                    &mut world,
                    &layout,
                    p.transform,
                );
            }
        }
        world.scene.shrink_static_batches();
        finalize_world_spawn(vfs, pack, &mut st, &mut world, class_id);
        if !world.particles.emitters.is_empty() {
            world.particles.prewarm(0.8, 1.0 / 30.0);
        }
        return Ok(world);
    }

    let layout_path = match &args.layout {
        Some(p) => Some(p.clone()),
        None => discover_starter_layout(vfs, pack),
    };
    if let Some(lp) = layout_path {
        let t_cat = Instant::now();
        let catalog = RoomPieceCatalog::load(vfs);
        let cat_ms = t_cat.elapsed().as_secs_f32() * 1000.0;

        let t_lay = Instant::now();
        let layout = LayoutScene::load(vfs, &lp, Some(dict))
            .map_err(|e| format!("failed to load layout '{lp}': {e}"))?;
        let lay_ms = t_lay.elapsed().as_secs_f32() * 1000.0;

        apply_default_environment(&mut world, &lp);
        if let Some(tod) = layout.preferred_daytime_env() {
            world.scene.apply_time_of_day(tod, world.camera.distance);
        } else if let Some(env_scene) = probe_sibling_environment(vfs, &lp, dict) {
            if let Some(tod) = env_scene.preferred_daytime_env() {
                world.scene.apply_time_of_day(tod, world.camera.distance);
            }
        }
        append_layout(
            vfs,
            pack,
            &mut st,
            Some(&catalog),
            &mut world,
            &layout,
            Transform::IDENTITY,
        );
        world.scene.shrink_static_batches();
        world.scene.source_path = lp.clone();
        world.scene.name = lp.rsplit('/').next().unwrap_or(&lp).to_string();
        finalize_world_spawn(vfs, pack, &mut st, &mut world, class_id);
        if !world.particles.emitters.is_empty() {
            world.particles.prewarm(0.8, 1.0 / 30.0);
        }
        let sp = world.camera.target;
        let static_verts: usize = world
            .scene
            .static_batches
            .iter()
            .map(|b| b.vertices.len())
            .sum();
        let static_tris: usize = world
            .scene
            .static_batches
            .iter()
            .map(|b| b.indices.len() / 3)
            .sum();
        eprintln!(
            "[load] '{}' in {:.0} ms (catalog {} pcs / {:.0} ms, layout {:.0} ms) | batches={} ({} verts, {} tris) entities={} lights={} walkable={} interact={} warps={} mat_dirs={} spawn=({:.1},{:.1},{:.1})",
            lp,
            t0.elapsed().as_secs_f32() * 1000.0,
            catalog.pieces.len(),
            cat_ms,
            lay_ms,
            world.scene.static_batches.len(),
            static_verts,
            static_tris,
            world.entities.len(),
            world.scene.point_lights.len(),
            world.collision.walkable_cell_count(),
            world.scene.interactables.len(),
            world.scene.warps.len(),
            st.loaded_mat_dirs.len(),
            sp.x,
            sp.y,
            sp.z,
        );
        return Ok(world);
    }

    if let Some(first_mesh) = vfs.filter_suffixes(&[".mesh"]).into_iter().next() {
        eprintln!("No .layout found; auto-previewing first mesh: {first_mesh}");
        load_mesh_preview(
            vfs,
            pack,
            &mut st,
            &mut world,
            &first_mesh,
            None,
            args.anim.as_deref(),
        )?;
        return Ok(world);
    }

    Err(format!(
        "no starter .layout or .mesh discovered in data directory ({} VFS files). Try:\n  openrunic inspect --data {} --stats --list-layouts --list-meshes",
        vfs.len(),
        args.data.as_deref().map(|p| p.display().to_string()).unwrap_or_default()
    ))
}

fn discover_starter_layout(vfs: &Vfs, pack: Option<&PackedDataset>) -> Option<String> {
    for &exact in PREFERRED_STARTER_LAYOUTS {
        if vfs.exists(exact) {
            return Some(exact.to_string());
        }
    }
    let layouts: Vec<String> = match pack {
        Some(p) if !p.index.layouts.is_empty() => p.index.layouts.clone(),
        _ => vfs.filter_suffixes(&[".layout", ".layout.cmp"]),
    };
    for kw in [
        "mainmenu_town",
        "act1_town",
        "enclave",
        "estheria",
        "town",
        "hub",
        "start",
    ] {
        if let Some(hit) = layouts
            .iter()
            .find(|l| l.starts_with("media/layouts/") && l.contains(kw))
        {
            return Some(hit.clone());
        }
    }
    for kw in ["town", "enclave", "hub", "start", "intro"] {
        if let Some(hit) = layouts.iter().find(|l| l.contains(kw)) {
            return Some(hit.clone());
        }
    }
    layouts.into_iter().next()
}

fn probe_sibling_environment(vfs: &Vfs, layout_path: &str, dict: &HashDict) -> Option<LayoutScene> {
    let norm = normalize_path(layout_path);
    let mut dir = norm.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    for _ in 0..3 {
        if dir.is_empty() {
            break;
        }
        for fname in ["environment.layout", "env.layout"] {
            let cand = format!("{dir}/{fname}");
            if vfs.exists(&cand) {
                if let Ok(raw) = vfs.read(&cand) {
                    if let Ok(scene) =
                        openrunic_formats::layout::parse_layout_bytes(&raw, &cand, Some(dict))
                    {
                        if !scene.time_of_day.is_empty() {
                            return Some(scene);
                        }
                    }
                }
            }
        }
        dir = dir.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    }
    None
}

fn apply_default_environment(world: &mut GameWorld, path: &str) {
    let lower = path.to_ascii_lowercase();
    if lower.contains("act1")
        || lower.contains("act2")
        || lower.contains("town")
        || lower.contains("steppe")
        || lower.contains("overworld")
    {
        world.scene.env = EnvironmentState {
            sun_dir: Vec3::new(0.28, 0.80, -0.52).normalize_or(Vec3::Y),
            sun_color: [1.08, 1.00, 0.86],
            ambient_color: [0.84, 0.88, 0.96],
            sky_color: [0.70, 0.82, 1.00],
            ground_color: [0.48, 0.44, 0.40],
            sky_top: [0.26, 0.46, 0.76],
            sky_horizon: [0.64, 0.78, 0.92],
            fog_color: [0.56, 0.68, 0.82],
            fog_near: 42.0,
            fog_far: 96.0,
        };
        world.camera.distance = 22.0;
        world.camera.min_distance = 6.0;
        world.camera.max_distance = 48.0;
        world.camera.pitch = 46.0f32.to_radians();
        // Torchlight II isometric camera sits on the open (+X, -Z) side looking toward (-X, +Z).
        world.camera.yaw = (145.0f32).to_radians();
        world.camera.far = 108.0;
    } else {
        world.scene.env = EnvironmentState {
            sun_dir: Vec3::new(0.30, 0.82, -0.48).normalize_or(Vec3::Y),
            sun_color: [0.98, 0.92, 0.84],
            ambient_color: [0.74, 0.78, 0.88],
            sky_color: [0.58, 0.68, 0.88],
            ground_color: [0.38, 0.34, 0.32],
            sky_top: [0.10, 0.13, 0.22],
            sky_horizon: [0.22, 0.26, 0.38],
            fog_color: [0.18, 0.21, 0.30],
            fog_near: 32.0,
            fog_far: 82.0,
        };
        world.camera.distance = 20.0;
        world.camera.max_distance = 44.0;
        world.camera.pitch = 46.0f32.to_radians();
        world.camera.yaw = (145.0f32).to_radians();
        world.camera.far = 96.0;
    }
}

fn load_mesh(vfs: &Vfs, pack: Option<&PackedDataset>, path: &str) -> Result<OgreMesh, String> {
    let resolved = resolve_vfs_or_search(vfs, path);
    if let Some(pk) = pack {
        let key = resolved.as_deref().unwrap_or(path);
        if let Ok(m) = pk.read_mesh(key) {
            return Ok(m);
        }
    }
    let resolved = resolved?;
    let bytes = vfs.read(&resolved).map_err(|e| e.to_string())?;
    let mut mesh = ogre_mesh::parse_mesh(&bytes)
        .map_err(|e| format!("failed to parse mesh '{resolved}': {e}"))?;
    mesh.compact_shared_vertices();
    Ok(mesh)
}

fn load_skeleton_with_anims(
    vfs: &Vfs,
    mesh_dir: &str,
    name: &str,
    extra_anim: Option<&str>,
) -> Option<(String, OgreSkeleton)> {
    let norm = normalize_path(name);
    let cand = if norm.contains('/') {
        norm
    } else if !mesh_dir.is_empty() {
        format!("{mesh_dir}/{norm}")
    } else {
        norm
    };
    let resolved = resolve_vfs_or_search(vfs, &cand).ok()?;
    let bytes = vfs.read(&resolved).ok()?;
    let mut skel = ogre_skeleton::parse_skeleton(&bytes).ok()?;
    let skel_dir = resolved
        .rsplit_once('/')
        .map(|(d, _)| d)
        .unwrap_or(mesh_dir);

    let try_merge = |skel: &mut OgreSkeleton, dir: &str, fname: &str, fallback: &str| {
        if dir.is_empty() {
            return;
        }
        let p = format!("{dir}/{fname}");
        if let Ok(raw) = vfs.read(&p) {
            if let Ok(other) = ogre_skeleton::parse_skeleton(&raw) {
                skel.merge_animations_from(&other, fallback);
            }
        }
    };

    if let Some(req) = extra_anim {
        let stem = req
            .trim()
            .to_ascii_lowercase()
            .trim_end_matches(".skeleton")
            .to_string();
        if !stem.is_empty() {
            try_merge(&mut skel, skel_dir, &format!("{stem}.skeleton"), req.trim());
        }
    }
    let parent_dir = skel_dir.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    for dir in [skel_dir, parent_dir] {
        if dir.is_empty() {
            continue;
        }
        for &(fname, fallback) in SIBLING_ANIM_FILES {
            try_merge(&mut skel, dir, fname, fallback);
        }
        if skel.find_animation("Idle").is_none() {
            let mut cands = vfs.files_in_dir(dir, ".skeleton");
            cands.sort_by_key(|p| p.len());
            for p in cands {
                let base = p.rsplit('/').next().unwrap_or(&p);
                let skip = ["die", "dead", "wounded", "tied", "sit", "horse", "sleep"]
                    .iter()
                    .any(|kw| base.contains(kw));
                if base.contains("idle") && !skip {
                    if let Ok(raw) = vfs.read(&p) {
                        if let Ok(other) = ogre_skeleton::parse_skeleton(&raw) {
                            skel.merge_animations_from(&other, "Idle");
                            if skel.find_animation("Idle").is_some() {
                                break;
                            }
                        }
                    }
                }
            }
        }
        if skel.find_animation("Idle").is_some() && skel.find_animation("Run").is_some() {
            break;
        }
    }
    Some((resolved, skel))
}

fn resolve_vfs_or_search(vfs: &Vfs, path: &str) -> Result<String, String> {
    if let Some(r) = vfs.resolve(path) {
        return Ok(r);
    }
    let norm = normalize_path(path);
    if let Some(hit) = vfs.resolve_by_basename(&norm) {
        return Ok(hit);
    }
    let basename = norm.rsplit('/').next().unwrap_or(&norm);
    if let Some(hit) = vfs
        .search(basename)
        .into_iter()
        .find(|p| p.ends_with(basename))
    {
        return Ok(hit);
    }
    Err(format!("asset not found in VFS: {path}"))
}

fn attach_entity_skeleton(
    vfs: &Vfs,
    world: &mut GameWorld,
    mesh_dir: &str,
    skel_name: Option<&str>,
    extra_anim: Option<&str>,
) -> Option<String> {
    let sn = skel_name?;
    let norm = normalize_path(sn);
    let cand = if norm.contains('/') {
        norm
    } else if !mesh_dir.is_empty() {
        format!("{mesh_dir}/{norm}")
    } else {
        norm
    };
    if let Some(resolved) = vfs.resolve(&cand) {
        if world.skeletons.contains_key(&resolved) {
            return Some(resolved);
        }
    }
    let (key, skel) = load_skeleton_with_anims(vfs, mesh_dir, sn, extra_anim)?;
    world.skeletons.entry(key.clone()).or_insert(skel);
    Some(key)
}

fn load_mesh_preview(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    st: &mut LoaderState,
    world: &mut GameWorld,
    mesh_path: &str,
    skeleton_override: Option<&str>,
    anim_name: Option<&str>,
) -> Result<(), String> {
    let resolved = resolve_vfs_or_search(vfs, mesh_path)?;
    let mesh_dir = resolved.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let mesh = load_mesh(vfs, pack, &resolved)?;
    st.register_mesh_materials(vfs, world, mesh_dir, &mesh);

    let center = mesh.bounds.center();
    let radius = mesh
        .bounds
        .radius()
        .max(mesh.bounding_radius * 0.5)
        .max(0.5);
    let min_y = if mesh.bounds.is_valid() {
        mesh.bounds.min.y
    } else {
        center.y - radius * 0.75
    };
    let skel_ref = skeleton_override.or(mesh.skeleton_name.as_deref());
    let skel_key = attach_entity_skeleton(vfs, world, mesh_dir, skel_ref, anim_name);

    world.meshes.insert(resolved.clone(), mesh);
    world.scene.name = resolved.rsplit('/').next().unwrap_or(&resolved).to_string();

    // Bright neutral studio lighting so textures read crisply.
    world.scene.env = EnvironmentState {
        sun_dir: Vec3::new(0.45, 0.72, 0.52).normalize_or(Vec3::Y),
        sun_color: [1.05, 0.98, 0.90],
        ambient_color: [0.85, 0.88, 0.95],
        sky_color: [0.68, 0.76, 0.92],
        ground_color: [0.42, 0.38, 0.36],
        sky_top: [0.10, 0.13, 0.22],
        sky_horizon: [0.24, 0.28, 0.40],
        fog_color: [0.18, 0.21, 0.30],
        fog_near: (radius * 10.0).max(20.0),
        fog_far: (radius * 30.0).max(60.0),
    };

    // Subtle studio floor pad
    let pad = (radius * 2.2).max(2.0);
    world.collision.default_ground_y = min_y;
    let fv = [
        OgreVertex {
            pos: [-pad, min_y, -pad],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0, 0.0],
            color: [68, 72, 86, 255],
            ..Default::default()
        },
        OgreVertex {
            pos: [-pad, min_y, pad],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0, 1.0],
            color: [68, 72, 86, 255],
            ..Default::default()
        },
        OgreVertex {
            pos: [pad, min_y, pad],
            normal: [0.0, 1.0, 0.0],
            uv: [1.0, 1.0],
            color: [68, 72, 86, 255],
            ..Default::default()
        },
        OgreVertex {
            pos: [pad, min_y, -pad],
            normal: [0.0, 1.0, 0.0],
            uv: [1.0, 0.0],
            color: [68, 72, 86, 255],
            ..Default::default()
        },
    ];
    world
        .scene
        .push_static_geometry("preview_floor", &fv, &[0, 1, 2, 0, 2, 3], &Mat4::IDENTITY);
    world.scene.point_lights.push(PointLight::steady(
        center + Vec3::new(radius * 2.0, radius * 2.0, radius * 2.4),
        [1.0, 0.94, 0.86],
        radius * 10.0,
        1.4,
    ));
    world.scene.point_lights.push(PointLight::steady(
        center + Vec3::new(-radius * 2.2, radius * 1.2, -radius * 1.4),
        [0.62, 0.78, 1.0],
        radius * 9.0,
        0.85,
    ));

    let mut ent = Entity::new("Preview", EntityKind::Prop, Faction::Neutral, Vec3::ZERO);
    ent.mesh_key = resolved;
    ent.skeleton_key = skel_key.clone();
    ent.shadow_radius = (radius * 0.55).clamp(0.4, 3.0);
    if let Some(a) = anim_name {
        ent.anim.play(a, true, 0.0);
    } else if let Some(ref sk) = skel_key {
        if let Some(skel) = world.skeletons.get(sk) {
            if let Some(idx) = skel
                .find_animation("Idle")
                .or(if skel.animations.is_empty() {
                    None
                } else {
                    Some(0)
                })
            {
                ent.anim.play(&skel.animations[idx].name, true, 0.0);
            }
        }
    }
    world.spawn_entity(ent);
    world.camera.frame_sphere(center, radius);
    world.camera.yaw = (-18.0f32).to_radians();
    world.camera.pitch = 16.0f32.to_radians();
    world.camera.distance *= 0.80;
    world.camera.turntable_speed = 0.45;
    world.camera.free_cam = true;
    Ok(())
}

fn append_layout(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    st: &mut LoaderState,
    catalog: Option<&RoomPieceCatalog>,
    world: &mut GameWorld,
    layout: &LayoutScene,
    offset: Transform,
) {
    let ingest = world.scene.ingest_layout_with_catalog(layout, catalog);
    let offset_m = offset.to_mat4();

    for (xform, mpath, is_shadow) in ingest.static_meshes {
        let norm = normalize_path(&mpath);
        let dir = norm
            .rsplit_once('/')
            .map(|(d, _)| d)
            .unwrap_or("")
            .to_string();
        let mesh_clone = st.get_mesh(vfs, pack, &norm).cloned();
        if let Some(mesh) = mesh_clone {
            st.register_mesh_materials(vfs, world, &dir, &mesh);
            let m = offset_m * xform.to_mat4();
            world
                .scene
                .push_static_ogre_mesh_tagged(&mesh, &m, is_shadow);
        }
    }

    for (xform, cpath) in ingest.collision_meshes {
        let norm = normalize_path(&cpath);
        if let Some(mesh) = st.get_mesh(vfs, pack, &norm).cloned() {
            let m = offset_m * xform.to_mat4();
            for (si, sm) in mesh.submeshes.iter().enumerate() {
                world
                    .collision
                    .ingest_walkable_mesh(mesh.submesh_vertices(si), &sm.indices, &m);
            }
        }
    }

    for (pos, half) in ingest.collision_boxes {
        let wp = offset_m.transform_point(pos);
        world
            .collision
            .add_aabb(wp.x - half.x, wp.x + half.x, wp.z - half.z, wp.z + half.z);
    }
    for (pos, r) in ingest.collision_circles {
        let wp = offset_m.transform_point(pos);
        world.collision.add_circle(wp.x, wp.z, r);
    }

    // Wire logic triggers, logic groups, and interactive triggerables (`0x04`).
    for (id, name, pos, extents) in ingest.triggers {
        let wp = offset_m.transform_point(pos);
        let half = Vec3::new(
            (extents.x * 0.5).max(0.5),
            (extents.y * 0.5).max(1.5),
            (extents.z * 0.5).max(0.5),
        );
        world.logic.triggers.push(TriggerBox {
            id,
            name,
            bounds: Aabb::new(wp - half, wp + half),
            once: false,
            fired: false,
            inside: false,
            target_logic_id: 0,
        });
    }
    for (id, name) in ingest.logic_groups {
        world.logic.groups.push(LogicGroup {
            id,
            name: name.clone(),
            op: LogicOp::Relay,
            fired: false,
            output_timelines: Vec::new(),
            output_event: name,
        });
    }
    for tr in ingest.triggerables {
        let wp = offset_m.transform_point(tr.transform.position);
        let is_portal = tr.action.eq_ignore_ascii_case("LeaveArea");
        let label = if tr.display_name.is_empty() {
            if !tr.target.is_empty() {
                tr.target.clone()
            } else {
                tr.action.clone()
            }
        } else {
            tr.display_name
        };
        if !label.is_empty() || is_portal {
            if is_portal {
                if let Some(existing) = world.scene.interactables.iter_mut().find(|x| {
                    x.action.eq_ignore_ascii_case("LeaveArea") && x.position.distance(wp) < 4.0
                }) {
                    if !label.is_empty() {
                        existing.label = label;
                    }
                    if !tr.target.is_empty() {
                        existing.target = tr.target;
                    }
                    continue;
                }
            }
            world.scene.interactables.push(Interactable {
                id: tr.id,
                label,
                action: tr.action,
                target: tr.target,
                position: wp,
                radius: if is_portal { 3.4 } else { 2.6 },
                used: false,
            });
        }
    }

    // Spawn a bounded set of hostile monsters from `0x05` spawners (skipping lootables/urns/towns).
    let is_town = layout.source_path.to_ascii_lowercase().contains("town");
    if !is_town {
        let mut spawned_foes = world
            .entities
            .iter()
            .filter(|e| e.kind == EntityKind::Monster)
            .count();
        let max_foes = 12usize;
        let spawn_hint = world
            .scene
            .spawns
            .first()
            .map(|s| s.transform.position)
            .or_else(|| world.scene.warps.first().map(|w| w.position));
        for sp in ingest.spawners {
            if spawned_foes >= max_foes {
                break;
            }
            let up = sp.spawn_class.to_ascii_uppercase();
            if [
                "LOOTABLE", "URN", "CHEST", "CRATE", "BARREL", "PROP", "SHRINE", "GOLD", "POTION",
            ]
            .iter()
            .any(|k| up.contains(k))
            {
                continue;
            }
            let wp = offset_m.transform_point(sp.transform.position);
            if spawn_hint.is_some_and(|sh| sh.distance(wp) < 8.5) {
                continue;
            }
            let mpath = if up.contains("ARCHER") || up.contains("RANGED") || up.contains("MAGE") {
                "media/models/monsters/goblins/goblin_winter_ranged01.mesh"
            } else if up.contains("CHAMP") || up.contains("BOSS") {
                "media/models/monsters/goblins/goblin_winter_champ.mesh"
            } else {
                "media/models/monsters/goblins/goblin_winter_melee01.mesh"
            };
            if !world.meshes.contains_key(mpath) {
                if let Some(m) = st.get_mesh(vfs, pack, mpath).cloned() {
                    let dir = mpath.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                    st.register_mesh_materials(vfs, world, dir, &m);
                    world.meshes.insert(mpath.to_string(), m);
                } else {
                    continue;
                }
            }
            let skel_name = world
                .meshes
                .get(mpath)
                .and_then(|m| m.skeleton_name.clone());
            let dir = mpath.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            let skel_key = attach_entity_skeleton(vfs, world, dir, skel_name.as_deref(), None);
            let gy = world.collision.sample_ground_y_near(wp.x, wp.z, wp.y);
            let mut foe = Entity::new(
                sp.spawn_class.clone(),
                EntityKind::Monster,
                Faction::Hostile,
                Vec3::new(wp.x, gy, wp.z),
            );
            foe.mesh_key = mpath.to_string();
            foe.skeleton_key = skel_key.clone();
            foe.hp = 60.0;
            foe.max_hp = 60.0;
            foe.damage = 12.0;
            foe.move_speed = 4.2;
            foe.shadow_radius = 0.65;
            if let Some(ref sk) = skel_key {
                if let Some(skel) = world.skeletons.get(sk) {
                    if let Some(idx) = skel.find_animation("Idle") {
                        foe.anim.play(&skel.animations[idx].name, true, 0.0);
                        foe.anim.time = spawned_foes as f32 * 0.53;
                    }
                }
            }
            world.spawn_entity(foe);
            spawned_foes += 1;
        }
    }

    let max_emitters = if world.particles.capacity() <= 300 {
        16usize
    } else {
        36usize
    };
    let max_lights = if world.particles.capacity() <= 300 {
        16usize
    } else {
        32usize
    };
    for (xform, pfile) in ingest.particles {
        let lower = pfile.to_ascii_lowercase();
        if [
            "puddle",
            "rain",
            "snow",
            "cloud",
            "leaf",
            "leaves",
            "waterrings",
            "riversparkle",
        ]
        .iter()
        .any(|k| lower.contains(k))
        {
            continue;
        }
        let wp = offset_m.transform_point(xform.position);
        let is_fire = ["fire", "torch", "brazier", "flame", "ember", "camp"]
            .iter()
            .any(|k| lower.contains(k));
        let is_lamp = lower.contains("lamp") || lower.contains("lantern");
        let is_arcane = [
            "aura", "healing", "exit", "portal", "crystal", "firefl", "glow", "rune", "warp",
        ]
        .iter()
        .any(|k| lower.contains(k));
        let is_mist =
            lower.contains("waterfall") || lower.contains("mist") || lower.contains("splash");
        if is_fire {
            if world.particles.emitters.len() < max_emitters {
                let mut em = ParticleEmitter::torch_fire(wp);
                em.rate = 14.0;
                world.particles.emitters.push(em);
            }
            if world.scene.point_lights.len() < max_lights {
                world.scene.point_lights.push(PointLight {
                    position: wp + Vec3::new(0.0, 0.4, 0.0),
                    color: [1.0, 0.68, 0.28],
                    radius: 8.5,
                    base_intensity: 1.05,
                    intensity: 1.05,
                    flicker_amp: 0.14,
                    flicker_speed: 6.5,
                    phase: wp.x * 0.37 + wp.z * 0.19,
                });
            }
        } else if is_lamp {
            if world.scene.point_lights.len() < max_lights {
                world.scene.point_lights.push(PointLight {
                    position: wp,
                    color: [1.0, 0.78, 0.44],
                    radius: 7.5,
                    base_intensity: 0.75,
                    intensity: 0.75,
                    flicker_amp: 0.06,
                    flicker_speed: 4.2,
                    phase: wp.x * 0.23 + wp.z * 0.41,
                });
            }
            if world.particles.emitters.len() < max_emitters {
                let mut em = ParticleEmitter::arcane_wisps(wp);
                em.rate = 3.5;
                em.spread = 0.18;
                em.size_start = 0.18;
                em.size_end = 0.02;
                em.color_start = [1.0, 0.86, 0.48, 0.55];
                em.color_end = [1.0, 0.52, 0.14, 0.0];
                world.particles.emitters.push(em);
            }
        } else if is_arcane {
            if world.particles.emitters.len() < max_emitters {
                let mut em = ParticleEmitter::arcane_wisps(wp);
                em.rate = 8.0;
                if lower.contains("healing") {
                    em.color_start = [0.35, 1.0, 0.58, 0.85];
                    em.color_end = [0.18, 0.72, 0.42, 0.0];
                } else if lower.contains("regent") {
                    em.color_start = [1.0, 0.88, 0.42, 0.75];
                    em.color_end = [0.95, 0.62, 0.18, 0.0];
                }
                world.particles.emitters.push(em);
            }
            if world.scene.point_lights.len() < max_lights
                && (lower.contains("crystal") || lower.contains("exit") || lower.contains("portal"))
            {
                world.scene.point_lights.push(PointLight::steady(
                    wp + Vec3::new(0.0, 0.6, 0.0),
                    [0.36, 0.84, 1.0],
                    9.0,
                    0.85,
                ));
            }
        } else if is_mist
            && world.particles.capacity() > 300
            && world.particles.emitters.len() < max_emitters
        {
            world.particles.emitters.push(ParticleEmitter {
                position: wp,
                rate: 6.0,
                accum: 0.0,
                spread: 1.2,
                base_vel: Vec3::new(0.0, 0.55, 0.0),
                vel_jitter: Vec3::new(0.5, 0.35, 0.5),
                lifetime_min: 0.9,
                lifetime_max: 1.7,
                size_start: 0.9,
                size_end: 1.8,
                color_start: [0.80, 0.88, 0.96, 0.22],
                color_end: [0.80, 0.88, 0.96, 0.0],
                gravity: -0.05,
                additive: false,
                enabled: true,
            });
        }
    }

    let mut actor_count = 0usize;
    for (xform, label, mpath, anim, kind) in ingest.mesh_actors {
        let norm = normalize_path(&mpath);
        let dir = norm
            .rsplit_once('/')
            .map(|(d, _)| d)
            .unwrap_or("")
            .to_string();
        let mesh_opt = if world.meshes.contains_key(&norm) {
            Some(())
        } else if let Some(m) = st.get_mesh(vfs, pack, &norm).cloned() {
            st.register_mesh_materials(vfs, world, &dir, &m);
            world.meshes.insert(norm.clone(), m);
            Some(())
        } else {
            None
        };
        if mesh_opt.is_none() {
            continue;
        }
        let wx = offset.mul_transform(&xform);
        let (ek, fac, has_shadow) = match kind {
            LayoutObjectKind::Monster => (EntityKind::Monster, Faction::Hostile, true),
            LayoutObjectKind::Npc => (EntityKind::Npc, Faction::Neutral, true),
            _ => (EntityKind::Prop, Faction::Neutral, false),
        };
        let skel_name = world
            .meshes
            .get(&norm)
            .and_then(|m| m.skeleton_name.clone());
        let skel_key = if ek != EntityKind::Prop || anim.is_some() {
            attach_entity_skeleton(vfs, world, &dir, skel_name.as_deref(), anim.as_deref())
        } else {
            None
        };
        let mut ent = Entity::new(label, ek, fac, wx.position);
        ent.transform = wx;
        let fwd = wx.rotation.rotate_vec3(Vec3::Z);
        ent.facing_yaw = fwd.x.atan2(fwd.z);
        ent.mesh_key = norm;
        ent.skeleton_key = skel_key.clone();
        ent.shadow_radius = if has_shadow { 0.72 } else { 0.0 };
        if let Some(ref a) = anim {
            ent.anim.play(a, true, 0.0);
        } else if let Some(ref sk) = skel_key {
            if let Some(skel) = world.skeletons.get(sk) {
                if let Some(idx) = skel.find_animation("Idle") {
                    ent.anim.play(&skel.animations[idx].name, true, 0.0);
                    // Slightly offset NPC idle phases so towns feel alive.
                    ent.anim.time = (actor_count as f32) * 0.37;
                }
            }
        }
        world.spawn_entity(ent);
        actor_count += 1;
    }

    for (xform, upath, kind) in ingest.unit_actors {
        if let Ok(tpl) = UnitTemplate::load(vfs, &upath, Some(HashDict::builtin())) {
            let (ek, fac) = match kind {
                LayoutObjectKind::Monster => (EntityKind::Monster, Faction::Hostile),
                _ => (EntityKind::Npc, Faction::Neutral),
            };
            let wx = offset.mul_transform(&xform);
            let mut ent = Entity::from_template(tpl, ek, fac, wx.position);
            if !ent.mesh_key.is_empty() && !world.meshes.contains_key(&ent.mesh_key) {
                if let Ok(m) = load_mesh(vfs, pack, &ent.mesh_key) {
                    let dir = ent
                        .mesh_key
                        .rsplit_once('/')
                        .map(|(d, _)| d)
                        .unwrap_or("")
                        .to_string();
                    st.register_mesh_materials(vfs, world, &dir, &m);
                    let skel_ref = ent.skeleton_key.clone().or_else(|| m.skeleton_name.clone());
                    ent.skeleton_key =
                        attach_entity_skeleton(vfs, world, &dir, skel_ref.as_deref(), None);
                    world.meshes.insert(ent.mesh_key.clone(), m);
                }
            }
            let fwd = wx.rotation.rotate_vec3(Vec3::Z);
            ent.facing_yaw = fwd.x.atan2(fwd.z);
            ent.transform.rotation = wx.rotation;
            world.spawn_entity(ent);
        }
    }
}

fn finalize_world_spawn(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    st: &mut LoaderState,
    world: &mut GameWorld,
    class_id: u8,
) {
    let spawn_pos = world
        .scene
        .spawns
        .first()
        .map(|s| s.transform.position)
        .or_else(|| world.scene.warps.first().map(|w| w.position))
        .or_else(|| {
            world
                .entities
                .iter()
                .find(|e| e.kind == EntityKind::Npc)
                .map(|e| e.transform.position)
        })
        .or_else(|| {
            world
                .entities
                .iter()
                .find(|e| e.transform.position.y > -20.0 && e.transform.position.y < 80.0)
                .map(|e| e.transform.position)
        })
        .or_else(|| world.collision.nearest_walkable_to(Vec3::ZERO))
        .unwrap_or(Vec3::ZERO);
    world.collision.default_ground_y = spawn_pos.y;
    let grounded = Vec3::new(
        spawn_pos.x,
        world
            .collision
            .sample_ground_y_near(spawn_pos.x, spawn_pos.z, spawn_pos.y),
        spawn_pos.z,
    );
    world.camera.target = grounded + Vec3::new(0.0, 1.1, 0.0);
    if world.scene.bounds.is_valid() && world.scene.spawns.is_empty() {
        let r = world.scene.bounds.radius();
        if r < 24.0 {
            world.camera.distance = (r * 0.85).clamp(10.0, 22.0);
        }
    }

    let cls = hero_class(class_id);
    world.profile.class_id = cls.id;
    world.profile.class_name = cls.name.to_string();
    world.profile.weapon_name = cls.weapon_name.to_string();
    world.profile.mark_visited(&world.scene.name);

    let mut player = Entity::new(cls.name, EntityKind::Player, Faction::Player, grounded);
    player.facing_yaw = (-45.0f32).to_radians();
    player.sync_rotation_from_yaw();
    player.hp = cls.max_hp;
    player.max_hp = cls.max_hp;
    player.mp = cls.max_mp;
    player.max_mp = cls.max_mp;
    player.damage = cls.damage;
    player.move_speed = cls.move_speed;
    player.radius = 0.45;
    player.shadow_radius = 0.85;

    let mut loaded = false;
    for &cand in cls.meshes.iter().chain(HERO_MESH_CANDIDATES.iter()) {
        if !vfs.exists(cand) {
            continue;
        }
        let Ok(mesh) = load_mesh(vfs, pack, cand) else {
            continue;
        };
        let dir = cand.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        st.register_mesh_materials(vfs, world, dir, &mesh);
        let skel_key = attach_entity_skeleton(vfs, world, dir, mesh.skeleton_name.as_deref(), None);
        world.meshes.insert(cand.to_string(), mesh);
        player.mesh_key = cand.to_string();
        player.skeleton_key = skel_key.clone();
        if let Some(ref sk) = skel_key {
            if let Some(skel) = world.skeletons.get(sk) {
                if let Some(idx) = skel.find_animation("Idle") {
                    player.anim.play(&skel.animations[idx].name, true, 0.0);
                }
            }
        }
        attach_weapon_mesh(
            vfs,
            pack,
            st,
            world,
            &mut player,
            cls.weapon_mesh,
            &["tag_righthand", "Bip01 R Hand", "R_Hand", "RightHand"],
        );
        loaded = true;
        break;
    }
    let _ = loaded;
    world.spawn_entity(player);
}

pub fn attach_weapon_mesh(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    st: &mut LoaderState,
    world: &mut GameWorld,
    entity: &mut Entity,
    weapon_path: &str,
    bone_candidates: &[&str],
) {
    let Some(ref sk) = entity.skeleton_key else {
        return;
    };
    let bone_name = world.skeletons.get(sk).and_then(|skel| {
        bone_candidates
            .iter()
            .find(|&&b| skel.bone_index_by_name(b).is_some())
            .map(|&b| b.to_string())
    });
    let Some(bone_name) = bone_name else {
        return;
    };
    let norm = normalize_path(weapon_path);
    if !world.meshes.contains_key(&norm) {
        let Ok(mesh) = load_mesh(vfs, pack, &norm) else {
            return;
        };
        let dir = norm.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        st.register_mesh_materials(vfs, world, dir, &mesh);
        world.meshes.insert(norm.clone(), mesh);
    }
    entity.attachments.push(BoneAttachment {
        bone_name,
        mesh_key: norm,
        local_offset: Transform::IDENTITY,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires OPENRUNIC_DATA pointing at a local Torchlight II install"]
    fn act1_town_collision_and_dungeon_resolve_smoke() {
        let Some(root) = std::env::var_os("OPENRUNIC_DATA") else {
            return;
        };
        let vfs = Vfs::open_game_dir(std::path::Path::new(&root)).unwrap();
        let args = RunArgs {
            data: Some(root.into()),
            ..Default::default()
        };
        let world = load_world_from_data(&vfs, None, &args).unwrap();
        let start = world.player().unwrap().transform.position;
        assert!(
            world
                .collision
                .try_sample_walkable(start.x, start.z, start.y, 0.85, 0.72)
                .is_some(),
            "spawn {start:?} is not on a walkable cell"
        );
        let mut max_travel = 0.0f32;
        for deg in (0..360).step_by(45) {
            let rad = (deg as f32).to_radians();
            let dx = rad.cos() * 0.25;
            let dz = rad.sin() * 0.25;
            let mut p = start;
            let mut prev_y = p.y;
            for _ in 0..24 {
                p = world.collision.move_and_slide(p, [dx, dz], 0.45);
                let dy = prev_y - p.y;
                assert!(
                    dy <= 0.75,
                    "dir {deg} dropped {dy:.2}m in a single step: {prev_y:.2} -> {:.2} at {p:?}",
                    p.y
                );
                prev_y = p.y;
            }
            let dist = ((p.x - start.x).powi(2) + (p.z - start.z).powi(2)).sqrt();
            eprintln!(
                "  walk deg={deg:>3} -> ({:.2}, {:.2}, {:.2}) dist={dist:.2}",
                p.x, p.y, p.z
            );
            max_travel = max_travel.max(dist);
        }
        assert!(
            max_travel > 2.5,
            "hero appears trapped near spawn (max_travel={max_travel:.2})"
        );
        assert!(resolve_dungeon_target(&vfs, "CrowsPass").is_some());
        assert!(resolve_dungeon_target(&vfs, "Zeryphesh").is_some());
    }
}
