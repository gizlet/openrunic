//! `openrunic` CLI binary and interactive runtime loop.

mod cli;
mod loader;
mod save;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::time::Instant;

use game_kit_gfx::{BackendPreference, GfxDevice, SamplerDesc};
use game_kit_host::input::{Button, InputHost};
use game_kit_host::sdl::{
    SdlEvent, SdlWindow, WindowConfig, SCANCODE_A, SCANCODE_D, SCANCODE_DOWN, SCANCODE_E,
    SCANCODE_ESCAPE, SCANCODE_F, SCANCODE_LEFT, SCANCODE_Q, SCANCODE_RIGHT, SCANCODE_S,
    SCANCODE_SPACE, SCANCODE_UP, SCANCODE_W,
};
use openrunic_formats::dat::{self, HashDict};
use openrunic_formats::layout;
use openrunic_formats::math::Vec3;
use openrunic_formats::ogre_material::MaterialLibrary;
use openrunic_formats::ogre_mesh;
use openrunic_formats::ogre_skeleton;
use openrunic_formats::texture;
use openrunic_formats::vfs::{resolve_game_root, Vfs};
use openrunic_gfx::audio::AudioEngine;
use openrunic_gfx::renderer::{Renderer, RendererConfig};
use openrunic_pack::{pack_dataset, PackConfig, PackedDataset};
use openrunic_world::demo_scene::{build_demo_textures, build_demo_world, TEX_RUNE_DAIS};
use openrunic_world::gameplay::{SimEvent, SimInput};
use openrunic_world::GameWorld;

use crate::cli::{parse_args, Command, InspectArgs, PackArgs, RunArgs, USAGE};
use crate::save::{SaveData, SAVE_SCHEMA_VERSION};

const SFX_SWING: &str = "media/sounds/skill/slashing_swing.wav";
const SFX_HIT: &str = "media/sounds/impact/hit_largemetalswordimpact.wav";
const SFX_DEATH: &str = "media/sounds/character/goblin/goblinlarge_death.wav";
const SFX_CHEST: &str = "media/sounds/item/event/closechest.wav";
const SFX_UI_CLICK: &str = "media/sounds/character/frontendsounds/outlander_select_swishclick.ogg";

fn main() {
    let cmd = match parse_args(std::env::args()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            process::exit(2);
        }
    };
    let res = match cmd {
        Command::Help => {
            print!("{USAGE}");
            Ok(())
        }
        Command::Inspect(a) => cmd_inspect(a),
        Command::Pack(a) => cmd_pack(a),
        Command::Run(a) => cmd_run(*a),
    };
    if let Err(e) = res {
        eprintln!("error: {e}");
        process::exit(1);
    }
}

fn cmd_inspect(args: InspectArgs) -> Result<(), String> {
    let vfs = Vfs::open_game_dir(&args.data).map_err(|e| e.to_string())?;
    for w in vfs.warnings() {
        eprintln!("warn: {w}");
    }
    if let Some(ref vpath) = args.extract {
        let out = args
            .out
            .as_ref()
            .ok_or_else(|| "--extract requires --out <FILE>".to_string())?;
        let bytes = vfs.read(vpath).map_err(|e| e.to_string())?;
        if let Some(parent) = out.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        fs::write(out, &bytes).map_err(|e| e.to_string())?;
        println!("extracted {} bytes -> {}", bytes.len(), out.display());
        return Ok(());
    }
    if let Some(ref vpath) = args.dump_dat {
        let bytes = vfs.read(vpath).map_err(|e| e.to_string())?;
        let node = dat::parse_auto(&bytes, None).map_err(|e| e.to_string())?;
        print!("{}", node.dump_text());
        return Ok(());
    }
    let any_list = args.list_layouts
        || args.list_meshes
        || args.list_units
        || args.filter.is_some()
        || args.audit;
    if args.stats || !any_list {
        let st = vfs.stats();
        println!("Data root: {}", args.data.display());
        println!(
            "Archives:  {} PAK, {} MOD, {} ZIP, {} loose files",
            st.pak_archives, st.mod_archives, st.zip_archives, st.loose_files
        );
        println!("Total:     {} virtual files", st.total_files);
        let mut exts: Vec<_> = st.by_extension.iter().collect();
        exts.sort_by(|a, b| b.1.cmp(a.1));
        for (ext, count) in exts.into_iter().take(20) {
            println!("  .{ext:<12} {count}");
        }
    }
    if args.audit {
        run_audit(&vfs);
    }
    if args.list_layouts {
        for p in vfs.filter_suffixes(&[".layout", ".layout.cmp"]) {
            println!("{p}");
        }
    }
    if args.list_meshes {
        for p in vfs.filter_suffixes(&[".mesh"]) {
            println!("{p}");
        }
    }
    if args.list_units {
        for p in vfs
            .filter_suffixes(&[".dat", ".dat.adm"])
            .into_iter()
            .filter(|p| p.contains("/units/"))
        {
            println!("{p}");
        }
    }
    if let Some(ref f) = args.filter {
        for p in vfs.search(f) {
            println!("{p}");
        }
    }
    Ok(())
}

