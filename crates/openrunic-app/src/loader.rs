//! Asset & scene loader bridging `openrunic-formats` / `openrunic-pack` into `openrunic-world`.

use std::collections::HashSet;

use openrunic_formats::dat::{self, HashDict};
use openrunic_formats::layout::{LayoutObjectKind, LayoutScene};
use openrunic_formats::levelset::LevelSet;
use openrunic_formats::math::{Mat4, Transform, Vec3};
use openrunic_formats::normalize_path;
use openrunic_formats::ogre_material::MaterialLibrary;
use openrunic_formats::ogre_mesh::{self, OgreMesh, OgreVertex};
use openrunic_formats::ogre_skeleton::{self, OgreSkeleton};
use openrunic_formats::units::UnitTemplate;
use openrunic_formats::vfs::Vfs;
use openrunic_pack::PackedDataset;
use openrunic_world::entity::{Entity, EntityKind, Faction};
use openrunic_world::scene::{PointLight, SceneMaterial};
use openrunic_world::GameWorld;

use crate::cli::RunArgs;

pub fn load_world_from_data(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    args: &RunArgs,
) -> Result<GameWorld, String> {
    let mut world = GameWorld::new();
    let mut mat_lib = MaterialLibrary::new();
    load_material_scripts(vfs, &mut mat_lib, None);
    let dict = HashDict::new();

    if let Some(ref mesh_path) = args.mesh {
        load_mesh_preview(
            vfs,
            pack,
            &mut mat_lib,
            &mut world,
            mesh_path,
            None,
            args.anim.as_deref(),
        )?;
        return Ok(world);
    }
    if let Some(ref unit_path) = args.unit {
        let tpl = UnitTemplate::load(vfs, unit_path, Some(&dict)).map_err(|e| e.to_string())?;
        let mesh_path = tpl
            .mesh
            .clone()
            .ok_or_else(|| format!("unit '{unit_path}' specifies no MESHFILE"))?;
        load_mesh_preview(
            vfs,
            pack,
            &mut mat_lib,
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
        let node = dat::parse_auto(&raw, Some(&dict)).map_err(|e| e.to_string())?;
        let ls = LevelSet::from_dat(&node);
        let placed = ls.stitch(args.seed);
        world.scene.name = format!("{} (seed={}, {} pcs)", ls.name, args.seed, placed.len());
        let mut loaded_mats = HashSet::new();
        for p in placed {
            if let Ok(layout) = LayoutScene::load(vfs, &p.layout, Some(&dict)) {
                append_layout(
                    vfs,
                    pack,
                    &mut mat_lib,
                    &mut loaded_mats,
                    &mut world,
                    &layout,
                    p.transform,
                );
            }
        }
        finalize_world_spawn(&mut world);
        return Ok(world);
    }

    let layout_path = match &args.layout {
        Some(p) => Some(p.clone()),
        None => discover_starter_layout(vfs, pack),
    };
    if let Some(lp) = layout_path {
        let layout = LayoutScene::load(vfs, &lp, Some(&dict))
            .map_err(|e| format!("failed to load layout '{lp}': {e}"))?;
        let mut loaded_mats = HashSet::new();
        append_layout(
            vfs,
            pack,
            &mut mat_lib,
            &mut loaded_mats,
            &mut world,
            &layout,
            Transform::IDENTITY,
        );
        finalize_world_spawn(&mut world);
        return Ok(world);
    }

    if let Some(first_mesh) = vfs.filter_suffixes(&[".mesh"]).into_iter().next() {
        eprintln!("No .layout found; auto-previewing first mesh: {first_mesh}");
        load_mesh_preview(
            vfs,
            pack,
            &mut mat_lib,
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
    let layouts: Vec<String> = match pack {
        Some(p) if !p.index.layouts.is_empty() => p.index.layouts.clone(),
        _ => vfs.filter_suffixes(&[".layout", ".layout.cmp"]),
    };
    for kw in ["town", "enclave", "estheria", "hub", "start", "intro"] {
        if let Some(hit) = layouts.iter().find(|l| l.contains(kw)) {
            return Some(hit.clone());
        }
    }
    layouts.into_iter().next()
}

fn load_mesh(vfs: &Vfs, pack: Option<&PackedDataset>, path: &str) -> Result<OgreMesh, String> {
    if let Some(pk) = pack {
        if let Ok(m) = pk.read_mesh(path) {
            return Ok(m);
        }
    }
    let resolved = resolve_vfs_or_search(vfs, path)?;
    let bytes = vfs.read(&resolved).map_err(|e| e.to_string())?;
    ogre_mesh::parse_mesh(&bytes).map_err(|e| format!("failed to parse mesh '{resolved}': {e}"))
}

fn load_skeleton(vfs: &Vfs, mesh_dir: &str, name: &str) -> Option<OgreSkeleton> {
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
    ogre_skeleton::parse_skeleton(&bytes).ok()
}

fn resolve_vfs_or_search(vfs: &Vfs, path: &str) -> Result<String, String> {
    if let Some(r) = vfs.resolve(path) {
        return Ok(r);
    }
    let norm = normalize_path(path);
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

fn load_material_scripts(vfs: &Vfs, lib: &mut MaterialLibrary, dir_filter: Option<&str>) {
    let mats = vfs.filter_suffixes(&[".material"]);
    let mut loaded = 0usize;
    for path in mats {
        if let Some(f) = dir_filter {
            if !path.starts_with(f) {
                continue;
            }
        } else if loaded >= 1200 {
            break;
        }
        if let Ok(bytes) = vfs.read(&path) {
            let text = dat::decode_text(&bytes);
            lib.parse_script(&text);
            loaded += 1;
        }
    }
}

fn register_mesh_materials(
    vfs: &Vfs,
    mat_lib: &mut MaterialLibrary,
    world: &mut GameWorld,
    mesh_dir: &str,
    mesh: &OgreMesh,
) {
    if !mesh_dir.is_empty() {
        load_material_scripts(vfs, mat_lib, Some(mesh_dir));
    }
    for sm in &mesh.submeshes {
        if sm.material.is_empty() || world.scene.material(&sm.material).is_some() {
            continue;
        }
        if let Some(resolved) = mat_lib.resolve(&sm.material, Some(&sm.texture_aliases)) {
            let mut smat = SceneMaterial::from(&resolved);
            if let Some(ref t) = smat.texture {
                if !t.contains('/') && !mesh_dir.is_empty() {
                    let candidate = format!("{mesh_dir}/{}", normalize_path(t));
                    if vfs.exists(&candidate) {
                        smat.texture = Some(candidate);
                    }
                }
            }
            world.scene.add_material(smat);
        }
    }
}

fn load_mesh_preview(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    mat_lib: &mut MaterialLibrary,
    world: &mut GameWorld,
    mesh_path: &str,
    skeleton_override: Option<&str>,
    anim_name: Option<&str>,
) -> Result<(), String> {
    let norm = normalize_path(mesh_path);
    let mesh_dir = norm.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let mesh = load_mesh(vfs, pack, &norm)?;
    register_mesh_materials(vfs, mat_lib, world, mesh_dir, &mesh);

    let center = mesh.bounds.center();
    let radius = mesh.bounding_radius.max(mesh.bounds.radius()).max(0.5);
    let skel_key = skeleton_override
        .map(str::to_string)
        .or_else(|| mesh.skeleton_name.clone())
        .and_then(|sn| {
            let skel = load_skeleton(vfs, mesh_dir, &sn)?;
            let key = normalize_path(&sn);
            world.skeletons.insert(key.clone(), skel);
            Some(key)
        });

    world.meshes.insert(norm.clone(), mesh);
    world.scene.name = norm.rsplit('/').next().unwrap_or(&norm).to_string();

    // Subtle studio floor pad
    let pad = (radius * 2.4).max(2.0);
    let y = center.y - radius * 0.75;
    world.collision.default_ground_y = y;
    let fv = [
        OgreVertex {
            pos: [-pad, y, -pad],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0, 0.0],
            color: [74, 78, 92, 255],
            ..Default::default()
        },
        OgreVertex {
            pos: [-pad, y, pad],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0, 1.0],
            color: [74, 78, 92, 255],
            ..Default::default()
        },
        OgreVertex {
            pos: [pad, y, pad],
            normal: [0.0, 1.0, 0.0],
            uv: [1.0, 1.0],
            color: [74, 78, 92, 255],
            ..Default::default()
        },
        OgreVertex {
            pos: [pad, y, -pad],
            normal: [0.0, 1.0, 0.0],
            uv: [1.0, 0.0],
            color: [74, 78, 92, 255],
            ..Default::default()
        },
    ];
    world
        .scene
        .push_static_geometry("preview_floor", &fv, &[0, 1, 2, 0, 2, 3], &Mat4::IDENTITY);
    world.scene.point_lights.push(PointLight::steady(
        center + Vec3::new(radius * 2.0, radius * 2.2, radius * 2.0),
        [1.0, 0.92, 0.82],
        radius * 10.0,
        2.4,
    ));

    let mut ent = Entity::new("Preview", EntityKind::Prop, Faction::Neutral, Vec3::ZERO);
    ent.mesh_key = norm;
    ent.skeleton_key = skel_key.clone();
    ent.shadow_radius = radius * 0.65;
    if let Some(a) = anim_name {
        ent.anim.play(a, true, 0.0);
    } else if let Some(ref sk) = skel_key {
        if let Some(skel) = world.skeletons.get(sk) {
            if let Some(first) = skel.animations.first() {
                ent.anim.play(&first.name, true, 0.0);
            }
        }
    }
    world.spawn_entity(ent);
    world.camera.frame_sphere(center, radius);
    world.camera.turntable_speed = 0.45;
    world.camera.free_cam = true;
    Ok(())
}

fn append_layout(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    mat_lib: &mut MaterialLibrary,
    loaded_dirs: &mut HashSet<String>,
    world: &mut GameWorld,
    layout: &LayoutScene,
    offset: Transform,
) {
    let (static_meshes, actors) = world.scene.ingest_layout_metadata(layout);
    let offset_m = offset.to_mat4();
    let mut mesh_cache: std::collections::HashMap<String, Option<OgreMesh>> =
        std::collections::HashMap::new();

    for (xform, mpath) in static_meshes {
        let norm = normalize_path(&mpath);
        let mesh_opt = mesh_cache.entry(norm.clone()).or_insert_with(|| {
            let m = load_mesh(vfs, pack, &norm).ok()?;
            let dir = norm
                .rsplit_once('/')
                .map(|(d, _)| d)
                .unwrap_or("")
                .to_string();
            if loaded_dirs.insert(dir.clone()) {
                load_material_scripts(vfs, mat_lib, Some(&dir));
            }
            Some(m)
        });
        if let Some(mesh) = mesh_opt.as_ref() {
            let dir = norm.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            register_mesh_materials(vfs, mat_lib, world, dir, mesh);
            let m = offset_m * xform.to_mat4();
            world.scene.push_static_ogre_mesh(mesh, &m);
        }
    }

    for (xform, upath, kind) in actors {
        if let Ok(tpl) = UnitTemplate::load(vfs, &upath, None) {
            let (ek, fac) = match kind {
                LayoutObjectKind::Monster => (EntityKind::Monster, Faction::Hostile),
                _ => (EntityKind::Npc, Faction::Neutral),
            };
            let pos = offset.mul_transform(&xform).position;
            let mut ent = Entity::from_template(tpl, ek, fac, pos);
            if !ent.mesh_key.is_empty() && !world.meshes.contains_key(&ent.mesh_key) {
                if let Ok(m) = load_mesh(vfs, pack, &ent.mesh_key) {
                    let dir = ent.mesh_key.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                    register_mesh_materials(vfs, mat_lib, world, dir, &m);
                    world.meshes.insert(ent.mesh_key.clone(), m);
                }
            }
            ent.facing_yaw = 0.0;
            world.spawn_entity(ent);
        }
    }
}

fn finalize_world_spawn(world: &mut GameWorld) {
    let spawn_pos = world
        .scene
        .spawns
        .first()
        .map(|s| s.transform.position)
        .unwrap_or_else(|| {
            if world.scene.bounds.is_valid() {
                let c = world.scene.bounds.center();
                Vec3::new(c.x, world.scene.bounds.min.y, c.z)
            } else {
                Vec3::ZERO
            }
        });
    world.collision.default_ground_y = spawn_pos.y;
    world.camera.target = spawn_pos + Vec3::new(0.0, 1.0, 0.0);
    if world.scene.bounds.is_valid() && world.scene.spawns.is_empty() {
        let r = world.scene.bounds.radius().clamp(8.0, 60.0);
        world.camera.distance = r * 0.9;
    }
    let player = Entity::new("Player", EntityKind::Player, Faction::Player, spawn_pos);
    world.spawn_entity(player);
}
