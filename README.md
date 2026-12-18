# openrunic

Clean-room, pure-Rust isometric ARPG engine targeting Runic Games / OGRE 3D asset formats (primary target: **Torchlight II**, with a `.zip` VFS extension point for **Torchlight I**), built directly on [`gizlet/game-kit`](https://github.com/gizlet/game-kit) `v0.2.1` for Gizlet Linux ARM64 handhelds and desktop (macOS/Linux).

> **Clean-room & zero-assets policy**: This repository contains **zero** copyrighted game assets, screenshots, Win32/D3D9 shims, or proprietary code. Bring your own legally owned copy of Torchlight II (or run `--demo-scene` to explore the built-in procedural courtyard).

## Workspace Crates

| Crate | Purpose |
| --- | --- |
| `crates/openrunic-formats` | Right-handed Y-up math (`perspective_rh_zo`, rays, frustum), case-insensitive VFS (`PAKS/*.PAK` + `.PAK.MAN`, `.MOD`, `.ZIP`, loose overlays), `.DAT` text (UTF-16LE/UTF-8) & compiled binary (`.DAT.ADM`) parser + localization tables, OGRE `.MESH` (v1.40/1.41/1.80) & `.SKELETON` (v1.10/1.80) with linear-blend CPU skinning, `.MATERIAL` inheritance/alias parser, DDS/PNG/TGA decoder, `.LAYOUT` recursive link expansion (cycle-guarded), `.LEVELSET` deterministic seeded stitcher, `UnitTemplate` (`BASEFILE` inheritance) / `.ANIMATION` / soundbank definitions. |
| `crates/openrunic-pack` | Offline handheld asset optimizer reusing `game-kit-pack` (`etc2`, `texpack`, `meshopt`, `binio`). Streams mip-chained ETC2 `textures.ortex`, welded + bone-seam-preserving QEM-decimated `meshes.ormsh`, `index.oridx`, and `pack.json` into `.openrunic/`. |
| `crates/openrunic-world` | Pure-CPU simulation (zero GPU deps): chunked/material-batched `WorldScene`, 2D spatial-grid `CollisionWorld`, `Entity` & cross-fading `AnimController`, smooth isometric chase / `--free-cam` camera, capped CPU billboard `ParticleSystem`, `TriggerBox` / `LogicGroup` / `Timeline` / `SkillEvent` / `Affix` substrate, minimal interactive ARPG loop, and the built-in zero-asset `demo_scene`. |
| `crates/openrunic-gfx` | Zero-`unsafe` renderer over `game-kit-gfx` (`gl` + `vk`, offline-compiled WGSL → GLSL 330 / GLES 300 / SPIR-V 1.0), desktop (per-pixel, 8 point lights, rim) and handheld (per-vertex, 4 point lights, Early-Z opaque) pipelines, ETC2 + `decode_etc2_rgba` fallback, `Rgb565` compaction, LRU VRAM cache, single-pass rendering & `--render-scale` upscale blit, stylized ARPG HUD/minimap, and `AudioEngine` over `game-kit-host::audio`. |
| `crates/openrunic-app` | `openrunic` binary CLI (`run`, `--demo-scene`, `inspect`, `pack`), SDL2/headless Vulkan startup, `gizlet-device-input` gamepad + keyboard + mouse click-to-move, and `repo_hygiene` integration test. |

## Quick Start

Run the built-in zero-asset procedural courtyard showcase:

```bash
cargo run --release -p openrunic-app -- --demo-scene
```

Inspect a game data directory (or a macOS `.app` wrapper bundle) and optionally audit every archive entry:

```bash
cargo run --release -p openrunic-app -- inspect --data "/path/to/Torchlight II" --stats --audit
```

Pack optimized handheld assets (`.openrunic/`):

```bash
cargo run --release -p openrunic-app -- pack --input "/path/to/Torchlight II" --output "/path/to/Torchlight II/.openrunic" --max-tex 256 --lod-ratio 0.65 [--max-textures N] [--max-meshes N]
```

Launch directly into an auto-discovered starter town (with loose `music/` BGM if present, or pass `--no-audio`), or preview a specific layout, mesh, or unit:

```bash
cargo run --release -p openrunic-app -- --data "/path/to/Torchlight II"
cargo run --release -p openrunic-app -- --data "/path/to/Torchlight II" --layout "MEDIA/LAYOUTS/ACT2_TOWN/1X1SINGLE_ROOM_A/ACT2_TOWN_PB_A.LAYOUT"
cargo run --release -p openrunic-app -- --data "/path/to/Torchlight II" --mesh "MEDIA/MODELS/..." --anim Idle
```

Capture an offscreen screenshot (supports `GAME_KIT_GFX_BACKEND=vk` headless Vulkan on Linux/Lavapipe):

```bash
cargo run --release -p openrunic-app -- --demo-scene --width 640 --height 360 --frames 4 --screenshot demo.ppm
```

## Controls

- **WASD / Arrow Keys / Left Stick**: Move hero (or pan camera in `--free-cam`)
- **Left Click**: Click-to-move on ground
- **Space / Gamepad A or X**: Melee attack swing
- **Right Drag / Right Stick**: Orbit camera
- **Mouse Wheel**: Zoom in/out
- **Q / E**: Fly down/up in `--free-cam`
- **Esc / Start+Select**: Quit

## License

MIT — see [LICENSE](LICENSE).