fn run_audit(vfs: &Vfs) {
    let t0 = Instant::now();
    let dict = HashDict::builtin();
    println!("--- Format Audit ---");

    let report = |label: &str, ok: usize, total: usize, extra: &str, errs: &[String]| {
        let pct = if total == 0 {
            100.0
        } else {
            ok as f64 * 100.0 / total as f64
        };
        println!("  {label:<18} {ok:>6} / {total:<6} ({pct:5.1}%){extra}");
        for e in errs {
            println!("    ! {e}");
        }
    };

    // DAT / TEMPLATE / ANIMATION / HIE
    let dats = vfs.filter_suffixes(&[".dat", ".dat.adm", ".template", ".animation", ".hie"]);
    let (mut ok, mut errs) = (0usize, Vec::new());
    for p in &dats {
        match vfs.read(p).and_then(|b| dat::parse_auto(&b, Some(dict))) {
            Ok(_) => ok += 1,
            Err(e) if errs.len() < 5 => errs.push(format!("{p}: {e}")),
            Err(_) => {}
        }
    }
    report("DAT/TPL/ANIM/HIE", ok, dats.len(), "", &errs);

    // LAYOUT
    let layouts = vfs.filter_suffixes(&[".layout", ".layout.cmp"]);
    let (mut ok, mut objs, mut errs) = (0usize, 0usize, Vec::new());
    for p in &layouts {
        match vfs
            .read(p)
            .and_then(|b| layout::parse_layout_bytes(&b, p, Some(dict)))
        {
            Ok(s) => {
                ok += 1;
                objs += s.flatten_enabled().len();
            }
            Err(e) if errs.len() < 5 => errs.push(format!("{p}: {e}")),
            Err(_) => {}
        }
    }
    report(
        "LAYOUT",
        ok,
        layouts.len(),
        &format!("  ({objs} objects)"),
        &errs,
    );

    // MESH
    let meshes = vfs.filter_suffixes(&[".mesh"]);
    let (mut ok, mut subs, mut errs) = (0usize, 0usize, Vec::new());
    for p in &meshes {
        match vfs.read(p).and_then(|b| ogre_mesh::parse_mesh(&b)) {
            Ok(m) => {
                ok += 1;
                subs += m.submeshes.len();
            }
            Err(e) if errs.len() < 5 => errs.push(format!("{p}: {e}")),
            Err(_) => {}
        }
    }
    report(
        "OGRE MESH",
        ok,
        meshes.len(),
        &format!("  ({subs} submeshes)"),
        &errs,
    );

    // SKELETON
    let skels = vfs.filter_suffixes(&[".skeleton"]);
    let (mut ok, mut bones, mut anims, mut errs) = (0usize, 0usize, 0usize, Vec::new());
    for p in &skels {
        match vfs.read(p).and_then(|b| ogre_skeleton::parse_skeleton(&b)) {
            Ok(s) => {
                ok += 1;
                bones += s.bones.len();
                anims += s.animations.len();
            }
            Err(e) if errs.len() < 5 => errs.push(format!("{p}: {e}")),
            Err(_) => {}
        }
    }
    report(
        "OGRE SKELETON",
        ok,
        skels.len(),
        &format!("  ({bones} bones, {anims} anims)"),
        &errs,
    );

    // MATERIAL
    let mats = vfs.filter_suffixes(&[".material"]);
    let (mut ok, mut errs) = (0usize, Vec::new());
    let mut lib = MaterialLibrary::new();
    for p in &mats {
        match vfs.read(p) {
            Ok(b) => {
                let txt = dat::decode_text(&b);
                lib.parse_script(&txt);
                ok += 1;
            }
            Err(e) if errs.len() < 5 => errs.push(format!("{p}: {e}")),
            Err(_) => {}
        }
    }
    report(
        "OGRE MATERIAL",
        ok,
        mats.len(),
        &format!("  ({} unique mats)", lib.len()),
        &errs,
    );

    // DDS / PNG / TGA (max_dim=16 skips top DDS mips for fast audit)
    let texs = vfs.filter_suffixes(&[".dds", ".png", ".tga"]);
    let (mut ok, mut errs) = (0usize, Vec::new());
    for p in &texs {
        match vfs.read(p).and_then(|b| texture::decode_texture(&b, p, 16)) {
            Ok(_) => ok += 1,
            Err(e) if errs.len() < 5 => errs.push(format!("{p}: {e}")),
            Err(_) => {}
        }
    }
    report("DDS/PNG/TGA", ok, texs.len(), "", &errs);
    println!("Audit completed in {:.2}s", t0.elapsed().as_secs_f32());
}

