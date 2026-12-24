//! `openrunic` CLI binary and interactive runtime loop.

mod cli;
mod loader;
mod replay;
mod save;
mod scene_cache;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::time::Instant;

use game_kit_gfx::{BackendPreference, GfxDevice, SamplerDesc};
use game_kit_host::input::{Button, InputHost};
use game_kit_host::sdl::{
    SdlEvent, SdlWindow, WindowConfig, SCANCODE_1, SCANCODE_2, SCANCODE_3, SCANCODE_4, SCANCODE_A,
    SCANCODE_BACKSPACE, SCANCODE_D, SCANCODE_DOWN, SCANCODE_E, SCANCODE_ESCAPE, SCANCODE_F,
    SCANCODE_I, SCANCODE_K, SCANCODE_LEFT, SCANCODE_Q, SCANCODE_RETURN, SCANCODE_RIGHT, SCANCODE_S,
    SCANCODE_SPACE, SCANCODE_T, SCANCODE_TAB, SCANCODE_UP, SCANCODE_W, SCANCODE_Y,
};
use openrunic_formats::dat::{self, HashDict};
use openrunic_formats::l10n::{Language, StringTable};
use openrunic_formats::layout;
use openrunic_formats::levelset::RoomPieceCatalog;
use openrunic_formats::math::Vec3;
use openrunic_formats::ogre_material::MaterialLibrary;
use openrunic_formats::ogre_mesh;
use openrunic_formats::ogre_skeleton;
use openrunic_formats::rpg_data::{ItemDatabase, ItemSlotTag};
use openrunic_formats::sound_bank::SoundBank;
use openrunic_formats::texture;
use openrunic_formats::vfs::{resolve_game_root, Vfs};
use openrunic_gfx::audio::AudioEngine;
use openrunic_gfx::renderer::{Renderer, RendererConfig};
use openrunic_gfx::ui::{
    CharCreateView, ClassCard, SaveSlotCard, ServiceEntry, UiArt, UiOverlay, UiScreen,
};
use openrunic_pack::{pack_dataset, PackConfig, PackedDataset};
use openrunic_world::demo_scene::{build_demo_textures, build_demo_world, TEX_RUNE_DAIS};
use openrunic_world::entity::{EntityKind, EntityState, Faction, PetState};
use openrunic_world::gameplay::{SimEvent, SimInput};
use openrunic_world::quest::{TUT_COMBAT, TUT_INTERACT, TUT_MENU, TUT_MOVE};
use openrunic_world::{
    pick_loot_slot_tag, roll_gamble_item, roll_loot_item, upgrade_gem_tier, GameWorld,
    ItemInstance, ItemKind, MonsterTier, PlayerInventory, PlayerProfile, Rarity, SkillBook,
    TownPortal, ALL_EQUIP_SLOTS, MAX_BAG_SLOTS,
};

use crate::cli::{parse_args, Command, InspectArgs, PackArgs, RunArgs, USAGE};
use crate::replay::{ReplayKey, ReplayRunner, ReplaySnapshot};
use crate::save::{SaveData, SharedStash, UserSettings, SAVE_SCHEMA_VERSION};

const SFX_SWING: &str = "media/sounds/skill/slashing_swing.wav";
const SFX_HIT: &str = "media/sounds/impact/hit_largemetalswordimpact.wav";
const SFX_DEATH: &str = "media/sounds/character/goblin/goblinlarge_death.wav";
const SFX_CHEST: &str = "media/sounds/item/event/closechest.wav";
const SFX_UI_CLICK: &str = "media/sounds/character/frontendsounds/outlander_select_swishclick.ogg";
const BGM_TITLE: &str = "music/TL2Title.ogg";
const BGM_INTRO: &str = "music/Title.ogg";
const VFS_FONT_EN: &str = "media/ui/brlnsdb.ttf";
// Prefer TL2's crisp bold sans-serif (方正黑体) for Chinese readability over decorative 隶书.
const VFS_FONT_ZH: &str = "media/translations/mandarin/ui/fzhtk.ttf";
const VFS_FONT_ZH_FALLBACK: &str = "media/translations/mandarin/ui/fzlbjw.ttf";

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
        terrain_max_tex: args.terrain_max_tex,
        lod_ratio: args.lod_ratio,
        keep_hero_lod: true,
        max_textures: args.max_textures,
        max_meshes: args.max_meshes,
        filter: args.filter,
        jobs: args.jobs,
    };
    let t0 = Instant::now();
    let st = pack_dataset(&vfs, &args.output, &cfg).map_err(|e| e.to_string())?;
    if args.transcode_intro {
        transcode_intro_bik(&args.input, &args.output);
    }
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

/// Optional offline `.BIK` intro transcoder using system `ffmpeg` when installed; falls back
/// gracefully to the built-in illustrated 3-page intro if `ffmpeg` or `movies/intro.bik` is absent.
fn transcode_intro_bik(input_dir: &Path, out_dir: &Path) {
    let root = resolve_game_root(input_dir);
    let bik = ["movies/intro.bik", "MOVIES/intro.bik", "movies/INTRO.BIK"]
        .iter()
        .map(|rel| root.join(rel))
        .find(|p| p.is_file());
    let Some(bik) = bik else {
        eprintln!("[pack] --transcode-intro: movies/intro.bik not found; skipping");
        return;
    };
    let dst = out_dir.join("movies").join("intro");
    if let Err(e) = fs::create_dir_all(&dst) {
        eprintln!("[pack] --transcode-intro: mkdir failed: {e}");
        return;
    }
    let pattern = dst.join("frame_%04d.png");
    let status = process::Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-i"])
        .arg(&bik)
        .args(["-t", "30", "-vf", "fps=2,scale=320:180", "-an"])
        .arg(&pattern)
        .status();
    match status {
        Ok(s) if s.success() => {
            let _ = process::Command::new("ffmpeg")
                .args(["-y", "-loglevel", "error", "-i"])
                .arg(&bik)
                .args(["-t", "30", "-vn", "-c:a", "libvorbis", "-q:a", "2"])
                .arg(dst.join("audio.ogg"))
                .status();
            println!("  intro:    transcoded -> {}", dst.display());
        }
        Ok(s) => eprintln!("[pack] --transcode-intro: ffmpeg exited with {s}; skipping"),
        Err(e) => eprintln!("[pack] --transcode-intro: ffmpeg unavailable ({e}); skipping"),
    }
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
    if args.headless_sim || (args.screenshot.is_none() && args.replay.is_none()) {
        return false;
    }
    std::env::var("GAME_KIT_GFX_BACKEND")
        .map(|v| matches!(v.to_ascii_lowercase().as_str(), "vk" | "vulkan"))
        .unwrap_or(false)
}

fn font_cache_dir(save_dir: Option<&Path>) -> PathBuf {
    save_dir
        .map(|d| d.join("fonts"))
        .unwrap_or_else(|| std::env::temp_dir().join("openrunic_fonts"))
}

fn extract_vfs_font(vfs: Option<&Vfs>, cache_dir: &Path, lang: Language) -> Option<PathBuf> {
    let v = vfs?;
    let candidates: &[(&str, &str)] = match lang {
        Language::SimplifiedChinese => &[
            (VFS_FONT_ZH, "fzhtk.ttf"),
            (VFS_FONT_ZH_FALLBACK, "fzlbjw.ttf"),
            (VFS_FONT_EN, "brlnsdb.ttf"),
        ],
        Language::English => &[(VFS_FONT_EN, "brlnsdb.ttf")],
    };
    for &(vpath, fname) in candidates {
        if !v.exists(vpath) {
            continue;
        }
        let dest = cache_dir.join(fname);
        if fs::metadata(&dest).is_ok_and(|m| m.len() > 1024) {
            return Some(dest);
        }
        if let Ok(bytes) = v.read(vpath) {
            let _ = fs::create_dir_all(cache_dir);
            if fs::write(&dest, &bytes).is_ok() {
                return Some(dest);
            }
        }
    }
    None
}

/// Resolve the active HUD/UI font:
/// 1. Explicit `--font <PATH>` override
/// 2. Gizlet OS Runtime 1 font (`GizletSans-Bold.ttf`: Atkinson Hyperlegible + Noto Sans CJK SC)
/// 3. TL2 VFS bundled font (`fzhtk.ttf` bold Chinese sans / `brlnsdb.ttf` English sans)
fn resolve_font_path(
    args: &RunArgs,
    vfs: Option<&Vfs>,
    cache_dir: &Path,
    lang: Language,
) -> Option<PathBuf> {
    args.font_path
        .clone()
        .or_else(game_kit_host::font::discover_gizlet_font)
        .or_else(|| extract_vfs_font(vfs, cache_dir, lang))
}

fn has_zh_font_support(args: &RunArgs, vfs: Option<&Vfs>) -> bool {
    args.font_path.is_some()
        || args.system_font
        || game_kit_host::font::discover_gizlet_font().is_some()
        || vfs.is_some_and(|v| v.exists(VFS_FONT_ZH) || v.exists(VFS_FONT_ZH_FALLBACK))
}

fn resolve_initial_language(
    args: &RunArgs,
    settings: &UserSettings,
    vfs: Option<&Vfs>,
    has_saved_settings: bool,
) -> Language {
    let can_zh = has_zh_font_support(args, vfs);
    let requested = match args.lang.as_deref() {
        Some("auto") | None => {
            if has_saved_settings {
                Some(Language::from_tag(&settings.lang))
            } else {
                std::env::var("GIZLET_LANG")
                    .ok()
                    .or_else(|| {
                        if args.lang.as_deref() == Some("auto") {
                            std::env::var("LANG").ok()
                        } else {
                            None
                        }
                    })
                    .map(|t| Language::from_tag(&t))
            }
        }
        Some(tag) => Some(Language::from_tag(tag)),
    }
    .unwrap_or(Language::English);
    if requested == Language::SimplifiedChinese && !can_zh {
        Language::English
    } else {
        requested
    }
}

fn start_zone_bgm(
    audio: &mut AudioEngine,
    vfs: Option<&Vfs>,
    world: &GameWorld,
    override_track: Option<&str>,
    music_volume: f32,
    current_bgm: &mut Option<String>,
) {
    if !audio.is_active() {
        return;
    }
    audio.set_music_volume(music_volume.clamp(0.0, 1.0));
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
    let started = if current_bgm.is_some() {
        audio.crossfade_bgm_vfs(v, &track, true, 0.9)
    } else {
        audio.play_bgm_vfs(v, &track, 1.0, true)
    };
    if started {
        eprintln!(
            "[audio] streaming BGM: {track} ({} ms){}",
            t_aud.elapsed().as_millis(),
            rss_tag()
        );
        *current_bgm = Some(track);
    }
}

fn default_bgm_for_layout(layout_path: &str) -> String {
    let lower = layout_path.to_ascii_lowercase();
    if lower.contains("mainmenu") {
        BGM_TITLE.to_string()
    } else if lower.contains("act1_town") {
        "music/Town.ogg".to_string()
    } else {
        format!("music/{}", loader::bgm_for_zone(layout_path))
    }
}

fn localize_world_profile(world: &mut GameWorld, strings: &StringTable) {
    let cls = loader::hero_class(world.profile.class_id);
    world.profile.class_name = strings.tr(cls.name, cls.name_zh).to_string();
    world.profile.weapon_name = strings.tr(cls.weapon_name, cls.weapon_name_zh).to_string();
    if !world.scene.source_path.is_empty() {
        let zh = strings.lang == Language::SimplifiedChinese;
        world.scene.name = loader::zone_display_name(&world.scene.source_path, zh);
    }
}

#[allow(clippy::too_many_arguments)]
fn warp_to_layout(
    layout_path: &str,
    bgm_override: Option<&str>,
    preserve_player: bool,
    profile_override: Option<&PlayerProfile>,
    showcase: bool,
    args: &RunArgs,
    vfs: Option<&Vfs>,
    pack: Option<&PackedDataset>,
    catalog: Option<&RoomPieceCatalog>,
    cache_dir: Option<&Path>,
    renderer: Option<&mut Renderer>,
    gpu: Option<&mut GfxDevice>,
    audio: &mut AudioEngine,
    music_volume: f32,
    current_bgm: &mut Option<String>,
    strings: &StringTable,
    world: &mut GameWorld,
) -> Result<(), String> {
    let Some(v) = vfs else {
        return Err("cannot warp without --data".into());
    };
    let prev_profile = world.profile.clone();
    let prev_inventory = world.inventory.clone();
    let prev_skills = world.skills.clone();
    let prev_quests = world.quests.clone();
    let prev_tp_return = world.town_portal_return.clone();
    let prev_tp_map = world.town_portal_map.clone();
    let prev_pet_transform = world.pet().and_then(|p| p.pet_transform.clone());
    let prev_pet_stance = world.pet().map(|p| p.pet_stance).unwrap_or_default();
    let prev_fish_buff = world.fish_buff;
    let prev_sets = world.sets.clone();
    let prev_vitals = world
        .player()
        .map(|p| (p.hp, p.max_hp, p.mp, p.max_mp, p.damage));
    let prof = profile_override
        .cloned()
        .unwrap_or_else(|| prev_profile.clone());

    let mut next_args = args.clone();
    let lp_lc = layout_path.to_ascii_lowercase();
    if lp_lc.ends_with(".levelset") || lp_lc.ends_with(".ruleset") || lp_lc.ends_with(".template") {
        next_args.levelset = Some(layout_path.to_string());
        next_args.layout = None;
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for b in lp_lc.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        next_args.seed = prof.world_seed ^ h;
    } else {
        next_args.layout = Some(layout_path.to_string());
        next_args.levelset = None;
    }
    next_args.mesh = None;
    next_args.unit = None;

    if let (Some(r), Some(g)) = (renderer, gpu) {
        r.clear_scene(g);
    }
    // Drop the old world BEFORE loading the next zone so peak RAM stays bounded to one zone.
    *world = GameWorld::new();
    let mut next_world =
        loader::load_world_with_options(v, pack, &next_args, &prof, showcase, catalog, cache_dir)?;
    if args.free_cam && !showcase {
        next_world.camera.free_cam = true;
    }
    if preserve_player && profile_override.is_none() {
        let mut kept = prev_profile;
        kept.mark_visited(&next_world.scene.name);
        next_world.profile = kept;
        next_world.inventory = prev_inventory;
        next_world.skills = prev_skills;
        next_world.quests = prev_quests;
        next_world.sets = prev_sets;
        next_world.fish_buff = prev_fish_buff;
        next_world.town_portal_return = prev_tp_return;
        next_world.town_portal_map = prev_tp_map;
        next_world.quests.pending_tutorial = None;
        if let Some(pid) = next_world.pet_id {
            if let Some(pet) = next_world.entities.iter_mut().find(|e| e.id == pid) {
                pet.pet_stance = prev_pet_stance;
            }
        }
        loader::recompute_world_stats(&mut next_world);
        loader::sync_player_equipment_visuals(v, pack, &mut next_world);
        if let Some(tf) = prev_pet_transform {
            if loader::apply_pet_fish_transform(
                v,
                pack,
                &mut next_world,
                tf.form_id,
                tf.remaining.is_none(),
            )
            .is_some()
            {
                if let Some(pid) = next_world.pet_id {
                    if let Some(pet) = next_world.entities.iter_mut().find(|e| e.id == pid) {
                        if let Some(ref mut cur_tf) = pet.pet_transform {
                            cur_tf.remaining = tf.remaining;
                        }
                    }
                }
            }
        }
        if let (Some(p), Some((hp, max_hp, mp, max_mp, damage))) =
            (next_world.player_mut(), prev_vitals)
        {
            p.max_hp = p.max_hp.max(max_hp);
            p.hp = hp.clamp(1.0, p.max_hp);
            p.max_mp = p.max_mp.max(max_mp);
            p.mp = mp.clamp(0.0, p.max_mp);
            p.damage = p.damage.max(damage);
        }
    }
    localize_world_profile(&mut next_world, strings);
    *world = next_world;
    let fallback_bgm = default_bgm_for_layout(layout_path);
    start_zone_bgm(
        audio,
        vfs,
        world,
        bgm_override.or(Some(fallback_bgm.as_str())),
        music_volume,
        current_bgm,
    );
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
    let prof = &world.profile;
    SaveData {
        schema: SAVE_SCHEMA_VERSION,
        slot: prof.slot,
        name: prof.name.clone(),
        class_id: prof.class_id,
        gender: prof.gender,
        style_id: prof.style_id,
        pet_id: prof.pet_id,
        pet_name: prof.pet_name.clone(),
        difficulty: prof.difficulty,
        ng_plus: prof.ng_plus,
        hardcore: prof.hardcore,
        dead: prof.dead,
        layout: world.scene.source_path.clone(),
        world_seed: prof.world_seed,
        pos,
        yaw,
        hp,
        max_hp,
        mp,
        max_mp,
        level: prof.level,
        xp: prof.xp,
        gold: prof.gold,
        stat_points: prof.stat_points,
        strength: prof.strength,
        dexterity: prof.dexterity,
        focus: prof.focus,
        vitality: prof.vitality,
        potions_hp: prof.potions_hp,
        potions_mp: prof.potions_mp,
        playtime_secs: prof.playtime_secs,
        visited_zones: prof.visited_zones.clone(),
        opened_props: prof.opened_props.clone(),
        active_quests: world.quests.serialize_active(),
        completed_quests: world.quests.completed.clone(),
        seen_tutorials: world.quests.seen_tutorials.clone(),
        equipped_items: world.inventory.encode_equipped(),
        weapon_set_b: world.inventory.encode_weapon_set_b(),
        using_weapon_set_b: world.inventory.using_weapon_set_b,
        bag_items: world.inventory.encode_bag(),
        id_scrolls: world.inventory.id_scrolls,
        tp_scrolls: world.inventory.tp_scrolls,
        skill_points: world.skills.skill_points,
        learned_skills: world.skills.encode_ranks(),
        hotbar: world.skills.encode_hotbar(),
        hero_spells: world.skills.hero_spells.clone(),
        pet_spells: world.skills.pet_spells.clone(),
        pet_transform: world
            .pet()
            .and_then(|p| p.pet_transform.as_ref())
            .map(openrunic_world::PetTransform::encode_compact)
            .unwrap_or_default(),
        pet_stance: world.pet().map(|p| p.pet_stance.as_u8()).unwrap_or(0),
        fish_buff: world
            .fish_buff
            .map(|(fid, rem)| format!("{fid}:{rem:.1}"))
            .unwrap_or_default(),
        active_map: world
            .active_map
            .as_ref()
            .map(openrunic_world::ActiveMapModifier::encode_compact)
            .unwrap_or_default(),
        saved_epoch_secs: SaveData::now_epoch_secs(),
    }
}

fn profile_from_save(save: &SaveData) -> PlayerProfile {
    let cls = loader::hero_class(save.class_id);
    PlayerProfile {
        slot: save.slot,
        name: save.name.clone(),
        class_id: save.class_id,
        class_name: cls.name.to_string(),
        gender: save.gender,
        style_id: save.style_id,
        pet_id: save.pet_id,
        pet_name: save.pet_name.clone(),
        difficulty: save.difficulty,
        ng_plus: save.ng_plus,
        hardcore: save.hardcore,
        dead: save.dead,
        weapon_name: cls.weapon_name.to_string(),
        level: save.level.max(1),
        xp: save.xp,
        gold: save.gold,
        stat_points: save.stat_points,
        strength: save.strength,
        dexterity: save.dexterity,
        focus: save.focus,
        vitality: save.vitality,
        potions_hp: save.potions_hp,
        potions_mp: save.potions_mp,
        world_seed: save.world_seed,
        playtime_secs: save.playtime_secs,
        visited_zones: save.visited_zones.clone(),
        opened_props: save.opened_props.clone(),
    }
}

fn resolve_save_dir(args: &RunArgs) -> Option<PathBuf> {
    args.save_dir
        .clone()
        .or_else(|| std::env::var_os("GIZLET_SAVE_DIR").map(PathBuf::from))
        .filter(|p| !p.as_os_str().is_empty())
}

