//! Zero-dependency CLI argument parser for `openrunic`.

use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug)]
pub enum Command {
    Run(Box<RunArgs>),
    Inspect(InspectArgs),
    Pack(PackArgs),
    Help,
}

#[derive(Clone, Debug)]
pub struct RunArgs {
    pub data: Option<PathBuf>,
    pub demo_scene: bool,
    pub layout: Option<String>,
    pub levelset: Option<String>,
    pub seed: u64,
    pub mesh: Option<String>,
    pub unit: Option<String>,
    pub anim: Option<String>,
    pub width: u32,
    pub height: u32,
    pub render_scale: f32,
    pub render_scale_set: bool,
    pub max_tex: u32,
    pub compact_tex: bool,
    pub handheld: bool,
    pub free_cam: bool,
    pub no_audio: bool,
    pub no_hud: bool,
    pub font_path: Option<PathBuf>,
    pub system_font: bool,
    pub screenshot: Option<PathBuf>,
    pub save_dir: Option<PathBuf>,
    pub title_screen: bool,
    pub ui_screen: Option<String>,
    pub replay: Option<PathBuf>,
    pub headless_sim: bool,
    pub lang: Option<String>,
    pub no_intro: bool,
    pub frames: Option<u64>,
    pub bench: bool,
}