fn cmd_pack(args: PackArgs) -> Result<(), String> {
    let vfs = Vfs::open_game_dir(&args.input).map_err(|e| e.to_string())?;
    let cfg = PackConfig {
        max_tex: args.max_tex,
        lod_ratio: args.lod_ratio,
        max_textures: args.max_textures,
        max_meshes: args.max_meshes,
        filter: args.filter,
    };
    let t0 = Instant::now();
    let st = pack_dataset(&vfs, &args.output, &cfg).map_err(|e| e.to_string())?;
    println!(
        "Packed -> {} in {:.2}s",
        args.output.display(),
        t0.elapsed().as_secs_f32()
    );
    let mib = |b: u64| b as f64 / (1024.0 * 1024.0);
    println!(
        "  textures: {} packed ({} failed), {:.2} MiB -> {:.2} MiB",
        st.textures_packed,
        st.textures_failed,
        mib(st.texture_bytes_in),
        mib(st.texture_bytes_out)
    );
    println!(
        "  meshes:   {} packed ({} failed), {} -> {} tris, {:.2} MiB -> {:.2} MiB",
        st.meshes_packed,
        st.meshes_failed,
        st.mesh_tris_in,
        st.mesh_tris_out,
        mib(st.mesh_bytes_in),
        mib(st.mesh_bytes_out)
    );
    println!(
        "  index:    {} layouts, {} units, {} materials, {} skeletons",
        st.layouts_indexed, st.units_indexed, st.materials_indexed, st.skeletons_indexed
    );
    // Verify the produced archive opens cleanly via PackedDataset.
    let verified =
        PackedDataset::open(&args.output).map_err(|e| format!("pack verify failed: {e}"))?;
    println!(
        "  verified: PackedDataset opened ({} layouts, {} meshes indexed)",
        verified.index.layouts.len(),
        verified.index.meshes.len()
    );
    Ok(())
}

fn rss_tag() -> String {
    #[cfg(target_os = "linux")]
    {
        let Ok(status) = fs::read_to_string("/proc/self/status") else {
            return String::new();
        };
        let mut rss_kb: Option<u64> = None;
        let mut hwm_kb: Option<u64> = None;
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                rss_kb = rest.split_whitespace().next().and_then(|v| v.parse().ok());
            } else if let Some(rest) = line.strip_prefix("VmHWM:") {
                hwm_kb = rest.split_whitespace().next().and_then(|v| v.parse().ok());
            }
        }
        match (rss_kb, hwm_kb) {
            (Some(r), Some(h)) => {
                format!(
                    " | rss={:.1} MiB (hwm={:.1})",
                    r as f64 / 1024.0,
                    h as f64 / 1024.0
                )
            }
            (Some(r), None) => format!(" | rss={:.1} MiB", r as f64 / 1024.0),
            _ => String::new(),
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        String::new()
    }
}

fn wants_headless_vulkan(args: &RunArgs) -> bool {
    if args.screenshot.is_none() {
        return false;
    }
    std::env::var("GAME_KIT_GFX_BACKEND")
        .map(|v| matches!(v.to_ascii_lowercase().as_str(), "vk" | "vulkan"))
        .unwrap_or(false)
}