fn apply_save_to_world(
    world: &mut GameWorld,
    save: &SaveData,
    strings: &StringTable,
    vfs: Option<&Vfs>,
    pack: Option<&PackedDataset>,
) {
    world.profile = profile_from_save(save);
    world.inventory.restore(
        &save.equipped_items,
        &save.bag_items,
        save.id_scrolls,
        save.tp_scrolls,
    );
    world
        .inventory
        .restore_weapon_set_b(&save.weapon_set_b, save.using_weapon_set_b);
    world.inventory.ensure_starter_gear(save.class_id);
    // Restore learned hero/pet spells BEFORE `skills.restore` so bound `spell:*` hotbar slots survive reload.
    world.skills.hero_spells = save.hero_spells.clone();
    world.skills.pet_spells = save.pet_spells.clone();
    world.skills.restore(
        save.class_id,
        save.skill_points,
        &save.learned_skills,
        &save.hotbar,
    );
    if let Some(v) = vfs {
        loader::hydrate_world_skills(v, world);
        loader::hydrate_world_quests(v, world);
    }
    loader::recompute_world_stats(world);
    if let Some(v) = vfs {
        loader::sync_player_equipment_visuals(v, pack, world);
    }
    localize_world_profile(world, strings);
    world.quests.restore_active(&save.active_quests);
    world.quests.completed = save.completed_quests.clone();
    world.quests.reconcile_campaign();
    world.quests.seen_tutorials = save.seen_tutorials.clone();
    world.quests.pending_tutorial = None;
    loader::apply_opened_props(world, &save.opened_props);
    // Restore persisted pet fish transformation (permanent or timed) across reloads.
    if let (Some(v), Some((form_id, rem))) = (
        vfs,
        openrunic_world::PetTransform::decode_compact(&save.pet_transform),
    ) {
        if loader::apply_pet_fish_transform(v, pack, world, form_id, rem.is_none()).is_some() {
            if let Some(pid) = world.pet_id {
                if let Some(pet) = world.entities.iter_mut().find(|e| e.id == pid) {
                    if let Some(ref mut tf) = pet.pet_transform {
                        tf.remaining = rem;
                    }
                }
            }
        }
    }
    // Restore purchased Mapworks scroll level & modifiers when reloading inside an active map.
    if !loader::zone_is_town(&world.scene.source_path) {
        if let Some((scroll_idx, ng_plus)) =
            openrunic_world::ActiveMapModifier::decode_compact(&save.active_map)
        {
            let map_mod = loader::mapworks_modifier(scroll_idx, ng_plus);
            let prof_snap = world.profile.clone();
            loader::apply_mapworks_modifier(world, &prof_snap, map_mod);
        }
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
    if let Some(pet_id) = world.pet_id {
        let pr = grounded + Vec3::new(1.35, 0.0, 0.95);
        let pgy = world.collision.sample_ground_y_near(pr.x, pr.z, pr.y);
        if let Some(pet) = world.entities.iter_mut().find(|e| e.id == pet_id) {
            pet.transform.position = Vec3::new(pr.x, pgy, pr.z);
            pet.facing_yaw = save.yaw;
            pet.sync_rotation_from_yaw();
            pet.pet_stance = openrunic_world::PetStance::from_u8(save.pet_stance);
        }
    }
    world.fish_buff = save.fish_buff.split_once(':').and_then(|(a, b)| {
        let fid = a.parse::<u8>().ok()?;
        let rem = b.parse::<f32>().ok()?;
        (rem > 0.5 && openrunic_world::fish_is_stat_boost(fid)).then_some((fid, rem))
    });
    world.camera.target = grounded + Vec3::new(0.0, 1.1, 0.0);
}

fn save_current_slot(
    world: &GameWorld,
    save_dir: Option<&Path>,
    settings: &mut UserSettings,
    stash: &SharedStash,
    slots: &mut Vec<SaveData>,
) -> Result<(), String> {
    let Some(sd) = save_dir else {
        return Err("No save directory set".into());
    };
    let data = build_save_data(world);
    data.save_slot(sd, world.profile.slot)?;
    settings.last_slot = Some(world.profile.slot);
    let _ = settings.save(sd);
    let _ = stash.save(sd);
    *slots = SaveData::list_slots(sd);
    Ok(())
}

fn format_playtime(secs: f32) -> String {
    let total = secs.max(0.0) as u64;
    let mins = total / 60;
    let hrs = mins / 60;
    if hrs > 0 {
        format!("{hrs}h {:02}m", mins % 60)
    } else if mins > 0 {
        format!("{mins}m")
    } else {
        "<1m".into()
    }
}

fn build_slot_cards(slots: &[SaveData], strings: &StringTable, zh: bool) -> Vec<SaveSlotCard> {
    slots
        .iter()
        .map(|s| {
            let cls = loader::hero_class(s.class_id);
            let prof = profile_from_save(s);
            SaveSlotCard {
                slot: s.slot,
                name: s.name.clone(),
                class_id: s.class_id,
                gender: s.gender,
                class_label: strings.tr(cls.name, cls.name_zh).to_string(),
                level: s.level,
                zone: loader::zone_display_name(&s.layout, zh),
                diff_badge: if zh {
                    prof.difficulty_label_zh().to_string()
                } else {
                    prof.difficulty_label_en().to_string()
                },
                hardcore: s.hardcore,
                dead: s.dead,
                gold: s.gold,
                playtime_label: format_playtime(s.playtime_secs),
            }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn make_new_profile(
    slot: usize,
    class_id: u8,
    gender: u8,
    style_id: u8,
    pet_id: u8,
    difficulty: u8,
    hardcore: bool,
    name: &str,
    pet_name: &str,
    seed: u64,
) -> PlayerProfile {
    let cls = loader::hero_class(class_id);
    PlayerProfile {
        slot,
        name: name.to_string(),
        class_id: cls.id,
        class_name: cls.name.to_string(),
        gender: gender.min(1),
        style_id,
        pet_id,
        pet_name: pet_name.to_string(),
        difficulty: difficulty.min(3),
        ng_plus: 0,
        hardcore,
        dead: false,
        weapon_name: cls.weapon_name.to_string(),
        level: 1,
        xp: 0,
        gold: 50,
        stat_points: 0,
        strength: cls.strength,
        dexterity: cls.dexterity,
        focus: cls.focus,
        vitality: cls.vitality,
        potions_hp: 3,
        potions_mp: 2,
        world_seed: seed,
        playtime_secs: 0.0,
        visited_zones: Vec::new(),
        opened_props: Vec::new(),
    }
}

fn hero_name_for(gender: u8, idx: usize) -> &'static str {
    let list = if gender == 1 {
        loader::HERO_NAMES_F
    } else {
        loader::HERO_NAMES_M
    };
    list[idx % list.len()]
}

fn pet_name_for(idx: usize, zh: bool) -> &'static str {
    let p = &loader::PET_DEFS[idx % loader::PET_DEFS.len()];
    if zh {
        p.default_pet_name_zh
    } else {
        loader::PET_NAMES[idx % loader::PET_NAMES.len()]
    }
}

fn apply_xp_and_level_up(world: &mut GameWorld, xp: u32, zh: bool) {
    let prev_lv = world.profile.level;
    if world.profile.add_xp(xp) {
        let gained = world.profile.level.saturating_sub(prev_lv).max(1);
        world.skills.skill_points += gained;
        loader::recompute_world_stats(world);
        if let Some(p) = world.player_mut() {
            p.hp = p.max_hp;
            p.mp = p.max_mp;
            let pos = p.transform.position + Vec3::new(0.0, 2.2, 0.0);
            let txt = if zh { "升级！" } else { "LEVEL UP!" };
            world.push_floating_text(pos, txt, [0.45, 1.0, 0.55, 1.0]);
        }
    }
}

fn advance_quest(
    world: &mut GameWorld,
    objective_id: &str,
    delta: u32,
    zh: bool,
    toast: &mut Option<(String, f32)>,
) -> bool {
    let done = world.quests.record_progress(objective_id, delta);
    if done.is_empty() {
        return false;
    }
    for (_, title_en, title_zh, rxp, rgold) in done {
        world.profile.gold += rgold;
        apply_xp_and_level_up(world, rxp, zh);
        let t = if zh { title_zh } else { title_en };
        let msg = if zh {
            format!("任务完成：{t}（+{rxp} 经验，+{rgold} 金币）")
        } else {
            format!("Quest Complete: {t} (+{rxp} XP, +{rgold} G)")
        };
        *toast = Some((msg, 3.2));
    }
    true
}

fn update_objective_marker(world: &mut GameWorld) {
    let Some(ppos) = world.player().map(|p| p.transform.position) else {
        world.quests.objective_marker = None;
        return;
    };
    let obj_id = world
        .quests
        .active
        .first()
        .and_then(|q| q.objectives.iter().find(|o| !o.done()))
        .map(|o| o.id.as_str());
    let nearest_npc = |world: &GameWorld, kw1: &str, kw2: &str| {
        world
            .entities
            .iter()
            .filter(|e| e.kind == EntityKind::Npc && e.can_talk)
            .filter(|e| {
                let l = e.name.to_ascii_lowercase();
                l.contains(kw1) || l.contains(kw2)
            })
            .min_by(|a, b| {
                a.transform
                    .position
                    .distance(ppos)
                    .total_cmp(&b.transform.position.distance(ppos))
            })
            .map(|e| e.transform.position)
    };
    let nearest_exit = |world: &GameWorld, kw: Option<&str>| {
        world
            .scene
            .interactables
            .iter()
            .filter(|it| !it.used && it.action.eq_ignore_ascii_case("LeaveArea"))
            .filter(|it| {
                kw.is_none_or(|k| {
                    it.target.to_ascii_lowercase().contains(k)
                        || it.label.to_ascii_lowercase().contains(k)
                })
            })
            .min_by(|a, b| {
                a.position
                    .distance(ppos)
                    .total_cmp(&b.position.distance(ppos))
            })
            .map(|it| it.position)
            .or_else(|| world.scene.warps.first().map(|w| w.position))
    };
    world.quests.objective_marker = match obj_id {
        Some("talk_guard") => nearest_npc(world, "guard", "vanquisher").or_else(|| {
            world
                .entities
                .iter()
                .find(|e| e.kind == EntityKind::Npc && e.can_talk)
                .map(|e| e.transform.position)
        }),
        Some("slay_foes") => world
            .entities
            .iter()
            .filter(|e| e.faction == Faction::Hostile && e.is_alive())
            .min_by(|a, b| {
                a.transform
                    .position
                    .distance(ppos)
                    .total_cmp(&b.transform.position.distance(ppos))
            })
            .map(|e| e.transform.position),
        Some("enter_town") => nearest_exit(world, None),
        Some("talk_regent") => nearest_npc(world, "regent", "eldrayn"),
        Some("visit_pass2") => {
            nearest_exit(world, Some("steppe")).or_else(|| nearest_exit(world, Some("pass2")))
        }
        Some("visit_pass3") => {
            nearest_exit(world, Some("crow")).or_else(|| nearest_exit(world, Some("pass3")))
        }
        Some("defeat_boss") => world
            .entities
            .iter()
            .find(|e| e.tier == MonsterTier::Boss && e.is_alive())
            .map(|e| e.transform.position),
        _ => None,
    };
}

fn loading_art_for(layout_path: &str) -> usize {
    let lower = layout_path.to_ascii_lowercase();
    if lower.contains("town") {
        1
    } else if lower.contains("pass3") || lower.contains("boss") {
        2
    } else {
        0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DialogAction {
    Shop,
    Enchant,
    Gamble,
    Transmute,
    GemDissolver,
    QuestBoard,
    Respec,
    Mapworks,
    Stash,
    Close,
}

#[derive(Clone, Copy, Debug)]
struct GambleSlot {
    tag: ItemSlotTag,
    name_en: &'static str,
    name_zh: &'static str,
    price_mul: u32,
}

const GAMBLE_SLOTS: [GambleSlot; 6] = [
    GambleSlot {
        tag: ItemSlotTag::MainHand,
        name_en: "Mystery Weapon ???",
        name_zh: "神秘武器 ???",
        price_mul: 22,
    },
    GambleSlot {
        tag: ItemSlotTag::OffHand,
        name_en: "Mystery Offhand ???",
        name_zh: "神秘副手 ???",
        price_mul: 19,
    },
    GambleSlot {
        tag: ItemSlotTag::Helm,
        name_en: "Mystery Helm ???",
        name_zh: "神秘头盔 ???",
        price_mul: 18,
    },
    GambleSlot {
        tag: ItemSlotTag::Chest,
        name_en: "Mystery Armor ???",
        name_zh: "神秘胸甲 ???",
        price_mul: 20,
    },
    GambleSlot {
        tag: ItemSlotTag::Ring,
        name_en: "Mystery Ring ???",
        name_zh: "神秘戒指 ???",
        price_mul: 16,
    },
    GambleSlot {
        tag: ItemSlotTag::Amulet,
        name_en: "Mystery Amulet ???",
        name_zh: "神秘护符 ???",
        price_mul: 17,
    },
];

fn gamble_price(level: u32, slot: GambleSlot) -> u32 {
    35 + level.max(1) * slot.price_mul
}

/// Spawn a glowing bidirectional Town Portal right in front of the player in non-town zones.
fn cast_town_portal(world: &mut GameWorld, zh: bool, toast: &mut Option<(String, f32)>) -> bool {
    let in_town = world
        .scene
        .source_path
        .to_ascii_lowercase()
        .contains("town");
    if in_town {
        *toast = Some((
            if zh {
                if world.town_portal.is_some() {
                    "已在城镇，靠近蓝色传送门即可返回原处".into()
                } else {
                    "已在城镇中，无需开启回城传送门".into()
                }
            } else if world.town_portal.is_some() {
                "Already in town — use the blue portal to return".into()
            } else {
                "Already in town".into()
            },
            2.0,
        ));
        return false;
    }
    if world.inventory.tp_scrolls == 0 {
        *toast = Some((
            if zh {
                "回城卷轴不足（可在商店购买）".into()
            } else {
                "No Town Portal Scrolls left (buy at Merchant)".into()
            },
            2.0,
        ));
        return false;
    }
    let Some((ppos, yaw)) = world.player().map(|p| (p.transform.position, p.facing_yaw)) else {
        return false;
    };
    world.inventory.tp_scrolls -= 1;
    let fwd = Vec3::new(yaw.sin(), 0.0, yaw.cos());
    let px = ppos.x + fwd.x * 1.9;
    let pz = ppos.z + fwd.z * 1.9;
    let gy = world.collision.sample_ground_y_near(px, pz, ppos.y);
    let portal_pos = Vec3::new(px, gy, pz);
    let act = loader::act_for_zone(&world.scene.source_path);
    let town_layout = loader::town_for_act(act);
    let town_en = loader::zone_display_name(town_layout, false);
    let town_zh = loader::zone_display_name(town_layout, true);
    world.town_portal = Some(TownPortal {
        pos: portal_pos,
        dest_layout: town_layout.to_string(),
        dest_pos: None,
        label_en: format!("Town Portal: {town_en}"),
        label_zh: format!("回城传送门：{town_zh}"),
    });
    world.town_portal_return = Some((world.scene.source_path.clone(), ppos));
    world.town_portal_map = world.active_map.clone();
    world.particles.spawn_burst(
        portal_pos + Vec3::new(0.0, 1.0, 0.0),
        18,
        [0.32, 0.88, 1.0, 0.96],
        3.2,
    );
    *toast = Some((
        if zh {
            format!(
                "已开启回城传送门！按 [A/F] 进入（剩余 {} 张卷轴）",
                world.inventory.tp_scrolls
            )
        } else {
            format!(
                "Town Portal opened! Press [A/F] to enter ({} left)",
                world.inventory.tp_scrolls
            )
        },
        2.4,
    ));
    true
}

fn generate_shop_stock(
    world: &mut GameWorld,
    item_db: &mut Option<ItemDatabase>,
    vfs: Option<&Vfs>,
) -> Vec<ItemInstance> {
    let mut stock = Vec::with_capacity(6);
    let lv = world.profile.level.max(1);
    let base_seed = world.profile.world_seed ^ (lv as u64).wrapping_mul(0x9e37_79b9);
    for i in 0..6u64 {
        let seed = base_seed ^ i.wrapping_mul(0x517c_c1b7_2722_0a95).wrapping_add(17);
        let tag = pick_loot_slot_tag(seed);
        let tpl = match (item_db.as_mut(), vfs) {
            (Some(db), Some(v)) => db.pick_slot(v, tag, seed),
            _ => None,
        };
        let mut it = roll_loot_item(lv, seed ^ 0xbeef, 35, tag, tpl.as_ref());
        it.identified = true;
        it.uid = world.inventory.alloc_uid();
        stock.push(it);
    }
    stock
}

fn enchant_cost(it: &ItemInstance) -> u32 {
    40 + it.enchants as u32 * 45 + it.level * 15
}

fn build_dialog_options(speaker: &str, in_town: bool, zh: bool) -> Vec<(DialogAction, String)> {
    let lc = speaker.to_ascii_lowercase();
    let mut opts = Vec::new();
    let is_gambler = lc.contains("gambler") || lc.contains("basko");
    let is_transmuter = lc.contains("transmut") || lc.contains("stoker");
    let is_dissolver = lc.contains("jurick") || lc.contains("dissolv");
    let is_bounty = lc.contains("bounty") || lc.contains("vale") || lc.contains("regent");
    let is_respec = lc.contains("respec") || lc.contains("mystic");
    let is_mapworks = lc.contains("mapworks") || lc.contains("cartographer");
    let is_ench = lc.contains("enchanter") || lc.contains("borris") || lc.contains("alchemist");
    let is_shop = lc.contains("merchant")
        || lc.contains("vendor")
        || lc.contains("quartermaster")
        || lc.contains("trader")
        || lc.contains("smith");
    if is_mapworks {
        opts.push((
            DialogAction::Mapworks,
            if zh {
                "地图工坊与多周目 (NG+)"
            } else {
                "Mapworks & New Game+"
            }
            .into(),
        ));
    } else if is_bounty {
        opts.push((
            DialogAction::QuestBoard,
            if zh {
                "支线与悬赏任务板"
            } else {
                "Sidequest & Bounty Board"
            }
            .into(),
        ));
    } else if is_dissolver {
        opts.push((
            DialogAction::GemDissolver,
            if zh {
                "宝石拆解（朱里克）"
            } else {
                "Dissolve / Salvage Gems"
            }
            .into(),
        ));
    } else if is_gambler {
        opts.push((
            DialogAction::Gamble,
            if zh { "神秘赌博" } else { "Gamble" }.into(),
        ));
        opts.push((
            DialogAction::Shop,
            if zh { "交易商店" } else { "Shop" }.into(),
        ));
    } else if is_transmuter {
        opts.push((
            DialogAction::Transmute,
            if zh { "融合合成" } else { "Transmute" }.into(),
        ));
        opts.push((
            DialogAction::Enchant,
            if zh { "装备附魔" } else { "Enchant" }.into(),
        ));
    } else if is_respec {
        opts.push((
            DialogAction::Respec,
            if zh { "重置技能" } else { "Respec" }.into(),
        ));
    } else if is_ench {
        opts.push((
            DialogAction::Enchant,
            if zh { "装备附魔" } else { "Enchant" }.into(),
        ));
        opts.push((
            DialogAction::Transmute,
            if zh { "融合合成" } else { "Transmute" }.into(),
        ));
    } else if is_shop || in_town {
        opts.push((
            DialogAction::Shop,
            if zh { "交易商店" } else { "Shop" }.into(),
        ));
        opts.push((
            DialogAction::Gamble,
            if zh { "神秘赌博" } else { "Gamble" }.into(),
        ));
    }
    if in_town && !is_respec {
        opts.push((
            DialogAction::Stash,
            if zh { "储物箱" } else { "Stash" }.into(),
        ));
    }
    opts.push((
        DialogAction::Close,
        if zh { "离开" } else { "Close" }.into(),
    ));
    opts
}

#[derive(Clone, Debug)]
enum AppScreen {
    BootSplash {
        elapsed: f32,
    },
    MainMenu {
        cursor: usize,
    },
    CharCreate {
        row: usize,
        class_id: u8,
        gender: u8,
        style_id: u8,
        pet_id: u8,
        difficulty: u8,
        hardcore: bool,
        name_idx: usize,
        pet_name_idx: usize,
    },
    LoadGame {
        cursor: usize,
        confirm_delete: bool,
    },
    IntroCutscene {
        page: usize,
        pending_profile: Box<PlayerProfile>,
        pending_layout: String,
    },
    Loading {
        layout: String,
        bgm: Option<String>,
        zone_title: String,
        art_idx: usize,
        preserve_player: bool,
        pending_profile: Option<Box<PlayerProfile>>,
        pending_save: Option<Box<SaveData>>,
        is_new_game: bool,
        frames_shown: u8,
    },
    Options {
        cursor: usize,
        from_pause: bool,
    },
    ZoneSelect {
        tab: usize,
        cursor: usize,
        from_pause: bool,
    },
    Playing,
    Paused {
        cursor: usize,
        show_controls: bool,
    },
    Inventory {
        cursor: usize,
    },
    SkillTree {
        tree_idx: usize,
        cursor: usize,
    },
    NpcDialog {
        speaker: String,
        body: String,
        options: Vec<(DialogAction, String)>,
        cursor: usize,
    },
    Shop {
        tab: usize,
        cursor: usize,
        stock: Vec<ItemInstance>,
    },
    Enchant {
        tab: usize,
        cursor: usize,
    },
    Gamble {
        cursor: usize,
        roll_count: u64,
    },
    Transmute {
        cursor: usize,
    },
    GemDissolver {
        tab: usize,
        cursor: usize,
    },
    QuestBoard {
        tab: usize,
        cursor: usize,
    },
    Respec {
        cursor: usize,
    },
    Mapworks {
        cursor: usize,
    },
    SharedStash {
        tab: usize,
        cursor: usize,
    },
    Death {
        cursor: usize,
        hardcore: bool,
        revive_cost: u32,
    },
}

impl AppScreen {
    fn tag(&self) -> &'static str {
        match self {
            Self::BootSplash { .. } => "splash",
            Self::MainMenu { .. } => "menu",
            Self::CharCreate { .. } => "charcreate",
            Self::LoadGame { .. } => "load",
            Self::IntroCutscene { .. } => "intro",
            Self::Loading { .. } => "loading",
            Self::Options { .. } => "options",
            Self::ZoneSelect { .. } => "zones",
            Self::Playing => "playing",
            Self::Paused { .. } => "paused",
            Self::Inventory { .. } => "inventory",
            Self::SkillTree { .. } => "skills",
            Self::NpcDialog { .. } => "dialog",
            Self::Shop { .. } => "shop",
            Self::Enchant { .. } => "enchant",
            Self::Gamble { .. } => "gamble",
            Self::Transmute { .. } => "transmute",
            Self::GemDissolver { .. } => "gemdissolver",
            Self::QuestBoard { .. } => "questboard",
            Self::Respec { .. } => "respec",
            Self::Mapworks { .. } => "mapworks",
            Self::SharedStash { .. } => "stash",
            Self::Death { .. } => "death",
        }
    }

    fn is_showcase_screen(&self) -> bool {
        matches!(
            self,
            Self::BootSplash { .. }
                | Self::MainMenu { .. }
                | Self::CharCreate { .. }
                | Self::LoadGame { .. }
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MenuAction {
    Continue,
    NewGame,
    LoadGame,
    Options,
    Quit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PauseAction {
    Resume,
    Save,
    Bag,
    Skills,
    SwapWeapons,
    PetStance,
    Mapworks,
    TownPortal,
    SendPet,
    Zones,
    Options,
    Controls,
    Title,
    Quit,
}

#[derive(Default)]
struct NavInput {
    up: bool,
    down: bool,
    left: bool,
    right: bool,
    confirm: bool,
    cancel: bool,
    action: bool,
    pause: bool,
    bag: bool,
    skills: bool,
    portal: bool,
    swap_weapons: bool,
    delete: bool,
    tab_l: bool,
    tab_r: bool,
}

fn npc_greeting(speaker: &str, zh: bool) -> String {
    let lower = speaker.to_ascii_lowercase();
    if zh {
        if lower.contains("commander") || lower.contains("vale") {
            "飞地之外的道路愈发寒冷。旅人，握紧你的武器。"
        } else if lower.contains("regent") || lower.contains("eldrayn") {
            "埃斯特里亚守护者庇佑着这片山谷。准备好后便前往神殿阶地吧。"
        } else if lower.contains("smith") || lower.contains("vendor") || lower.contains("merchant") {
            "精钢与灰烬锻造的好货！把你在隘口找到的战利品都带回来吧。"
        } else if lower.contains("guard") || lower.contains("vanquisher") {
            "紧跟石板路，小心峭壁。前方有腐化的风暴熊人阻拦通往飞地的道路。"
        } else if lower.contains("gambler") || lower.contains("basko") {
            "来试试手气吧，旅人！盒子里兴许藏着暗金神兵！"
        } else if lower.contains("transmut") || lower.contains("stoker") {
            "三颗宝石融为更强灰烬，三件装备重铸极品神装！"
        } else if lower.contains("jurick") || lower.contains("dissolv") {
            "想要拆出镶嵌的灰烬宝石，还是清除旧宝石保留装备？交给我朱里克！"
        } else if lower.contains("respec") || lower.contains("mystic") {
            "想要另辟蹊径？我可以帮你洗去旧技，重塑天赋！"
        } else if lower.contains("enchanter") || lower.contains("syl") || lower.contains("alchemist") {
            "古老的石碑中涌动着强烈的灰烬之力，面对敌群时请善用法力。"
        } else {
            "你好，冒险者！按 Start 可随时保存进度或在已解锁区域间快速传送。"
        }
    } else if lower.contains("commander") || lower.contains("vale") {
        "The roads beyond the Enclave grow colder by the hour. Keep your blade ready, traveler."
    } else if lower.contains("regent") || lower.contains("eldrayn") {
        "The Estherian Guardians watch over this valley. Travel to the Temple Steppes when prepared."
    } else if lower.contains("smith") || lower.contains("vendor") || lower.contains("merchant") {
        "Fine steel and ember-forged wares! Bring back whatever spoils you uncover in the pass."
    } else if lower.contains("guard") || lower.contains("vanquisher") {
        "Stay on the flagstones and watch the cliffs. Corrupted Sturmbeorn block the road to the Enclave."
    } else if lower.contains("gambler") || lower.contains("basko") {
        "Feeling lucky, traveler? Step right up — Uniques hide inside my mystery coffers!"
    } else if lower.contains("transmut") || lower.contains("stoker") {
        "Bring me three Ember gems or three pieces of gear, and I shall fuse them into greater power!"
    } else if lower.contains("respec") || lower.contains("mystic") {
        "Seeking a new discipline? I can unwind your learned skills and restore every spent point."
    } else if lower.contains("enchanter") || lower.contains("syl") || lower.contains("alchemist") {
        "Ember flows strongly through these ancient stones. Use your mana wisely when facing packs."
    } else {
        "Hail, adventurer! Press Start to save your journey or jump between discovered zones."
    }
    .to_string()
}

fn localize_interact_prompt(raw: &str, strings: &StringTable, zh: bool) -> String {
    if !zh {
        return raw.to_string();
    }
    if let Some(rest) = raw.strip_prefix("Talk: ") {
        format!("对话：{}", strings.tr_or_self(rest))
    } else if let Some(rest) = raw.strip_prefix("Enter: ") {
        let z = loader::zone_display_name(rest, true);
        let disp = if z == rest.trim_end_matches(".layout") {
            strings.tr_or_self(rest)
        } else {
            z
        };
        format!("进入：{disp}")
    } else if let Some(rest) = raw.strip_prefix("Open: ") {
        format!("开启：{}", strings.tr_or_self(rest))
    } else if let Some(rest) = raw.strip_prefix("Take: ") {
        format!("拾取：{}", strings.tr_or_self(rest))
    } else {
        strings.tr_or_self(raw)
    }
}

fn cmd_run(args: RunArgs) -> Result<(), String> {
    let mut replay = match &args.replay {
        Some(p) => Some(ReplayRunner::load(p)?),
        None => None,
    };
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

    let save_dir = resolve_save_dir(&args);
    let loaded_settings = save_dir.as_deref().and_then(UserSettings::load);
    let has_saved_settings = loaded_settings.is_some();
    let mut settings = loaded_settings.unwrap_or_default();
    let mut stash = save_dir
        .as_deref()
        .map(SharedStash::load)
        .unwrap_or_default();
    let mut slots = save_dir
        .as_deref()
        .map(SaveData::list_slots)
        .unwrap_or_default();

    let mut lang = resolve_initial_language(&args, &settings, vfs.as_ref(), has_saved_settings);
    settings.lang = lang.code().to_string();
    let mut active_render_scale =
        if args.render_scale_set && (args.screenshot.is_some() || args.bench) {
            args.render_scale
        } else {
            settings.render_scale.unwrap_or(args.render_scale)
        }
        .clamp(0.5, 1.0);
    let scene_cache_dir = save_dir.as_deref().map(|d| d.join("cache"));
    let room_catalog = vfs.as_ref().map(RoomPieceCatalog::load);
    let mut item_db = vfs.as_ref().map(|v| {
        let db = ItemDatabase::index(v);
        eprintln!(
            "[rpg] indexed {} items, {} spawnclasses",
            db.total_indexed,
            db.spawnclasses.len()
        );
        db
    });
    let mut loot_seq = 1u64;
    let mut sound_bank = SoundBank::default();
    if let Some(ref v) = vfs {
        for sf in [
            "media/sounds/attacks.dat",
            "media/sounds/hits.dat",
            "media/sounds/items.dat",
            "media/sounds/events.dat",
            "media/sounds/monsters.dat",
        ] {
            if let Ok(raw) = v.read(sf) {
                sound_bank.ingest_bytes(&raw);
            }
        }
    }
    let mut sfx_seq = 0usize;
    let mut zh = lang == Language::SimplifiedChinese;
    let mut strings = match &vfs {
        Some(v) if zh => StringTable::load(v, lang),
        _ => StringTable::english(),
    };
    if zh {
        eprintln!("[l10n] loaded {} Mandarin entries", strings.len());
    }

    let explicit_scene = args.layout.is_some()
        || args.levelset.is_some()
        || args.mesh.is_some()
        || args.unit.is_some();
    let opening_layout = vfs
        .as_ref()
        .and_then(|v| {
            v.exists(loader::OPENING_LAYOUT)
                .then(|| loader::OPENING_LAYOUT.to_string())
                .or_else(|| {
                    v.exists(loader::TOWN_ACT1_LAYOUT)
                        .then(|| loader::TOWN_ACT1_LAYOUT.to_string())
                })
        })
        .unwrap_or_else(|| loader::TOWN_ACT1_LAYOUT.to_string());

    let mut screen = match args.ui_screen.as_deref() {
        Some("splash") => AppScreen::BootSplash { elapsed: 0.6 },
        Some("title" | "menu") => AppScreen::MainMenu { cursor: 0 },
        Some("class" | "classes" | "charcreate") => AppScreen::CharCreate {
            row: 0,
            class_id: 3,
            gender: 0,
            style_id: 0,
            pet_id: 0,
            difficulty: 1,
            hardcore: false,
            name_idx: 0,
            pet_name_idx: 0,
        },
        Some("load") => AppScreen::LoadGame {
            cursor: 0,
            confirm_delete: false,
        },
        Some("intro") => AppScreen::IntroCutscene {
            page: 0,
            pending_profile: Box::new(PlayerProfile::default()),
            pending_layout: opening_layout.clone(),
        },
        Some("loading") => AppScreen::Loading {
            layout: opening_layout.clone(),
            bgm: Some(default_bgm_for_layout(&opening_layout)),
            zone_title: loader::zone_display_name(&opening_layout, zh),
            art_idx: loading_art_for(&opening_layout),
            preserve_player: false,
            pending_profile: None,
            pending_save: None,
            is_new_game: false,
            frames_shown: 0,
        },
        Some("options") => AppScreen::Options {
            cursor: 0,
            from_pause: false,
        },
        Some("zones" | "zone" | "atlas") => AppScreen::ZoneSelect {
            tab: 0,
            cursor: 0,
            from_pause: false,
        },
        Some("pause" | "paused") => AppScreen::Paused {
            cursor: 0,
            show_controls: false,
        },
        Some("controls") => AppScreen::Paused {
            cursor: 0,
            show_controls: true,
        },
        Some("bag" | "inventory") => AppScreen::Inventory { cursor: 0 },
        Some("skills" | "skill" | "skilltree") => AppScreen::SkillTree {
            tree_idx: 0,
            cursor: 0,
        },
        Some("dialog") => AppScreen::NpcDialog {
            speaker: "Enclave Quartermaster".into(),
            body: npc_greeting("merchant", zh),
            options: build_dialog_options("merchant", true, zh),
            cursor: 0,
        },
        Some("shop") => AppScreen::Shop {
            tab: 0,
            cursor: 0,
            stock: Vec::new(),
        },
        Some("enchant") => AppScreen::Enchant { tab: 0, cursor: 0 },
        Some("gamble") => AppScreen::Gamble {
            cursor: 0,
            roll_count: 0,
        },
        Some("transmute") => AppScreen::Transmute { cursor: 0 },
        Some("gemdissolver" | "jurick" | "dissolver") => {
            AppScreen::GemDissolver { tab: 0, cursor: 0 }
        }
        Some("questboard" | "quests" | "bounty") => AppScreen::QuestBoard { tab: 0, cursor: 0 },
        Some("respec") => AppScreen::Respec { cursor: 0 },
        Some("mapworks") => AppScreen::Mapworks { cursor: 0 },
        Some("stash") => AppScreen::SharedStash { tab: 0, cursor: 0 },
        Some("death") => AppScreen::Death {
            cursor: 0,
            hardcore: false,
            revive_cost: 25,
        },
        _ if args.title_screen => AppScreen::BootSplash { elapsed: 0.0 },
        _ => AppScreen::Playing,
    };

    let want_showcase = screen.is_showcase_screen() && vfs.is_some() && !explicit_scene;
    let initial_profile = slots.first().map(profile_from_save).unwrap_or_default();

    let mut world = if args.demo_scene {
        let mut w = build_demo_world();
        w.showcase_mode = screen.is_showcase_screen();
        w
    } else if want_showcase {
        let v = vfs.as_ref().unwrap();
        let last_zone = slots.first().map(|s| s.layout.as_str()).unwrap_or("");
        let mm = loader::mainmenu_layout_for_zone(last_zone);
        let chosen = if v.exists(mm) {
            mm
        } else if v.exists(loader::MAINMENU_LAYOUT) {
            loader::MAINMENU_LAYOUT
        } else {
            loader::TOWN_ACT1_LAYOUT
        };
        let mut mm_args = args.clone();
        mm_args.layout = Some(chosen.to_string());
        loader::load_world_with_options(
            v,
            pack.as_ref(),
            &mm_args,
            &initial_profile,
            true,
            room_catalog.as_ref(),
            None,
        )?
    } else {
        loader::load_world_with_options(
            vfs.as_ref().unwrap(),
            pack.as_ref(),
            &args,
            &PlayerProfile::default(),
            false,
            room_catalog.as_ref(),
            scene_cache_dir.as_deref(),
        )?
    };
    if let (Some(v), Some(db)) = (vfs.as_ref(), item_db.as_mut()) {
        loader::hydrate_world_sets(v, db, &mut world);
        loader::hydrate_all_dat_quests(v, db, &mut world);
        loader::recompute_world_stats(&mut world);
    }
    localize_world_profile(&mut world, &strings);
    if args.free_cam && !world.showcase_mode {
        world.camera.free_cam = true;
    }
    if matches!(screen, AppScreen::Playing)
        && world
            .scene
            .source_path
            .to_ascii_lowercase()
            .contains("pass1")
    {
        world.quests.ensure_starter_quest();
        world.quests.trigger_tutorial(TUT_MOVE);
    }
    let mut base_showcase_yaw = world.camera.yaw;

    let fcache = font_cache_dir(save_dir.as_deref());
    let resolved_font = resolve_font_path(&args, vfs.as_ref(), &fcache, lang);

    let t_gfx = Instant::now();
    // On Gizlet OS Linux handhelds (no X11/Wayland session), default SDL2 to KMSDRM + ALSA
    // unless the launcher or caller already configured explicit drivers.
    #[cfg(target_os = "linux")]
    if (args.handheld || std::env::var_os("GIZLET_RUNTIME_1").is_some())
        && std::env::var_os("DISPLAY").is_none()
        && std::env::var_os("WAYLAND_DISPLAY").is_none()
    {
        if std::env::var_os("SDL_VIDEODRIVER").is_none() {
            std::env::set_var("SDL_VIDEODRIVER", "kmsdrm");
        }
        if std::env::var_os("SDL_AUDIODRIVER").is_none() {
            std::env::set_var("SDL_AUDIODRIVER", "alsa");
        }
    }
    let headless_vk = wants_headless_vulkan(&args);
    let offscreen_mode = args.screenshot.is_some() || args.replay.is_some();
    let (window, mut gpu, mut renderer, mut ui_art): (
        Option<SdlWindow>,
        Option<GfxDevice>,
        Option<Renderer>,
        UiArt,
    ) = if args.headless_sim {
        eprintln!("[sim] headless CPU-only mode (no window/GPU)");
        (None, None, None, UiArt::default())
    } else {
        let (win, mut dev) = if headless_vk {
            (None, GfxDevice::new_vulkan_headless()?)
        } else {
            let mut wcfg = WindowConfig::new("openrunic", args.width as i32, args.height as i32);
            wcfg.hidden = offscreen_mode;
            wcfg.high_dpi = !offscreen_mode;
            wcfg.vsync = Some(!offscreen_mode && !args.bench);
            let (w, mut d) = GfxDevice::create_window_and_device(&wcfg, BackendPreference::Auto)?;
            let (dw, dh) = w.drawable_size();
            if dw > 0 && dh > 0 {
                d.resize(dw as u32, dh as u32);
            }
            (Some(w), d)
        };
        let mut rend = Renderer::new(
            &mut dev,
            RendererConfig {
                render_scale: active_render_scale,
                max_tex: args.max_tex,
                compact_textures: args.compact_tex,
                force_handheld: args.handheld,
                font_path: resolved_font,
                use_system_font: args.system_font,
                ..Default::default()
            },
        )?;
        let art = match &vfs {
            Some(v) => {
                let a = rend.load_ui_art(&mut dev, v);
                eprintln!(
                    "[ui] loaded {} imagesets ({} sprites indexed)",
                    a.sheets_loaded, a.sprites_indexed
                );
                a
            }
            None => UiArt::default(),
        };
        eprintln!(
            "[gfx] {} ({}) | font={} | {} ms{}",
            rend.backend_tag(),
            dev.caps().renderer_name,
            rend.font_name(),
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
                rend.preload_texture(&mut dev, &key, &tex, sampler)?;
            }
        }
        (win, Some(dev), Some(rend), art)
    };

    let icon_catalog = if renderer.is_some() {
        vfs.as_ref().map(Renderer::load_icon_catalog)
    } else {
        None
    };

    let mut audio = match (&window, args.no_audio || offscreen_mode) {
        (Some(win), false) => AudioEngine::try_open(win),
        _ => AudioEngine::disabled(),
    };
    let mut current_bgm: Option<String> = None;
    let init_bgm = if matches!(screen, AppScreen::IntroCutscene { .. }) {
        Some(BGM_INTRO.to_string())
    } else if world.showcase_mode {
        Some(BGM_TITLE.to_string())
    } else {
        Some(default_bgm_for_layout(&world.scene.source_path))
    };
    start_zone_bgm(
        &mut audio,
        vfs.as_ref(),
        &world,
        init_bgm.as_deref(),
        settings.music_volume,
        &mut current_bgm,
    );

    let mut input_host = InputHost::new();
    let dungeon_atlas: Vec<loader::DungeonAtlasEntry> = match (&vfs, &mut item_db) {
        (Some(v), Some(db)) => loader::build_dungeon_atlas(v, db),
        (Some(v), None) => loader::QUICK_ZONES
            .iter()
            .copied()
            .filter(|(_, _, p)| v.exists(p))
            .map(|(en, zn, p)| loader::DungeonAtlasEntry {
                name_en: en.to_string(),
                name_zh: zn.to_string(),
                act: if en.starts_with("Endgame") {
                    5
                } else {
                    loader::act_for_zone(p)
                },
                min_level: loader::zone_recommended_level(p, 0),
                max_level: loader::zone_recommended_level(p, 0) + 3,
                layout_path: p.to_string(),
                floors: vec![p.to_string()],
                is_town: loader::zone_is_town(p),
                is_boss: en.contains("Boss"),
            })
            .collect(),
        _ => Vec::new(),
    };
    loader::attach_multifloor_portal(&mut world, &dungeon_atlas);

    let mut toast: Option<(String, f32)> = None;
    let mut prev_stick_dir: (i8, i8) = (0, 0);
    let mut tip_counter = 0usize;
    let mut pending_portal_dest_pos: Option<Vec3> = None;

    let max_frames = args
        .frames
        .or_else(|| (args.screenshot.is_some() && replay.is_none()).then_some(1));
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
    let mut pending_map_modifier: Option<openrunic_world::ActiveMapModifier> = None;

    if let (Some(ref mut rep), Some(p)) = (&mut replay, world.player()) {
        rep.reset_walk_tracking(p.transform.position.to_array());
    }

    loop {
        let now = Instant::now();
        let dt = if offscreen_mode || args.headless_sim {
            1.0 / 60.0
        } else {
            now.duration_since(last_tick)
                .as_secs_f32()
                .clamp(0.001, 0.05)
        };
        last_tick = now;

        let mut sim_in = SimInput::default();
        let mut nav = NavInput::default();
        let mut quit = false;
        let is_playing = matches!(screen, AppScreen::Playing);
        let (dw, dh) = if let Some(ref win) = window {
            let (w, h) = win.drawable_size();
            (w.max(1) as u32, h.max(1) as u32)
        } else {
            (args.width, args.height)
        };

        if let Some(ref win) = window {
            while let Some(ev) = win.poll_event() {
                match ev {
                    SdlEvent::Quit => quit = true,
                    SdlEvent::WindowResized(w, h) => {
                        logical_w = w.max(1) as f32;
                        logical_h = h.max(1) as f32;
                        if let Some(ref mut g) = gpu {
                            let (ndw, ndh) = win.drawable_size();
                            g.resize(ndw.max(1) as u32, ndh.max(1) as u32);
                        }
                    }
                    SdlEvent::KeyDown { scancode, repeat } if !repeat => {
                        if scancode == SCANCODE_ESCAPE {
                            if is_playing {
                                if world.quests.pending_tutorial.is_some() {
                                    nav.cancel = true;
                                } else {
                                    nav.pause = true;
                                }
                            } else {
                                nav.cancel = true;
                            }
                        } else if scancode == SCANCODE_BACKSPACE {
                            nav.cancel = true;
                        } else if scancode == SCANCODE_RETURN {
                            nav.confirm = true;
                        } else if scancode == SCANCODE_F && !is_playing {
                            nav.action = true;
                        } else if scancode == SCANCODE_Y {
                            nav.delete = true;
                        } else if scancode == SCANCODE_I || scancode == SCANCODE_TAB {
                            nav.bag = true;
                        } else if scancode == SCANCODE_K {
                            nav.skills = true;
                        } else if scancode == SCANCODE_T && is_playing {
                            nav.portal = true;
                        } else if scancode == SCANCODE_Q && is_playing && !world.camera.free_cam {
                            nav.swap_weapons = true;
                        } else if scancode == SCANCODE_UP || scancode == SCANCODE_W {
                            nav.up = true;
                        } else if scancode == SCANCODE_DOWN || scancode == SCANCODE_S {
                            nav.down = true;
                        } else if scancode == SCANCODE_LEFT || scancode == SCANCODE_A {
                            nav.left = true;
                        } else if scancode == SCANCODE_RIGHT || scancode == SCANCODE_D {
                            nav.right = true;
                        } else if scancode == SCANCODE_SPACE {
                            if is_playing {
                                sim_in.attack_pressed = true;
                            } else {
                                nav.confirm = true;
                            }
                        } else if is_playing && scancode == SCANCODE_1 {
                            sim_in.use_hp_potion = true;
                        } else if is_playing && scancode == SCANCODE_2 {
                            sim_in.use_mp_potion = true;
                        } else if is_playing && scancode == SCANCODE_3 {
                            sim_in.cast_skill = Some(0);
                        } else if is_playing && scancode == SCANCODE_4 {
                            sim_in.cast_skill = Some(1);
                        } else if is_playing && scancode == SCANCODE_4 + 1 {
                            sim_in.cast_skill = Some(2);
                        } else if is_playing
                            && (scancode == SCANCODE_F
                                || (scancode == SCANCODE_E && !world.camera.free_cam))
                        {
                            sim_in.interact_pressed = true;
                        }
                    }
                    SdlEvent::MouseButtonDown { button: 1, x, y }
                        if is_playing && world.quests.pending_tutorial.is_none() =>
                    {
                        let gy = world
                            .player()
                            .map(|p| p.transform.position.y)
                            .unwrap_or(world.collision.default_ground_y);
                        sim_in.click_ground = world
                            .camera
                            .pick_ground(x as f32, y as f32, logical_w, logical_h, gy);
                    }
                    SdlEvent::MouseButtonDown { button: 3, .. } if is_playing => rmb_down = true,
                    SdlEvent::MouseButtonUp { button: 3, .. } => rmb_down = false,
                    SdlEvent::MouseMotion { xrel, yrel, .. } if rmb_down && is_playing => {
                        sim_in.orbit_delta[0] -= xrel as f32 * 0.008;
                        sim_in.orbit_delta[1] += yrel as f32 * 0.006;
                    }
                    SdlEvent::MouseWheel { y, .. } if is_playing => {
                        sim_in.zoom_delta += y as f32 * 1.4;
                    }
                    _ => {}
                }
            }

            if replay.is_none() {
                let t_sec = now.duration_since(start).as_secs_f64();
                let gframe = input_host.read(win, t_sec);
                let (lx, ly) = gframe.mapped.sticks[0];
                let sx: i8 = if lx < -0.55 {
                    -1
                } else if lx > 0.55 {
                    1
                } else if lx.abs() < 0.35 {
                    0
                } else {
                    prev_stick_dir.0
                };
                let sy: i8 = if ly < -0.55 {
                    -1
                } else if ly > 0.55 {
                    1
                } else if ly.abs() < 0.35 {
                    0
                } else {
                    prev_stick_dir.1
                };
                if sx == -1 && prev_stick_dir.0 != -1 {
                    nav.left = true;
                }
                if sx == 1 && prev_stick_dir.0 != 1 {
                    nav.right = true;
                }
                if sy == -1 && prev_stick_dir.1 != -1 {
                    nav.up = true;
                }
                if sy == 1 && prev_stick_dir.1 != 1 {
                    nav.down = true;
                }
                prev_stick_dir = (sx, sy);

                if gframe.presses[Button::Up as usize] {
                    nav.up = true;
                }
                if gframe.presses[Button::Down as usize] {
                    nav.down = true;
                }
                if gframe.presses[Button::Left as usize] {
                    nav.left = true;
                }
                if gframe.presses[Button::Right as usize] {
                    nav.right = true;
                }
                if gframe.presses[Button::A as usize] {
                    nav.confirm = true;
                }
                if gframe.presses[Button::B as usize] {
                    nav.cancel = true;
                }
                if gframe.presses[Button::X as usize] {
                    nav.action = true;
                }
                if gframe.presses[Button::L1 as usize] {
                    nav.tab_l = true;
                }
                if gframe.presses[Button::R1 as usize] {
                    nav.tab_r = true;
                }
                if gframe.presses[Button::Y as usize] {
                    nav.delete = true;
                }
                if gframe.presses[Button::Start as usize] {
                    nav.pause = true;
                }
                if gframe.presses[Button::Select as usize] {
                    nav.bag = true;
                }
                if gframe.mapped.down(Button::Start) && gframe.mapped.down(Button::Select) {
                    quit = true;
                }

                if is_playing {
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
                    if gframe.presses[Button::L2 as usize] {
                        sim_in.use_hp_potion = true;
                    }
                    if gframe.presses[Button::R2 as usize] {
                        sim_in.use_mp_potion = true;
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
                    if gframe.presses[Button::Y as usize] {
                        if gframe.mapped.down(Button::R1) {
                            sim_in.cast_skill = Some(2);
                        } else {
                            sim_in.cast_skill = Some(0);
                        }
                    }
                    if gframe.presses[Button::B as usize] {
                        sim_in.cast_skill = Some(1);
                    }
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
            }
        }

        let replay_frame = replay.as_mut().map(ReplayRunner::next_frame);
        if let (Some(ref mut rep), Some(ref rf)) = (&mut replay, &replay_frame) {
            if rf.dump || !rf.asserts.is_empty() {
                let (pos, hp, mp) = world
                    .player()
                    .map(|p| (p.transform.position.to_array(), p.hp, p.mp))
                    .unwrap_or(([0.0; 3], 0.0, 0.0));
                let active_ids: Vec<String> =
                    world.quests.active.iter().map(|q| q.id.clone()).collect();
                let pre_prompt = if matches!(screen, AppScreen::Playing) {
                    world.nearest_interact_prompt().map(|(txt, _)| txt)
                } else {
                    None
                };
                let snap = ReplaySnapshot {
                    screen: screen.tag(),
                    zone: &world.scene.source_path,
                    lang: lang.code(),
                    pos,
                    hp,
                    mp,
                    level: world.profile.level,
                    gold: world.profile.gold,
                    bag_count: world.inventory.bag.len(),
                    skill_ranks: world.skills.total_ranks(),
                    stash_gold: stash.gold,
                    has_save: !slots.is_empty(),
                    has_pet: world.pet().is_some(),
                    has_portal: world.town_portal.is_some(),
                    interact_prompt: pre_prompt.as_deref(),
                    active_quests: &active_ids,
                    completed_quests: &world.quests.completed,
                };
                if rf.dump {
                    println!(
                        "[replay] f={frame_count} screen={} zone={} lang={} pos=({:.2},{:.2},{:.2}) hp={:.0} lv={} gold={} pet={} saves={} prompt={:?} quests={:?}",
                        snap.screen,
                        snap.zone,
                        snap.lang,
                        pos[0],
                        pos[1],
                        pos[2],
                        hp,
                        snap.level,
                        snap.gold,
                        snap.has_pet,
                        slots.len(),
                        snap.interact_prompt,
                        active_ids
                    );
                }
                for expr in &rf.asserts {
                    rep.check_assert(expr, &snap);
                }
            }
            if rf.quit {
                break;
            }
        }
        if let Some(ref rf) = replay_frame {
            if let Some(k) = rf.press {
                match k {
                    ReplayKey::Up => nav.up = true,
                    ReplayKey::Down => nav.down = true,
                    ReplayKey::Left => nav.left = true,
                    ReplayKey::Right => nav.right = true,
                    ReplayKey::Confirm => {
                        nav.confirm = true;
                        if is_playing && world.quests.pending_tutorial.is_none() {
                            if world.nearest_interact_prompt().is_some() {
                                sim_in.interact_pressed = true;
                            } else {
                                sim_in.attack_pressed = true;
                            }
                        }
                    }
                    ReplayKey::Cancel => nav.cancel = true,
                    ReplayKey::Pause => nav.pause = true,
                    ReplayKey::Bag => nav.bag = true,
                    ReplayKey::Attack => {
                        if is_playing {
                            sim_in.attack_pressed = true;
                        } else {
                            nav.action = true;
                        }
                    }
                    ReplayKey::Interact => sim_in.interact_pressed = true,
                    ReplayKey::HpPotion => sim_in.use_hp_potion = true,
                    ReplayKey::MpPotion => sim_in.use_mp_potion = true,
                    ReplayKey::Delete => {
                        nav.delete = true;
                        if is_playing && world.quests.pending_tutorial.is_none() {
                            sim_in.cast_skill = Some(0);
                        }
                    }
                    ReplayKey::Skills => nav.skills = true,
                    ReplayKey::Skill1 => sim_in.cast_skill = Some(0),
                    ReplayKey::Skill2 => sim_in.cast_skill = Some(1),
                    ReplayKey::TabL => nav.tab_l = true,
                    ReplayKey::TabR => nav.tab_r = true,
                    ReplayKey::Portal => nav.portal = true,
                }
            }
            if is_playing {
                sim_in.move_axis[0] = rf.move_axis[0].clamp(-1.0, 1.0);
                sim_in.move_axis[1] = rf.move_axis[1].clamp(-1.0, 1.0);
            }
        }

        if let Some((_, ref mut rem)) = toast {
            *rem -= dt;
            if *rem <= 0.0 {
                toast = None;
            }
        }

        let sfx_vol = settings.sfx_volume.clamp(0.0, 1.0);
        let play_click = |audio: &mut AudioEngine, vfs: Option<&Vfs>| {
            if let Some(v) = vfs {
                audio.play_sfx_vfs(v, SFX_UI_CLICK, 0.55 * sfx_vol);
            }
        };

        // Localized menu entries paired with action enums.
        let mut menu_actions: Vec<(MenuAction, String)> = Vec::with_capacity(5);
        if !slots.is_empty() {
            menu_actions.push((
                MenuAction::Continue,
                strings.tr("Continue", "继续游戏").to_string(),
            ));
        }
        menu_actions.push((
            MenuAction::NewGame,
            strings.tr("New Game", "开始新游戏").to_string(),
        ));
        if !slots.is_empty() {
            menu_actions.push((
                MenuAction::LoadGame,
                strings.tr("Load Game", "读取存档").to_string(),
            ));
        }
        menu_actions.push((
            MenuAction::Options,
            strings.tr("Options", "游戏设置").to_string(),
        ));
        menu_actions.push((MenuAction::Quit, strings.tr("Quit", "退出游戏").to_string()));

        let mut pause_actions: Vec<(PauseAction, String)> = Vec::with_capacity(8);
        pause_actions.push((
            PauseAction::Resume,
            strings.tr("Resume", "继续游戏").to_string(),
        ));
        pause_actions.push((
            PauseAction::Save,
            strings.tr("Save Game", "保存进度").to_string(),
        ));
        pause_actions.push((
            PauseAction::Bag,
            strings.tr("Character / Bag", "角色与背包").to_string(),
        ));
        pause_actions.push((
            PauseAction::Skills,
            strings.tr("Skill Tree", "技能树").to_string(),
        ));
        pause_actions.push((
            PauseAction::SwapWeapons,
            if zh {
                format!(
                    "切换武器组 [{}] (Q)",
                    if world.inventory.using_weapon_set_b {
                        "II"
                    } else {
                        "I"
                    }
                )
            } else {
                format!(
                    "Swap Weapon Set [{}] (Q)",
                    if world.inventory.using_weapon_set_b {
                        "II"
                    } else {
                        "I"
                    }
                )
            },
        ));
        if let Some(stance_lbl) = world.pet().map(|p| p.pet_stance.label(zh)) {
            pause_actions.push((
                PauseAction::PetStance,
                if zh {
                    format!("宠物姿态：{stance_lbl}")
                } else {
                    format!("Pet Stance: {stance_lbl}")
                },
            ));
        }
        let in_town_now = loader::zone_is_town(&world.scene.source_path);
        if !in_town_now
            && world.inventory.tp_scrolls > 0
            && vfs
                .as_ref()
                .is_some_and(|v| v.exists(loader::TOWN_ACT1_LAYOUT))
        {
            pause_actions.push((
                PauseAction::TownPortal,
                if zh {
                    format!("开启回城传送门 ({})", world.inventory.tp_scrolls)
                } else {
                    format!("Open Town Portal ({})", world.inventory.tp_scrolls)
                },
            ));
        }
        let junk_count = world
            .inventory
            .bag
            .iter()
            .filter(|it| matches!(it.kind, ItemKind::Equipment(_)) && it.rarity <= Rarity::Magic)
            .count();
        if junk_count > 0 && world.pet().is_some_and(|p| p.pet_state == PetState::Follow) {
            pause_actions.push((
                PauseAction::SendPet,
                if zh {
                    format!("派宠物回城出售 ({junk_count}件)")
                } else {
                    format!("Send Pet to Sell ({junk_count})")
                },
            ));
        }
        if !dungeon_atlas.is_empty() {
            pause_actions.push((
                PauseAction::Mapworks,
                if zh {
                    format!(
                        "地图工坊 / 多周目{}",
                        if world.profile.ng_plus > 0 {
                            format!(" [{}]", world.profile.ng_plus_label())
                        } else {
                            String::new()
                        }
                    )
                } else {
                    format!(
                        "Mapworks / NG+{}",
                        if world.profile.ng_plus > 0 {
                            format!(" [{}]", world.profile.ng_plus_label())
                        } else {
                            String::new()
                        }
                    )
                },
            ));
            pause_actions.push((
                PauseAction::Zones,
                strings.tr("Waypoint Travel", "传送点旅行").to_string(),
            ));
        }
        pause_actions.push((
            PauseAction::Options,
            strings.tr("Options", "游戏设置").to_string(),
        ));
        pause_actions.push((
            PauseAction::Controls,
            strings.tr("Controls", "操作说明").to_string(),
        ));
        pause_actions.push((
            PauseAction::Title,
            strings.tr("Return to Title", "返回主菜单").to_string(),
        ));
        pause_actions.push((
            PauseAction::Quit,
            strings.tr("Quit", "退出游戏").to_string(),
        ));

        let mut next_screen: Option<AppScreen> = None;
        let mut live_swap_profile: Option<PlayerProfile> = None;
        let mut return_to_title = false;
        let mut execute_loading = false;
        let mut need_save = false;
        let mut toggle_language = false;
        let mut new_render_scale: Option<f32> = None;
        let mut pending_bgm_override: Option<String> = None;

        match &mut screen {
            AppScreen::BootSplash { elapsed } => {
                *elapsed += dt;
                if nav.confirm || nav.cancel || nav.pause || *elapsed >= 1.8 {
                    next_screen = Some(AppScreen::MainMenu { cursor: 0 });
                }
            }
            AppScreen::Playing => {
                if world.quests.pending_tutorial.is_some()
                    && (nav.confirm
                        || nav.cancel
                        || sim_in.attack_pressed
                        || sim_in.interact_pressed)
                {
                    world.quests.dismiss_tutorial();
                    sim_in.attack_pressed = false;
                    sim_in.interact_pressed = false;
                    nav.pause = false;
                    play_click(&mut audio, vfs.as_ref());
                } else if nav.pause {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::Paused {
                        cursor: 0,
                        show_controls: false,
                    });
                } else if nav.bag {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::Inventory { cursor: 0 });
                } else if nav.skills {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::SkillTree {
                        tree_idx: 0,
                        cursor: 0,
                    });
                } else if nav.portal && cast_town_portal(&mut world, zh, &mut toast) {
                    play_click(&mut audio, vfs.as_ref());
                } else if nav.swap_weapons && world.inventory.swap_weapon_set() {
                    loader::recompute_world_stats(&mut world);
                    if let Some(ref v) = vfs {
                        loader::sync_player_equipment_visuals(v, pack.as_ref(), &mut world);
                        if let (Some(pid), Some(r), Some(g)) =
                            (world.player_id, renderer.as_mut(), gpu.as_mut())
                        {
                            r.evict_entity(g, pid);
                        }
                    }
                    play_click(&mut audio, vfs.as_ref());
                    let set_tag = if world.inventory.using_weapon_set_b {
                        "II"
                    } else {
                        "I"
                    };
                    toast = Some((
                        if zh {
                            format!("已切换至武器组 {set_tag}：{}", world.profile.weapon_name)
                        } else {
                            format!(
                                "Swapped to Weapon Set {set_tag}: {}",
                                world.profile.weapon_name
                            )
                        },
                        1.8,
                    ));
                }
            }
            AppScreen::MainMenu { cursor } => {
                let n = menu_actions.len().max(1);
                if *cursor >= n {
                    *cursor = 0;
                }
                if nav.up {
                    *cursor = (*cursor + n - 1) % n;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.down {
                    *cursor = (*cursor + 1) % n;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.confirm || nav.pause {
                    play_click(&mut audio, vfs.as_ref());
                    match menu_actions[*cursor].0 {
                        MenuAction::Continue => {
                            if let Some(sd) = slots.first().cloned() {
                                let lp = if sd.layout.is_empty() {
                                    opening_layout.clone()
                                } else {
                                    sd.layout.clone()
                                };
                                tip_counter += 1;
                                next_screen = Some(AppScreen::Loading {
                                    zone_title: loader::zone_display_name(&lp, zh),
                                    art_idx: loading_art_for(&lp),
                                    bgm: Some(default_bgm_for_layout(&lp)),
                                    layout: lp,
                                    preserve_player: false,
                                    pending_profile: Some(Box::new(profile_from_save(&sd))),
                                    pending_save: Some(Box::new(sd)),
                                    is_new_game: false,
                                    frames_shown: 0,
                                });
                            }
                        }
                        MenuAction::NewGame => {
                            if vfs.is_some() {
                                let cc = AppScreen::CharCreate {
                                    row: 0,
                                    class_id: 3,
                                    gender: 0,
                                    style_id: 0,
                                    pet_id: 0,
                                    difficulty: 1,
                                    hardcore: false,
                                    name_idx: 0,
                                    pet_name_idx: 0,
                                };
                                live_swap_profile = Some(make_new_profile(
                                    0,
                                    3,
                                    0,
                                    0,
                                    0,
                                    1,
                                    false,
                                    hero_name_for(0, 0),
                                    pet_name_for(0, zh),
                                    args.seed,
                                ));
                                next_screen = Some(cc);
                            } else {
                                world.showcase_mode = false;
                                next_screen = Some(AppScreen::Playing);
                            }
                        }
                        MenuAction::LoadGame => {
                            if let Some(sd) = slots.first() {
                                live_swap_profile = Some(profile_from_save(sd));
                            }
                            next_screen = Some(AppScreen::LoadGame {
                                cursor: 0,
                                confirm_delete: false,
                            });
                        }
                        MenuAction::Options => {
                            next_screen = Some(AppScreen::Options {
                                cursor: 0,
                                from_pause: false,
                            });
                        }
                        MenuAction::Quit => quit = true,
                    }
                }
            }
            AppScreen::CharCreate {
                row,
                class_id,
                gender,
                style_id,
                pet_id,
                difficulty,
                hardcore,
                name_idx,
                pet_name_idx,
            } => {
                if nav.up {
                    *row = (*row + 7) % 8;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.down {
                    *row = (*row + 1) % 8;
                    play_click(&mut audio, vfs.as_ref());
                }
                let mut actor_changed = false;
                let dir: i32 = if nav.left {
                    -1
                } else if nav.right {
                    1
                } else {
                    0
                };
                if dir != 0 {
                    play_click(&mut audio, vfs.as_ref());
                    match *row {
                        0 => {
                            *class_id = ((*class_id as i32 + dir).rem_euclid(4)) as u8;
                            actor_changed = true;
                        }
                        1 => {
                            *gender = (*gender + 1) % 2;
                            actor_changed = true;
                        }
                        2 => {
                            *style_id = ((*style_id as i32 + dir).rem_euclid(4)) as u8;
                            actor_changed = true;
                        }
                        3 => {
                            *pet_id = ((*pet_id as i32 + dir)
                                .rem_euclid(loader::PET_DEFS.len() as i32))
                                as u8;
                            *pet_name_idx = *pet_id as usize;
                            actor_changed = true;
                        }
                        4 => {
                            let n = if *gender == 1 {
                                loader::HERO_NAMES_F.len()
                            } else {
                                loader::HERO_NAMES_M.len()
                            } as i32;
                            *name_idx = ((*name_idx as i32 + dir).rem_euclid(n)) as usize;
                        }
                        5 => {
                            *difficulty = ((*difficulty as i32 + dir).rem_euclid(4)) as u8;
                        }
                        6 => {
                            *hardcore = !*hardcore;
                        }
                        _ => {}
                    }
                }
                if actor_changed && vfs.is_some() {
                    live_swap_profile = Some(make_new_profile(
                        0,
                        *class_id,
                        *gender,
                        *style_id,
                        *pet_id,
                        *difficulty,
                        *hardcore,
                        hero_name_for(*gender, *name_idx),
                        pet_name_for(*pet_name_idx, zh),
                        args.seed,
                    ));
                }
                if nav.confirm || nav.pause {
                    play_click(&mut audio, vfs.as_ref());
                    let slot = save_dir
                        .as_deref()
                        .map(SaveData::first_free_slot)
                        .unwrap_or(0);
                    let prof = make_new_profile(
                        slot,
                        *class_id,
                        *gender,
                        *style_id,
                        *pet_id,
                        *difficulty,
                        *hardcore,
                        hero_name_for(*gender, *name_idx),
                        pet_name_for(*pet_name_idx, zh),
                        args.seed.wrapping_add(slot as u64 * 131),
                    );
                    if args.no_intro || args.demo_scene {
                        tip_counter += 1;
                        next_screen = Some(AppScreen::Loading {
                            zone_title: loader::zone_display_name(&opening_layout, zh),
                            art_idx: loading_art_for(&opening_layout),
                            bgm: Some(default_bgm_for_layout(&opening_layout)),
                            layout: opening_layout.clone(),
                            preserve_player: false,
                            pending_profile: Some(Box::new(prof)),
                            pending_save: None,
                            is_new_game: true,
                            frames_shown: 0,
                        });
                    } else {
                        pending_bgm_override = Some(BGM_INTRO.to_string());
                        next_screen = Some(AppScreen::IntroCutscene {
                            page: 0,
                            pending_profile: Box::new(prof),
                            pending_layout: opening_layout.clone(),
                        });
                    }
                } else if nav.cancel {
                    play_click(&mut audio, vfs.as_ref());
                    if let Some(sd) = slots.first() {
                        live_swap_profile = Some(profile_from_save(sd));
                    }
                    next_screen = Some(AppScreen::MainMenu { cursor: 0 });
                }
            }
            AppScreen::LoadGame {
                cursor,
                confirm_delete,
            } => {
                if slots.is_empty() {
                    if nav.cancel || nav.confirm {
                        next_screen = Some(AppScreen::MainMenu { cursor: 0 });
                    }
                } else if *confirm_delete {
                    if nav.confirm {
                        play_click(&mut audio, vfs.as_ref());
                        if let (Some(sd), Some(entry)) = (save_dir.as_deref(), slots.get(*cursor)) {
                            SaveData::delete_slot(sd, entry.slot);
                            slots = SaveData::list_slots(sd);
                        }
                        *confirm_delete = false;
                        if slots.is_empty() {
                            next_screen = Some(AppScreen::MainMenu { cursor: 0 });
                        } else {
                            *cursor = (*cursor).min(slots.len() - 1);
                            live_swap_profile = Some(profile_from_save(&slots[*cursor]));
                        }
                    } else if nav.cancel {
                        *confirm_delete = false;
                        play_click(&mut audio, vfs.as_ref());
                    }
                } else {
                    let n = slots.len();
                    if *cursor >= n {
                        *cursor = n - 1;
                    }
                    if nav.up {
                        *cursor = (*cursor + n - 1) % n;
                        live_swap_profile = Some(profile_from_save(&slots[*cursor]));
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.down {
                        *cursor = (*cursor + 1) % n;
                        live_swap_profile = Some(profile_from_save(&slots[*cursor]));
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.delete {
                        *confirm_delete = true;
                        play_click(&mut audio, vfs.as_ref());
                    } else if nav.confirm {
                        let sd = slots[*cursor].clone();
                        if sd.hardcore && sd.dead {
                            toast = Some((
                                if zh {
                                    "专家模式角色已阵亡，无法读取".into()
                                } else {
                                    "Hardcore hero is dead".into()
                                },
                                2.4,
                            ));
                        } else {
                            play_click(&mut audio, vfs.as_ref());
                            let lp = if sd.layout.is_empty() {
                                opening_layout.clone()
                            } else {
                                sd.layout.clone()
                            };
                            tip_counter += 1;
                            next_screen = Some(AppScreen::Loading {
                                zone_title: loader::zone_display_name(&lp, zh),
                                art_idx: loading_art_for(&lp),
                                bgm: Some(default_bgm_for_layout(&lp)),
                                layout: lp,
                                preserve_player: false,
                                pending_profile: Some(Box::new(profile_from_save(&sd))),
                                pending_save: Some(Box::new(sd)),
                                is_new_game: false,
                                frames_shown: 0,
                            });
                        }
                    } else if nav.cancel {
                        play_click(&mut audio, vfs.as_ref());
                        next_screen = Some(AppScreen::MainMenu { cursor: 0 });
                    }
                }
            }
            AppScreen::IntroCutscene {
                page,
                pending_profile,
                pending_layout,
            } => {
                let total = loader::INTRO_PAGES.len();
                let mut finish = false;
                if nav.confirm {
                    play_click(&mut audio, vfs.as_ref());
                    if *page + 1 < total {
                        *page += 1;
                    } else {
                        finish = true;
                    }
                } else if nav.cancel || nav.pause {
                    play_click(&mut audio, vfs.as_ref());
                    finish = true;
                }
                if finish {
                    let lp = pending_layout.clone();
                    tip_counter += 1;
                    next_screen = Some(AppScreen::Loading {
                        zone_title: loader::zone_display_name(&lp, zh),
                        art_idx: loading_art_for(&lp),
                        bgm: Some(default_bgm_for_layout(&lp)),
                        layout: lp,
                        preserve_player: false,
                        pending_profile: Some(pending_profile.clone()),
                        pending_save: None,
                        is_new_game: true,
                        frames_shown: 0,
                    });
                }
            }
            AppScreen::Loading { frames_shown, .. } => {
                if *frames_shown >= 2 {
                    execute_loading = true;
                }
            }
            AppScreen::Options { cursor, from_pause } => {
                if nav.up {
                    *cursor = (*cursor + 5) % 6;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.down {
                    *cursor = (*cursor + 1) % 6;
                    play_click(&mut audio, vfs.as_ref());
                }
                let dir: i32 = if nav.left {
                    -1
                } else if nav.right {
                    1
                } else {
                    0
                };
                if dir != 0 || nav.confirm {
                    match *cursor {
                        0 => {
                            toggle_language = true;
                            play_click(&mut audio, vfs.as_ref());
                        }
                        1 if dir != 0 => {
                            settings.music_volume = ((settings.music_volume * 10.0).round()
                                + dir as f32)
                                .clamp(0.0, 10.0)
                                / 10.0;
                            audio.set_music_volume(settings.music_volume);
                            play_click(&mut audio, vfs.as_ref());
                        }
                        2 if dir != 0 => {
                            settings.sfx_volume = ((settings.sfx_volume * 10.0).round()
                                + dir as f32)
                                .clamp(0.0, 10.0)
                                / 10.0;
                            play_click(&mut audio, vfs.as_ref());
                        }
                        3 => {
                            const SCALES: [f32; 3] = [0.75, 0.85, 1.0];
                            let cur_i = SCALES
                                .iter()
                                .enumerate()
                                .min_by(|(_, a), (_, b)| {
                                    (*a - active_render_scale)
                                        .abs()
                                        .total_cmp(&(*b - active_render_scale).abs())
                                })
                                .map(|(i, _)| i)
                                .unwrap_or(2);
                            let step = if dir < 0 { 2 } else { 1 };
                            let next_s = SCALES[(cur_i + step) % SCALES.len()];
                            active_render_scale = next_s;
                            settings.render_scale = Some(next_s);
                            new_render_scale = Some(next_s);
                            play_click(&mut audio, vfs.as_ref());
                        }
                        4 => {
                            settings.show_telemetry = !settings.show_telemetry;
                            play_click(&mut audio, vfs.as_ref());
                        }
                        5 if nav.confirm => {
                            if let Some(ref sd) = save_dir {
                                let _ = settings.save(sd);
                            }
                            play_click(&mut audio, vfs.as_ref());
                            next_screen = Some(if *from_pause {
                                AppScreen::Paused {
                                    cursor: 0,
                                    show_controls: false,
                                }
                            } else {
                                AppScreen::MainMenu { cursor: 0 }
                            });
                        }
                        _ => {}
                    }
                }
                if nav.cancel {
                    if let Some(ref sd) = save_dir {
                        let _ = settings.save(sd);
                    }
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(if *from_pause {
                        AppScreen::Paused {
                            cursor: 0,
                            show_controls: false,
                        }
                    } else {
                        AppScreen::MainMenu { cursor: 0 }
                    });
                }
            }
            AppScreen::ZoneSelect {
                tab,
                cursor,
                from_pause,
            } => {
                if nav.tab_l || nav.left {
                    *tab = (*tab + 4) % 5;
                    *cursor = 0;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.tab_r || nav.right {
                    *tab = (*tab + 1) % 5;
                    *cursor = 0;
                    play_click(&mut audio, vfs.as_ref());
                }
                let target_act = (*tab + 1) as u8;
                let filtered: Vec<&loader::DungeonAtlasEntry> = dungeon_atlas
                    .iter()
                    .filter(|e| e.act == target_act)
                    .collect();
                let n = filtered.len();
                if n > 0 {
                    if *cursor >= n {
                        *cursor = n - 1;
                    }
                    if nav.up {
                        *cursor = (*cursor + n - 1) % n;
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.down {
                        *cursor = (*cursor + 1) % n;
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.confirm {
                        play_click(&mut audio, vfs.as_ref());
                        let entry = filtered[*cursor];
                        let lp = entry.layout_path.clone();
                        tip_counter += 1;
                        next_screen = Some(AppScreen::Loading {
                            zone_title: if zh {
                                entry.name_zh.clone()
                            } else {
                                entry.name_en.clone()
                            },
                            art_idx: loading_art_for(&lp),
                            bgm: Some(default_bgm_for_layout(&lp)),
                            layout: lp,
                            preserve_player: *from_pause,
                            pending_profile: None,
                            pending_save: None,
                            is_new_game: false,
                            frames_shown: 0,
                        });
                    }
                }
                if nav.cancel {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(if *from_pause {
                        AppScreen::Paused {
                            cursor: 0,
                            show_controls: false,
                        }
                    } else {
                        AppScreen::MainMenu { cursor: 0 }
                    });
                }
            }
            AppScreen::Paused {
                cursor,
                show_controls,
            } => {
                if *show_controls {
                    if nav.confirm || nav.cancel || nav.pause {
                        *show_controls = false;
                        play_click(&mut audio, vfs.as_ref());
                    }
                } else {
                    let n = pause_actions.len();
                    if *cursor >= n {
                        *cursor = 0;
                    }
                    if nav.up {
                        *cursor = (*cursor + n - 1) % n;
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.down {
                        *cursor = (*cursor + 1) % n;
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.cancel || nav.pause {
                        play_click(&mut audio, vfs.as_ref());
                        next_screen = Some(AppScreen::Playing);
                    } else if nav.confirm {
                        play_click(&mut audio, vfs.as_ref());
                        match pause_actions[*cursor].0 {
                            PauseAction::Resume => next_screen = Some(AppScreen::Playing),
                            PauseAction::Save => {
                                match save_current_slot(
                                    &world,
                                    save_dir.as_deref(),
                                    &mut settings,
                                    &stash,
                                    &mut slots,
                                ) {
                                    Ok(()) => {
                                        let msg = if zh {
                                            format!("已保存至存档槽 {}", world.profile.slot + 1)
                                        } else {
                                            format!("Saved to slot {}", world.profile.slot + 1)
                                        };
                                        toast = Some((msg, 2.2));
                                        next_screen = Some(AppScreen::Playing);
                                    }
                                    Err(e) => {
                                        eprintln!("[save] {e}");
                                        toast = Some((
                                            if zh {
                                                "保存失败".into()
                                            } else {
                                                "Save failed".into()
                                            },
                                            2.2,
                                        ));
                                    }
                                }
                            }
                            PauseAction::Bag => {
                                next_screen = Some(AppScreen::Inventory { cursor: 0 });
                            }
                            PauseAction::Skills => {
                                next_screen = Some(AppScreen::SkillTree {
                                    tree_idx: 0,
                                    cursor: 0,
                                });
                            }
                            PauseAction::SwapWeapons => {
                                if world.inventory.swap_weapon_set() {
                                    loader::recompute_world_stats(&mut world);
                                    if let Some(ref v) = vfs {
                                        loader::sync_player_equipment_visuals(
                                            v,
                                            pack.as_ref(),
                                            &mut world,
                                        );
                                        if let (Some(pid), Some(r), Some(g)) =
                                            (world.player_id, renderer.as_mut(), gpu.as_mut())
                                        {
                                            r.evict_entity(g, pid);
                                        }
                                    }
                                    let set_tag = if world.inventory.using_weapon_set_b {
                                        "II"
                                    } else {
                                        "I"
                                    };
                                    toast = Some((
                                        if zh {
                                            format!(
                                                "已切换至武器组 {set_tag}：{}",
                                                world.profile.weapon_name
                                            )
                                        } else {
                                            format!(
                                                "Swapped to Weapon Set {set_tag}: {}",
                                                world.profile.weapon_name
                                            )
                                        },
                                        2.0,
                                    ));
                                }
                                next_screen = Some(AppScreen::Playing);
                            }
                            PauseAction::PetStance => {
                                if let Some(pid) = world.pet_id {
                                    if let Some(pet) =
                                        world.entities.iter_mut().find(|e| e.id == pid)
                                    {
                                        pet.pet_stance = pet.pet_stance.next();
                                        let lbl = pet.pet_stance.label(zh);
                                        toast = Some((
                                            if zh {
                                                format!("宠物姿态切换为：{lbl}")
                                            } else {
                                                format!("Pet stance set to: {lbl}")
                                            },
                                            1.8,
                                        ));
                                    }
                                }
                            }
                            PauseAction::TownPortal => {
                                if cast_town_portal(&mut world, zh, &mut toast) {
                                    play_click(&mut audio, vfs.as_ref());
                                }
                                next_screen = Some(AppScreen::Playing);
                            }
                            PauseAction::SendPet => {
                                let mut kept = Vec::new();
                                let mut sold_gold = 0u32;
                                let mut sold_cnt = 0u32;
                                for it in world.inventory.bag.drain(..) {
                                    if matches!(it.kind, ItemKind::Equipment(_))
                                        && it.rarity <= Rarity::Magic
                                    {
                                        sold_gold += (it.value / 2).max(1);
                                        sold_cnt += 1;
                                    } else {
                                        kept.push(it);
                                    }
                                }
                                world.inventory.bag = kept;
                                if sold_cnt > 0 {
                                    world.pet_sell_gold += sold_gold;
                                    world.pet_sell_count += sold_cnt;
                                    if let Some(pid) = world.pet_id {
                                        if let Some(pet) =
                                            world.entities.iter_mut().find(|e| e.id == pid)
                                        {
                                            pet.pet_state =
                                                PetState::ReturningToTown { remaining: 15.0 };
                                        }
                                    }
                                    toast = Some((
                                        if zh {
                                            format!(
                                                "{} 带着 {sold_cnt} 件装备回城出售中…",
                                                world.profile.pet_name
                                            )
                                        } else {
                                            format!(
                                                "{} heading to town to sell {sold_cnt} item(s)...",
                                                world.profile.pet_name
                                            )
                                        },
                                        2.4,
                                    ));
                                }
                                next_screen = Some(AppScreen::Playing);
                            }
                            PauseAction::Mapworks => {
                                next_screen = Some(AppScreen::Mapworks { cursor: 0 });
                            }
                            PauseAction::Zones => {
                                let act_tab = loader::act_for_zone(&world.scene.source_path)
                                    .saturating_sub(1)
                                    .min(4) as usize;
                                next_screen = Some(AppScreen::ZoneSelect {
                                    tab: act_tab,
                                    cursor: 0,
                                    from_pause: true,
                                });
                            }
                            PauseAction::Options => {
                                next_screen = Some(AppScreen::Options {
                                    cursor: 0,
                                    from_pause: true,
                                });
                            }
                            PauseAction::Controls => *show_controls = true,
                            PauseAction::Title => {
                                need_save = true;
                                return_to_title = true;
                            }
                            PauseAction::Quit => {
                                need_save = true;
                                quit = true;
                            }
                        }
                    }
                }
            }
            AppScreen::Inventory { cursor } => {
                if nav.left {
                    *cursor = (*cursor + MAX_BAG_SLOTS - 1) % MAX_BAG_SLOTS;
                }
                if nav.right {
                    *cursor = (*cursor + 1) % MAX_BAG_SLOTS;
                }
                if nav.up {
                    *cursor = (*cursor + MAX_BAG_SLOTS - 6) % MAX_BAG_SLOTS;
                }
                if nav.down {
                    *cursor = (*cursor + 6) % MAX_BAG_SLOTS;
                }
                let sel_idx = *cursor % MAX_BAG_SLOTS;
                if nav.delete && world.profile.stat_points > 0 {
                    world.profile.stat_points -= 1;
                    match world.profile.class_id {
                        0 => world.profile.vitality += 1,
                        1 => world.profile.dexterity += 1,
                        2 => world.profile.focus += 1,
                        _ => world.profile.strength += 1,
                    }
                    loader::recompute_world_stats(&mut world);
                    play_click(&mut audio, vfs.as_ref());
                    toast = Some((
                        if zh {
                            "已分配 1 点主属性！".into()
                        } else {
                            "Spent 1 stat point!".into()
                        },
                        1.8,
                    ));
                }
                if nav.confirm {
                    if let Some(it) = world.inventory.bag.get(sel_idx).cloned() {
                        if !it.identified && it.rarity != openrunic_world::Rarity::Normal {
                            if world.inventory.identify_bag(sel_idx) {
                                let name = world.inventory.bag[sel_idx].name.clone();
                                play_click(&mut audio, vfs.as_ref());
                                toast = Some((
                                    if zh {
                                        format!("已鉴定：{name}")
                                    } else {
                                        format!("Identified: {name}")
                                    },
                                    2.0,
                                ));
                            } else {
                                toast = Some((
                                    if zh {
                                        "鉴定卷轴不足".into()
                                    } else {
                                        "No Identify Scrolls left".into()
                                    },
                                    1.8,
                                ));
                            }
                        } else if let ItemKind::Fish { form_id, permanent } = it.kind {
                            if let Some(ref v) = vfs {
                                if let Some((en, cn)) = loader::apply_pet_fish_transform(
                                    v,
                                    pack.as_ref(),
                                    &mut world,
                                    form_id,
                                    permanent,
                                ) {
                                    if let (Some(pet_id), Some(r), Some(g)) =
                                        (world.pet_id, renderer.as_mut(), gpu.as_mut())
                                    {
                                        r.evict_entity(g, pet_id);
                                    }
                                    world.inventory.bag.remove(sel_idx);
                                    loader::recompute_world_stats(&mut world);
                                    play_click(&mut audio, vfs.as_ref());
                                    toast = Some((
                                        if form_id == openrunic_world::FISH_RETURN_FORM_ID {
                                            if zh {
                                                "宠物吃下归元犬鱼，恢复了原本形态！".into()
                                            } else {
                                                "Pet ate Dogfish and reverted to its original form!"
                                                    .into()
                                            }
                                        } else if openrunic_world::fish_is_stat_boost(form_id) {
                                            if zh {
                                                format!("食用秘鱼获得增益：【{cn}】（180秒）！")
                                            } else {
                                                format!("Fish Buff active: {en} (180s)!")
                                            }
                                        } else if zh {
                                            format!(
                                                "宠物吃下鱼获，变身为【{cn}】{}！",
                                                if permanent {
                                                    "（永久）"
                                                } else {
                                                    "（180秒）"
                                                }
                                            )
                                        } else {
                                            format!(
                                                "Pet transformed into {en}{}!",
                                                if permanent { " (Permanent)" } else { " (180s)" }
                                            )
                                        },
                                        2.6,
                                    ));
                                }
                            }
                        } else if let ItemKind::SpellScroll { spell_id } = it.kind {
                            let (key, en, cn) = openrunic_world::spell_scroll_info(spell_id);
                            if world.skills.learn_spell_scroll(key, false) {
                                let sid = openrunic_world::shared_spell_id(key);
                                let bound_note = match world.skills.hotbar_slot_of(&sid) {
                                    Some(0) => {
                                        if zh {
                                            "并自动绑定至 [Y/3]"
                                        } else {
                                            " (bound to [Y/3])"
                                        }
                                    }
                                    Some(1) => {
                                        if zh {
                                            "并自动绑定至 [B/4]"
                                        } else {
                                            " (bound to [B/4])"
                                        }
                                    }
                                    Some(2) => {
                                        if zh {
                                            "并自动绑定至 [R1+Y/5]"
                                        } else {
                                            " (bound to [R1+Y/5])"
                                        }
                                    }
                                    _ => {
                                        if zh {
                                            "（可在技能→通用法术中绑定）"
                                        } else {
                                            " (bind in Skills -> Spells)"
                                        }
                                    }
                                };
                                world.inventory.bag.remove(sel_idx);
                                play_click(&mut audio, vfs.as_ref());
                                toast = Some((
                                    if zh {
                                        format!("主角习得 {cn}{bound_note}")
                                    } else {
                                        format!("Hero learned {en}{bound_note}")
                                    },
                                    2.6,
                                ));
                            } else {
                                toast = Some((
                                    if zh {
                                        format!("主角已学会 {cn}（按 X 可教给宠物）")
                                    } else {
                                        format!("Hero already knows {en} (press X to teach Pet)")
                                    },
                                    2.2,
                                ));
                            }
                        } else if matches!(it.kind, ItemKind::Gem { .. }) {
                            if let Some(target_name) =
                                world.inventory.socket_gem_into_equipped(sel_idx)
                            {
                                loader::recompute_world_stats(&mut world);
                                play_click(&mut audio, vfs.as_ref());
                                toast = Some((
                                    if zh {
                                        format!("已镶嵌至 {target_name}")
                                    } else {
                                        format!("Socketed into {target_name}")
                                    },
                                    2.0,
                                ));
                            } else {
                                toast = Some((
                                    if zh {
                                        "已装备物品无空宝石孔".into()
                                    } else {
                                        "No empty socket on equipped gear".into()
                                    },
                                    1.8,
                                ));
                            }
                        } else if world.inventory.equip_from_bag(sel_idx).is_some() {
                            loader::recompute_world_stats(&mut world);
                            if let Some(ref v) = vfs {
                                loader::sync_player_equipment_visuals(v, pack.as_ref(), &mut world);
                                if let (Some(pid), Some(r), Some(g)) =
                                    (world.player_id, renderer.as_mut(), gpu.as_mut())
                                {
                                    r.evict_entity(g, pid);
                                }
                            }
                            play_click(&mut audio, vfs.as_ref());
                            toast = Some((
                                if zh {
                                    format!("已装备：{}", it.name)
                                } else {
                                    format!("Equipped: {}", it.name)
                                },
                                1.8,
                            ));
                        }
                    }
                }
                if nav.action {
                    if sel_idx < world.inventory.bag.len() {
                        if let ItemKind::SpellScroll { spell_id } =
                            world.inventory.bag[sel_idx].kind
                        {
                            let (key, en, cn) = openrunic_world::spell_scroll_info(spell_id);
                            if world.skills.learn_spell_scroll(key, true) {
                                world.inventory.bag.remove(sel_idx);
                                play_click(&mut audio, vfs.as_ref());
                                toast = Some((
                                    if zh {
                                        format!("宠物已习得 {cn}！战斗中将自动施放")
                                    } else {
                                        format!("Pet learned {en}! Will auto-cast in combat")
                                    },
                                    2.4,
                                ));
                            } else {
                                toast = Some((
                                    if zh {
                                        format!("宠物已学会 {cn}")
                                    } else {
                                        format!("Pet already knows {en}")
                                    },
                                    1.8,
                                ));
                            }
                        } else {
                            let dropped = world.inventory.bag.remove(sel_idx);
                            let dname = dropped.display_name(zh);
                            let dpos = world
                                .player()
                                .map(|p| p.transform.position + Vec3::new(0.4, 0.0, 0.4))
                                .unwrap_or(Vec3::ZERO);
                            world.spawn_ground_loot(dpos, Some(dropped), 0);
                            play_click(&mut audio, vfs.as_ref());
                            toast = Some((
                                if zh {
                                    format!("已丢弃：{dname}")
                                } else {
                                    format!("Dropped: {dname}")
                                },
                                1.6,
                            ));
                        }
                    } else if world.inventory.tp_scrolls > 0
                        && vfs
                            .as_ref()
                            .is_some_and(|v| v.exists(loader::TOWN_ACT1_LAYOUT))
                    {
                        let in_town = world
                            .scene
                            .source_path
                            .to_ascii_lowercase()
                            .contains("town");
                        if !in_town {
                            if let Some(ppos) = world.player().map(|p| p.transform.position) {
                                world.town_portal_return =
                                    Some((world.scene.source_path.clone(), ppos));
                                world.town_portal_map = world.active_map.clone();
                            }
                        }
                        world.inventory.tp_scrolls -= 1;
                        play_click(&mut audio, vfs.as_ref());
                        let lp = loader::TOWN_ACT1_LAYOUT.to_string();
                        tip_counter += 1;
                        next_screen = Some(AppScreen::Loading {
                            zone_title: loader::zone_display_name(&lp, zh),
                            art_idx: 1,
                            bgm: Some(default_bgm_for_layout(&lp)),
                            layout: lp,
                            preserve_player: true,
                            pending_profile: None,
                            pending_save: None,
                            is_new_game: false,
                            frames_shown: 0,
                        });
                    } else if world.inventory.tp_scrolls == 0 {
                        toast = Some((
                            if zh {
                                "回城卷轴不足".into()
                            } else {
                                "No Town Portal Scrolls left".into()
                            },
                            1.8,
                        ));
                    }
                }
                if nav.tab_l || nav.tab_r || nav.skills {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::SkillTree {
                        tree_idx: 0,
                        cursor: 0,
                    });
                } else if nav.cancel || nav.bag || nav.pause {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::Playing);
                }
            }
            AppScreen::SkillTree { tree_idx, cursor } => {
                if nav.tab_l || nav.left {
                    *tree_idx = (*tree_idx + 3) % 4;
                    *cursor = 0;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.tab_r || nav.right {
                    *tree_idx = (*tree_idx + 1) % 4;
                    *cursor = 0;
                    play_click(&mut audio, vfs.as_ref());
                }
                let is_spell_tab = *tree_idx % 4 == 3;
                let ids: Vec<String> = if is_spell_tab {
                    world
                        .skills
                        .spell_defs
                        .iter()
                        .map(|d| d.id.clone())
                        .collect()
                } else {
                    world
                        .skills
                        .defs
                        .iter()
                        .filter(|d| d.tree_idx == *tree_idx % 4)
                        .map(|d| d.id.clone())
                        .collect()
                };
                if !ids.is_empty() {
                    if nav.up {
                        *cursor = (*cursor + ids.len() - 1) % ids.len();
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.down {
                        *cursor = (*cursor + 1) % ids.len();
                        play_click(&mut audio, vfs.as_ref());
                    }
                    let sid = &ids[*cursor % ids.len()];
                    if nav.confirm {
                        if is_spell_tab {
                            if world.skills.rank(sid) > 0 {
                                let cur_slot = world.skills.hotbar_slot_of(sid);
                                let next_slot = match cur_slot {
                                    Some(0) => 1,
                                    Some(1) => 2,
                                    _ => 0,
                                };
                                if world.skills.bind_hotbar(next_slot, sid) {
                                    play_click(&mut audio, vfs.as_ref());
                                    let key = match next_slot {
                                        0 => "Y/3",
                                        1 => "B/4",
                                        _ => "R1+Y/5",
                                    };
                                    toast = Some((
                                        if zh {
                                            format!("法术已绑定至按键 [{key}]")
                                        } else {
                                            format!("Spell bound to [{key}]")
                                        },
                                        1.6,
                                    ));
                                }
                            } else {
                                toast = Some((
                                    if zh {
                                        "需在背包中阅读对应法术卷轴习得".into()
                                    } else {
                                        "Read the matching Spell Scroll in Bag to learn".into()
                                    },
                                    2.0,
                                ));
                            }
                        } else if world.skills.learn(sid) {
                            loader::recompute_world_stats(&mut world);
                            play_click(&mut audio, vfs.as_ref());
                            let dname = world
                                .skills
                                .get_def(sid)
                                .map(|d| d.display_name(zh).to_string())
                                .unwrap_or_else(|| sid.clone());
                            toast = Some((
                                if zh {
                                    format!("已升级：{dname} ({})", world.skills.rank(sid))
                                } else {
                                    format!("Learned: {dname} (Lv.{})", world.skills.rank(sid))
                                },
                                1.8,
                            ));
                        } else if world.skills.skill_points == 0 {
                            toast = Some((
                                if zh {
                                    "技能点不足".into()
                                } else {
                                    "No skill points available".into()
                                },
                                1.6,
                            ));
                        }
                    }
                    if nav.action {
                        if world.skills.rank(sid) == 0 {
                            toast = Some((
                                if zh {
                                    if is_spell_tab {
                                        "需先阅读对应法术卷轴习得".into()
                                    } else {
                                        "请先学习该技能".into()
                                    }
                                } else if is_spell_tab {
                                    "Learn this spell from a Spell Scroll first".into()
                                } else {
                                    "Learn this skill first".into()
                                },
                                1.6,
                            ));
                        } else {
                            let cur_slot = world.skills.hotbar_slot_of(sid);
                            let next_slot = match cur_slot {
                                Some(0) => 1,
                                Some(1) => 2,
                                _ => 0,
                            };
                            if world.skills.bind_hotbar(next_slot, sid) {
                                play_click(&mut audio, vfs.as_ref());
                                let key = match next_slot {
                                    0 => "Y/3",
                                    1 => "B/4",
                                    _ => "R1+Y/5",
                                };
                                toast = Some((
                                    if zh {
                                        format!("已绑定至按键 [{key}]")
                                    } else {
                                        format!("Bound to [{key}]")
                                    },
                                    1.6,
                                ));
                            }
                        }
                    }
                }
                if nav.bag {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::Inventory { cursor: 0 });
                } else if nav.cancel || nav.skills || nav.pause {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::Playing);
                }
            }
            AppScreen::NpcDialog {
                options, cursor, ..
            } => {
                let n = options.len().max(1);
                if nav.left || nav.up {
                    *cursor = (*cursor + n - 1) % n;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.right || nav.down {
                    *cursor = (*cursor + 1) % n;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.cancel || nav.pause {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::Playing);
                } else if nav.confirm {
                    play_click(&mut audio, vfs.as_ref());
                    let act = options
                        .get(*cursor % n)
                        .map(|(a, _)| *a)
                        .unwrap_or(DialogAction::Close);
                    next_screen = Some(match act {
                        DialogAction::Shop => AppScreen::Shop {
                            tab: 0,
                            cursor: 0,
                            stock: generate_shop_stock(&mut world, &mut item_db, vfs.as_ref()),
                        },
                        DialogAction::Enchant => AppScreen::Enchant { tab: 0, cursor: 0 },
                        DialogAction::Gamble => AppScreen::Gamble {
                            cursor: 0,
                            roll_count: 0,
                        },
                        DialogAction::Transmute => AppScreen::Transmute { cursor: 0 },
                        DialogAction::GemDissolver => AppScreen::GemDissolver { tab: 0, cursor: 0 },
                        DialogAction::QuestBoard => AppScreen::QuestBoard { tab: 0, cursor: 0 },
                        DialogAction::Respec => AppScreen::Respec { cursor: 0 },
                        DialogAction::Mapworks => AppScreen::Mapworks { cursor: 0 },
                        DialogAction::Stash => AppScreen::SharedStash { tab: 0, cursor: 0 },
                        DialogAction::Close => AppScreen::Playing,
                    });
                }
            }
            AppScreen::Shop { tab, cursor, stock } => {
                if stock.is_empty() && *tab == 0 {
                    *stock = generate_shop_stock(&mut world, &mut item_db, vfs.as_ref());
                }
                if nav.tab_l || nav.tab_r || nav.left || nav.right {
                    *tab = (*tab + 1) % 2;
                    *cursor = 0;
                    play_click(&mut audio, vfs.as_ref());
                }
                let count = if *tab == 0 {
                    4 + stock.len()
                } else {
                    world.inventory.bag.len()
                };
                if count > 0 {
                    if *cursor >= count {
                        *cursor = count - 1;
                    }
                    if nav.up {
                        *cursor = (*cursor + count - 1) % count;
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.down {
                        *cursor = (*cursor + 1) % count;
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.confirm {
                        if *tab == 0 {
                            let idx = *cursor;
                            let (ok, msg) = match idx {
                                0 if world.profile.gold >= 25 => {
                                    world.profile.gold -= 25;
                                    world.profile.potions_hp += 1;
                                    (
                                        true,
                                        if zh {
                                            "购买：生命药水"
                                        } else {
                                            "Bought Health Potion"
                                        }
                                        .into(),
                                    )
                                }
                                1 if world.profile.gold >= 25 => {
                                    world.profile.gold -= 25;
                                    world.profile.potions_mp += 1;
                                    (
                                        true,
                                        if zh {
                                            "购买：法力药水"
                                        } else {
                                            "Bought Mana Potion"
                                        }
                                        .into(),
                                    )
                                }
                                2 if world.profile.gold >= 20 => {
                                    world.profile.gold -= 20;
                                    world.inventory.id_scrolls += 1;
                                    (
                                        true,
                                        if zh {
                                            "购买：鉴定卷轴"
                                        } else {
                                            "Bought Identify Scroll"
                                        }
                                        .into(),
                                    )
                                }
                                3 if world.profile.gold >= 35 => {
                                    world.profile.gold -= 35;
                                    world.inventory.tp_scrolls += 1;
                                    (
                                        true,
                                        if zh {
                                            "购买：回城卷轴"
                                        } else {
                                            "Bought Portal Scroll"
                                        }
                                        .into(),
                                    )
                                }
                                0..=3 => (
                                    false,
                                    if zh {
                                        "金币不足"
                                    } else {
                                        "Not enough gold"
                                    }
                                    .into(),
                                ),
                                i => {
                                    let si = i - 4;
                                    let price = stock[si].value.max(10);
                                    if world.profile.gold < price {
                                        (
                                            false,
                                            if zh {
                                                "金币不足"
                                            } else {
                                                "Not enough gold"
                                            }
                                            .into(),
                                        )
                                    } else if world.inventory.bag.len() >= MAX_BAG_SLOTS {
                                        (false, if zh { "背包已满" } else { "Bag is full" }.into())
                                    } else {
                                        world.profile.gold -= price;
                                        let bought = stock.remove(si);
                                        let nm = bought.name.clone();
                                        world.inventory.add_to_bag(bought);
                                        (
                                            true,
                                            if zh {
                                                format!("购买：{nm}")
                                            } else {
                                                format!("Bought {nm}")
                                            },
                                        )
                                    }
                                }
                            };
                            if ok {
                                play_click(&mut audio, vfs.as_ref());
                            }
                            toast = Some((msg, 1.8));
                        } else {
                            let sold = world.inventory.bag.remove(*cursor);
                            let gain = (sold.value / 2).max(1);
                            world.profile.gold += gain;
                            play_click(&mut audio, vfs.as_ref());
                            toast = Some((
                                if zh {
                                    format!("出售 {} (+{gain}G)", sold.display_name(true))
                                } else {
                                    format!("Sold {} (+{gain}G)", sold.display_name(false))
                                },
                                1.8,
                            ));
                        }
                    }
                }
                if nav.cancel || nav.pause {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::Playing);
                }
            }
            AppScreen::Enchant { tab, cursor } => {
                if nav.tab_l || nav.left {
                    *tab = (*tab + 3) % 4;
                    *cursor = 0;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.tab_r || nav.right {
                    *tab = (*tab + 1) % 4;
                    *cursor = 0;
                    play_click(&mut audio, vfs.as_ref());
                }
                let focus = match *tab {
                    1 => openrunic_world::EnchantFocus::Attribute,
                    2 => openrunic_world::EnchantFocus::Elemental,
                    3 => openrunic_world::EnchantFocus::Socket,
                    _ => openrunic_world::EnchantFocus::Standard,
                };
                // Collect `(is_equipped, index)` of enchantable identified equipment items.
                let mut targets: Vec<(bool, usize)> = Vec::new();
                for (i, slot) in world.inventory.equipped.iter().enumerate() {
                    if slot.is_some() {
                        targets.push((true, i));
                    }
                }
                for (i, it) in world.inventory.bag.iter().enumerate() {
                    if matches!(it.kind, ItemKind::Equipment(_))
                        && (it.identified || it.rarity == Rarity::Normal)
                    {
                        targets.push((false, i));
                    }
                }
                if !targets.is_empty() {
                    if *cursor >= targets.len() {
                        *cursor = targets.len() - 1;
                    }
                    if nav.up {
                        *cursor = (*cursor + targets.len() - 1) % targets.len();
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.down {
                        *cursor = (*cursor + 1) % targets.len();
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.confirm {
                        let (is_eq, idx) = targets[*cursor];
                        if focus == openrunic_world::EnchantFocus::Socket {
                            let cur_info = if is_eq {
                                world.inventory.equipped[idx]
                                    .as_ref()
                                    .map(|it| (it.name.clone(), it.sockets, it.level))
                            } else {
                                world
                                    .inventory
                                    .bag
                                    .get(idx)
                                    .map(|it| (it.name.clone(), it.sockets, it.level))
                            };
                            if let Some((nm, sockets, lv)) = cur_info {
                                let cost = 180 + lv * 25;
                                if sockets >= 2 {
                                    toast = Some((
                                        if zh {
                                            "已达打孔上限 (2孔)".into()
                                        } else {
                                            "Max sockets reached (2)".into()
                                        },
                                        1.8,
                                    ));
                                } else if world.profile.gold < cost {
                                    toast = Some((
                                        if zh {
                                            format!("金币不足（需要 {cost}G）")
                                        } else {
                                            format!("Need {cost}G to add socket")
                                        },
                                        1.8,
                                    ));
                                } else if world.inventory.add_socket_to_item(is_eq, idx).is_ok() {
                                    world.profile.gold -= cost;
                                    play_click(&mut audio, vfs.as_ref());
                                    toast = Some((
                                        if zh {
                                            format!("打孔成功：{nm}（现 {} 孔）", sockets + 1)
                                        } else {
                                            format!("Socketed {nm} ({} sockets)", sockets + 1)
                                        },
                                        2.2,
                                    ));
                                }
                            }
                        } else {
                            let it_ref = if is_eq {
                                world.inventory.equipped[idx].as_mut()
                            } else {
                                world.inventory.bag.get_mut(idx)
                            };
                            if let Some(it) = it_ref {
                                if it.enchants >= 3 {
                                    toast = Some((
                                        if zh {
                                            "已达最大附魔次数 (3/3)".into()
                                        } else {
                                            "Max enchants reached (3/3)".into()
                                        },
                                        1.8,
                                    ));
                                } else {
                                    let cost = enchant_cost(it)
                                        + match focus {
                                            openrunic_world::EnchantFocus::Standard => 0,
                                            openrunic_world::EnchantFocus::Attribute => 35,
                                            _ => 55,
                                        };
                                    if world.profile.gold < cost {
                                        toast = Some((
                                            if zh {
                                                "金币不足".into()
                                            } else {
                                                "Not enough gold".into()
                                            },
                                            1.8,
                                        ));
                                    } else {
                                        world.profile.gold -= cost;
                                        let seed = world.profile.world_seed
                                            ^ it.uid.wrapping_mul(0x9e37_79b9)
                                            ^ ((it.enchants as u64 + 1) * 1337)
                                            ^ (*tab as u64 * 0x517c_c1b7);
                                        let (aff, maybe_proc) =
                                            openrunic_world::roll_specialized_affix(
                                                it.level.max(world.profile.level),
                                                seed,
                                                focus,
                                            );
                                        let bonus_str = aff.stat.format_bonus(aff.value, zh);
                                        it.affixes.push(aff);
                                        it.enchants += 1;
                                        let mut proc_note = String::new();
                                        if let Some(pk) = maybe_proc {
                                            if it.proc_kind.is_none() {
                                                it.proc_kind = Some(pk);
                                                proc_note = format!(" + ★{}", pk.label(zh));
                                            }
                                        }
                                        if it.rarity == Rarity::Normal {
                                            it.rarity = Rarity::Magic;
                                        }
                                        it.value = it.value.saturating_add(cost / 2);
                                        let nm = it.name.clone();
                                        loader::recompute_world_stats(&mut world);
                                        play_click(&mut audio, vfs.as_ref());
                                        toast = Some((
                                            if zh {
                                                format!("附魔成功：{nm} ({bonus_str}{proc_note})")
                                            } else {
                                                format!("Enchanted {nm} ({bonus_str}{proc_note})")
                                            },
                                            2.4,
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
                if nav.cancel || nav.pause {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::Playing);
                }
            }
            AppScreen::Gamble { cursor, roll_count } => {
                let n = GAMBLE_SLOTS.len();
                if *cursor >= n {
                    *cursor = 0;
                }
                if nav.up {
                    *cursor = (*cursor + n - 1) % n;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.down {
                    *cursor = (*cursor + 1) % n;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.confirm {
                    let gslot = GAMBLE_SLOTS[*cursor];
                    let price = gamble_price(world.profile.level, gslot);
                    if world.profile.gold < price {
                        toast = Some((
                            if zh {
                                "金币不足".into()
                            } else {
                                "Not enough gold".into()
                            },
                            1.8,
                        ));
                    } else if world.inventory.bag.len() >= MAX_BAG_SLOTS {
                        toast = Some((
                            if zh {
                                "背包已满".into()
                            } else {
                                "Bag is full".into()
                            },
                            1.8,
                        ));
                    } else {
                        world.profile.gold -= price;
                        *roll_count = roll_count.wrapping_add(1);
                        let seed = world.profile.world_seed
                            ^ roll_count.wrapping_mul(0x9e37_79b9_7f4a_7c15)
                            ^ ((*cursor as u64 + 1) * 0xbf58_476d_1ce4_e5b9)
                            ^ (world.profile.gold as u64);
                        let tpl = match (item_db.as_mut(), vfs.as_ref()) {
                            (Some(db), Some(v)) => db.pick_slot(v, gslot.tag, seed),
                            _ => None,
                        };
                        let uid = world.inventory.alloc_uid();
                        let rolled = roll_gamble_item(
                            world.profile.level,
                            seed,
                            gslot.tag,
                            tpl.as_ref(),
                            uid,
                        );
                        let r_lbl = rolled.rarity.label(zh);
                        let nm = rolled.name.clone();
                        world.inventory.add_to_bag(rolled);
                        need_save = true;
                        play_click(&mut audio, vfs.as_ref());
                        toast = Some((
                            if zh {
                                format!("获得 [{r_lbl}] {nm}！")
                            } else {
                                format!("Won [{r_lbl}] {nm}!")
                            },
                            2.4,
                        ));
                    }
                }
                if nav.cancel || nav.pause {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::Playing);
                }
            }
            AppScreen::Transmute { cursor } => {
                let n = 4usize;
                if *cursor >= n {
                    *cursor = 0;
                }
                if nav.up {
                    *cursor = (*cursor + n - 1) % n;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.down {
                    *cursor = (*cursor + 1) % n;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.confirm {
                    match *cursor {
                        0 => {
                            let gem_indices: Vec<usize> = world
                                .inventory
                                .bag
                                .iter()
                                .enumerate()
                                .filter(|(_, it)| matches!(it.kind, ItemKind::Gem { .. }))
                                .map(|(i, _)| i)
                                .take(3)
                                .collect();
                            if gem_indices.len() < 3 {
                                toast = Some((
                                    if zh {
                                        "需要背包中至少 3 颗灰烬宝石".into()
                                    } else {
                                        "Need 3 Ember Gems in bag".into()
                                    },
                                    1.8,
                                ));
                            } else if world.profile.gold < 30 {
                                toast = Some((
                                    if zh {
                                        "金币不足（需要 30G）".into()
                                    } else {
                                        "Need 30G to transmute".into()
                                    },
                                    1.8,
                                ));
                            } else {
                                let mut taken = Vec::with_capacity(3);
                                for &idx in gem_indices.iter().rev() {
                                    taken.push(world.inventory.bag.remove(idx));
                                }
                                let uid = world.inventory.alloc_uid();
                                let seed = world.profile.world_seed ^ uid.wrapping_mul(1337);
                                if let Some(upgraded) = upgrade_gem_tier(&taken, seed, uid) {
                                    world.profile.gold -= 30;
                                    let nm = upgraded.name.clone();
                                    world.inventory.add_to_bag(upgraded);
                                    need_save = true;
                                    play_click(&mut audio, vfs.as_ref());
                                    toast = Some((
                                        if zh {
                                            format!("合成成功：{nm}！")
                                        } else {
                                            format!("Transmuted: {nm}!")
                                        },
                                        2.2,
                                    ));
                                } else {
                                    for g in taken {
                                        world.inventory.add_to_bag(g);
                                    }
                                }
                            }
                        }
                        1 => {
                            let gear_indices: Vec<usize> = world
                                .inventory
                                .bag
                                .iter()
                                .enumerate()
                                .filter(|(_, it)| {
                                    matches!(it.kind, ItemKind::Equipment(_))
                                        && it.rarity >= Rarity::Magic
                                })
                                .map(|(i, _)| i)
                                .take(3)
                                .collect();
                            if gear_indices.len() < 3 {
                                toast = Some((
                                    if zh {
                                        "需要背包中至少 3 件附魔/稀有装备".into()
                                    } else {
                                        "Need 3 Magic/Rare items in bag".into()
                                    },
                                    1.8,
                                ));
                            } else if world.profile.gold < 60 {
                                toast = Some((
                                    if zh {
                                        "金币不足（需要 60G）".into()
                                    } else {
                                        "Need 60G to reforge".into()
                                    },
                                    1.8,
                                ));
                            } else {
                                let mut avg_lvl = world.profile.level.max(1);
                                for &idx in gear_indices.iter().rev() {
                                    let rem = world.inventory.bag.remove(idx);
                                    avg_lvl = avg_lvl.max(rem.level);
                                }
                                world.profile.gold -= 60;
                                let uid = world.inventory.alloc_uid();
                                let seed = world.profile.world_seed ^ uid.wrapping_mul(0x9e37_79b9);
                                let tag = pick_loot_slot_tag(seed);
                                let tpl = match (item_db.as_mut(), vfs.as_ref()) {
                                    (Some(db), Some(v)) => db.pick_slot(v, tag, seed),
                                    _ => None,
                                };
                                let mut forged = roll_loot_item(
                                    avg_lvl + 1,
                                    seed ^ 0xface,
                                    160,
                                    tag,
                                    tpl.as_ref(),
                                );
                                if forged.rarity < Rarity::Rare {
                                    forged.rarity = Rarity::Rare;
                                }
                                forged.identified = true;
                                forged.uid = uid;
                                let r_lbl = forged.rarity.label(zh);
                                let nm = forged.name.clone();
                                world.inventory.add_to_bag(forged);
                                need_save = true;
                                play_click(&mut audio, vfs.as_ref());
                                toast = Some((
                                    if zh {
                                        format!("重铸成功：[{r_lbl}] {nm}！")
                                    } else {
                                        format!("Reforged [{r_lbl}] {nm}!")
                                    },
                                    2.4,
                                ));
                            }
                        }
                        2 => {
                            // Authentic TL2 recipe: `2sets_1randomset.dat` (2 Set Items -> 1 Random Set Item).
                            let set_indices: Vec<usize> = world
                                .inventory
                                .bag
                                .iter()
                                .enumerate()
                                .filter(|(_, it)| it.set_id.is_some())
                                .map(|(i, _)| i)
                                .take(2)
                                .collect();
                            if set_indices.len() < 2 {
                                toast = Some((
                                    if zh {
                                        "需要背包中至少 2 件套装装备".into()
                                    } else {
                                        "Need 2 Set items in bag".into()
                                    },
                                    1.8,
                                ));
                            } else if world.profile.gold < 80 {
                                toast = Some((
                                    if zh {
                                        "金币不足（需要 80G）".into()
                                    } else {
                                        "Need 80G to transmute set".into()
                                    },
                                    1.8,
                                ));
                            } else {
                                let mut lvl = world.profile.level.max(1);
                                for &idx in set_indices.iter().rev() {
                                    let rem = world.inventory.bag.remove(idx);
                                    lvl = lvl.max(rem.level);
                                }
                                world.profile.gold -= 80;
                                let uid = world.inventory.alloc_uid();
                                let seed = world.profile.world_seed ^ uid.wrapping_mul(0x517c_c1b7);
                                // Restrict Set Transmutation strictly to equippable gear slots (never a Gem!).
                                const SET_EQUIP_SLOTS: [ItemSlotTag; 10] = [
                                    ItemSlotTag::MainHand,
                                    ItemSlotTag::OffHand,
                                    ItemSlotTag::Helm,
                                    ItemSlotTag::Chest,
                                    ItemSlotTag::Shoulders,
                                    ItemSlotTag::Gloves,
                                    ItemSlotTag::Belt,
                                    ItemSlotTag::Boots,
                                    ItemSlotTag::Amulet,
                                    ItemSlotTag::Ring,
                                ];
                                let tag = SET_EQUIP_SLOTS[(seed as usize) % SET_EQUIP_SLOTS.len()];
                                let tpl = match (item_db.as_mut(), vfs.as_ref()) {
                                    (Some(db), Some(v)) => db.pick_slot(v, tag, seed),
                                    _ => None,
                                };
                                let mut forged =
                                    roll_loot_item(lvl + 1, seed, 200, tag, tpl.as_ref());
                                if forged.rarity < Rarity::Rare {
                                    forged.rarity = Rarity::Rare;
                                }
                                let pool = [
                                    "estherian_valor",
                                    "desert_nomad",
                                    "grunnheim_forge",
                                    "clockwork_sovereign",
                                ];
                                forged.set_id =
                                    Some(pool[(seed as usize) % pool.len()].to_string());
                                forged.identified = true;
                                forged.uid = uid;
                                let nm = forged.name.clone();
                                world.inventory.add_to_bag(forged);
                                need_save = true;
                                play_click(&mut audio, vfs.as_ref());
                                toast = Some((
                                    if zh {
                                        format!("套装合成成功：{nm}！")
                                    } else {
                                        format!("Set Transmuted: {nm}!")
                                    },
                                    2.4,
                                ));
                            }
                        }
                        _ => {
                            if world.profile.potions_hp < 2 || world.profile.potions_mp < 2 {
                                toast = Some((
                                    if zh {
                                        "需要至少 2 瓶生命药水 + 2 瓶法力药水".into()
                                    } else {
                                        "Need 2 HP + 2 MP Potions".into()
                                    },
                                    1.8,
                                ));
                            } else if world.profile.gold < 20 {
                                toast = Some((
                                    if zh {
                                        "金币不足（需要 20G）".into()
                                    } else {
                                        "Need 20G to distill".into()
                                    },
                                    1.8,
                                ));
                            } else {
                                world.profile.potions_hp -= 2;
                                world.profile.potions_mp -= 2;
                                world.profile.gold -= 20;
                                world.inventory.tp_scrolls += 2;
                                world.inventory.id_scrolls += 2;
                                let uid = world.inventory.alloc_uid();
                                let scroll = openrunic_world::roll_spell_scroll(
                                    world.profile.world_seed ^ uid,
                                    uid,
                                );
                                let sname = scroll.name.clone();
                                let dropped_floor = !world.inventory.add_to_bag(scroll.clone());
                                if dropped_floor {
                                    let dpos = world
                                        .player()
                                        .map(|p| p.transform.position + Vec3::new(0.4, 0.0, 0.4))
                                        .unwrap_or(Vec3::ZERO);
                                    world.spawn_ground_loot(dpos, Some(scroll), 0);
                                }
                                need_save = true;
                                play_click(&mut audio, vfs.as_ref());
                                toast = Some((
                                    if zh {
                                        if dropped_floor {
                                            format!(
                                                "提炼成功：+2 回城/鉴定卷轴，背包已满，{sname} 已掉落脚边！"
                                            )
                                        } else {
                                            format!("提炼成功：+2 回城/鉴定卷轴 + {sname}！")
                                        }
                                    } else if dropped_floor {
                                        format!(
                                            "Distilled +2 TP/ID Scrolls ({sname} dropped on ground — bag full)!"
                                        )
                                    } else {
                                        format!("Distilled +2 TP/ID Scrolls + {sname}!")
                                    },
                                    2.4,
                                ));
                            }
                        }
                    }
                }
                if nav.cancel || nav.pause {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::Playing);
                }
            }
            AppScreen::Respec { cursor } => {
                let n = 2usize;
                if *cursor >= n {
                    *cursor = 0;
                }
                if nav.up || nav.down {
                    *cursor = (*cursor + 1) % n;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.confirm {
                    if *cursor == 0 {
                        let pts = world.skills.respec_refundable_points();
                        let cost = world.skills.respec_cost(world.profile.level);
                        if pts == 0 {
                            toast = Some((
                                if zh {
                                    "当前没有可重置的已分配技能点".into()
                                } else {
                                    "No spent skill points to refund".into()
                                },
                                1.8,
                            ));
                        } else if world.profile.gold < cost {
                            toast = Some((
                                if zh {
                                    format!("金币不足（需要 {cost}G）")
                                } else {
                                    format!("Not enough gold (need {cost}G)")
                                },
                                1.8,
                            ));
                        } else {
                            world.profile.gold -= cost;
                            let refunded = world.skills.respec();
                            loader::recompute_world_stats(&mut world);
                            need_save = true;
                            play_click(&mut audio, vfs.as_ref());
                            toast = Some((
                                if zh {
                                    format!("技能重置完成！已返还 {refunded} 点技能点")
                                } else {
                                    format!("Skills reset! Refunded {refunded} skill point(s)")
                                },
                                2.4,
                            ));
                            next_screen = Some(AppScreen::Playing);
                        }
                    } else {
                        play_click(&mut audio, vfs.as_ref());
                        next_screen = Some(AppScreen::Playing);
                    }
                }
                if nav.cancel || nav.pause {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::Playing);
                }
            }
            AppScreen::Mapworks { cursor } => {
                let n = loader::MAPWORKS_SCROLLS.len() + 1;
                if *cursor >= n {
                    *cursor = 0;
                }
                if nav.up {
                    *cursor = (*cursor + n - 1) % n;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.down {
                    *cursor = (*cursor + 1) % n;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.confirm {
                    if *cursor < loader::MAPWORKS_SCROLLS.len() {
                        let (en, cn, tpl, _base_lv) = loader::MAPWORKS_SCROLLS[*cursor];
                        let map_mod = loader::mapworks_modifier(*cursor, world.profile.ng_plus);
                        let cost = 150 + (*cursor as u32) * 50;
                        if world.profile.gold < cost {
                            toast = Some((
                                if zh {
                                    format!("金币不足（需要 {cost}G）")
                                } else {
                                    format!("Need {cost}G to buy map scroll")
                                },
                                1.8,
                            ));
                        } else if vfs.as_ref().is_some_and(|v| v.exists(tpl)) {
                            world.profile.gold -= cost;
                            world.profile.world_seed = world
                                .profile
                                .world_seed
                                .wrapping_mul(6364136223846793005)
                                .wrapping_add(1442695040888963407);
                            let lv = map_mod.level;
                            pending_map_modifier = Some(map_mod);
                            need_save = true;
                            play_click(&mut audio, vfs.as_ref());
                            tip_counter += 1;
                            let lp = tpl.to_string();
                            next_screen = Some(AppScreen::Loading {
                                zone_title: format!("{} (Lv.{lv})", if zh { cn } else { en }),
                                art_idx: loading_art_for(&lp),
                                bgm: Some(default_bgm_for_layout(&lp)),
                                layout: lp,
                                preserve_player: true,
                                pending_profile: None,
                                pending_save: None,
                                is_new_game: false,
                                frames_shown: 0,
                            });
                        }
                    } else if !world.quests.campaign_complete() {
                        toast = Some((
                            if zh {
                                "请先通关第四章（击败冥王）再开启下周目 NG+！".into()
                            } else {
                                "Defeat the Netherlord in Act 4 to unlock New Game+!".into()
                            },
                            2.6,
                        ));
                    } else if world.profile.ng_plus >= 5 {
                        toast = Some((
                            if zh {
                                "已达到最高周目 NG+++++！".into()
                            } else {
                                "Already at maximum NG+++++ cycle!".into()
                            },
                            2.2,
                        ));
                    } else {
                        world.profile.ng_plus = (world.profile.ng_plus + 1).min(5);
                        world.profile.world_seed = world
                            .profile
                            .world_seed
                            .wrapping_mul(0x5851_f42d_4c95_7f2d)
                            .wrapping_add(1);
                        world.profile.opened_props.clear();
                        world.quests.reset_for_ng_plus();
                        need_save = true;
                        let ng_lbl = world.profile.ng_plus_label();
                        play_click(&mut audio, vfs.as_ref());
                        toast = Some((
                            if zh {
                                format!("开启 {ng_lbl}！保留角色装备与技能，世界全面强化！")
                            } else {
                                format!("Entered {ng_lbl}! Hero & gear kept — monsters scaled up!")
                            },
                            3.5,
                        ));
                        let lp = loader::OPENING_LAYOUT.to_string();
                        next_screen = Some(AppScreen::Loading {
                            zone_title: format!(
                                "{} [{ng_lbl}]",
                                loader::zone_display_name(&lp, zh)
                            ),
                            art_idx: loading_art_for(&lp),
                            bgm: Some(default_bgm_for_layout(&lp)),
                            layout: lp,
                            preserve_player: true,
                            pending_profile: None,
                            pending_save: None,
                            is_new_game: false,
                            frames_shown: 0,
                        });
                    }
                }
                if nav.cancel || nav.pause {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::Playing);
                }
            }
            AppScreen::GemDissolver { tab, cursor } => {
                if nav.tab_l || nav.tab_r || nav.left || nav.right {
                    *tab = (*tab + 1) % 2;
                    *cursor = 0;
                    play_click(&mut audio, vfs.as_ref());
                }
                // Collect `(is_equipped, index)` of items that currently have >= 1 socketed gem.
                let mut targets: Vec<(bool, usize)> = Vec::new();
                if *tab == 1 {
                    for (i, slot) in world.inventory.equipped.iter().enumerate() {
                        if slot.as_ref().is_some_and(|it| !it.socketed_gems.is_empty()) {
                            targets.push((true, i));
                        }
                    }
                }
                for (i, it) in world.inventory.bag.iter().enumerate() {
                    if !it.socketed_gems.is_empty() {
                        targets.push((false, i));
                    }
                }
                if !targets.is_empty() {
                    if *cursor >= targets.len() {
                        *cursor = targets.len() - 1;
                    }
                    if nav.up {
                        *cursor = (*cursor + targets.len() - 1) % targets.len();
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.down {
                        *cursor = (*cursor + 1) % targets.len();
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.confirm {
                        let (is_eq, idx) = targets[*cursor];
                        let lv = if is_eq {
                            world.inventory.equipped[idx]
                                .as_ref()
                                .map(|it| it.level)
                                .unwrap_or(1)
                        } else {
                            world.inventory.bag[idx].level
                        };
                        let cost = if *tab == 0 {
                            60 + lv * 15
                        } else {
                            40 + lv * 10
                        };
                        if world.profile.gold < cost {
                            toast = Some((
                                if zh {
                                    format!("金币不足（需要 {cost}G）")
                                } else {
                                    format!("Need {cost}G")
                                },
                                1.8,
                            ));
                        } else if *tab == 0 {
                            match world.inventory.salvage_gems_from_item(false, idx) {
                                Ok((_, n)) => {
                                    world.profile.gold -= cost;
                                    play_click(&mut audio, vfs.as_ref());
                                    toast = Some((
                                        if zh {
                                            format!(
                                                "拆解成功！已取回 {n} 颗灰烬宝石（原装备已销毁）"
                                            )
                                        } else {
                                            format!("Salvaged {n} gem(s)! (Item destroyed)")
                                        },
                                        2.4,
                                    ));
                                }
                                Err(msg) => {
                                    toast = Some((msg.to_string(), 2.0));
                                }
                            }
                        } else {
                            match world.inventory.destroy_gems_in_item(is_eq, idx) {
                                Ok((_, removed)) => {
                                    world.profile.gold -= cost;
                                    loader::recompute_world_stats(&mut world);
                                    play_click(&mut audio, vfs.as_ref());
                                    toast = Some((
                                        if zh {
                                            format!("已清除 {removed} 颗宝石，保留原装备与空孔！")
                                        } else {
                                            format!(
                                                "Destroyed {removed} gem(s) — gear & sockets kept!"
                                            )
                                        },
                                        2.4,
                                    ));
                                }
                                Err(msg) => {
                                    toast = Some((msg.to_string(), 2.0));
                                }
                            }
                        }
                    }
                }
                if nav.cancel || nav.pause {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::Playing);
                }
            }
            AppScreen::QuestBoard { tab, cursor } => {
                if nav.tab_l || nav.left {
                    *tab = (*tab + 2) % 3;
                    *cursor = 0;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.tab_r || nav.right {
                    *tab = (*tab + 1) % 3;
                    *cursor = 0;
                    play_click(&mut audio, vfs.as_ref());
                }
                let cur_act = loader::act_for_zone(&world.scene.source_path);
                let list = match *tab {
                    0 => world.quests.available_sidequests(cur_act),
                    1 => world.quests.available_sidequests(0),
                    _ => world.quests.active.clone(),
                };
                if !list.is_empty() {
                    if *cursor >= list.len() {
                        *cursor = list.len() - 1;
                    }
                    if nav.up {
                        *cursor = (*cursor + list.len() - 1) % list.len();
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.down {
                        *cursor = (*cursor + 1) % list.len();
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.confirm && *tab < 2 {
                        let q = &list[*cursor];
                        if world.quests.active.len() >= 10 {
                            toast = Some((
                                if zh {
                                    "当前追踪任务已满 (10/10)，请先完成部分任务".into()
                                } else {
                                    "Quest log full (10/10) — complete active quests first".into()
                                },
                                2.2,
                            ));
                        } else if world.quests.accept_sidequest(&q.id) {
                            need_save = true;
                            play_click(&mut audio, vfs.as_ref());
                            let title = if zh { &q.title_zh } else { &q.title_en };
                            toast = Some((
                                if zh {
                                    format!("已接取支线：{title}")
                                } else {
                                    format!("Accepted Quest: {title}")
                                },
                                2.4,
                            ));
                        }
                    }
                }
                if nav.cancel || nav.pause {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::Playing);
                }
            }
            AppScreen::SharedStash { tab, cursor } => {
                if nav.tab_l || nav.left {
                    *tab = (*tab + 2) % 3;
                    *cursor = 0;
                    play_click(&mut audio, vfs.as_ref());
                }
                if nav.tab_r || nav.right {
                    *tab = (*tab + 1) % 3;
                    *cursor = 0;
                    play_click(&mut audio, vfs.as_ref());
                }
                let mut stash_dirty = false;
                if nav.delete {
                    let moved = if *tab < 2 {
                        stash.withdraw_gold(50, &mut world.profile.gold)
                    } else {
                        stash.deposit_gold(50, &mut world.profile.gold)
                    };
                    if moved > 0 {
                        stash_dirty = true;
                        play_click(&mut audio, vfs.as_ref());
                        toast = Some((
                            if *tab < 2 {
                                if zh {
                                    format!("取出 {moved}G")
                                } else {
                                    format!("Withdrew {moved}G")
                                }
                            } else if zh {
                                format!("存入 {moved}G")
                            } else {
                                format!("Deposited {moved}G")
                            },
                            1.6,
                        ));
                    }
                }
                let page_offset = if *tab == 1 { 40usize } else { 0usize };
                let count = if *tab == 0 {
                    stash.items.len().min(40)
                } else if *tab == 1 {
                    stash.items.len().saturating_sub(40).min(40)
                } else {
                    world.inventory.bag.len()
                };
                if count > 0 {
                    if *cursor >= count {
                        *cursor = count - 1;
                    }
                    if nav.up {
                        *cursor = (*cursor + count - 1) % count;
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.down {
                        *cursor = (*cursor + 1) % count;
                        play_click(&mut audio, vfs.as_ref());
                    }
                    if nav.confirm {
                        if *tab < 2 {
                            if world.inventory.bag.len() >= MAX_BAG_SLOTS {
                                toast = Some((
                                    if zh {
                                        "背包已满".into()
                                    } else {
                                        "Bag is full".into()
                                    },
                                    1.6,
                                ));
                            } else if let Some(raw) = stash.withdraw_item(page_offset + *cursor) {
                                let uid = world.inventory.alloc_uid();
                                if let Some(it) = ItemInstance::decode_compact(&raw, uid) {
                                    let nm = it.display_name(zh);
                                    world.inventory.add_to_bag(it);
                                    stash_dirty = true;
                                    play_click(&mut audio, vfs.as_ref());
                                    toast = Some((
                                        if zh {
                                            format!("取出：{nm}")
                                        } else {
                                            format!("Withdrew {nm}")
                                        },
                                        1.6,
                                    ));
                                } else {
                                    stash.deposit_item(raw);
                                }
                            }
                        } else if stash.items.len() >= SharedStash::MAX_ITEMS {
                            toast = Some((
                                if zh {
                                    "共享箱已满 (80/80)".into()
                                } else {
                                    "Shared stash is full (80/80)".into()
                                },
                                1.6,
                            ));
                        } else {
                            let it = world.inventory.bag.remove(*cursor);
                            let nm = it.display_name(zh);
                            stash.deposit_item(it.encode_compact());
                            stash_dirty = true;
                            play_click(&mut audio, vfs.as_ref());
                            toast = Some((
                                if zh {
                                    format!("存入：{nm}")
                                } else {
                                    format!("Stored {nm}")
                                },
                                1.6,
                            ));
                        }
                    }
                }
                if stash_dirty {
                    if let Some(ref sd) = save_dir {
                        let _ = stash.save(sd);
                    }
                }
                if nav.cancel || nav.pause {
                    play_click(&mut audio, vfs.as_ref());
                    next_screen = Some(AppScreen::Playing);
                }
            }
            AppScreen::Death {
                cursor,
                hardcore,
                revive_cost,
            } => {
                let n = if *hardcore { 1 } else { 3 };
                if nav.up {
                    *cursor = (*cursor + n - 1) % n;
                }
                if nav.down {
                    *cursor = (*cursor + 1) % n;
                }
                if nav.confirm {
                    play_click(&mut audio, vfs.as_ref());
                    if *hardcore || *cursor == 2 {
                        return_to_title = true;
                    } else if *cursor == 0 {
                        if let Some(p) = world.player_mut() {
                            p.hp = p.max_hp;
                            p.mp = p.max_mp;
                            p.state = EntityState::Idle;
                        }
                        let town = loader::TOWN_ACT1_LAYOUT.to_string();
                        tip_counter += 1;
                        next_screen = Some(AppScreen::Loading {
                            zone_title: loader::zone_display_name(&town, zh),
                            art_idx: loading_art_for(&town),
                            bgm: Some("music/Town.ogg".into()),
                            layout: town,
                            preserve_player: true,
                            pending_profile: None,
                            pending_save: None,
                            is_new_game: false,
                            frames_shown: 0,
                        });
                    } else {
                        let cost = (*revive_cost).min(world.profile.gold);
                        world.profile.gold -= cost;
                        if let Some(p) = world.player_mut() {
                            p.hp = p.max_hp;
                            p.mp = p.max_mp;
                            p.state = EntityState::Idle;
                            p.anim.play("Idle", true, 0.12);
                        }
                        need_save = true;
                        next_screen = Some(AppScreen::Playing);
                    }
                }
            }
        }

        if let Some(track) = pending_bgm_override {
            start_zone_bgm(
                &mut audio,
                vfs.as_ref(),
                &world,
                Some(&track),
                settings.music_volume,
                &mut current_bgm,
            );
        }

        if let Some(scale) = new_render_scale {
            if let (Some(rend), Some(dev)) = (renderer.as_mut(), gpu.as_mut()) {
                rend.set_render_scale(dev, scale);
            }
        }

        if toggle_language {
            let candidate = lang.toggle();
            let can_zh = has_zh_font_support(&args, vfs.as_ref());
            if candidate == Language::English || can_zh {
                lang = candidate;
                zh = lang == Language::SimplifiedChinese;
                settings.lang = lang.code().to_string();
                strings = match &vfs {
                    Some(v) if zh => StringTable::load(v, lang),
                    _ => StringTable::english(),
                };
                if let (Some(r), Some(g)) = (renderer.as_mut(), gpu.as_mut()) {
                    let fp = resolve_font_path(&args, vfs.as_ref(), &fcache, lang);
                    if let Err(e) = r.reload_font(g, fp) {
                        eprintln!("[font] reload failed: {e}");
                    }
                }
                if let (Some(v), Some(db)) = (vfs.as_ref(), item_db.as_mut()) {
                    loader::hydrate_world_sets(v, db, &mut world);
                    loader::recompute_world_stats(&mut world);
                }
                localize_world_profile(&mut world, &strings);
                if let Some(ref sd) = save_dir {
                    let _ = settings.save(sd);
                }
            }
        }

        if let (Some(prof), Some(ref v)) = (live_swap_profile, &vfs) {
            if world.showcase_mode {
                world.inventory = PlayerInventory::default();
                world.skills = SkillBook::default();
            }
            let (old_p, old_pet) = loader::spawn_or_replace_player_and_pet(
                v,
                pack.as_ref(),
                &mut world,
                &prof,
                None,
                None,
            );
            if let (Some(v), Some(db)) = (vfs.as_ref(), item_db.as_mut()) {
                loader::hydrate_world_sets(v, db, &mut world);
                loader::recompute_world_stats(&mut world);
            }
            localize_world_profile(&mut world, &strings);
            if let (Some(r), Some(g)) = (renderer.as_mut(), gpu.as_mut()) {
                if let Some(id) = old_p {
                    r.evict_entity(g, id);
                }
                if let Some(id) = old_pet {
                    r.evict_entity(g, id);
                }
            }
        }

        if need_save && !world.showcase_mode {
            let _ = save_current_slot(
                &world,
                save_dir.as_deref(),
                &mut settings,
                &stash,
                &mut slots,
            );
        }

        if return_to_title {
            toast = None;
            if let Some(ref v) = vfs {
                let mm = loader::mainmenu_layout_for_zone(&world.scene.source_path);
                let chosen = if v.exists(mm) {
                    mm
                } else {
                    loader::MAINMENU_LAYOUT
                };
                let prof = slots
                    .first()
                    .map(profile_from_save)
                    .unwrap_or_else(|| world.profile.clone());
                if let Err(e) = warp_to_layout(
                    chosen,
                    Some(BGM_TITLE),
                    false,
                    Some(&prof),
                    true,
                    &args,
                    vfs.as_ref(),
                    pack.as_ref(),
                    room_catalog.as_ref(),
                    None,
                    renderer.as_mut(),
                    gpu.as_mut(),
                    &mut audio,
                    settings.music_volume,
                    &mut current_bgm,
                    &strings,
                    &mut world,
                ) {
                    eprintln!("[title] reload failed: {e}");
                    world.showcase_mode = true;
                } else {
                    base_showcase_yaw = world.camera.yaw;
                }
            } else {
                world.showcase_mode = true;
            }
            next_screen = Some(AppScreen::MainMenu { cursor: 0 });
        }

        if execute_loading {
            if let AppScreen::Loading {
                layout,
                bgm,
                preserve_player,
                pending_profile,
                pending_save,
                is_new_game,
                ..
            } = std::mem::replace(&mut screen, AppScreen::Playing)
            {
                let active_map_to_apply = pending_map_modifier.take();
                if vfs.is_some() {
                    if let Err(e) = warp_to_layout(
                        &layout,
                        bgm.as_deref(),
                        preserve_player,
                        pending_profile.as_deref(),
                        false,
                        &args,
                        vfs.as_ref(),
                        pack.as_ref(),
                        room_catalog.as_ref(),
                        scene_cache_dir.as_deref(),
                        renderer.as_mut(),
                        gpu.as_mut(),
                        &mut audio,
                        settings.music_volume,
                        &mut current_bgm,
                        &strings,
                        &mut world,
                    ) {
                        eprintln!("[load] failed '{layout}': {e}");
                        toast = Some((
                            if zh {
                                "加载区域失败".into()
                            } else {
                                "Zone load failed".into()
                            },
                            2.4,
                        ));
                    } else if let Some(map_mod) = active_map_to_apply {
                        let summary = if zh {
                            format!(
                                "{} (Lv.{}) · {}",
                                map_mod.title_zh, map_mod.level, map_mod.summary_zh
                            )
                        } else {
                            format!(
                                "{} (Lv.{}) · {}",
                                map_mod.title_en, map_mod.level, map_mod.summary_en
                            )
                        };
                        let prof_snap = world.profile.clone();
                        loader::apply_mapworks_modifier(&mut world, &prof_snap, map_mod);
                        toast = Some((summary, 3.6));
                    }
                } else {
                    world.showcase_mode = false;
                    if let Some(prof) = pending_profile {
                        world.profile = *prof;
                        if let (Some(v), Some(db)) = (vfs.as_ref(), item_db.as_mut()) {
                            loader::hydrate_world_sets(v, db, &mut world);
                            loader::recompute_world_stats(&mut world);
                        }
                        localize_world_profile(&mut world, &strings);
                    }
                }
                if let (Some(v), Some(db)) = (vfs.as_ref(), item_db.as_mut()) {
                    loader::hydrate_world_sets(v, db, &mut world);
                    loader::hydrate_all_dat_quests(v, db, &mut world);
                }
                loader::attach_multifloor_portal(&mut world, &dungeon_atlas);
                if let Some(sd) = pending_save {
                    apply_save_to_world(&mut world, &sd, &strings, vfs.as_ref(), pack.as_ref());
                    toast = Some((
                        if zh {
                            format!("已读取 {}", sd.name)
                        } else {
                            format!("Loaded {}", sd.name)
                        },
                        2.2,
                    ));
                } else if is_new_game {
                    world.quests.ensure_starter_quest();
                    if layout.to_ascii_lowercase().contains("pass1") {
                        world.quests.trigger_tutorial(TUT_MOVE);
                    }
                    let _ = save_current_slot(
                        &world,
                        save_dir.as_deref(),
                        &mut settings,
                        &stash,
                        &mut slots,
                    );
                    toast = Some((
                        if zh {
                            format!("欢迎踏上旅途，{}！", world.profile.name)
                        } else {
                            format!("Welcome, {}!", world.profile.name)
                        },
                        2.6,
                    ));
                } else {
                    let lower = layout.to_ascii_lowercase();
                    if lower.contains("pass1") {
                        world.quests.trigger_tutorial(TUT_MOVE);
                    }
                    if loader::zone_is_town(&lower) {
                        if lower.contains("act1_town") {
                            advance_quest(&mut world, "enter_town", 1, zh, &mut toast);
                        } else if lower.contains("act2_town") {
                            advance_quest(&mut world, "visit_act2_town", 1, zh, &mut toast);
                        } else if lower.contains("act3_town") {
                            advance_quest(&mut world, "visit_act3_town", 1, zh, &mut toast);
                        } else if lower.contains("act4_town") {
                            advance_quest(&mut world, "visit_act4_town", 1, zh, &mut toast);
                        }
                        // Spawn a glowing bidirectional return portal beside town spawn if the
                        // hero arrived from a field/dungeon Town Portal.
                        if let Some((ref ret_layout, ret_pos)) = world.town_portal_return.clone() {
                            if let Some(ppos) = world.player().map(|p| p.transform.position) {
                                let px = ppos.x - 1.8;
                                let pz = ppos.z + 1.8;
                                let gy = world.collision.sample_ground_y_near(px, pz, ppos.y);
                                world.town_portal = Some(TownPortal {
                                    pos: Vec3::new(px, gy, pz),
                                    dest_layout: ret_layout.clone(),
                                    dest_pos: Some(ret_pos),
                                    label_en: format!(
                                        "Return: {}",
                                        loader::zone_display_name(ret_layout, false)
                                    ),
                                    label_zh: format!(
                                        "返回：{}",
                                        loader::zone_display_name(ret_layout, true)
                                    ),
                                });
                            }
                        }
                    } else if lower.contains("pass2") {
                        advance_quest(&mut world, "visit_pass2", 1, zh, &mut toast);
                    } else if lower.contains("defiledcrypt") {
                        advance_quest(&mut world, "visit_crypt", 1, zh, &mut toast);
                    } else if lower.contains("frosted") {
                        advance_quest(&mut world, "visit_frosted", 1, zh, &mut toast);
                    } else if lower.contains("phasebeast") || lower.contains("phase_beast") {
                        advance_quest(&mut world, "visit_phase_beast", 1, zh, &mut toast);
                    } else if lower.contains("tarroch") {
                        advance_quest(&mut world, "visit_tarroch", 1, zh, &mut toast);
                    } else if lower.contains("pass3") || lower.contains("crow") {
                        advance_quest(&mut world, "visit_pass3", 1, zh, &mut toast);
                    } else if lower.contains("esthshrine") || lower.contains("wellspring") {
                        advance_quest(&mut world, "visit_wellspring", 1, zh, &mut toast);
                    } else if lower.contains("ossean") {
                        advance_quest(&mut world, "visit_ossean", 1, zh, &mut toast);
                    } else if lower.contains("manticore") {
                        advance_quest(&mut world, "visit_manticore", 1, zh, &mut toast);
                    } else if lower.contains("salt_barren") {
                        advance_quest(&mut world, "visit_salt_barrens", 1, zh, &mut toast);
                    } else if lower.contains("genie") {
                        advance_quest(&mut world, "visit_luminous", 1, zh, &mut toast);
                    } else if lower.contains("vaultofsouls") {
                        advance_quest(&mut world, "visit_vault_souls", 1, zh, &mut toast);
                    } else if lower.contains("blightbog") {
                        advance_quest(&mut world, "visit_blightbogs", 1, zh, &mut toast);
                    } else if lower.contains("scrapworks") {
                        advance_quest(&mut world, "visit_scrapworks", 1, zh, &mut toast);
                    } else if lower.contains("sundered") {
                        advance_quest(&mut world, "visit_battlefield", 1, zh, &mut toast);
                    } else if lower.contains("warforge") {
                        advance_quest(&mut world, "visit_warforge", 1, zh, &mut toast);
                    } else if lower.contains("alchemist") {
                        advance_quest(&mut world, "visit_alchemist", 1, zh, &mut toast);
                    } else if lower.contains("finalboss") {
                        advance_quest(&mut world, "visit_final_boss", 1, zh, &mut toast);
                    } else if lower.contains("clockwork") {
                        advance_quest(&mut world, "visit_clockwork", 1, zh, &mut toast);
                    }
                    if let Some(ret_pos) = pending_portal_dest_pos.take() {
                        let gy = world
                            .collision
                            .sample_ground_y_near(ret_pos.x, ret_pos.z, ret_pos.y);
                        let snapped = Vec3::new(ret_pos.x, gy, ret_pos.z);
                        if let Some(p) = world.player_mut() {
                            p.transform.position = snapped;
                        }
                        if let Some(pid) = world.pet_id {
                            let pg = world.collision.sample_ground_y_near(
                                snapped.x + 1.2,
                                snapped.z + 1.2,
                                snapped.y,
                            );
                            if let Some(pet) = world.entities.iter_mut().find(|e| e.id == pid) {
                                pet.transform.position =
                                    Vec3::new(snapped.x + 1.2, pg, snapped.z + 1.2);
                            }
                        }
                        world.camera.target = snapped + Vec3::new(0.0, 1.0, 0.0);
                        world.town_portal = None;
                        world.town_portal_return = None;
                    }
                    if preserve_player {
                        let _ = save_current_slot(
                            &world,
                            save_dir.as_deref(),
                            &mut settings,
                            &stash,
                            &mut slots,
                        );
                    }
                    let zname = loader::zone_display_name(&layout, zh);
                    let act_num = loader::act_for_zone(&layout);
                    let act_banner = if act_num == 2 && lower.contains("act2_town") {
                        Some(if zh {
                            "第二幕 · 魔力荒原：抵达泽拉菲什，追寻曼提柯尔与灯神之谜！"
                        } else {
                            "Act II · Mana Wastes: Welcome to Zeryphesh — hunt the Manticore & Djinni!"
                        })
                    } else if act_num == 3 && lower.contains("act3_town") {
                        Some(if zh {
                            "第三幕 · 格伦海姆：集结帝国营地，穿越疫病沼泽与战争熔炉！"
                        } else {
                            "Act III · Grunnheim: Rally at Imperial Camp and storm the Warforge!"
                        })
                    } else if act_num == 4 && lower.contains("act4_town") {
                        Some(if zh {
                            "第四幕 · 发条核心：自矿井营地深入发条核心，终结冥王奥达克！"
                        } else {
                            "Act IV · Clockwork Core: Descend into the Core to face the Netherlord!"
                        })
                    } else {
                        None
                    };
                    toast = Some((
                        if let Some(banner) = act_banner {
                            banner.to_string()
                        } else if zh {
                            format!("进入 {zname}")
                        } else {
                            format!("Entered {zname}")
                        },
                        if act_banner.is_some() { 3.6 } else { 2.2 },
                    ));
                }
                if let (Some(ref mut rep), Some(p)) = (&mut replay, world.player()) {
                    rep.reset_walk_tracking(p.transform.position.to_array());
                }
                screen = AppScreen::Playing;
            }
        } else if let Some(ns) = next_screen {
            screen = ns;
        }

        if quit {
            break;
        }

        let events = match &screen {
            AppScreen::Playing => {
                world.profile.playtime_secs += dt;
                world.step(dt, &sim_in)
            }
            AppScreen::BootSplash { .. }
            | AppScreen::MainMenu { .. }
            | AppScreen::CharCreate { .. }
            | AppScreen::LoadGame { .. } => {
                if world.showcase_mode && world.scene.camera_pos.is_some() {
                    world.camera.yaw = base_showcase_yaw + (world.time * 0.25).sin() * 0.025;
                } else {
                    world.camera.yaw += dt * 0.14;
                }
                world.step(dt, &SimInput::default())
            }
            AppScreen::NpcDialog { .. } => world.step(dt, &SimInput::default()),
            AppScreen::IntroCutscene { .. }
            | AppScreen::Loading { .. }
            | AppScreen::Options { .. }
            | AppScreen::Paused { .. }
            | AppScreen::Inventory { .. }
            | AppScreen::SkillTree { .. }
            | AppScreen::Shop { .. }
            | AppScreen::Enchant { .. }
            | AppScreen::Gamble { .. }
            | AppScreen::Transmute { .. }
            | AppScreen::GemDissolver { .. }
            | AppScreen::QuestBoard { .. }
            | AppScreen::Respec { .. }
            | AppScreen::Mapworks { .. }
            | AppScreen::SharedStash { .. }
            | AppScreen::ZoneSelect { .. }
            | AppScreen::Death { .. } => Vec::new(),
        };

        let listener = world
            .player()
            .map(|p| p.transform.position)
            .unwrap_or(world.camera.target);
        let mut play_bank_sfx =
            |audio: &mut AudioEngine, name: &str, fallback: &str, gain: f32, pos: Option<Vec3>| {
                let Some(ref v) = vfs else { return };
                sfx_seq = sfx_seq.wrapping_add(1);
                let (path, bvol, rad) = sound_bank
                    .pick(name, sfx_seq)
                    .unwrap_or((fallback, 1.0, 22.0));
                let g = gain * bvol * sfx_vol;
                if let Some(wp) = pos {
                    audio.play_sfx_3d(v, path, g, wp.distance(listener), rad);
                } else {
                    audio.play_sfx_vfs(v, path, g);
                }
            };
        let mut pending_warp: Option<String> = None;
        let mut quest_autosave = false;
        let mut player_died_now = false;
        for ev in events {
            match ev {
                SimEvent::AttackSwing { attacker } => {
                    let wp = world.entities.iter().find(|e| e.id == attacker).map(|e| {
                        (
                            e.transform.position,
                            e.facing_yaw,
                            e.id == world.player_id.unwrap_or(u32::MAX),
                        )
                    });
                    play_bank_sfx(&mut audio, "SwordSwing", SFX_SWING, 0.90, wp.map(|x| x.0));
                    if let Some((ppos, yaw, true)) = wp {
                        let hit_center = ppos + Vec3::new(yaw.sin() * 1.4, 0.0, yaw.cos() * 1.4);
                        let broken = world.logic.hit_destructibles(hit_center, 1.8);
                        for (bid, _lbl, bpos, btier) in broken {
                            let g = 8 + (btier as u32) * 10 + world.profile.level * 3;
                            world.profile.gold += g;
                            world.particles.spawn_burst(
                                bpos + Vec3::new(0.0, 0.7, 0.0),
                                12,
                                [0.85, 0.62, 0.30, 1.0],
                                3.8,
                            );
                            world.push_floating_text(
                                bpos + Vec3::new(0.0, 1.3, 0.0),
                                if zh {
                                    format!("+{g} 金币")
                                } else {
                                    format!("+{g} Gold")
                                },
                                [1.0, 0.88, 0.32, 1.0],
                            );
                            if (bid ^ world.profile.world_seed) % 4 == 0 {
                                world.profile.potions_hp += 1;
                            }
                            play_bank_sfx(&mut audio, "WoodBreak", SFX_CHEST, 0.7, Some(bpos));
                        }
                    }
                }
                SimEvent::EntityHit { target, .. } => {
                    let wp = world
                        .entities
                        .iter()
                        .find(|e| e.id == target)
                        .map(|e| e.transform.position);
                    play_bank_sfx(&mut audio, "MetalFlesh", SFX_HIT, 0.95, wp);
                }
                SimEvent::EntityDied { entity, .. } => {
                    let info = world
                        .entities
                        .iter()
                        .find(|e| e.id == entity)
                        .map(|e| (e.transform.position, e.tier));
                    let wp = info.map(|(p, _)| p);
                    let tier = info.map(|(_, t)| t).unwrap_or(MonsterTier::Normal);
                    play_bank_sfx(&mut audio, "GoblinDeath", SFX_DEATH, 1.0, wp);
                    let map_ref = world.active_map.clone();
                    let zone_lvl = map_ref.as_ref().map(|m| m.level).unwrap_or_else(|| {
                        loader::zone_recommended_level(
                            &world.scene.source_path,
                            world.profile.ng_plus,
                        )
                    });
                    let xp_mult = map_ref.as_ref().map(|m| m.xp_mult).unwrap_or(1.0);
                    let gold_mult = map_ref.as_ref().map(|m| m.gold_mult).unwrap_or(1.0);
                    let mf_bonus = map_ref.as_ref().map(|m| m.mf_bonus).unwrap_or(0);
                    let base_xp = match tier {
                        MonsterTier::Normal => 32,
                        MonsterTier::Champion => 88,
                        MonsterTier::Boss => 260,
                    };
                    let raw_xp = base_xp
                        + zone_lvl
                            * match tier {
                                MonsterTier::Normal => 6,
                                MonsterTier::Champion => 16,
                                MonsterTier::Boss => 45,
                            };
                    let xp_gain = ((raw_xp as f32) * xp_mult).round().max(1.0) as u32;
                    apply_xp_and_level_up(&mut world, xp_gain, zh);
                    if let Some(pos) = wp {
                        let seed = world.profile.world_seed
                            ^ loot_seq.wrapping_mul(0x9e37_79b9_7f4a_7c15)
                            ^ (entity as u64);
                        loot_seq = loot_seq.wrapping_add(1);
                        let tier_gold = match tier {
                            MonsterTier::Normal => 1.0,
                            MonsterTier::Champion => 2.5,
                            MonsterTier::Boss => 6.0,
                        };
                        let gold_amt = (10
                            + zone_lvl.max(world.profile.level) * 5
                            + (seed % 11) as u32) as f32
                            * tier_gold
                            * gold_mult
                            * (1.0 + world.effective_gold_find() * 0.01);
                        world.spawn_ground_loot(
                            pos + Vec3::new(-0.35, 0.0, 0.15),
                            None,
                            gold_amt.round() as u32,
                        );
                        let drops = match tier {
                            MonsterTier::Boss => 3,
                            MonsterTier::Champion => 1,
                            MonsterTier::Normal => usize::from((seed & 0xFF) < 150),
                        };
                        let boost = world.profile.difficulty as u32 * 18
                            + mf_bonus
                            + match tier {
                                MonsterTier::Normal => 0,
                                MonsterTier::Champion => 50,
                                MonsterTier::Boss => 180,
                            };
                        let loot_lv = zone_lvl.max(world.profile.level)
                            + u32::from(tier != MonsterTier::Normal);
                        for di in 0..drops {
                            let dseed = seed ^ (di as u64).wrapping_mul(0x2545_f491_4f6c_dd1d);
                            let tag = pick_loot_slot_tag(dseed ^ 0x55aa);
                            let tpl = match (&mut item_db, &vfs) {
                                (Some(db), Some(v)) => db.pick_slot(v, tag, dseed),
                                _ => None,
                            };
                            let mut item =
                                roll_loot_item(loot_lv, dseed ^ 0xa5a5, boost, tag, tpl.as_ref());
                            // Guarantee dramatic Rare + Unique boss loot pillars!
                            if tier == MonsterTier::Boss {
                                if di == 0
                                    && matches!(
                                        item.rarity,
                                        openrunic_world::items::Rarity::Normal
                                            | openrunic_world::items::Rarity::Magic
                                    )
                                {
                                    item.rarity = openrunic_world::items::Rarity::Unique;
                                } else if di == 1
                                    && item.rarity == openrunic_world::items::Rarity::Normal
                                {
                                    item.rarity = openrunic_world::items::Rarity::Rare;
                                }
                            }
                            let col = item.rarity.color();
                            item.uid = world.inventory.alloc_uid();
                            let off =
                                Vec3::new(0.45 + di as f32 * 0.55, 0.0, -0.25 + di as f32 * 0.35);
                            world.spawn_ground_loot(pos + off, Some(item), 0);
                            world.particles.spawn_burst(
                                pos + off + Vec3::new(0.0, 0.5, 0.0),
                                12,
                                col,
                                3.6,
                            );
                        }
                    }
                    if tier == MonsterTier::Boss {
                        let zone_lc = world.scene.source_path.to_ascii_lowercase();
                        let obj = if zone_lc.contains("finalboss") {
                            "defeat_netherlord"
                        } else if zone_lc.contains("alchemist") {
                            "defeat_alchemist"
                        } else if zone_lc.contains("warforge") {
                            "defeat_warforge"
                        } else if zone_lc.contains("vaultofsouls") {
                            "defeat_artificer"
                        } else if zone_lc.contains("genie") {
                            "defeat_djinni"
                        } else if zone_lc.contains("manticore") {
                            "defeat_manticore"
                        } else if zone_lc.contains("esthshrine") || zone_lc.contains("wellspring") {
                            "defeat_guardian"
                        } else {
                            "defeat_boss"
                        };
                        if advance_quest(&mut world, obj, 1, zh, &mut toast) {
                            quest_autosave = true;
                        }
                        if obj == "defeat_netherlord" {
                            toast = Some((
                                if zh {
                                    "恭喜通关主线！已解锁【地图工坊】与【二周目 NG+】！"
                                } else {
                                    "Campaign Complete! Mapworks & New Game+ unlocked!"
                                }
                                .to_string(),
                                4.5,
                            ));
                        }
                    }
                    if tier == MonsterTier::Champion
                        && advance_quest(&mut world, "slay_champion", 1, zh, &mut toast)
                    {
                        quest_autosave = true;
                    }
                    if advance_quest(&mut world, "slay_foes", 1, zh, &mut toast) {
                        quest_autosave = true;
                    }
                    world.quests.trigger_tutorial(TUT_MENU);
                }
                SimEvent::PickupLoot { id } => {
                    if let Some(idx) = world.ground_loot.iter().position(|g| g.id == id) {
                        let full = world.ground_loot[idx].item.is_some()
                            && world.inventory.bag.len() >= MAX_BAG_SLOTS;
                        if full {
                            let pos = world.ground_loot[idx].pos;
                            world.push_floating_text(
                                pos + Vec3::new(0.0, 1.3, 0.0),
                                if zh { "背包已满" } else { "Bag full!" },
                                [1.0, 0.42, 0.36, 1.0],
                            );
                        } else {
                            let gl = world.ground_loot.remove(idx);
                            if let Some(item) = gl.item {
                                let name = item.display_name(zh);
                                let col = item.rarity.color();
                                world.inventory.add_to_bag(item);
                                world.push_floating_text(
                                    gl.pos + Vec3::new(0.0, 1.3, 0.0),
                                    format!("+{name}"),
                                    col,
                                );
                                play_click(&mut audio, vfs.as_ref());
                            } else if gl.gold > 0 {
                                world.profile.gold += gl.gold;
                                world.push_floating_text(
                                    gl.pos + Vec3::new(0.0, 1.3, 0.0),
                                    if zh {
                                        format!("+{} 金币", gl.gold)
                                    } else {
                                        format!("+{} Gold", gl.gold)
                                    },
                                    [1.0, 0.86, 0.28, 1.0],
                                );
                                play_click(&mut audio, vfs.as_ref());
                            }
                        }
                    }
                }
                SimEvent::SkillCast {
                    skill_id,
                    rank,
                    pos,
                    ..
                } => {
                    let sfx_name = match world.skills.get_def(&skill_id).map(|d| d.element) {
                        Some(openrunic_world::Element::Fire) => "Fireball",
                        Some(openrunic_world::Element::Ice) => "IceCast",
                        Some(openrunic_world::Element::Electric) => "Lightning",
                        Some(openrunic_world::Element::Poison) => "PoisonCast",
                        _ => "SwordSwing",
                    };
                    play_bank_sfx(&mut audio, sfx_name, SFX_SWING, 1.0, Some(pos));
                    if let Some(ref v) = vfs {
                        loader::spawn_skill_vfx(v, &mut world, &skill_id, pos);
                        if matches!(
                            skill_id.as_str(),
                            "healbot"
                                | "repairbot"
                                | "spidermines"
                                | "gunbot"
                                | "sledgebot"
                                | "wolfshade"
                                | "astralally"
                                | "shadowbrute"
                                | "spell:skeleton"
                                | "skeleton"
                        ) {
                            loader::spawn_player_summon(
                                v,
                                pack.as_ref(),
                                &mut world,
                                &skill_id,
                                rank,
                                pos,
                            );
                        }
                    }
                }
                SimEvent::PlayerDied => {
                    player_died_now = true;
                }
                SimEvent::PetTransformExpired { pet_id } => {
                    if let (Some(r), Some(g)) = (renderer.as_mut(), gpu.as_mut()) {
                        r.evict_entity(g, pet_id);
                    }
                    toast = Some((
                        if zh {
                            format!(
                                "{} 的鱼获变形效果已结束，恢复原本形态",
                                world.profile.pet_name
                            )
                        } else {
                            format!("{} returned to its normal form", world.profile.pet_name)
                        },
                        2.4,
                    ));
                }
                SimEvent::PetReturned => {
                    let gold = world.pet_sell_gold;
                    let cnt = world.pet_sell_count;
                    world.pet_sell_gold = 0;
                    world.pet_sell_count = 0;
                    if gold > 0 {
                        world.profile.gold += gold;
                        if let Some(p) = world.player() {
                            let pos = p.transform.position + Vec3::new(0.0, 2.2, 0.0);
                            world.push_floating_text(
                                pos,
                                format!("+{gold}G"),
                                [1.0, 0.86, 0.28, 1.0],
                            );
                        }
                        toast = Some((
                            if zh {
                                format!(
                                    "{} 归来！售出 {cnt} 件装备获得 +{gold}G",
                                    world.profile.pet_name
                                )
                            } else {
                                format!(
                                    "{} returned! Sold {cnt} item(s) for +{gold}G",
                                    world.profile.pet_name
                                )
                            },
                            3.0,
                        ));
                    } else {
                        toast = Some((
                            if zh {
                                format!("{} 已从城镇归来", world.profile.pet_name)
                            } else {
                                format!("{} returned from town", world.profile.pet_name)
                            },
                            2.5,
                        ));
                    }
                }
                SimEvent::BossEnraged { name, .. } => {
                    play_bank_sfx(&mut audio, "GoblinDeath", SFX_SWING, 1.0, None);
                    toast = Some((
                        if zh {
                            format!("{name} 进入狂暴阶段！")
                        } else {
                            format!("{name} is ENRAGED!")
                        },
                        2.8,
                    ));
                }
                SimEvent::BossSummonAdds { pos, count } => {
                    if let Some(ref v) = vfs {
                        let prof = world.profile.clone();
                        loader::spawn_boss_adds(v, pack.as_ref(), &mut world, pos, count, &prof);
                    }
                }
                SimEvent::UseTownPortal => {
                    if let Some(tp) = world.town_portal.clone() {
                        if tp.dest_pos.is_none() {
                            if let Some(ppos) = world.player().map(|p| p.transform.position) {
                                world.town_portal_return =
                                    Some((world.scene.source_path.clone(), ppos));
                                world.town_portal_map = world.active_map.clone();
                            }
                        } else if let Some(saved_map) = world.town_portal_map.take() {
                            pending_map_modifier = Some(saved_map);
                        }
                        pending_portal_dest_pos = tp.dest_pos;
                        pending_warp = Some(tp.dest_layout);
                    }
                }
                SimEvent::PotionUsed { is_hp } => {
                    if let Some(p) = world.player() {
                        let pos = p.transform.position + Vec3::new(0.0, 2.0, 0.0);
                        let (txt, col) = if is_hp {
                            (if zh { "+生命" } else { "+HP" }, [0.98, 0.36, 0.36, 1.0])
                        } else {
                            (if zh { "+法力" } else { "+MP" }, [0.36, 0.68, 1.0, 1.0])
                        };
                        world.push_floating_text(pos, txt, col);
                    }
                    play_click(&mut audio, vfs.as_ref());
                }
                SimEvent::InteractNpc { name, .. } => {
                    play_click(&mut audio, vfs.as_ref());
                    let lower = name.to_ascii_lowercase();
                    if lower.contains("bounty") || lower.contains("vale") {
                        let act = loader::act_for_zone(&world.scene.source_path);
                        let qid = match act {
                            1 => {
                                if !world
                                    .quests
                                    .completed
                                    .iter()
                                    .any(|c| c == "q_bounty_sturmbeorn")
                                {
                                    "q_bounty_sturmbeorn"
                                } else {
                                    "q_bounty_crypt"
                                }
                            }
                            2 => "q_bounty_desert",
                            _ => "q_bounty_bogs",
                        };
                        if world.quests.accept_sidequest(qid) {
                            quest_autosave = true;
                            toast = Some((
                                if zh {
                                    "已接取城镇悬赏支线任务！"
                                } else {
                                    "Accepted Town Bounty Sidequest!"
                                }
                                .to_string(),
                                2.4,
                            ));
                        }
                    }
                    if lower.contains("guard") || lower.contains("vanquisher") {
                        if advance_quest(&mut world, "talk_guard", 1, zh, &mut toast) {
                            quest_autosave = true;
                        }
                    } else if (lower.contains("regent") || lower.contains("eldrayn"))
                        && advance_quest(&mut world, "talk_regent", 1, zh, &mut toast)
                    {
                        quest_autosave = true;
                    }
                    let in_town = loader::zone_is_town(&world.scene.source_path);
                    let body = if !zh && (lower.contains("regent") || lower.contains("eldrayn")) {
                        world
                            .quests
                            .dat_dialogs
                            .get("q_defeat_boss")
                            .or_else(|| world.quests.dat_dialogs.get("q_grand_regent"))
                            .map(|s| s.lines().next().unwrap_or(s).to_string())
                            .unwrap_or_else(|| npc_greeting(&name, false))
                    } else {
                        npc_greeting(&name, zh)
                    };
                    let speaker = strings.tr_or_self(&name);
                    let options = build_dialog_options(&name, in_town, zh);
                    screen = AppScreen::NpcDialog {
                        speaker,
                        body,
                        options,
                        cursor: 0,
                    };
                }
                SimEvent::InteractProp {
                    id, action, target, ..
                } => {
                    world.logic.emit_event(id, "Activated");
                    if (action.eq_ignore_ascii_case("LeaveArea")
                        || action.eq_ignore_ascii_case("PhasePortal"))
                        && !target.is_empty()
                    {
                        pending_warp = Some(target);
                    } else if action.eq_ignore_ascii_case("PullLever") {
                        if let Some(it) = world.scene.interactables.iter_mut().find(|x| x.id == id)
                        {
                            it.used = true;
                        }
                        let unlocked = world.logic.activate_lever(id);
                        for (did, cid) in &unlocked {
                            world.collision.set_dynamic_enabled(*cid, false);
                            let mut gate_pos = None;
                            for e in &mut world.entities {
                                if e.layout_guid == *did {
                                    e.hidden = true;
                                    gate_pos = Some(e.transform.position);
                                }
                            }
                            if let Some(gp) = gate_pos {
                                world.particles.spawn_burst(
                                    gp + Vec3::new(0.0, 1.2, 0.0),
                                    24,
                                    [1.0, 0.86, 0.30, 1.0],
                                    5.4,
                                );
                            }
                        }
                        if let Some(ppos) = world.player().map(|p| p.transform.position) {
                            world.particles.spawn_burst(
                                ppos + Vec3::new(0.0, 1.0, 0.0),
                                22,
                                [1.0, 0.84, 0.28, 1.0],
                                5.0,
                            );
                        }
                        play_click(&mut audio, vfs.as_ref());
                        toast = Some((
                            if zh {
                                "机关已拉动！地牢密室大门已开启！".into()
                            } else {
                                "Lever pulled! Dungeon vault gate unlocked!".into()
                            },
                            2.5,
                        ));
                    } else if action.eq_ignore_ascii_case("Fish") {
                        let seed = world.profile.world_seed
                            ^ loot_seq.wrapping_mul(0x9e37_79b9_7f4a_7c15)
                            ^ (world.time.to_bits() as u64);
                        loot_seq = loot_seq.wrapping_add(1);
                        let uid = world.inventory.alloc_uid();
                        let caught = if seed.is_multiple_of(4) {
                            openrunic_world::roll_spell_scroll(seed >> 3, uid)
                        } else if let (Some(v), Some(db)) = (vfs.as_ref(), item_db.as_mut()) {
                            loader::roll_caught_fish(v, db, seed, uid)
                        } else {
                            openrunic_world::roll_caught_fish(seed, uid)
                        };
                        let cname = caught.display_name(zh);
                        let added = world.inventory.add_to_bag(caught);
                        if let Some(ppos) = world.player().map(|p| p.transform.position) {
                            world.particles.spawn_burst(
                                ppos + Vec3::new(0.0, 0.8, 0.0),
                                16,
                                [0.35, 0.78, 1.0, 0.95],
                                3.4,
                            );
                        }
                        toast = Some((
                            if added {
                                if zh {
                                    format!("垂钓收获：【{cname}】！（在背包按 A 喂给宠物或学习）")
                                } else {
                                    format!("Caught {cname}! (Use in Bag to feed Pet or learn)")
                                }
                            } else if zh {
                                "行囊已满，鱼获滑脱了！".into()
                            } else {
                                "Bag full — the catch slipped away!".into()
                            },
                            2.8,
                        ));
                        play_click(&mut audio, vfs.as_ref());
                    } else if let Some(it) =
                        world.scene.interactables.iter_mut().find(|x| x.id == id)
                    {
                        if !it.used {
                            it.used = true;
                            let base_pos = it.position;
                            let pos = base_pos + Vec3::new(0.0, 1.6, 0.0);
                            let gold_amt = 18 + world.profile.level * 6;
                            world.profile.gold += gold_amt;
                            if !world.profile.opened_props.contains(&id) {
                                world.profile.opened_props.push(id);
                                if advance_quest(&mut world, "open_chest", 1, zh, &mut toast) {
                                    quest_autosave = true;
                                }
                            }
                            let txt = if zh {
                                format!("+{gold_amt} 金币")
                            } else {
                                format!("+{gold_amt} Gold")
                            };
                            world.push_floating_text(pos, txt, [1.0, 0.86, 0.28, 1.0]);
                            let seed = world.profile.world_seed
                                ^ id
                                ^ loot_seq.wrapping_mul(0x517c_c1b7_2722_0a95);
                            loot_seq = loot_seq.wrapping_add(1);
                            let tag = pick_loot_slot_tag(seed);
                            let tpl = match (&mut item_db, &vfs) {
                                (Some(db), Some(v)) => db.pick_slot(v, tag, seed),
                                _ => None,
                            };
                            let mut item = roll_loot_item(
                                world.profile.level,
                                seed ^ 0x1337,
                                55 + world.profile.difficulty as u32 * 20,
                                tag,
                                tpl.as_ref(),
                            );
                            let col = item.rarity.color();
                            item.uid = world.inventory.alloc_uid();
                            world.spawn_ground_loot(
                                base_pos + Vec3::new(0.0, 0.0, 0.9),
                                Some(item),
                                0,
                            );
                            world.particles.spawn_burst(
                                base_pos + Vec3::new(0.0, 0.7, 0.9),
                                14,
                                col,
                                3.6,
                            );
                            if let Some(ref v) = vfs {
                                audio.play_sfx_vfs(v, SFX_CHEST, 0.75 * sfx_vol);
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
        // Step environmental dungeon traps during active play.
        if matches!(screen, AppScreen::Playing) {
            if let Some(ppos) = world.player().map(|p| p.transform.position) {
                let trap_hits = world.logic.step_traps(dt, ppos);
                for (tname, tpos, tdmg, telem) in trap_hits {
                    let tcol = match telem {
                        1 => [1.0, 0.45, 0.15, 1.0],
                        4 => [0.35, 0.95, 0.35, 1.0],
                        _ => [0.95, 0.35, 0.30, 1.0],
                    };
                    let mut died = false;
                    let armor_red = world.derived.armor * 0.2;
                    let mut hit_lbl: Option<String> = None;
                    if let Some(p) = world.player_mut() {
                        if p.is_alive() && !p.invulnerable {
                            let actual = (tdmg - armor_red).max(2.0);
                            p.hp = (p.hp - actual).max(0.0);
                            if p.hp <= 0.0 {
                                p.state = EntityState::Dead;
                                died = true;
                            }
                            hit_lbl = Some(format!("-{} ({tname})", actual.round() as i32));
                        }
                    }
                    if let Some(lbl) = hit_lbl {
                        world.push_floating_text(ppos + Vec3::new(0.0, 2.0, 0.0), lbl, tcol);
                    }
                    world
                        .particles
                        .spawn_burst(tpos + Vec3::new(0.0, 0.6, 0.0), 10, tcol, 3.2);
                    if died {
                        player_died_now = true;
                    }
                }
                // Tick Logic VM Wave Rooms and timed Survival trials independently of rendering
                // so `--headless-sim` simulates identical encounters!
                let living_hostiles = world
                    .entities
                    .iter()
                    .filter(|e| {
                        e.kind == EntityKind::Monster
                            && e.faction == Faction::Hostile
                            && e.is_alive()
                    })
                    .count();
                let (wave_spawns, door_updates) =
                    world.logic.step_wave_rooms(ppos, living_hostiles);
                for (cid, locked) in door_updates {
                    world.collision.set_dynamic_enabled(cid, locked);
                    for e in &mut world.entities {
                        if e.layout_guid == cid {
                            e.hidden = !locked;
                        }
                    }
                }
                if !wave_spawns.is_empty() {
                    if let Some(ref v) = vfs {
                        let prof = world.profile.clone();
                        for (wpos, cnt) in wave_spawns {
                            loader::spawn_boss_adds(v, pack.as_ref(), &mut world, wpos, cnt, &prof);
                        }
                    }
                    toast = Some((
                        if zh {
                            "竞技场新一波敌人已涌现！".into()
                        } else {
                            "Arena Wave incoming!".into()
                        },
                        2.2,
                    ));
                }
                if world.logic.step_survival(dt) {
                    let bonus_xp = 350 + world.profile.level * 45;
                    let bonus_gold = 400 + world.profile.level * 50;
                    world.profile.gold += bonus_gold;
                    apply_xp_and_level_up(&mut world, bonus_xp, zh);
                    toast = Some((
                        if zh {
                            format!("生存试炼完成！奖励 +{bonus_xp} XP · +{bonus_gold}G")
                        } else {
                            format!("Survival Trial Complete! +{bonus_xp} XP · +{bonus_gold}G")
                        },
                        3.2,
                    ));
                }
            }
        }
        if !world.logic.pending_actions.is_empty() {
            let actions = std::mem::take(&mut world.logic.pending_actions);
            for (target_guid, input_ev) in actions {
                let lc = input_ev.to_ascii_lowercase();
                if lc.contains("open") || lc == "disable" || lc == "hide" {
                    world.collision.set_dynamic_enabled(target_guid, false);
                    for e in &mut world.entities {
                        if e.layout_guid == target_guid {
                            e.hidden = true;
                        }
                    }
                } else if lc.contains("close") || lc == "enable" || lc == "show" {
                    world.collision.set_dynamic_enabled(target_guid, true);
                    for e in &mut world.entities {
                        if e.layout_guid == target_guid {
                            e.hidden = false;
                        }
                    }
                } else if lc == "make invulnerable" {
                    for e in &mut world.entities {
                        if e.layout_guid == target_guid {
                            e.invulnerable = true;
                        }
                    }
                } else if lc == "make vulnerable" {
                    for e in &mut world.entities {
                        if e.layout_guid == target_guid {
                            e.invulnerable = false;
                        }
                    }
                }
            }
        }
        if player_died_now && !matches!(screen, AppScreen::Death { .. }) {
            let hc = world.profile.hardcore;
            if hc {
                world.profile.dead = true;
                quest_autosave = true;
            }
            let cost = if hc || world.profile.gold < 10 {
                0
            } else {
                (world.profile.gold / 10).min(100)
            };
            screen = AppScreen::Death {
                cursor: 0,
                hardcore: hc,
                revive_cost: cost,
            };
        }
        if quest_autosave {
            let _ = save_current_slot(
                &world,
                save_dir.as_deref(),
                &mut settings,
                &stash,
                &mut slots,
            );
        }
        if let Some(target) = pending_warp {
            if let Some(ref v) = vfs {
                let resolved = if (target.ends_with(".layout")
                    || target.ends_with(".template")
                    || target.ends_with(".levelset")
                    || target.ends_with(".ruleset"))
                    && v.exists(&target)
                {
                    Some((target.clone(), None))
                } else {
                    loader::resolve_dungeon_target(v, &target)
                };
                if let Some((lp, bgm)) = resolved {
                    tip_counter += 1;
                    screen = AppScreen::Loading {
                        zone_title: loader::zone_display_name(&lp, zh),
                        art_idx: loading_art_for(&lp),
                        bgm: bgm.or_else(|| Some(default_bgm_for_layout(&lp))),
                        layout: lp,
                        preserve_player: true,
                        pending_profile: None,
                        pending_save: None,
                        is_new_game: false,
                        frames_shown: 0,
                    };
                }
            }
        }

        let raw_prompt = if matches!(screen, AppScreen::Playing) {
            world.nearest_interact_prompt().map(|(txt, _)| txt)
        } else {
            None
        };
        if matches!(screen, AppScreen::Playing) {
            update_objective_marker(&mut world);
            if world.quests.pending_tutorial.is_none() {
                let near_foe = world.player().is_some_and(|p| {
                    world.entities.iter().any(|e| {
                        e.faction == Faction::Hostile
                            && e.is_alive()
                            && e.transform.position.distance(p.transform.position) <= 10.0
                    })
                });
                if near_foe {
                    world.quests.trigger_tutorial(TUT_COMBAT);
                } else if raw_prompt.is_some() {
                    world.quests.trigger_tutorial(TUT_INTERACT);
                }
            }
            if let (Some(ref mut rep), Some(p)) = (&mut replay, world.player()) {
                rep.track_pos(p.transform.position.to_array());
            }
        }

        frame_count += 1;
        let is_last = max_frames.is_some_and(|m| frame_count >= m);

        if let (Some(ref mut rend), Some(ref mut dev)) = (&mut renderer, &mut gpu) {
            if matches!(screen, AppScreen::Inventory { .. }) {
                if let (Some(ref v), Some(ref icat)) = (&vfs, &icon_catalog) {
                    for it in world
                        .inventory
                        .equipped
                        .iter()
                        .flatten()
                        .chain(world.inventory.bag.iter())
                    {
                        rend.ensure_ui_icon(dev, v, icat, &mut ui_art, &it.icon);
                    }
                }
            } else if matches!(screen, AppScreen::SkillTree { .. }) {
                if let (Some(ref v), Some(ref icat)) = (&vfs, &icon_catalog) {
                    for def in world
                        .skills
                        .defs
                        .iter()
                        .chain(world.skills.spell_defs.iter())
                    {
                        rend.ensure_ui_icon(dev, v, icat, &mut ui_art, &def.icon);
                    }
                }
            }
            if !screen.is_showcase_screen() {
                if let (Some(ref v), Some(ref icat)) = (&vfs, &icon_catalog) {
                    for sid in &world.skills.hotbar {
                        if let Some(def) = world.skills.get_def(sid) {
                            rend.ensure_ui_icon(dev, v, icat, &mut ui_art, &def.icon);
                        }
                    }
                }
            }
            let menu_refs: Vec<&str> = menu_actions.iter().map(|(_, s)| s.as_str()).collect();
            let pause_refs: Vec<&str> = pause_actions.iter().map(|(_, s)| s.as_str()).collect();
            let class_cards: Vec<ClassCard<'_>> = loader::HERO_CLASSES
                .iter()
                .map(|c| ClassCard {
                    name: strings.tr(c.name, c.name_zh),
                    role: if zh { c.role_zh } else { c.role },
                    weapon: strings.tr(c.weapon_name, c.weapon_name_zh),
                    accent: c.accent,
                    hp: c.max_hp,
                    mp: c.max_mp,
                    dmg: c.damage,
                    spd: c.move_speed,
                })
                .collect();
            let slot_cards = build_slot_cards(&slots, &strings, zh);
            let interact_prompt = raw_prompt
                .as_deref()
                .map(|p| localize_interact_prompt(p, &strings, zh));
            let (tip_en, tip_zh) = loader::LOADING_TIPS[tip_counter % loader::LOADING_TIPS.len()];
            let tip_str = if zh { tip_zh } else { tip_en };

            let mut service_entries: Vec<ServiceEntry> = Vec::new();
            let mut dialog_opt_refs: Vec<&str> = Vec::new();
            match &screen {
                AppScreen::NpcDialog { options, .. } => {
                    dialog_opt_refs = options.iter().map(|(_, s)| s.as_str()).collect();
                }
                AppScreen::Shop { tab, stock, .. } => {
                    if *tab == 0 {
                        service_entries.push(ServiceEntry {
                            name: if zh { "生命药水" } else { "Health Potion" }.into(),
                            sub: format!(
                                "+45% HP ({}: {})",
                                if zh { "已有" } else { "Owned" },
                                world.profile.potions_hp
                            ),
                            price_label: "25G".into(),
                            color: [0.98, 0.42, 0.42, 1.0],
                            icon: "hp".into(),
                            is_gem: false,
                            delta: None,
                        });
                        service_entries.push(ServiceEntry {
                            name: if zh { "法力药水" } else { "Mana Potion" }.into(),
                            sub: format!(
                                "+55% MP ({}: {})",
                                if zh { "已有" } else { "Owned" },
                                world.profile.potions_mp
                            ),
                            price_label: "25G".into(),
                            color: [0.42, 0.72, 1.0, 1.0],
                            icon: "mp".into(),
                            is_gem: false,
                            delta: None,
                        });
                        service_entries.push(ServiceEntry {
                            name: if zh {
                                "鉴定卷轴"
                            } else {
                                "Identify Scroll"
                            }
                            .into(),
                            sub: format!(
                                "{}: {}",
                                if zh { "已有" } else { "Owned" },
                                world.inventory.id_scrolls
                            ),
                            price_label: "20G".into(),
                            color: [0.98, 0.84, 0.42, 1.0],
                            icon: "id".into(),
                            is_gem: false,
                            delta: None,
                        });
                        service_entries.push(ServiceEntry {
                            name: if zh {
                                "回城卷轴"
                            } else {
                                "Town Portal Scroll"
                            }
                            .into(),
                            sub: format!(
                                "{}: {}",
                                if zh { "已有" } else { "Owned" },
                                world.inventory.tp_scrolls
                            ),
                            price_label: "35G".into(),
                            color: [0.42, 0.92, 1.0, 1.0],
                            icon: "tp".into(),
                            is_gem: false,
                            delta: None,
                        });
                        for it in stock {
                            service_entries.push(ServiceEntry {
                                name: it.name.clone(),
                                sub: it.summary_line(zh),
                                price_label: format!("{}G", it.value.max(10)),
                                color: it.rarity.color(),
                                icon: it.icon.clone(),
                                is_gem: matches!(it.kind, ItemKind::Gem { .. }),
                                delta: it.compare_against_equipped(&world.inventory, zh),
                            });
                        }
                    } else {
                        for it in &world.inventory.bag {
                            service_entries.push(ServiceEntry {
                                name: it.display_name(zh),
                                sub: it.summary_line(zh),
                                price_label: format!("+{}G", (it.value / 2).max(1)),
                                color: it.rarity.color(),
                                icon: it.icon.clone(),
                                is_gem: matches!(it.kind, ItemKind::Gem { .. }),
                                delta: it.compare_against_equipped(&world.inventory, zh),
                            });
                        }
                    }
                }
                AppScreen::ZoneSelect { tab, .. } => {
                    let target_act = (*tab + 1) as u8;
                    for entry in dungeon_atlas.iter().filter(|e| e.act == target_act) {
                        let floor_tag = if entry.floors.len() >= 2 {
                            format!("{}F", entry.floors.len())
                        } else if entry.is_boss {
                            "BOSS".into()
                        } else if entry.is_town {
                            if zh { "主城" } else { "TOWN" }.into()
                        } else {
                            format!("Lv.{}", entry.min_level)
                        };
                        let col = if entry.is_boss {
                            [1.0, 0.56, 0.24, 1.0]
                        } else if entry.is_town {
                            [0.44, 0.96, 0.62, 1.0]
                        } else {
                            [0.72, 0.88, 1.0, 1.0]
                        };
                        service_entries.push(ServiceEntry {
                            name: if zh {
                                entry.name_zh.clone()
                            } else {
                                entry.name_en.clone()
                            },
                            sub: format!(
                                "Lv.{}-{} · {}",
                                entry.min_level,
                                entry.max_level,
                                if entry.floors.len() >= 2 {
                                    if zh {
                                        format!("{} 层地牢", entry.floors.len())
                                    } else {
                                        format!("{}-Floor Dungeon", entry.floors.len())
                                    }
                                } else if entry.is_boss {
                                    if zh {
                                        "首领决战区域"
                                    } else {
                                        "Boss Encounter"
                                    }
                                    .to_string()
                                } else if entry.is_town {
                                    if zh {
                                        "安全城镇枢纽"
                                    } else {
                                        "Safe Town Hub"
                                    }
                                    .to_string()
                                } else if zh {
                                    "野外 / 随机地牢".to_string()
                                } else {
                                    "Overworld / Dungeon".to_string()
                                }
                            ),
                            price_label: floor_tag,
                            color: col,
                            icon: "map".into(),
                            is_gem: false,
                            delta: None,
                        });
                    }
                }
                AppScreen::QuestBoard { tab, .. } => {
                    let cur_act = loader::act_for_zone(&world.scene.source_path);
                    let list = match *tab {
                        0 => world.quests.available_sidequests(cur_act),
                        1 => world.quests.available_sidequests(0),
                        _ => world.quests.active.clone(),
                    };
                    for q in list {
                        let obj_str = q
                            .objectives
                            .first()
                            .map(|o| {
                                format!(
                                    "{} ({}/{})",
                                    if zh { &o.label_zh } else { &o.label_en },
                                    o.current,
                                    o.target
                                )
                            })
                            .unwrap_or_default();
                        service_entries.push(ServiceEntry {
                            name: format!(
                                "[A{}] {}",
                                q.act.max(1),
                                if zh { &q.title_zh } else { &q.title_en }
                            ),
                            sub: format!("{} · +{}XP", obj_str, q.reward_xp),
                            price_label: format!("+{}G", q.reward_gold),
                            color: if *tab == 2 {
                                [0.46, 0.96, 0.62, 1.0]
                            } else {
                                [1.0, 0.84, 0.36, 1.0]
                            },
                            icon: "quest".into(),
                            is_gem: false,
                            delta: Some((
                                if *tab == 2 {
                                    if zh {
                                        "进行中"
                                    } else {
                                        "ACTIVE"
                                    }
                                } else if zh {
                                    "可接取"
                                } else {
                                    "ACCEPT"
                                }
                                .into(),
                                true,
                            )),
                        });
                    }
                }
                AppScreen::Enchant { tab, .. } => {
                    let is_socket = *tab == 3;
                    let extra_cost = match *tab {
                        1 => 35,
                        2 => 55,
                        _ => 0,
                    };
                    for &es in &ALL_EQUIP_SLOTS {
                        if let Some(it) = world.inventory.get_equipped(es) {
                            let price_label = if is_socket {
                                if it.sockets >= 2 {
                                    "2/2".into()
                                } else {
                                    format!("{}G", 180 + it.level * 25)
                                }
                            } else if it.enchants >= 3 {
                                "MAX".into()
                            } else {
                                format!("{}G", enchant_cost(it) + extra_cost)
                            };
                            service_entries.push(ServiceEntry {
                                name: if is_socket {
                                    format!("[E] {} ({}/2 孔)", it.name, it.sockets)
                                } else {
                                    format!("[E] {} ({}/3)", it.name, it.enchants)
                                },
                                sub: it.summary_line(zh),
                                price_label,
                                color: it.rarity.color(),
                                icon: it.icon.clone(),
                                is_gem: false,
                                delta: None,
                            });
                        }
                    }
                    for it in &world.inventory.bag {
                        if matches!(it.kind, ItemKind::Equipment(_))
                            && (it.identified || it.rarity == Rarity::Normal)
                        {
                            let price_label = if is_socket {
                                if it.sockets >= 2 {
                                    "2/2".into()
                                } else {
                                    format!("{}G", 180 + it.level * 25)
                                }
                            } else if it.enchants >= 3 {
                                "MAX".into()
                            } else {
                                format!("{}G", enchant_cost(it) + extra_cost)
                            };
                            service_entries.push(ServiceEntry {
                                name: if is_socket {
                                    format!("{} ({}/2)", it.name, it.sockets)
                                } else {
                                    format!("{} ({}/3)", it.name, it.enchants)
                                },
                                sub: it.summary_line(zh),
                                price_label,
                                color: it.rarity.color(),
                                icon: it.icon.clone(),
                                is_gem: false,
                                delta: it.compare_against_equipped(&world.inventory, zh),
                            });
                        }
                    }
                }
                AppScreen::GemDissolver { tab, .. } => {
                    if *tab == 1 {
                        for &es in &ALL_EQUIP_SLOTS {
                            if let Some(it) = world.inventory.get_equipped(es) {
                                if !it.socketed_gems.is_empty() {
                                    service_entries.push(ServiceEntry {
                                        name: format!(
                                            "[E] {} ({} 颗宝石)",
                                            it.display_name(zh),
                                            it.socketed_gems.len()
                                        ),
                                        sub: if zh {
                                            "摧毁镶嵌宝石，保留装备与空宝石孔".into()
                                        } else {
                                            "Destroy gems — keep item & empty sockets".into()
                                        },
                                        price_label: format!("{}G", 40 + it.level * 10),
                                        color: it.rarity.color(),
                                        icon: it.icon.clone(),
                                        is_gem: false,
                                        delta: None,
                                    });
                                }
                            }
                        }
                    }
                    for it in &world.inventory.bag {
                        if !it.socketed_gems.is_empty() {
                            service_entries.push(ServiceEntry {
                                name: format!(
                                    "{} ({} gem{})",
                                    it.display_name(zh),
                                    it.socketed_gems.len(),
                                    if it.socketed_gems.len() == 1 { "" } else { "s" }
                                ),
                                sub: if *tab == 0 {
                                    if zh {
                                        "摧毁此装备，完整回收所有镶嵌宝石".into()
                                    } else {
                                        "Destroy item — salvage all socketed gems".into()
                                    }
                                } else if zh {
                                    "摧毁镶嵌宝石，保留装备与空宝石孔".into()
                                } else {
                                    "Destroy gems — keep item & empty sockets".into()
                                },
                                price_label: format!(
                                    "{}G",
                                    if *tab == 0 {
                                        60 + it.level * 15
                                    } else {
                                        40 + it.level * 10
                                    }
                                ),
                                color: it.rarity.color(),
                                icon: it.icon.clone(),
                                is_gem: *tab == 0,
                                delta: None,
                            });
                        }
                    }
                }
                AppScreen::Gamble { .. } => {
                    for gslot in GAMBLE_SLOTS {
                        let price = gamble_price(world.profile.level, gslot);
                        service_entries.push(ServiceEntry {
                            name: if zh { gslot.name_zh } else { gslot.name_en }.into(),
                            sub: if zh {
                                "高概率产出稀有 (36%) / 暗金 (14%) 装备".into()
                            } else {
                                "Elevated Rare (36%) / Unique (14%) mystery roll".into()
                            },
                            price_label: format!("{price}G"),
                            color: [1.0, 0.78, 0.30, 1.0],
                            icon: "?".into(),
                            is_gem: false,
                            delta: None,
                        });
                    }
                }
                AppScreen::Transmute { .. } => {
                    let gem_cnt = world
                        .inventory
                        .bag
                        .iter()
                        .filter(|it| matches!(it.kind, ItemKind::Gem { .. }))
                        .count();
                    let gear_cnt = world
                        .inventory
                        .bag
                        .iter()
                        .filter(|it| {
                            matches!(it.kind, ItemKind::Equipment(_)) && it.rarity >= Rarity::Magic
                        })
                        .count();
                    let pot_ok = world.profile.potions_hp >= 2 && world.profile.potions_mp >= 2;
                    service_entries.push(ServiceEntry {
                        name: if zh {
                            "宝石升阶（3颗灰烬宝石 → 高阶灰烬）"
                        } else {
                            "Upgrade Ember Gem (3 Gems -> Higher Tier)"
                        }
                        .into(),
                        sub: if zh {
                            format!("背包宝石：{gem_cnt} / 3")
                        } else {
                            format!("Gems in bag: {gem_cnt} / 3")
                        },
                        price_label: "30G".into(),
                        color: if gem_cnt >= 3 {
                            [0.40, 0.94, 1.0, 1.0]
                        } else {
                            [0.64, 0.68, 0.74, 1.0]
                        },
                        icon: String::new(),
                        is_gem: true,
                        delta: Some((
                            if gem_cnt >= 3 {
                                if zh {
                                    "可合成"
                                } else {
                                    "READY"
                                }
                            } else if zh {
                                "缺材料"
                            } else {
                                "NEED 3"
                            }
                            .into(),
                            gem_cnt >= 3,
                        )),
                    });
                    service_entries.push(ServiceEntry {
                        name: if zh {
                            "神装重铸（3件附魔/稀有 → 高品质装备）"
                        } else {
                            "Reforge Gear (3 Magic/Rare -> High-Roll Rare/Unique)"
                        }
                        .into(),
                        sub: if zh {
                            format!("可用装备：{gear_cnt} / 3")
                        } else {
                            format!("Eligible gear in bag: {gear_cnt} / 3")
                        },
                        price_label: "60G".into(),
                        color: if gear_cnt >= 3 {
                            [1.0, 0.72, 0.24, 1.0]
                        } else {
                            [0.64, 0.68, 0.74, 1.0]
                        },
                        icon: "reforge".into(),
                        is_gem: false,
                        delta: Some((
                            if gear_cnt >= 3 {
                                if zh {
                                    "可重铸"
                                } else {
                                    "READY"
                                }
                            } else if zh {
                                "缺材料"
                            } else {
                                "NEED 3"
                            }
                            .into(),
                            gear_cnt >= 3,
                        )),
                    });
                    let set_cnt = world
                        .inventory
                        .bag
                        .iter()
                        .filter(|it| it.set_id.is_some())
                        .count();
                    service_entries.push(ServiceEntry {
                        name: if zh {
                            "套装转换（2件套装 → 随机新套装）"
                        } else {
                            "Set Transmute (2 Set Items -> Random Set Piece)"
                        }
                        .into(),
                        sub: if zh {
                            format!("背包套装：{set_cnt} / 2")
                        } else {
                            format!("Set pieces in bag: {set_cnt} / 2")
                        },
                        price_label: "80G".into(),
                        color: if set_cnt >= 2 {
                            [0.42, 1.0, 0.56, 1.0]
                        } else {
                            [0.64, 0.68, 0.74, 1.0]
                        },
                        icon: "set".into(),
                        is_gem: false,
                        delta: Some((
                            if set_cnt >= 2 {
                                if zh {
                                    "可合成"
                                } else {
                                    "READY"
                                }
                            } else if zh {
                                "缺套装"
                            } else {
                                "NEED 2"
                            }
                            .into(),
                            set_cnt >= 2,
                        )),
                    });
                    service_entries.push(ServiceEntry {
                        name: if zh {
                            "卷轴提炼（2红+2蓝 → 2回城+2鉴定+随机法术）"
                        } else {
                            "Distill Scrolls (2 HP + 2 MP -> 2 TP/ID + Spell Scroll)"
                        }
                        .into(),
                        sub: if zh {
                            format!(
                                "当前药水：生命 {} / 2 · 法力 {} / 2",
                                world.profile.potions_hp, world.profile.potions_mp
                            )
                        } else {
                            format!(
                                "Potions: HP {} / 2 · MP {} / 2",
                                world.profile.potions_hp, world.profile.potions_mp
                            )
                        },
                        price_label: "20G".into(),
                        color: if pot_ok {
                            [0.42, 0.92, 1.0, 1.0]
                        } else {
                            [0.64, 0.68, 0.74, 1.0]
                        },
                        icon: "tp".into(),
                        is_gem: false,
                        delta: Some((
                            if pot_ok {
                                if zh {
                                    "可提炼"
                                } else {
                                    "READY"
                                }
                            } else if zh {
                                "缺药水"
                            } else {
                                "NEED 2+2"
                            }
                            .into(),
                            pot_ok,
                        )),
                    });
                }
                AppScreen::Respec { .. } => {
                    let pts = world.skills.respec_refundable_points();
                    let cost = world.skills.respec_cost(world.profile.level);
                    service_entries.push(ServiceEntry {
                        name: if zh {
                            format!("重置所有已分配技能点（返还 {pts} 点）")
                        } else {
                            format!("Reset All Skill Points (Refund {pts} pt)")
                        },
                        sub: if zh {
                            "保留 1 级职业初始技能，其余技能点全部退回".into()
                        } else {
                            "Keeps Lv.1 starter skill; refunds all invested ranks".into()
                        },
                        price_label: if cost == 0 {
                            if zh { "免费" } else { "FREE" }.into()
                        } else {
                            format!("{cost}G")
                        },
                        color: if pts > 0 {
                            [0.46, 0.96, 0.84, 1.0]
                        } else {
                            [0.64, 0.68, 0.74, 1.0]
                        },
                        icon: "respec".into(),
                        is_gem: false,
                        delta: None,
                    });
                    service_entries.push(ServiceEntry {
                        name: if zh {
                            "取消并返回"
                        } else {
                            "Keep Current Build"
                        }
                        .into(),
                        sub: if zh {
                            format!("当前未分配技能点：{}", world.skills.skill_points)
                        } else {
                            format!("Unspent skill points: {}", world.skills.skill_points)
                        },
                        price_label: String::new(),
                        color: [0.84, 0.86, 0.92, 1.0],
                        icon: "quest".into(),
                        is_gem: false,
                        delta: None,
                    });
                }
                AppScreen::Mapworks { .. } => {
                    for i in 0..loader::MAPWORKS_SCROLLS.len() {
                        let m = loader::mapworks_modifier(i, world.profile.ng_plus);
                        let cost = 150 + i as u32 * 50;
                        service_entries.push(ServiceEntry {
                            name: format!(
                                "{} (Lv.{})",
                                if zh { &m.title_zh } else { &m.title_en },
                                m.level
                            ),
                            sub: if zh { m.summary_zh } else { m.summary_en },
                            price_label: format!("{cost}G"),
                            color: if i == 5 {
                                [1.0, 0.56, 0.24, 1.0]
                            } else {
                                [0.46, 0.90, 1.0, 1.0]
                            },
                            icon: "map".into(),
                            is_gem: false,
                            delta: Some((
                                if zh { "开启副本" } else { "OPEN" }.into(),
                                world.profile.gold >= cost,
                            )),
                        });
                    }
                    let next_ng = (world.profile.ng_plus + 1).min(5);
                    let ng_name = match next_ng {
                        1 => "NG+",
                        2 => "NG++",
                        3 => "NG+++",
                        4 => "NG++++",
                        _ => "NG+++++",
                    };
                    let can_ng = world.quests.campaign_complete() && world.profile.ng_plus < 5;
                    service_entries.push(ServiceEntry {
                        name: if zh {
                            format!("开启下周目挑战（进入 {ng_name}）")
                        } else {
                            format!("Advance to New Game+ ({ng_name})")
                        },
                        sub: if !world.quests.campaign_complete() {
                            if zh {
                                "需先击败第四章冥王通关主线后解锁".into()
                            } else {
                                "Defeat the Netherlord in Act 4 to unlock NG+".into()
                            }
                        } else if zh {
                            "保留等级/装备/技能/仓库，重置主线，全图怪物大幅强化".into()
                        } else {
                            "Keep level, gear, skills & stash; reset Acts 1-4 with stronger foes"
                                .into()
                        },
                        price_label: if world.profile.ng_plus >= 5 {
                            "MAX".into()
                        } else if !world.quests.campaign_complete() {
                            if zh { "未解锁" } else { "LOCKED" }.into()
                        } else {
                            ng_name.into()
                        },
                        color: if can_ng {
                            [1.0, 0.82, 0.26, 1.0]
                        } else {
                            [0.60, 0.64, 0.72, 1.0]
                        },
                        icon: "ngplus".into(),
                        is_gem: false,
                        delta: Some((
                            if world.profile.ng_plus >= 5 {
                                "MAX"
                            } else if !world.quests.campaign_complete() {
                                if zh {
                                    "待通关"
                                } else {
                                    "LOCKED"
                                }
                            } else if zh {
                                "可进阶"
                            } else {
                                "READY"
                            }
                            .into(),
                            can_ng,
                        )),
                    });
                }
                AppScreen::SharedStash { tab, .. } => {
                    if *tab < 2 {
                        let start = if *tab == 1 { 40usize } else { 0usize };
                        let slice = if start < stash.items.len() {
                            &stash.items[start..stash.items.len().min(start + 40)]
                        } else {
                            &[]
                        };
                        for (i, raw) in slice.iter().enumerate() {
                            if let Some(it) =
                                ItemInstance::decode_compact(raw, (start + i) as u64 + 1)
                            {
                                service_entries.push(ServiceEntry {
                                    name: it.display_name(zh),
                                    sub: it.summary_line(zh),
                                    price_label: if zh { "取出" } else { "Take" }.into(),
                                    color: it.rarity.color(),
                                    icon: it.icon.clone(),
                                    is_gem: matches!(it.kind, ItemKind::Gem { .. }),
                                    delta: it.compare_against_equipped(&world.inventory, zh),
                                });
                            } else {
                                service_entries.push(ServiceEntry {
                                    name: raw.clone(),
                                    sub: if zh {
                                        "旧版存档物品"
                                    } else {
                                        "Legacy stash item"
                                    }
                                    .into(),
                                    price_label: "--".into(),
                                    color: [0.7, 0.74, 0.8, 1.0],
                                    icon: String::new(),
                                    is_gem: false,
                                    delta: None,
                                });
                            }
                        }
                    } else {
                        for it in &world.inventory.bag {
                            service_entries.push(ServiceEntry {
                                name: it.display_name(zh),
                                sub: it.summary_line(zh),
                                price_label: if zh { "存入" } else { "Store" }.into(),
                                color: it.rarity.color(),
                                icon: it.icon.clone(),
                                is_gem: matches!(it.kind, ItemKind::Gem { .. }),
                                delta: it.compare_against_equipped(&world.inventory, zh),
                            });
                        }
                    }
                }
                _ => {}
            }
            if !service_entries.is_empty() {
                if let (Some(ref v), Some(ref icat)) = (&vfs, &icon_catalog) {
                    for se in &service_entries {
                        if !matches!(
                            se.icon.as_str(),
                            "" | "hp" | "mp" | "id" | "tp" | "quest" | "?" | "reforge" | "respec"
                        ) {
                            rend.ensure_ui_icon(dev, v, icat, &mut ui_art, &se.icon);
                        }
                    }
                }
            }
            let shop_tabs = if zh {
                ["购买", "出售"]
            } else {
                ["Buy", "Sell"]
            };
            let enchant_tabs = if zh {
                ["全能", "属性", "元素", "打孔"]
            } else {
                ["Standard", "Attribute", "Elemental", "Socket"]
            };
            let dissolver_tabs = if zh {
                ["毁装取宝", "毁宝留装"]
            } else {
                ["Salvage Gems", "Destroy Gems"]
            };
            let atlas_tabs = if zh {
                ["第一章", "第二章", "第三章", "第四章", "终局"]
            } else {
                ["Act 1", "Act 2", "Act 3", "Act 4", "Endgame"]
            };
            let quest_tabs = if zh {
                ["本章支线", "全部支线", "进行中"]
            } else {
                ["This Act", "All Quests", "Active"]
            };
            let stash_tabs = if zh {
                ["储物箱 1", "储物箱 2", "行囊"]
            } else {
                ["Stash P1", "Stash P2", "Pack"]
            };

            let ui_screen = match &screen {
                AppScreen::BootSplash { elapsed } => {
                    let a = if *elapsed < 0.35 {
                        *elapsed / 0.35
                    } else if *elapsed > 1.45 {
                        ((1.8 - *elapsed) / 0.35).max(0.0)
                    } else {
                        1.0
                    };
                    UiScreen::BootSplash { alpha: a }
                }
                AppScreen::MainMenu { cursor } => UiScreen::MainMenu {
                    cursor: *cursor,
                    items: &menu_refs,
                    subtitle: "CLEAN-ROOM ARPG ENGINE  |  v0.9",
                },
                AppScreen::CharCreate {
                    row,
                    class_id,
                    gender,
                    style_id,
                    pet_id,
                    difficulty,
                    hardcore,
                    name_idx,
                    pet_name_idx,
                } => {
                    let pdef = loader::pet_def(*pet_id);
                    let tmp_prof = PlayerProfile {
                        difficulty: *difficulty,
                        ..Default::default()
                    };
                    let diff_lbl = if zh {
                        tmp_prof.difficulty_label_zh()
                    } else {
                        tmp_prof.difficulty_label_en()
                    };
                    UiScreen::CharCreate(CharCreateView {
                        row: *row,
                        class_id: *class_id as usize,
                        gender: *gender as usize,
                        style_id: *style_id as usize,
                        pet_id: *pet_id as usize,
                        difficulty: *difficulty as usize,
                        hardcore: *hardcore,
                        name: hero_name_for(*gender, *name_idx),
                        pet_name: pet_name_for(*pet_name_idx, zh),
                        pet_label: strings.tr(pdef.name_en, pdef.name_zh),
                        diff_label: diff_lbl,
                        classes: &class_cards,
                    })
                }
                AppScreen::LoadGame {
                    cursor,
                    confirm_delete,
                } => UiScreen::LoadGame {
                    cursor: *cursor,
                    slots: &slot_cards,
                    confirm_delete: *confirm_delete,
                },
                AppScreen::IntroCutscene { page, .. } => {
                    let (t_en, t_zh, b_en, b_zh) =
                        loader::INTRO_PAGES[(*page).min(loader::INTRO_PAGES.len() - 1)];
                    UiScreen::IntroCutscene {
                        page: *page,
                        total_pages: loader::INTRO_PAGES.len(),
                        title: if zh { t_zh } else { t_en },
                        body: if zh { b_zh } else { b_en },
                    }
                }
                AppScreen::Loading {
                    zone_title,
                    art_idx,
                    ..
                } => UiScreen::Loading {
                    zone_title,
                    tip: tip_str,
                    art_idx: *art_idx,
                },
                AppScreen::Options { cursor, .. } => UiScreen::Options {
                    cursor: *cursor,
                    lang_label: lang.label(),
                    music_pct: (settings.music_volume * 100.0).round() as u32,
                    sfx_pct: (settings.sfx_volume * 100.0).round() as u32,
                    render_scale_pct: (active_render_scale * 100.0).round() as u32,
                    show_telemetry: settings.show_telemetry,
                },
                AppScreen::ZoneSelect { tab, cursor, .. } => UiScreen::ServiceList {
                    title: if zh {
                        "世界与地牢图鉴 · 187座遗迹"
                    } else {
                        "WORLD & DUNGEON ATLAS"
                    },
                    tabs: &atlas_tabs,
                    tab: *tab,
                    cursor: *cursor,
                    gold: world.profile.gold,
                    stash_gold: None,
                    entries: &service_entries,
                    empty_msg: if zh {
                        "该章节暂无可用区域"
                    } else {
                        "No zones in this Act"
                    },
                    hint: if zh {
                        "[上下] 选区域  [L1/R1] 切换章节  [A] 立即传送  [B] 返回"
                    } else {
                        "[Up/Dn] Zone  [L1/R1] Act Tab  [A] Travel  [B] Back"
                    },
                },
                AppScreen::Playing => UiScreen::Playing,
                AppScreen::Paused {
                    cursor,
                    show_controls,
                } => UiScreen::Paused {
                    cursor: *cursor,
                    items: &pause_refs,
                    show_controls: *show_controls,
                },
                AppScreen::Inventory { cursor } => UiScreen::Inventory {
                    cursor: *cursor,
                    stash_gold: stash.gold,
                },
                AppScreen::SkillTree { tree_idx, cursor } => UiScreen::SkillTree {
                    tree_idx: *tree_idx,
                    cursor: *cursor,
                },
                AppScreen::NpcDialog {
                    speaker,
                    body,
                    cursor,
                    ..
                } => UiScreen::NpcDialog {
                    speaker,
                    body,
                    options: &dialog_opt_refs,
                    cursor: *cursor,
                },
                AppScreen::Shop { tab, cursor, .. } => UiScreen::ServiceList {
                    title: if zh {
                        "埃斯特里亚商店"
                    } else {
                        "MERCHANT"
                    },
                    tabs: &shop_tabs,
                    tab: *tab,
                    cursor: *cursor,
                    gold: world.profile.gold,
                    stash_gold: None,
                    entries: &service_entries,
                    empty_msg: if zh {
                        "行囊内无可出售物品"
                    } else {
                        "No items to sell"
                    },
                    hint: if zh {
                        "[上下] 选择  [L1/R1] 买卖  [A] 交易  [B] 关闭"
                    } else {
                        "[Up/Dn] Select  [L1/R1] Buy/Sell  [A] Trade  [B] Close"
                    },
                },
                AppScreen::Enchant { tab, cursor } => UiScreen::ServiceList {
                    title: if zh {
                        "专精附魔师 · 属性/元素/打孔"
                    } else {
                        "MASTER ENCHANTERS"
                    },
                    tabs: &enchant_tabs,
                    tab: *tab,
                    cursor: *cursor,
                    gold: world.profile.gold,
                    stash_gold: None,
                    entries: &service_entries,
                    empty_msg: if zh {
                        "无已鉴定装备可附魔"
                    } else {
                        "No identified gear to enchant"
                    },
                    hint: if zh {
                        "[上下] 选装备  [L1/R1] 专精大师  [A] 附魔/打孔  [B] 关闭"
                    } else {
                        "[Up/Dn] Gear  [L1/R1] Specialist  [A] Enchant/Socket  [B] Close"
                    },
                },
                AppScreen::GemDissolver { tab, cursor } => UiScreen::ServiceList {
                    title: if zh {
                        "宝石拆解大师 · 朱里克"
                    } else {
                        "JURICK THE GEM DISSOLVER"
                    },
                    tabs: &dissolver_tabs,
                    tab: *tab,
                    cursor: *cursor,
                    gold: world.profile.gold,
                    stash_gold: None,
                    entries: &service_entries,
                    empty_msg: if zh {
                        "当前没有已镶嵌宝石的装备"
                    } else {
                        "No socketed gear with gems"
                    },
                    hint: if zh {
                        "[上下] 选装备  [L1/R1] 取宝/清孔  [A] 执行拆解  [B] 关闭"
                    } else {
                        "[Up/Dn] Item  [L1/R1] Mode  [A] Dissolve  [B] Close"
                    },
                },
                AppScreen::QuestBoard { tab, cursor } => UiScreen::ServiceList {
                    title: if zh {
                        "城镇悬赏与支线任务板"
                    } else {
                        "SIDEQUEST & BOUNTY BOARD"
                    },
                    tabs: &quest_tabs,
                    tab: *tab,
                    cursor: *cursor,
                    gold: world.profile.gold,
                    stash_gold: None,
                    entries: &service_entries,
                    empty_msg: if zh {
                        "暂无可接取或进行中的支线任务"
                    } else {
                        "No sidequests available in this tab"
                    },
                    hint: if zh {
                        "[上下] 选任务  [L1/R1] 章节/全部/进行中  [A] 接取  [B] 关闭"
                    } else {
                        "[Up/Dn] Quest  [L1/R1] Filter  [A] Accept  [B] Close"
                    },
                },
                AppScreen::Gamble { cursor, .. } => UiScreen::ServiceList {
                    title: if zh {
                        "巴斯科神秘赌坊"
                    } else {
                        "BASKO THE GAMBLER"
                    },
                    tabs: &[],
                    tab: 0,
                    cursor: *cursor,
                    gold: world.profile.gold,
                    stash_gold: None,
                    entries: &service_entries,
                    empty_msg: "",
                    hint: if zh {
                        "[上下] 选槽位  [A] 抽取装备  [B] 关闭"
                    } else {
                        "[Up/Dn] Slot  [A] Gamble Gear  [B] Close"
                    },
                },
                AppScreen::Transmute { cursor } => UiScreen::ServiceList {
                    title: if zh {
                        "斯托克教授融合炉"
                    } else {
                        "TRANSMUTER"
                    },
                    tabs: &[],
                    tab: 0,
                    cursor: *cursor,
                    gold: world.profile.gold,
                    stash_gold: None,
                    entries: &service_entries,
                    empty_msg: "",
                    hint: if zh {
                        "[上下] 选配方  [A] 融合合成  [B] 关闭"
                    } else {
                        "[Up/Dn] Recipe  [A] Transmute  [B] Close"
                    },
                },
                AppScreen::Respec { cursor } => UiScreen::ServiceList {
                    title: if zh {
                        "飞地洗点秘师"
                    } else {
                        "SKILL RESPEC MYSTIC"
                    },
                    tabs: &[],
                    tab: 0,
                    cursor: *cursor,
                    gold: world.profile.gold,
                    stash_gold: None,
                    entries: &service_entries,
                    empty_msg: "",
                    hint: if zh {
                        "[上下] 选择  [A] 确认重置  [B] 关闭"
                    } else {
                        "[Up/Dn] Choose  [A] Respec  [B] Close"
                    },
                },
                AppScreen::Mapworks { cursor } => UiScreen::ServiceList {
                    title: if zh {
                        "地图工坊 · 终局刷图与多周目"
                    } else {
                        "THE MAPWORKS · ENDGAME & NG+"
                    },
                    tabs: &[],
                    tab: 0,
                    cursor: *cursor,
                    gold: world.profile.gold,
                    stash_gold: None,
                    entries: &service_entries,
                    empty_msg: "",
                    hint: if zh {
                        "[上下] 选择卷轴/周目  [A] 开启传送  [B] 关闭"
                    } else {
                        "[Up/Dn] Select Map/NG+  [A] Open Portal  [B] Close"
                    },
                },
                AppScreen::SharedStash { tab, cursor } => UiScreen::ServiceList {
                    title: if zh {
                        "共享储物箱 (80格 · 双页)"
                    } else {
                        "SHARED STASH (80 SLOTS · 2 PAGES)"
                    },
                    tabs: &stash_tabs,
                    tab: *tab,
                    cursor: *cursor,
                    gold: world.profile.gold,
                    stash_gold: Some(stash.gold),
                    entries: &service_entries,
                    empty_msg: if *tab < 2 {
                        if zh {
                            "该页储物箱为空"
                        } else {
                            "This stash page is empty"
                        }
                    } else if zh {
                        "行囊为空"
                    } else {
                        "Pack is empty"
                    },
                    hint: if zh {
                        "[上下] 物品  [L1/R1] 翻页/行囊  [A] 存取  [Y] ±50G  [B] 关闭"
                    } else {
                        "[Up/Dn] Item  [L1/R1] Page/Pack  [A] Move  [Y] ±50G  [B] Close"
                    },
                },
                AppScreen::Death {
                    cursor,
                    hardcore,
                    revive_cost,
                } => UiScreen::Death {
                    cursor: *cursor,
                    hardcore: *hardcore,
                    revive_cost: *revive_cost,
                    gold: world.profile.gold,
                },
            };
            let toast_ref = toast
                .as_ref()
                .map(|(m, rem)| (m.as_str(), (*rem / 0.45).min(1.0)));
            let ui_overlay = UiOverlay {
                screen: ui_screen,
                art: &ui_art,
                zh,
                show_telemetry: settings.show_telemetry,
                interact_prompt: interact_prompt.as_deref(),
                toast: toast_ref,
            };
            let ui_opt = if args.no_hud && matches!(screen, AppScreen::Playing) {
                None
            } else {
                Some(&ui_overlay)
            };

            if let Some(ref shot_path) = replay_frame.as_ref().and_then(|rf| rf.shot.clone()) {
                if let Some(parent) = shot_path.parent() {
                    if !parent.as_os_str().is_empty() {
                        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                }
                let st = rend.render_to_ppm_with_ui(
                    dev,
                    args.width,
                    args.height,
                    &world,
                    vfs.as_ref(),
                    pack.as_ref(),
                    fps_est,
                    !args.no_hud,
                    ui_opt,
                    shot_path,
                )?;
                println!(
                    "[replay] shot {} (screen={}, draws={}, tris={}, missing_tex={})",
                    shot_path.display(),
                    screen.tag(),
                    st.draw_calls,
                    st.triangles,
                    rend.missing_texture_count()
                );
            }

            if let (Some(ref out_path), true) = (&args.screenshot, is_last) {
                if let Some(parent) = out_path.parent() {
                    if !parent.as_os_str().is_empty() {
                        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                }
                let st = rend.render_to_ppm_with_ui(
                    dev,
                    args.width,
                    args.height,
                    &world,
                    vfs.as_ref(),
                    pack.as_ref(),
                    fps_est,
                    !args.no_hud,
                    ui_opt,
                    out_path,
                )?;
                println!(
                    "saved {} ({}x{}, scale={:.2}, backend={}, draws={}, tris={}, missing_tex={})",
                    out_path.display(),
                    args.width,
                    args.height,
                    active_render_scale,
                    st.backend_tag,
                    st.draw_calls,
                    st.triangles,
                    rend.missing_texture_count()
                );
                let _ = io::stdout().flush();
                break;
            }

            let stats = if headless_vk || replay.is_some() {
                openrunic_gfx::renderer::FrameStats {
                    backend_tag: rend.backend_tag(),
                    fps: fps_est,
                    ..Default::default()
                }
            } else {
                let st = rend.render_to_target_with_ui(
                    dev,
                    None,
                    dw,
                    dh,
                    &world,
                    vfs.as_ref(),
                    pack.as_ref(),
                    fps_est,
                    !args.no_hud,
                    ui_opt,
                )?;
                rend.release_uploaded_static(&mut world.scene);
                let t_swap = Instant::now();
                dev.commit();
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
                    rend.missing_texture_count(),
                    start.elapsed().as_millis(),
                    rss_tag()
                );
            }

            bench_frames += 1;
            let elapsed = bench_timer.elapsed().as_secs_f32();
            if elapsed >= 0.5 {
                fps_est = bench_frames as f32 / elapsed;
                if args.bench {
                    let avg_swap = bench_swap_ms / bench_frames.max(1) as f32;
                    eprintln!(
                        "[bench] {} {:.1} FPS | draws={} | tris={} (op={} at={} ab={}) | culled={} | prep={:.1}ms pass={:.1}ms swap={:.1}ms | vram={:.1} MiB{}",
                        stats.backend_tag,
                        fps_est,
                        stats.draw_calls,
                        stats.triangles,
                        stats.opaque_tris,
                        stats.alpha_test_tris,
                        stats.alpha_blend_tris,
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
        }

        if let AppScreen::Loading {
            ref mut frames_shown,
            ..
        } = screen
        {
            *frames_shown = frames_shown.saturating_add(1);
        }

        if let (Some(ref rep), Some(rf)) = (&replay, replay_frame) {
            if rf.quit || rep.is_finished() {
                break;
            }
        }

        audio.update(dt, vfs.as_ref());
        if let Some(ref win) = window {
            audio.pump(win);
        }
        if is_last {
            break;
        }
    }

    if let (Some(rend), Some(ref mut dev)) = (renderer, &mut gpu) {
        rend.destroy(dev);
    }
    if let Some(rep) = replay {
        if !rep.errors.is_empty() {
            return Err(format!(
                "replay failed ({} assertion error(s)):\n  - {}",
                rep.errors.len(),
                rep.errors.join("\n  - ")
            ));
        }
        println!("[replay] PASS ({frame_count} frames, 0 errors)");
    }
    let _ = stash.gold;
    Ok(())
}