impl Default for RunArgs {
    fn default() -> Self {
        Self {
            data: None,
            demo_scene: false,
            layout: None,
            levelset: None,
            seed: 42,
            mesh: None,
            unit: None,
            anim: None,
            width: 1280,
            height: 720,
            render_scale: 1.0,
            render_scale_set: false,
            max_tex: 512,
            compact_tex: true,
            handheld: false,
            free_cam: false,
            no_audio: false,
            no_hud: false,
            font_path: None,
            system_font: false,
            screenshot: None,
            save_dir: None,
            title_screen: false,
            ui_screen: None,
            replay: None,
            headless_sim: false,
            lang: None,
            no_intro: false,
            frames: None,
            bench: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct InspectArgs {
    pub data: PathBuf,
    pub filter: Option<String>,
    pub extract: Option<String>,
    pub out: Option<PathBuf>,
    pub dump_dat: Option<String>,
    pub list_layouts: bool,
    pub list_meshes: bool,
    pub list_units: bool,
    pub stats: bool,
    pub audit: bool,
}

#[derive(Clone, Debug)]
pub struct PackArgs {
    pub input: PathBuf,
    pub output: PathBuf,
    pub max_tex: u32,
    pub terrain_max_tex: u32,
    pub lod_ratio: f32,
    pub max_textures: Option<usize>,
    pub max_meshes: Option<usize>,
    pub filter: Option<String>,
    pub jobs: usize,
    pub transcode_intro: bool,
}

impl Default for PackArgs {
    fn default() -> Self {
        Self {
            input: PathBuf::new(),
            output: PathBuf::new(),
            max_tex: 512,
            terrain_max_tex: 1024,
            lod_ratio: 0.60,
            max_textures: None,
            max_meshes: None,
            filter: None,
            jobs: 0,
            transcode_intro: false,
        }
    }
}

pub const USAGE: &str = "\
openrunic — Clean-room pure-Rust isometric ARPG engine for Runic/OGRE formats

USAGE:
  openrunic --demo-scene [OPTIONS]
  openrunic --data <DIR> [--layout <PATH> | --levelset <PATH> [--seed <N>] | --mesh <PATH> | --unit <PATH>] [OPTIONS]
  openrunic run --dir=<DIR> --entry=<RELPATH> --save=<SAVE_DIR> [-- [OPTIONS]]
  openrunic inspect --data <DIR> [--stats] [--audit] [--filter <SUBSTR>] [--list-layouts] [--list-meshes] [--list-units] [--dump-dat <PATH>] [--extract <PATH> --out <FILE>]
  openrunic pack --input <DIR> --output <OUT> [--max-tex 512] [--terrain-max-tex 1024] [--lod-ratio 0.60] [--jobs <N>] [--filter <SUBSTR>] [--transcode-intro] [--max-textures <N>] [--max-meshes <N>]

RUN OPTIONS:
  --demo-scene            Launch built-in zero-asset procedural courtyard showcase
  --data <DIR>            Game data dir or macOS .app (PAKS/*.PAK, *.zip, music/, MODS/, MEDIA/)
  --layout <PATH>         VFS path to a .LAYOUT file to load
  --levelset <PATH>       VFS path to a .LEVELSET/.RULESET dungeon file to stitch
  --seed <N>              Deterministic RNG seed for --levelset (default: 42)
  --mesh <PATH>           Preview a single OGRE .MESH on an auto-framed turntable
  --unit <PATH>           Preview a unit .DAT template (with BASEFILE inheritance)
  --anim <NAME>           Animation clip name to play on previewed mesh/unit
  --width <W>             Window / screenshot width (default: 1280)
  --height <H>            Window / screenshot height (default: 720)
  --render-scale <S>      3D render resolution scale 0.5..=1.0 (default: 1.0)
  --max-tex <D>           Maximum texture dimension in pixels (default: 512)
  --no-compact-tex        Disable RGB565 compaction for opaque textures
  --handheld              Force handheld shader path & distance detail culling
  --free-cam              Start in free orbit/fly camera mode
  --no-audio              Disable audio output
  --no-hud                Hide HUD overlay and minimap
  --font <FILE>           Load an explicit TTF/OTF/TTC HUD font (default: embedded 8x8 bitmap)
  --system-font           Auto-discover a system/CJK HUD font via fontdue
  --screenshot <OUT.ppm>  Render offscreen and write a binary P6 PPM screenshot
  --save-dir <DIR>        Directory for save files (default: $GIZLET_SAVE_DIR)
  --title-screen          Start on the boot splash and interactive 3D main menu
  --ui-screen <NAME>      Open a specific UI screen (splash|menu|charcreate|load|intro|loading|options|zones|pause|bag|dialog)
  --replay <FILE>         Run a deterministic replay/assertion script
  --headless-sim          Run without a window or GPU context (for pure-CPU replay)
  --lang <en|zh|auto>     Override UI language (default: saved settings or en)
  --no-intro              Skip the opening illustrated cutscene on New Game
  --frames <N>            Exit automatically after N frames
  --bench                 Print per-second frame timing telemetry

ENV:
  GAME_KIT_GFX_BACKEND    gl | vk | vk_or_gl (default: gl)
";

pub fn parse_args<I: IntoIterator<Item = String>>(iter: I) -> Result<Command, String> {
    let args: Vec<String> = iter.into_iter().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        return Ok(Command::Help);
    }
    match args[0].as_str() {
        "run" => parse_runner_or_run(&args[1..]).map(|r| Command::Run(Box::new(r))),
        "inspect" => parse_inspect(&args[1..]).map(Command::Inspect),
        "pack" => parse_pack(&args[1..]).map(Command::Pack),
        _ => parse_run(&args).map(|r| Command::Run(Box::new(r))),
    }
}

/// Gizlet OS Schema 3 runner entrypoint:
/// `openrunic run --dir=<dir> --entry=<relpath> --save=<save_dir> [-- <app_args...>]`
/// Falls back to standard `parse_run` when invoked without runner flags (e.g. `openrunic run --demo-scene`).
fn parse_runner_or_run(args: &[String]) -> Result<RunArgs, String> {
    let is_gizlet_runner = args.iter().any(|a| {
        a == "--dir"
            || a.starts_with("--dir=")
            || a == "--entry"
            || a.starts_with("--entry=")
            || a == "--save"
            || a.starts_with("--save=")
    });
    if !is_gizlet_runner {
        return parse_run(args);
    }

    let mut dir: Option<PathBuf> = None;
    let mut entry: Option<String> = None;
    let mut save: Option<PathBuf> = None;
    let mut tail: &[String] = &[];
    let mut i = 0;
    while i < args.len() {
        let cur = args[i].as_str();
        if cur == "--" {
            tail = &args[i + 1..];
            break;
        } else if let Some(v) = cur.strip_prefix("--dir=") {
            dir = Some(PathBuf::from(v));
        } else if cur == "--dir" {
            dir = Some(PathBuf::from(next_val(args, &mut i, "--dir")?));
        } else if let Some(v) = cur.strip_prefix("--entry=") {
            entry = Some(v.to_string());
        } else if cur == "--entry" {
            entry = Some(next_val(args, &mut i, "--entry")?.to_string());
        } else if let Some(v) = cur.strip_prefix("--save=") {
            save = Some(PathBuf::from(v));
        } else if cur == "--save" {
            save = Some(PathBuf::from(next_val(args, &mut i, "--save")?));
        } else {
            return Err(format!("unknown runner argument: {cur}"));
        }
        i += 1;
    }

    let dir = dir
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| "openrunic run requires --dir=<DIR>".to_string())?;
    let entry = entry
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "openrunic run requires --entry=<RELPATH>".to_string())?;
    let save = save
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| "openrunic run requires --save=<SAVE_DIR>".to_string())?;

    let data_root = resolve_runner_data_dir(&dir, &entry)?;
    let mut out = RunArgs {
        data: Some(data_root),
        width: 640,
        height: 480,
        render_scale: 0.80,
        render_scale_set: true,
        max_tex: 512,
        compact_tex: true,
        handheld: true,
        title_screen: true,
        save_dir: Some(save),
        ..RunArgs::default()
    };
    apply_run_flags(&mut out, tail)?;
    apply_bench_flag(&mut out)?;
    if !out.demo_scene && out.data.is_none() {
        return Err("specify either --demo-scene or --data <DIR>".into());
    }
    Ok(out)
}

/// Name of the one-shot benchmark request file inside the save directory.
pub const BENCH_FLAG_FILE: &str = "bench.flag";

/// Flags a `bench.flag` may not set: they point the engine at other files or directories.
const BENCH_FLAG_DENIED: &[&str] = &[
    "--data",
    "--save-dir",
    "--screenshot",
    "--replay",
    "--font",
    "--demo-scene",
];

/// One-shot on-device benchmark hook for the Gizlet runner: when `<save>/bench.flag` exists,
/// it is consumed (deleted) and its whitespace-separated run flags are applied with `--bench`
/// enabled and the title screen skipped. Path-taking flags are rejected so the file cannot
/// redirect reads or writes outside the app's own data.
fn apply_bench_flag(out: &mut RunArgs) -> Result<(), String> {
    let Some(save) = out.save_dir.clone() else {
        return Ok(());
    };
    let path = save.join(BENCH_FLAG_FILE);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(());
    };
    // Consume first so a crashing benchmark never traps the player in a benchmark loop.
    std::fs::remove_file(&path).map_err(|e| format!("cannot remove {}: {e}", path.display()))?;
    let flags: Vec<String> = text.split_whitespace().map(str::to_string).collect();
    if let Some(bad) = flags
        .iter()
        .find(|f| BENCH_FLAG_DENIED.contains(&f.as_str()))
    {
        return Err(format!("{BENCH_FLAG_FILE}: {bad} is not allowed"));
    }
    apply_run_flags(out, &flags)?;
    out.bench = true;
    out.title_screen = false;
    eprintln!("[bench] {BENCH_FLAG_FILE}: {}", flags.join(" "));
    Ok(())
}

fn is_safe_relative_entry(rel: &str) -> bool {
    let p = Path::new(rel);
    if p.is_absolute() {
        return false;
    }
    let mut has_normal = false;
    for comp in p.components() {
        match comp {
            Component::Normal(_) => has_normal = true,
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    has_normal
}

fn looks_like_game_data_root(dir: &Path) -> bool {
    dir.join("PAKS").is_dir()
        || dir.join("paks").is_dir()
        || dir.join(".openrunic").is_dir()
        || dir.join("MEDIA").is_dir()
        || dir.join("media").is_dir()
}

/// Resolve the game data root from Gizlet OS runner `--dir` and `--entry`.
/// Supports `--entry` pointing either directly at a data directory (`Data`) or at a marker file
/// inside a Schema 5 local asset slot (`Data/.openrunic/pack.json`, `Data/PAKS/DATA.PAK`, etc.).
fn resolve_runner_data_dir(dir: &Path, entry: &str) -> Result<PathBuf, String> {
    if !is_safe_relative_entry(entry) {
        return Err(format!(
            "--entry {entry:?} must be a relative path inside --dir"
        ));
    }
    let joined = dir.join(entry);
    let start = if joined.is_dir() {
        joined.clone()
    } else if joined.is_file() || joined.extension().is_some() {
        joined.parent().unwrap_or(dir).to_path_buf()
    } else {
        joined.clone()
    };

    let mut cur = start.as_path();
    loop {
        if looks_like_game_data_root(cur) {
            return Ok(cur.to_path_buf());
        }
        if cur == dir {
            break;
        }
        match cur.parent() {
            Some(p) if p.starts_with(dir) => cur = p,
            _ => break,
        }
    }
    Ok(start)
}

fn next_val<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn parse_run(args: &[String]) -> Result<RunArgs, String> {
    let mut out = RunArgs::default();
    apply_run_flags(&mut out, args)?;
    if !out.demo_scene && out.data.is_none() {
        return Err("specify either --demo-scene or --data <DIR>".into());
    }
    Ok(out)
}

fn apply_run_flags(out: &mut RunArgs, args: &[String]) -> Result<(), String> {
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--demo-scene" => out.demo_scene = true,
            "--data" => out.data = Some(PathBuf::from(next_val(args, &mut i, "--data")?)),
            "--layout" => out.layout = Some(next_val(args, &mut i, "--layout")?.to_string()),
            "--levelset" => out.levelset = Some(next_val(args, &mut i, "--levelset")?.to_string()),
            "--seed" => {
                out.seed = next_val(args, &mut i, "--seed")?
                    .parse()
                    .map_err(|_| "invalid --seed")?;
            }
            "--mesh" => out.mesh = Some(next_val(args, &mut i, "--mesh")?.to_string()),
            "--unit" => out.unit = Some(next_val(args, &mut i, "--unit")?.to_string()),
            "--anim" => out.anim = Some(next_val(args, &mut i, "--anim")?.to_string()),
            "--width" => {
                out.width = next_val(args, &mut i, "--width")?
                    .parse()
                    .map_err(|_| "invalid --width")?;
            }
            "--height" => {
                out.height = next_val(args, &mut i, "--height")?
                    .parse()
                    .map_err(|_| "invalid --height")?;
            }
            "--render-scale" => {
                out.render_scale = next_val(args, &mut i, "--render-scale")?
                    .parse::<f32>()
                    .map_err(|_| "invalid --render-scale")?
                    .clamp(0.5, 1.0);
                out.render_scale_set = true;
            }
            "--max-tex" => {
                out.max_tex = next_val(args, &mut i, "--max-tex")?
                    .parse()
                    .map_err(|_| "invalid --max-tex")?;
            }
            "--no-compact-tex" => out.compact_tex = false,
            "--handheld" => out.handheld = true,
            "--free-cam" => out.free_cam = true,
            "--no-audio" => out.no_audio = true,
            "--no-hud" => out.no_hud = true,
            "--font" => out.font_path = Some(PathBuf::from(next_val(args, &mut i, "--font")?)),
            "--system-font" => out.system_font = true,
            "--screenshot" => {
                out.screenshot = Some(PathBuf::from(next_val(args, &mut i, "--screenshot")?));
            }
            "--save-dir" => {
                out.save_dir = Some(PathBuf::from(next_val(args, &mut i, "--save-dir")?));
            }
            "--title-screen" => out.title_screen = true,
            "--ui-screen" => {
                out.ui_screen = Some(next_val(args, &mut i, "--ui-screen")?.to_ascii_lowercase());
            }
            "--replay" => {
                out.replay = Some(PathBuf::from(next_val(args, &mut i, "--replay")?));
            }
            "--headless-sim" => out.headless_sim = true,
            "--lang" => {
                out.lang = Some(next_val(args, &mut i, "--lang")?.to_ascii_lowercase());
            }
            "--no-intro" => out.no_intro = true,
            "--frames" => {
                out.frames = Some(
                    next_val(args, &mut i, "--frames")?
                        .parse()
                        .map_err(|_| "invalid --frames")?,
                );
            }
            "--bench" => out.bench = true,
            other => return Err(format!("unknown argument: {other}\n\n{USAGE}")),
        }
        i += 1;
    }
    Ok(())
}

fn parse_inspect(args: &[String]) -> Result<InspectArgs, String> {
    let mut out = InspectArgs::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--data" => out.data = PathBuf::from(next_val(args, &mut i, "--data")?),
            "--filter" => out.filter = Some(next_val(args, &mut i, "--filter")?.to_string()),
            "--extract" => out.extract = Some(next_val(args, &mut i, "--extract")?.to_string()),
            "--out" => out.out = Some(PathBuf::from(next_val(args, &mut i, "--out")?)),
            "--dump-dat" => out.dump_dat = Some(next_val(args, &mut i, "--dump-dat")?.to_string()),
            "--list-layouts" => out.list_layouts = true,
            "--list-meshes" => out.list_meshes = true,
            "--list-units" => out.list_units = true,
            "--stats" => out.stats = true,
            "--audit" => out.audit = true,
            other => return Err(format!("unknown inspect argument: {other}")),
        }
        i += 1;
    }
    if out.data.as_os_str().is_empty() {
        return Err("inspect requires --data <DIR>".into());
    }
    Ok(out)
}

fn parse_pack(args: &[String]) -> Result<PackArgs, String> {
    let mut out = PackArgs::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" => out.input = PathBuf::from(next_val(args, &mut i, "--input")?),
            "--output" => out.output = PathBuf::from(next_val(args, &mut i, "--output")?),
            "--max-tex" => {
                out.max_tex = next_val(args, &mut i, "--max-tex")?
                    .parse()
                    .map_err(|_| "invalid --max-tex")?;
            }
            "--terrain-max-tex" => {
                out.terrain_max_tex = next_val(args, &mut i, "--terrain-max-tex")?
                    .parse()
                    .map_err(|_| "invalid --terrain-max-tex")?;
            }
            "--lod-ratio" => {
                out.lod_ratio = next_val(args, &mut i, "--lod-ratio")?
                    .parse::<f32>()
                    .map_err(|_| "invalid --lod-ratio")?
                    .clamp(0.15, 1.0);
            }
            "--max-textures" => {
                out.max_textures = Some(
                    next_val(args, &mut i, "--max-textures")?
                        .parse()
                        .map_err(|_| "invalid --max-textures")?,
                );
            }
            "--max-meshes" => {
                out.max_meshes = Some(
                    next_val(args, &mut i, "--max-meshes")?
                        .parse()
                        .map_err(|_| "invalid --max-meshes")?,
                );
            }
            "--filter" => {
                out.filter = Some(next_val(args, &mut i, "--filter")?.to_string());
            }
            "--jobs" | "-j" => {
                out.jobs = next_val(args, &mut i, "--jobs")?
                    .parse()
                    .map_err(|_| "invalid --jobs")?;
            }
            "--transcode-intro" => out.transcode_intro = true,
            other => return Err(format!("unknown pack argument: {other}")),
        }
        i += 1;
    }
    if out.input.as_os_str().is_empty() || out.output.as_os_str().is_empty() {
        return Err("pack requires --input <DIR> and --output <OUT>".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(list: &[&str]) -> Vec<String> {
        list.iter().map(|x| (*x).to_string()).collect()
    }

    #[test]
    fn cli_parses_run_inspect_and_pack() {
        match parse_args(s(&[
            "openrunic",
            "--demo-scene",
            "--width",
            "640",
            "--height",
            "360",
            "--render-scale",
            "0.75",
            "--free-cam",
            "--frames",
            "4",
        ]))
        .unwrap()
        {
            Command::Run(r) => {
                assert!(r.demo_scene && r.free_cam);
                assert_eq!((r.width, r.height, r.frames), (640, 360, Some(4)));
                assert!((r.render_scale - 0.75).abs() < 1e-5);
            }
            other => panic!("unexpected {other:?}"),
        }

        match parse_args(s(&[
            "openrunic",
            "inspect",
            "--data",
            "d",
            "--stats",
            "--list-meshes",
        ]))
        .unwrap()
        {
            Command::Inspect(i) => assert!(i.stats && i.list_meshes),
            other => panic!("unexpected {other:?}"),
        }

        match parse_args(s(&[
            "openrunic",
            "pack",
            "--input",
            "in",
            "--output",
            "out",
            "--max-tex",
            "128",
            "--lod-ratio",
            "0.5",
        ]))
        .unwrap()
        {
            Command::Pack(p) => {
                assert_eq!(p.max_tex, 128);
                assert!((p.lod_ratio - 0.5).abs() < 1e-5);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn cli_parses_gizlet_schema3_runner_protocol() {
        let tmp = std::env::temp_dir().join(format!("openrunic_runner_cli_{}", std::process::id()));
        let data_dir = tmp.join("Data");
        let pack_dir = data_dir.join(".openrunic");
        std::fs::create_dir_all(&pack_dir).unwrap();
        std::fs::write(pack_dir.join("pack.json"), b"{}").unwrap();
        let save_dir = tmp.join("saves");

        match parse_args(s(&[
            "openrunic",
            "run",
            &format!("--dir={}", tmp.display()),
            "--entry=Data/.openrunic/pack.json",
            &format!("--save={}", save_dir.display()),
            "--",
            "--render-scale",
            "0.75",
            "--frames",
            "10",
        ]))
        .unwrap()
        {
            Command::Run(r) => {
                assert_eq!(r.data.as_deref(), Some(data_dir.as_path()));
                assert_eq!(r.save_dir.as_deref(), Some(save_dir.as_path()));
                assert_eq!((r.width, r.height, r.max_tex), (640, 480, 512));
                assert!(r.handheld && r.title_screen);
                assert!((r.render_scale - 0.75).abs() < 1e-5);
                assert_eq!(r.frames, Some(10));
            }
            other => panic!("unexpected {other:?}"),
        }

        // A one-shot bench.flag in the save dir is consumed and applied.
        std::fs::create_dir_all(&save_dir).unwrap();
        let flag = save_dir.join(BENCH_FLAG_FILE);
        std::fs::write(&flag, "--layout town.layout --frames 30\n").unwrap();
        let runner_args = s(&[
            "openrunic",
            "run",
            &format!("--dir={}", tmp.display()),
            "--entry=Data/.openrunic/pack.json",
            &format!("--save={}", save_dir.display()),
        ]);
        match parse_args(runner_args.clone()).unwrap() {
            Command::Run(r) => {
                assert!(r.bench && !r.title_screen);
                assert_eq!(r.layout.as_deref(), Some("town.layout"));
                assert_eq!(r.frames, Some(30));
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(!flag.exists(), "bench.flag must be consumed");
        match parse_args(runner_args.clone()).unwrap() {
            Command::Run(r) => assert!(!r.bench && r.title_screen),
            other => panic!("unexpected {other:?}"),
        }
        // Path-taking flags are rejected (and the file is still consumed).
        std::fs::write(&flag, "--screenshot /tmp/x.ppm").unwrap();
        assert!(parse_args(runner_args).is_err());
        assert!(!flag.exists());

        // Rejects path traversal outside --dir.
        let bad = parse_args(s(&[
            "openrunic",
            "run",
            &format!("--dir={}", tmp.display()),
            "--entry=../etc/passwd",
            &format!("--save={}", save_dir.display()),
        ]));
        assert!(bad.is_err());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