fn start_zone_bgm(
    audio: &mut AudioEngine,
    vfs: Option<&Vfs>,
    world: &GameWorld,
    override_track: Option<&str>,
    current_bgm: &mut Option<String>,
) {
    if !audio.is_active() {
        return;
    }
    let Some(v) = vfs else {
        return;
    };
    let bgm = override_track
        .and_then(|t| v.resolve(t).or_else(|| v.resolve_by_basename(t)))
        .or_else(|| {
            world
                .scene
                .music_tracks
                .iter()
                .find_map(|t| v.resolve(t).or_else(|| v.resolve_by_basename(t)))
        })
        .or_else(|| v.resolve("music/1day.ogg"))
        .or_else(|| {
            v.filter_suffixes(&[".ogg"])
                .into_iter()
                .find(|p| p.starts_with("music/"))
        });
    let Some(track) = bgm else {
        return;
    };
    if current_bgm.as_deref() == Some(track.as_str()) {
        return;
    }
    let t_aud = Instant::now();
    if audio.play_bgm_vfs(v, &track, 0.35, true) {
        eprintln!(
            "[audio] streaming BGM: {track} ({} ms){}",
            t_aud.elapsed().as_millis(),
            rss_tag()
        );
        *current_bgm = Some(track);
    }
}

#[allow(clippy::too_many_arguments)]
fn warp_to_layout(
    layout_path: &str,
    bgm_override: Option<&str>,
    preserve_player: bool,
    class_override: Option<u8>,
    args: &RunArgs,
    vfs: Option<&Vfs>,
    pack: Option<&PackedDataset>,
    renderer: &mut Renderer,
    gpu: &mut GfxDevice,
    audio: &mut AudioEngine,
    current_bgm: &mut Option<String>,
    world: &mut GameWorld,
) -> Result<(), String> {
    let Some(v) = vfs else {
        return Err("cannot warp without --data".into());
    };
    let prev_profile = world.profile.clone();
    let prev_vitals = world
        .player()
        .map(|p| (p.hp, p.max_hp, p.mp, p.max_mp, p.damage));
    let class_id = class_override.unwrap_or(prev_profile.class_id);

    let mut next_args = args.clone();
    next_args.layout = Some(layout_path.to_string());
    next_args.levelset = None;
    next_args.mesh = None;
    next_args.unit = None;

    renderer.clear_scene(gpu);
    let mut next_world = loader::load_world_with_class(v, pack, &next_args, class_id)?;
    if args.free_cam {
        next_world.camera.free_cam = true;
    }
    if preserve_player && class_override.is_none() {
        let mut prof = prev_profile;
        prof.mark_visited(&next_world.scene.name);
        next_world.profile = prof;
        if let (Some(p), Some((hp, max_hp, mp, max_mp, damage))) =
            (next_world.player_mut(), prev_vitals)
        {
            p.max_hp = max_hp.max(p.max_hp);
            p.hp = hp.clamp(1.0, p.max_hp);
            p.max_mp = max_mp.max(p.max_mp);
            p.mp = mp.clamp(0.0, p.max_mp);
            p.damage = damage.max(p.damage);
        }
    }
    *world = next_world;
    start_zone_bgm(audio, vfs, world, bgm_override, current_bgm);
    Ok(())
}

fn build_save_data(world: &GameWorld) -> SaveData {
    let (pos, yaw, hp, max_hp, mp, max_mp) = world
        .player()
        .map(|p| {
            (
                p.transform.position.to_array(),
                p.facing_yaw,
                p.hp,
                p.max_hp,
                p.mp,
                p.max_mp,
            )
        })
        .unwrap_or(([0.0; 3], 0.0, 100.0, 100.0, 50.0, 50.0));
    SaveData {
        schema: SAVE_SCHEMA_VERSION,
        name: world.profile.name.clone(),
        class_id: world.profile.class_id,
        layout: world.scene.source_path.clone(),
        pos,
        yaw,
        hp,
        max_hp,
        mp,
        max_mp,
        level: world.profile.level,
        xp: world.profile.xp,
        gold: world.profile.gold,
        visited_zones: world.profile.visited_zones.clone(),
        saved_epoch_secs: SaveData::now_epoch_secs(),
    }
}

