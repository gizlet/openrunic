//! `openrunic` CLI binary and interactive runtime loop.

mod cli;
mod loader;

use std::fs;
use std::process;
use std::time::Instant;

use game_kit_gfx::{BackendPreference, GfxDevice, SamplerDesc};
use game_kit_host::input::{Button, InputHost};
use game_kit_host::sdl::{
    SdlEvent, SdlWindow, WindowConfig, SCANCODE_A, SCANCODE_D, SCANCODE_E, SCANCODE_ESCAPE,
    SCANCODE_Q, SCANCODE_S, SCANCODE_SPACE, SCANCODE_W,
};
use openrunic_formats::dat;
use openrunic_formats::vfs::Vfs;
use openrunic_gfx::audio::AudioEngine;
use openrunic_gfx::renderer::{Renderer, RendererConfig};
use openrunic_pack::{pack_dataset, PackConfig, PackedDataset};
use openrunic_world::demo_scene::{build_demo_textures, build_demo_world, TEX_RUNE_DAIS};
use openrunic_world::gameplay::SimInput;

use crate::cli::{parse_args, Command, InspectArgs, PackArgs, RunArgs, USAGE};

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
    let any_list =
        args.list_layouts || args.list_meshes || args.list_units || args.filter.is_some();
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

fn cmd_pack(args: PackArgs) -> Result<(), String> {
    let vfs = Vfs::open_game_dir(&args.input).map_err(|e| e.to_string())?;
    let cfg = PackConfig {
        max_tex: args.max_tex,
        lod_ratio: args.lod_ratio,
        max_textures: args.max_textures,
    };
    let t0 = Instant::now();
    let st = pack_dataset(&vfs, &args.output, &cfg).map_err(|e| e.to_string())?;
    println!(
        "Packed -> {} in {:.2}s",
        args.output.display(),
        t0.elapsed().as_secs_f32()
    );
    println!(
        "  textures: {} packed ({} failed), {:.2} MiB",
        st.textures_packed,
        st.textures_failed,
        st.texture_bytes_out as f64 / (1024.0 * 1024.0)
    );
    println!(
        "  meshes:   {} packed ({} failed), {} -> {} tris, {:.2} MiB",
        st.meshes_packed,
        st.meshes_failed,
        st.mesh_tris_in,
        st.mesh_tris_out,
        st.mesh_bytes_out as f64 / (1024.0 * 1024.0)
    );
    println!(
        "  index:    {} layouts, {} units, {} materials, {} skeletons",
        st.layouts_indexed, st.units_indexed, st.materials_indexed, st.skeletons_indexed
    );
    Ok(())
}

fn wants_headless_vulkan(args: &RunArgs) -> bool {
    if args.screenshot.is_none() {
        return false;
    }
    std::env::var("GAME_KIT_GFX_BACKEND")
        .map(|v| matches!(v.to_ascii_lowercase().as_str(), "vk" | "vulkan"))
        .unwrap_or(false)
}

fn cmd_run(args: RunArgs) -> Result<(), String> {
    let vfs = if let Some(ref dir) = args.data {
        Some(Vfs::open_game_dir(dir).map_err(|e| e.to_string())?)
    } else {
        None
    };
    let pack = args.data.as_deref().and_then(PackedDataset::detect);

    let mut world = if args.demo_scene {
        build_demo_world()
    } else {
        loader::load_world_from_data(vfs.as_ref().unwrap(), pack.as_ref(), &args)?
    };
    if args.free_cam {
        world.camera.free_cam = true;
    }

    let headless = wants_headless_vulkan(&args);
    let (window, mut gpu): (Option<SdlWindow>, GfxDevice) = if headless {
        (None, GfxDevice::new_vulkan_headless()?)
    } else {
        let mut wcfg = WindowConfig::new("openrunic", args.width as i32, args.height as i32);
        wcfg.hidden = args.screenshot.is_some();
        wcfg.high_dpi = args.screenshot.is_none();
        wcfg.vsync = Some(args.screenshot.is_none() && !args.bench);
        let (win, dev) = GfxDevice::create_window_and_device(&wcfg, BackendPreference::Auto)?;
        (Some(win), dev)
    };

    let mut renderer = Renderer::new(
        &mut gpu,
        RendererConfig {
            render_scale: args.render_scale,
            max_tex: args.max_tex,
            compact_textures: args.compact_tex,
            ..Default::default()
        },
    )?;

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
    let mut input_host = InputHost::new();

    let max_frames = args.frames.or_else(|| args.screenshot.as_ref().map(|_| 1));
    let mut frame_count = 0u64;
    let start = Instant::now();
    let mut last_tick = start;
    let mut bench_timer = start;
    let mut bench_frames = 0u32;
    let mut fps_est = 60.0f32;
    let mut rmb_down = false;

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
                    SdlEvent::WindowResized(w, h) => gpu.resize(w as u32, h as u32),
                    SdlEvent::KeyDown { scancode, repeat } => {
                        if scancode == SCANCODE_ESCAPE {
                            quit = true;
                        } else if scancode == SCANCODE_SPACE && !repeat {
                            sim_in.attack_pressed = true;
                        }
                    }
                    SdlEvent::MouseButtonDown { button: 1, x, y } => {
                        let gy = world
                            .player()
                            .map(|p| p.transform.position.y)
                            .unwrap_or(world.collision.default_ground_y);
                        sim_in.click_ground = world
                            .camera
                            .pick_ground(x as f32, y as f32, dw as f32, dh as f32, gy);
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
            let (rx, ry) = gframe.mapped.sticks[1];
            sim_in.orbit_delta[0] -= rx * dt * 2.2;
            sim_in.orbit_delta[1] += ry * dt * 1.5;
            if gframe.presses[Button::A as usize] || gframe.presses[Button::X as usize] {
                sim_in.attack_pressed = true;
            }
            if gframe.mapped.down(Button::Start) && gframe.mapped.down(Button::Select) {
                quit = true;
            }

            // Direct WASD / Q / E desktop bindings
            if win.key_down(SCANCODE_A) {
                sim_in.move_axis[0] -= 1.0;
            }
            if win.key_down(SCANCODE_D) {
                sim_in.move_axis[0] += 1.0;
            }
            if win.key_down(SCANCODE_W) {
                sim_in.move_axis[1] += 1.0;
            }
            if win.key_down(SCANCODE_S) {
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

        let _events = world.step(dt, &sim_in);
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
                "saved {} ({}x{}, scale={:.2}, backend={}, draws={}, tris={})",
                out_path.display(),
                args.width,
                args.height,
                args.render_scale,
                st.backend_tag,
                st.draw_calls,
                st.triangles
            );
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
            gpu.commit();
            if let Some(ref win) = window {
                win.swap();
            }
            st
        };

        if let Some(ref win) = window {
            audio.pump(win);
        }

        bench_frames += 1;
        let elapsed = bench_timer.elapsed().as_secs_f32();
        if elapsed >= 0.5 {
            fps_est = bench_frames as f32 / elapsed;
            if args.bench {
                println!(
                    "[bench] {} {:.1} FPS | draws={} | tris={} | vram={:.1} MiB",
                    stats.backend_tag,
                    fps_est,
                    stats.draw_calls,
                    stats.triangles,
                    stats.vram_bytes as f32 / (1024.0 * 1024.0)
                );
            }
            bench_timer = Instant::now();
            bench_frames = 0;
        }

        if is_last {
            break;
        }
    }

    renderer.destroy(&mut gpu);
    Ok(())
}