fn resolve_save_dir(args: &RunArgs) -> Option<PathBuf> {
    args.save_dir
        .clone()
        .or_else(|| std::env::var_os("GIZLET_SAVE_DIR").map(PathBuf::from))
        .filter(|p| !p.as_os_str().is_empty())
}

#[allow(dead_code)]
fn apply_save_to_world(world: &mut GameWorld, save: &SaveData) {
    world.profile.name = save.name.clone();
    world.profile.level = save.level.max(1);
    world.profile.xp = save.xp;
    world.profile.gold = save.gold;
    for z in &save.visited_zones {
        world.profile.mark_visited(z);
    }
    let target_pos = Vec3::from_array(save.pos);
    let gy = world
        .collision
        .sample_ground_y_near(target_pos.x, target_pos.z, target_pos.y);
    let grounded = Vec3::new(target_pos.x, gy, target_pos.z);
    if let Some(p) = world.player_mut() {
        p.transform.position = grounded;
        p.facing_yaw = save.yaw;
        p.sync_rotation_from_yaw();
        p.max_hp = save.max_hp.max(1.0);
        p.hp = save.hp.clamp(1.0, p.max_hp);
        p.max_mp = save.max_mp.max(1.0);
        p.mp = save.mp.clamp(0.0, p.max_mp);
    }
    world.camera.target = grounded + Vec3::new(0.0, 1.1, 0.0);
}

#[allow(dead_code)]
fn save_game_to_dir(world: &GameWorld, dir: &Path) -> Result<PathBuf, String> {
    let data = build_save_data(world);
    data.save(dir)
}

fn cmd_run(args: RunArgs) -> Result<(), String> {
    let resolved_root = args.data.as_deref().map(resolve_game_root);
    let vfs = if let Some(ref dir) = args.data {
        let t_vfs = Instant::now();
        let v = Vfs::open_game_dir(dir).map_err(|e| e.to_string())?;
        for w in v.warnings() {
            eprintln!("warn: {w}");
        }
        eprintln!(
            "[vfs] mounted {} files in {:.0} ms{}",
            v.len(),
            t_vfs.elapsed().as_secs_f32() * 1000.0,
            rss_tag()
        );
        Some(v)
    } else {
        None
    };
    let pack = resolved_root.as_deref().and_then(PackedDataset::detect);
    if let Some(ref pk) = pack {
        eprintln!(
            "[pack] using pre-packed dataset at {} ({} meshes, {} textures)",
            pk.root.display(),
            pk.meshes.len(),
            pk.textures.len()
        );
    }

    let mut world = if args.demo_scene {
        build_demo_world()
    } else {
        loader::load_world_from_data(vfs.as_ref().unwrap(), pack.as_ref(), &args)?
    };
    if args.free_cam {
        world.camera.free_cam = true;
    }

    let t_gfx = Instant::now();
    let headless = wants_headless_vulkan(&args);
    let (window, mut gpu): (Option<SdlWindow>, GfxDevice) = if headless {
        (None, GfxDevice::new_vulkan_headless()?)
    } else {
        let mut wcfg = WindowConfig::new("openrunic", args.width as i32, args.height as i32);
        wcfg.hidden = args.screenshot.is_some();
        wcfg.high_dpi = args.screenshot.is_none();
        wcfg.vsync = Some(args.screenshot.is_none() && !args.bench);
        let (win, mut dev) = GfxDevice::create_window_and_device(&wcfg, BackendPreference::Auto)?;
        let (dw, dh) = win.drawable_size();
        if dw > 0 && dh > 0 {
            dev.resize(dw as u32, dh as u32);
        }
        (Some(win), dev)
    };

    let mut renderer = Renderer::new(
        &mut gpu,
        RendererConfig {
            render_scale: args.render_scale,
            max_tex: args.max_tex,
            compact_textures: args.compact_tex,
            force_handheld: args.handheld,
            font_path: args.font_path.clone(),
            use_system_font: args.system_font,
            ..Default::default()
        },
    )?;
    eprintln!(
        "[gfx] {} ({}) | font={} | {} ms{}",
        renderer.backend_tag(),
        gpu.caps().renderer_name,
        renderer.font_name(),
        t_gfx.elapsed().as_millis(),
        rss_tag()
    );

    if args.demo_scene {
        for (key, tex) in build_demo_textures() {
            let sampler = if key == TEX_RUNE_DAIS {
                SamplerDesc::linear_clamp()
            } else {
                SamplerDesc::linear_repeat_mips()
            };
            renderer.preload_texture(&mut gpu, &key, &tex, sampler)?;
        }
    }

    let mut audio = match (&window, args.no_audio || args.screenshot.is_some()) {
        (Some(win), false) => AudioEngine::try_open(win),
        _ => AudioEngine::disabled(),
    };
    let mut current_bgm: Option<String> = None;
    start_zone_bgm(&mut audio, vfs.as_ref(), &world, None, &mut current_bgm);
    let _save_dir = resolve_save_dir(&args);
    let mut input_host = InputHost::new();

    let max_frames = args.frames.or_else(|| args.screenshot.as_ref().map(|_| 1));
    let mut frame_count = 0u64;
    let start = Instant::now();
    let mut last_tick = start;
    let mut bench_timer = start;
    let mut bench_frames = 0u32;
    let mut bench_swap_ms = 0.0f32;
    let mut fps_est = 60.0f32;
    let mut rmb_down = false;
    let mut logical_w = args.width.max(1) as f32;
    let mut logical_h = args.height.max(1) as f32;

    loop {
        let now = Instant::now();
        let dt = if args.screenshot.is_some() {
            1.0 / 60.0
        } else {
            now.duration_since(last_tick)
                .as_secs_f32()
                .clamp(0.001, 0.05)
        };
        last_tick = now;

        let mut sim_in = SimInput::default();
        let mut quit = false;
        let (dw, dh) = if let Some(ref win) = window {
            let (w, h) = win.drawable_size();
            (w as u32, h as u32)
        } else {
            (args.width, args.height)
        };

        if let Some(ref win) = window {
            while let Some(ev) = win.poll_event() {
                match ev {
                    SdlEvent::Quit => quit = true,
                    SdlEvent::WindowResized(w, h) => {
                        logical_w = (w.max(1)) as f32;
                        logical_h = (h.max(1)) as f32;
                        let (ndw, ndh) = win.drawable_size();
                        gpu.resize(ndw.max(1) as u32, ndh.max(1) as u32);
                    }
                    SdlEvent::KeyDown { scancode, repeat } => {
                        if scancode == SCANCODE_ESCAPE {
                            quit = true;
                        } else if scancode == SCANCODE_SPACE && !repeat {
                            sim_in.attack_pressed = true;
                        } else if (scancode == SCANCODE_F
                            || (scancode == SCANCODE_E && !world.camera.free_cam))
                            && !repeat
                        {
                            sim_in.interact_pressed = true;
                        }
                    }
                    SdlEvent::MouseButtonDown { button: 1, x, y } => {
                        let gy = world
                            .player()
                            .map(|p| p.transform.position.y)
                            .unwrap_or(world.collision.default_ground_y);
                        sim_in.click_ground = world
                            .camera
                            .pick_ground(x as f32, y as f32, logical_w, logical_h, gy);
                    }
                    SdlEvent::MouseButtonDown { button: 3, .. } => rmb_down = true,
                    SdlEvent::MouseButtonUp { button: 3, .. } => rmb_down = false,
                    SdlEvent::MouseMotion { xrel, yrel, .. } if rmb_down => {
                        sim_in.orbit_delta[0] -= xrel as f32 * 0.008;
                        sim_in.orbit_delta[1] += yrel as f32 * 0.006;
                    }
                    SdlEvent::MouseWheel { y, .. } => {
                        sim_in.zoom_delta += y as f32 * 1.4;
                    }
                    _ => {}
                }
            }

            let t_sec = now.duration_since(start).as_secs_f64();
            let gframe = input_host.read(win, t_sec);
            let (lx, ly) = gframe.mapped.sticks[0];
            sim_in.move_axis[0] += lx;
            sim_in.move_axis[1] -= ly;
            if gframe.mapped.down(Button::Left) {
                sim_in.move_axis[0] -= 1.0;
            }
            if gframe.mapped.down(Button::Right) {
                sim_in.move_axis[0] += 1.0;
            }
            if gframe.mapped.down(Button::Up) {
                sim_in.move_axis[1] += 1.0;
            }
            if gframe.mapped.down(Button::Down) {
                sim_in.move_axis[1] -= 1.0;
            }
            let (rx, ry) = gframe.mapped.sticks[1];
            sim_in.orbit_delta[0] -= rx * dt * 2.2;
            sim_in.orbit_delta[1] += ry * dt * 1.5;
            if gframe.mapped.down(Button::R1) {
                sim_in.zoom_delta += dt * 18.0;
            }
            if gframe.mapped.down(Button::L1) {
                sim_in.zoom_delta -= dt * 18.0;
            }
            if gframe.presses[Button::A as usize] {
                if world.nearest_interact_prompt().is_some() {
                    sim_in.interact_pressed = true;
                } else {
                    sim_in.attack_pressed = true;
                }
            }
            if gframe.presses[Button::X as usize] {
                sim_in.attack_pressed = true;
            }
            if gframe.mapped.down(Button::Start) && gframe.mapped.down(Button::Select) {
                quit = true;
            }

            // Direct WASD / Arrow / Q / E desktop bindings
            if win.key_down(SCANCODE_A) || win.key_down(SCANCODE_LEFT) {
                sim_in.move_axis[0] -= 1.0;
            }
            if win.key_down(SCANCODE_D) || win.key_down(SCANCODE_RIGHT) {
                sim_in.move_axis[0] += 1.0;
            }
            if win.key_down(SCANCODE_W) || win.key_down(SCANCODE_UP) {
                sim_in.move_axis[1] += 1.0;
            }
            if win.key_down(SCANCODE_S) || win.key_down(SCANCODE_DOWN) {
                sim_in.move_axis[1] -= 1.0;
            }
            if win.key_down(SCANCODE_Q) {
                sim_in.fly_y -= 1.0;
            }
            if win.key_down(SCANCODE_E) {
                sim_in.fly_y += 1.0;
            }
            sim_in.move_axis[0] = sim_in.move_axis[0].clamp(-1.0, 1.0);
            sim_in.move_axis[1] = sim_in.move_axis[1].clamp(-1.0, 1.0);
        }

        if quit {
            break;
        }

        let events = world.step(dt, &sim_in);
        let mut pending_warp: Option<String> = None;
        for ev in events {
            match ev {
                SimEvent::AttackSwing { .. } => {
                    if let Some(ref v) = vfs {
                        audio.play_sfx_vfs(v, SFX_SWING, 0.45);
                    }
                }
                SimEvent::EntityHit { .. } => {
                    if let Some(ref v) = vfs {
                        audio.play_sfx_vfs(v, SFX_HIT, 0.50);
                    }
                }
                SimEvent::EntityDied { .. } => {
                    if let Some(ref v) = vfs {
                        audio.play_sfx_vfs(v, SFX_DEATH, 0.55);
                    }
                    let leveled = world.profile.add_xp(35);
                    world.profile.gold += 12;
                    if leveled {
                        if let Some(p) = world.player_mut() {
                            p.max_hp += 15.0;
                            p.hp = p.max_hp;
                            p.max_mp += 8.0;
                            p.mp = p.max_mp;
                            p.damage += 4.0;
                            let pos = p.transform.position + Vec3::new(0.0, 2.2, 0.0);
                            world.push_floating_text(pos, "LEVEL UP!", [0.45, 1.0, 0.55, 1.0]);
                        }
                    }
                }
                SimEvent::InteractNpc { name, .. } => {
                    if let Some(ref v) = vfs {
                        audio.play_sfx_vfs(v, SFX_UI_CLICK, 0.40);
                    }
                    if let Some(p) = world.player() {
                        let pos = p.transform.position + Vec3::new(0.0, 2.1, 0.0);
                        world.push_floating_text(
                            pos,
                            format!("{name}: Stay safe!"),
                            [0.95, 0.90, 0.62, 1.0],
                        );
                    }
                }
                SimEvent::InteractProp {
                    id, action, target, ..
                } => {
                    if action.eq_ignore_ascii_case("LeaveArea") && !target.is_empty() {
                        pending_warp = Some(target);
                    } else if let Some(it) =
                        world.scene.interactables.iter_mut().find(|x| x.id == id)
                    {
                        if !it.used {
                            it.used = true;
                            let pos = it.position + Vec3::new(0.0, 1.6, 0.0);
                            world.profile.gold += 15;
                            world.push_floating_text(pos, "+15 Gold", [1.0, 0.86, 0.28, 1.0]);
                            if let Some(ref v) = vfs {
                                audio.play_sfx_vfs(v, SFX_CHEST, 0.50);
                            }
                        }
                    }
                }
                SimEvent::WarpEntered { target_layout, .. } => {
                    if !target_layout.is_empty() {
                        pending_warp = Some(target_layout);
                    }
                }
            }
        }
        if let Some(target) = pending_warp {
            if let Some(ref v) = vfs {
                if let Some((lp, bgm)) = loader::resolve_dungeon_target(v, &target) {
                    if let Err(e) = warp_to_layout(
                        &lp,
                        bgm.as_deref(),
                        true,
                        None,
                        &args,
                        vfs.as_ref(),
                        pack.as_ref(),
                        &mut renderer,
                        &mut gpu,
                        &mut audio,
                        &mut current_bgm,
                        &mut world,
                    ) {
                        eprintln!("[warp] failed to enter '{target}' -> '{lp}': {e}");
                    } else {
                        eprintln!("[warp] entered '{target}' -> '{lp}'");
                    }
                }
            }
        }
        frame_count += 1;
        let is_last = max_frames.is_some_and(|m| frame_count >= m);

        if let (Some(ref out_path), true) = (&args.screenshot, is_last) {
            if let Some(parent) = out_path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
            }
            let st = renderer.render_to_ppm(
                &mut gpu,
                args.width,
                args.height,
                &world,
                vfs.as_ref(),
                pack.as_ref(),
                fps_est,
                !args.no_hud,
                out_path,
            )?;
            println!(
                "saved {} ({}x{}, scale={:.2}, backend={}, draws={}, tris={}, missing_tex={})",
                out_path.display(),
                args.width,
                args.height,
                args.render_scale,
                st.backend_tag,
                st.draw_calls,
                st.triangles,
                renderer.missing_texture_count()
            );
            let _ = io::stdout().flush();
            break;
        }

        let stats = if headless {
            // Offscreen warm-up frame without swapchain.
            let tmp_w = args.width;
            let tmp_h = args.height;
            let _ = (tmp_w, tmp_h);
            openrunic_gfx::renderer::FrameStats {
                backend_tag: renderer.backend_tag(),
                fps: fps_est,
                ..Default::default()
            }
        } else {
            let st = renderer.render_to_target(
                &mut gpu,
                None,
                dw,
                dh,
                &world,
                vfs.as_ref(),
                pack.as_ref(),
                fps_est,
                !args.no_hud,
            )?;
            renderer.release_uploaded_static(&mut world.scene);
            let t_swap = Instant::now();
            gpu.commit();
            if let Some(ref win) = window {
                win.swap();
            }
            bench_swap_ms += t_swap.elapsed().as_secs_f32() * 1000.0;
            st
        };

        if frame_count == 1 {
            eprintln!(
                "[frame1] {} | draws={} | tris={} | vram={:.1} MiB | missing_tex={} | {} ms{}",
                stats.backend_tag,
                stats.draw_calls,
                stats.triangles,
                stats.vram_bytes as f32 / (1024.0 * 1024.0),
                renderer.missing_texture_count(),
                start.elapsed().as_millis(),
                rss_tag()
            );
        }

        if let Some(ref win) = window {
            audio.pump(win);
        }

        bench_frames += 1;
        let elapsed = bench_timer.elapsed().as_secs_f32();
        if elapsed >= 0.5 {
            fps_est = bench_frames as f32 / elapsed;
            if args.bench {
                let avg_swap = bench_swap_ms / bench_frames.max(1) as f32;
                eprintln!(
                    "[bench] {} {:.1} FPS | draws={} | tris={} | culled={} | prep={:.1}ms pass={:.1}ms swap={:.1}ms | vram={:.1} MiB{}",
                    stats.backend_tag,
                    fps_est,
                    stats.draw_calls,
                    stats.triangles,
                    stats.culled_batches,
                    stats.prep_ms,
                    stats.pass_ms,
                    avg_swap,
                    stats.vram_bytes as f32 / (1024.0 * 1024.0),
                    rss_tag()
                );
            }
            bench_timer = Instant::now();
            bench_frames = 0;
            bench_swap_ms = 0.0;
        }

        if is_last {
            break;
        }
    }

    renderer.destroy(&mut gpu);
    Ok(())
}
