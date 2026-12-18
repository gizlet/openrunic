//! Console-first ARPG UI screens, world-space overhead HP bars, floating combat text, and
//! context prompts rendered through [`HudBatch`] and [`FontAtlas`] (ASCII-clean for fast startup).

use game_kit_host::font::FontAtlas;
use openrunic_formats::math::{Mat4, Vec3};
use openrunic_world::entity::{EntityKind, Faction};
use openrunic_world::GameWorld;

use crate::hud::{build_arpg_hud, HudBatch};
use crate::renderer::FrameStats;

const BRONZE: [f32; 4] = [0.68, 0.52, 0.26, 0.96];
const GOLD: [f32; 4] = [0.98, 0.86, 0.52, 1.0];
const GOLD_HI: [f32; 4] = [1.0, 0.94, 0.68, 1.0];
const TEXT_MAIN: [f32; 4] = [0.90, 0.92, 0.96, 0.98];
const TEXT_DIM: [f32; 4] = [0.64, 0.70, 0.80, 0.92];
const PANEL_BG: [f32; 4] = [0.05, 0.06, 0.11, 0.86];
const ROW_HI: [f32; 4] = [0.24, 0.19, 0.10, 0.92];
const DIM_BG: [f32; 4] = [0.02, 0.03, 0.06, 0.58];

#[derive(Clone, Copy, Debug)]
pub struct ClassCard<'a> {
    pub name: &'a str,
    pub role: &'a str,
    pub weapon: &'a str,
    pub accent: [f32; 4],
    pub hp: f32,
    pub mp: f32,
    pub dmg: f32,
    pub spd: f32,
}

#[derive(Clone, Copy, Debug)]
pub enum UiScreen<'a> {
    Playing,
    MainMenu {
        cursor: usize,
        items: &'a [&'a str],
        subtitle: &'a str,
    },
    ClassSelect {
        cursor: usize,
        classes: &'a [ClassCard<'a>],
    },
    ZoneSelect {
        cursor: usize,
        zones: &'a [&'a str],
    },
    Paused {
        cursor: usize,
        items: &'a [&'a str],
        show_controls: bool,
    },
    Inventory {
        cursor: usize,
    },
    NpcDialog {
        speaker: &'a str,
        body: &'a str,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct UiOverlay<'a> {
    pub screen: UiScreen<'a>,
    pub interact_prompt: Option<&'a str>,
    pub toast: Option<(&'a str, f32)>,
}

/// Project a world-space point into top-left screen pixels using a column-major RH zero-to-one
/// `view_proj` matrix.
pub fn project_world(pos: Vec3, vp: &Mat4, width: f32, height: f32) -> Option<(f32, f32)> {
    let m = vp.to_cols_array();
    let cx = m[0] * pos.x + m[4] * pos.y + m[8] * pos.z + m[12];
    let cy = m[1] * pos.x + m[5] * pos.y + m[9] * pos.z + m[13];
    let cz = m[2] * pos.x + m[6] * pos.y + m[10] * pos.z + m[14];
    let cw = m[3] * pos.x + m[7] * pos.y + m[11] * pos.z + m[15];
    if cw <= 0.1 {
        return None;
    }
    let inv_w = 1.0 / cw;
    let ndc_x = cx * inv_w;
    let ndc_y = cy * inv_w;
    let ndc_z = cz * inv_w;
    if !(-1.1..=1.1).contains(&ndc_x)
        || !(-1.1..=1.1).contains(&ndc_y)
        || !(0.0..=1.0).contains(&ndc_z)
    {
        return None;
    }
    let sx = (ndc_x * 0.5 + 0.5) * width;
    let sy = (0.5 - ndc_y * 0.5) * height;
    Some((sx, sy))
}

#[allow(clippy::too_many_arguments)]
pub fn build_ui_frame(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    vp: &Mat4,
    cam_eye: Vec3,
    world: &GameWorld,
    stats: &FrameStats,
    overlay: Option<&UiOverlay<'_>>,
) {
    let s = (height / 360.0).clamp(0.75, 2.5);
    let screen = overlay.map(|o| o.screen).unwrap_or(UiScreen::Playing);
    let is_title_flow = matches!(
        screen,
        UiScreen::MainMenu { .. } | UiScreen::ClassSelect { .. }
    );

    if is_title_flow {
        batch.clear();
    } else {
        build_arpg_hud(batch, atlas, width, height, world, stats);
        draw_world_overlays(batch, atlas, width, height, s, vp, cam_eye, world);
        draw_profile_strip(batch, atlas, width, height, s, world);
    }

    match screen {
        UiScreen::Playing => {
            if let Some(prompt) = overlay.and_then(|o| o.interact_prompt) {
                draw_interact_prompt(batch, atlas, width, height, s, prompt);
            }
        }
        UiScreen::MainMenu {
            cursor,
            items,
            subtitle,
        } => draw_main_menu(batch, atlas, width, height, s, cursor, items, subtitle),
        UiScreen::ClassSelect { cursor, classes } => {
            draw_class_select(batch, atlas, width, height, s, cursor, classes)
        }
        UiScreen::ZoneSelect { cursor, zones } => {
            draw_zone_select(batch, atlas, width, height, s, cursor, zones)
        }
        UiScreen::Paused {
            cursor,
            items,
            show_controls,
        } => draw_pause_menu(batch, atlas, width, height, s, cursor, items, show_controls),
        UiScreen::Inventory { cursor } => {
            draw_inventory(batch, atlas, width, height, s, world, cursor)
        }
        UiScreen::NpcDialog { speaker, body } => {
            draw_npc_dialog(batch, atlas, width, height, s, speaker, body)
        }
    }

    if let Some((msg, alpha)) = overlay.and_then(|o| o.toast) {
        if alpha > 0.02 {
            draw_toast(batch, atlas, width, s, msg, alpha.clamp(0.0, 1.0));
        }
    }
}

fn draw_centered_text(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    cx: f32,
    y: f32,
    scale: f32,
    color: [f32; 4],
    text: &str,
) {
    let tw = atlas.measure_text(text, scale);
    batch.text(atlas, cx - tw * 0.5, y, scale, color, text);
}

fn draw_hint_bar(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    text: &str,
) {
    let bh = 20.0 * s;
    let by = height - bh;
    batch.rect(atlas, 0.0, by, width, bh, [0.03, 0.04, 0.08, 0.80]);
    batch.rect(
        atlas,
        0.0,
        by,
        width,
        (1.0 * s).max(1.0),
        [BRONZE[0], BRONZE[1], BRONZE[2], 0.55],
    );
    draw_centered_text(
        batch,
        atlas,
        width * 0.5,
        by + 5.0 * s,
        0.68 * s,
        TEXT_DIM,
        text,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_world_overlays(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    vp: &Mat4,
    cam_eye: Vec3,
    world: &GameWorld,
) {
    // Overhead HP bars for hostile monsters (and damaged friendly NPCs) within 26m.
    for e in &world.entities {
        if !e.is_alive() || e.kind == EntityKind::Player || e.kind == EntityKind::Prop {
            continue;
        }
        let damaged = e.hp < e.max_hp - 0.5;
        if e.faction != Faction::Hostile && !damaged {
            continue;
        }
        let dist = e.transform.position.distance(cam_eye);
        if dist > 26.0 {
            continue;
        }
        let head = e.transform.position + Vec3::new(0.0, 2.05, 0.0);
        let Some((sx, sy)) = project_world(head, vp, width, height) else {
            continue;
        };
        let bw = 38.0 * s;
        let bh = 4.5 * s;
        let frac = (e.hp / e.max_hp.max(1.0)).clamp(0.0, 1.0);
        batch.rect(
            batch_atlas_ref(atlas),
            sx - bw * 0.5 - 1.0,
            sy - 1.0,
            bw + 2.0,
            bh + 2.0,
            [0.02, 0.02, 0.04, 0.85],
        );
        let col = if e.faction == Faction::Hostile {
            [0.92, 0.20, 0.18, 0.96]
        } else {
            [0.30, 0.86, 0.42, 0.96]
        };
        batch.rect(
            batch_atlas_ref(atlas),
            sx - bw * 0.5,
            sy,
            bw * frac,
            bh,
            col,
        );
        if (damaged || dist < 12.0) && !e.name.trim().is_empty() {
            let short = atlas.truncate_to_width(&e.name, 0.58 * s, 96.0 * s);
            draw_centered_text(batch, atlas, sx, sy - 10.0 * s, 0.58 * s, TEXT_MAIN, &short);
        }
    }

    // Floating combat & reward text.
    for ft in &world.floating_texts {
        let Some((sx, sy)) = project_world(ft.pos, vp, width, height) else {
            continue;
        };
        let t = (ft.age / ft.lifetime.max(0.1)).clamp(0.0, 1.0);
        let alpha = (1.0 - t * t).clamp(0.0, 1.0);
        let col = [ft.color[0], ft.color[1], ft.color[2], ft.color[3] * alpha];
        draw_centered_text(batch, atlas, sx, sy, 0.78 * s, col, &ft.text);
    }
}

#[inline]
fn batch_atlas_ref(atlas: &FontAtlas) -> &FontAtlas {
    atlas
}

fn draw_profile_strip(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    world: &GameWorld,
) {
    let Some(_) = world.player() else {
        return;
    };
    let pad = 10.0 * s;
    let bar_w = 188.0 * s;
    let bar_h = 30.0 * s;
    let cx = width * 0.5;
    let bar_y = height - pad - bar_h - 4.0 * s;

    // Thin XP progress bar along the bottom edge of the action bar.
    let xp_frac =
        (world.profile.xp as f32 / world.profile.xp_to_next().max(1) as f32).clamp(0.0, 1.0);
    let xp_y = bar_y + bar_h + 1.5 * s;
    batch.rect(
        atlas,
        cx - bar_w * 0.5,
        xp_y,
        bar_w,
        3.0 * s,
        [0.06, 0.06, 0.10, 0.9],
    );
    batch.rect(
        atlas,
        cx - bar_w * 0.5,
        xp_y,
        bar_w * xp_frac,
        3.0 * s,
        [0.92, 0.74, 0.24, 0.96],
    );

    // Compact level / class / gold label right above the action bar.
    let info = format!(
        "Lv.{} {}  |  {} G",
        world.profile.level, world.profile.class_name, world.profile.gold
    );
    let tw = atlas.measure_text(&info, 0.62 * s);
    let pw = tw + 12.0 * s;
    let ph = 13.0 * s;
    let py = bar_y - ph - 3.0 * s;
    batch.rect(atlas, cx - pw * 0.5, py, pw, ph, [0.05, 0.06, 0.11, 0.72]);
    draw_centered_text(batch, atlas, cx, py + 2.5 * s, 0.62 * s, GOLD, &info);
}

fn draw_interact_prompt(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    prompt: &str,
) {
    let label = format!("[A / F] {prompt}");
    let tw = atlas.measure_text(&label, 0.76 * s);
    let pw = (tw + 20.0 * s).min(width - 24.0 * s);
    let ph = 20.0 * s;
    let cx = width * 0.5;
    let py = height - 86.0 * s;
    batch.rect(atlas, cx - pw * 0.5, py, pw, ph, [0.06, 0.07, 0.13, 0.88]);
    batch.border_rect(atlas, cx - pw * 0.5, py, pw, ph, (1.2 * s).max(1.0), GOLD);
    let clipped = atlas.truncate_to_width(&label, 0.76 * s, pw - 12.0 * s);
    draw_centered_text(batch, atlas, cx, py + 5.0 * s, 0.76 * s, GOLD_HI, &clipped);
}

fn draw_toast(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    s: f32,
    msg: &str,
    alpha: f32,
) {
    let tw = atlas.measure_text(msg, 0.80 * s);
    let pw = (tw + 24.0 * s).min(width - 32.0 * s);
    let ph = 22.0 * s;
    let cx = width * 0.5;
    let py = 20.0 * s;
    batch.rect(
        atlas,
        cx - pw * 0.5,
        py,
        pw,
        ph,
        [0.06, 0.07, 0.13, 0.86 * alpha],
    );
    batch.border_rect(
        atlas,
        cx - pw * 0.5,
        py,
        pw,
        ph,
        (1.2 * s).max(1.0),
        [GOLD[0], GOLD[1], GOLD[2], 0.92 * alpha],
    );
    let clipped = atlas.truncate_to_width(msg, 0.80 * s, pw - 12.0 * s);
    draw_centered_text(
        batch,
        atlas,
        cx,
        py + 5.5 * s,
        0.80 * s,
        [GOLD_HI[0], GOLD_HI[1], GOLD_HI[2], alpha],
        &clipped,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_main_menu(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    cursor: usize,
    items: &[&str],
    subtitle: &str,
) {
    batch.rect(atlas, 0.0, 0.0, width, height, [0.02, 0.03, 0.06, 0.42]);
    let cx = width * 0.5;
    let title_y = height * 0.16;

    // Emblem plaque
    let ew = 260.0 * s;
    let eh = 56.0 * s;
    batch.rect(
        atlas,
        cx - ew * 0.5,
        title_y,
        ew,
        eh,
        [0.05, 0.05, 0.10, 0.82],
    );
    batch.border_rect(
        atlas,
        cx - ew * 0.5,
        title_y,
        ew,
        eh,
        (2.0 * s).max(1.5),
        GOLD,
    );
    draw_centered_text(
        batch,
        atlas,
        cx,
        title_y + 11.0 * s,
        2.05 * s,
        GOLD_HI,
        "OPENRUNIC",
    );
    draw_centered_text(
        batch,
        atlas,
        cx,
        title_y + 39.0 * s,
        0.68 * s,
        TEXT_DIM,
        subtitle,
    );

    // Menu box
    let row_h = 24.0 * s;
    let mw = 196.0 * s;
    let mh = items.len() as f32 * row_h + 18.0 * s;
    let my = title_y + eh + 24.0 * s;
    batch.rect(atlas, cx - mw * 0.5, my, mw, mh, PANEL_BG);
    batch.border_rect(atlas, cx - mw * 0.5, my, mw, mh, (1.5 * s).max(1.0), BRONZE);
    for (i, label) in items.iter().enumerate() {
        let ry = my + 9.0 * s + i as f32 * row_h;
        let sel = i == cursor;
        if sel {
            batch.rect(
                atlas,
                cx - mw * 0.5 + 6.0 * s,
                ry,
                mw - 12.0 * s,
                row_h - 3.0 * s,
                ROW_HI,
            );
            batch.border_rect(
                atlas,
                cx - mw * 0.5 + 6.0 * s,
                ry,
                mw - 12.0 * s,
                row_h - 3.0 * s,
                (1.0 * s).max(1.0),
                GOLD,
            );
        }
        let col = if sel { GOLD_HI } else { TEXT_MAIN };
        let txt = if sel {
            format!("> {label} <")
        } else {
            (*label).to_string()
        };
        draw_centered_text(batch, atlas, cx, ry + 6.0 * s, 0.86 * s, col, &txt);
    }

    draw_hint_bar(
        batch,
        atlas,
        width,
        height,
        s,
        "[D-Pad / Stick] Navigate   [A / Enter] Select   [Start+Sel] Quit",
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_class_select(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    cursor: usize,
    classes: &[ClassCard<'_>],
) {
    batch.rect(atlas, 0.0, 0.0, width, height, [0.02, 0.03, 0.07, 0.58]);
    let cx = width * 0.5;
    draw_centered_text(
        batch,
        atlas,
        cx,
        24.0 * s,
        1.35 * s,
        GOLD_HI,
        "CHOOSE YOUR HERO",
    );
    draw_centered_text(
        batch,
        atlas,
        cx,
        45.0 * s,
        0.70 * s,
        TEXT_DIM,
        "Select a starting class and weapon",
    );

    let gap = 10.0 * s;
    let cw = 186.0 * s;
    let ch = 104.0 * s;
    let grid_w = cw * 2.0 + gap;
    let gx0 = cx - grid_w * 0.5;
    let gy0 = 66.0 * s;

    let draw_stat = |batch: &mut HudBatch,
                     atlas: &mut FontAtlas,
                     x: f32,
                     y: f32,
                     lbl: &str,
                     val: f32,
                     max_v: f32,
                     col: [f32; 4]| {
        batch.text(atlas, x, y, 0.62 * s, TEXT_DIM, lbl);
        let bx = x + 32.0 * s;
        let bw = cw - 72.0 * s;
        let bh = 5.5 * s;
        batch.rect(atlas, bx, y + 1.5 * s, bw, bh, [0.10, 0.12, 0.18, 0.95]);
        batch.rect(
            atlas,
            bx,
            y + 1.5 * s,
            bw * (val / max_v).clamp(0.0, 1.0),
            bh,
            col,
        );
        batch.text(
            atlas,
            bx + bw + 5.0 * s,
            y,
            0.60 * s,
            TEXT_MAIN,
            &if max_v < 20.0 {
                format!("{val:.1}")
            } else {
                format!("{val:.0}")
            },
        );
    };

    for (i, c) in classes.iter().take(4).enumerate() {
        let col_i = i % 2;
        let row_i = i / 2;
        let x = gx0 + col_i as f32 * (cw + gap);
        let y = gy0 + row_i as f32 * (ch + gap);
        let sel = i == cursor;
        batch.rect(
            atlas,
            x,
            y,
            cw,
            ch,
            if sel {
                [0.10, 0.09, 0.13, 0.94]
            } else {
                PANEL_BG
            },
        );
        batch.rect(atlas, x, y, cw, 4.0 * s, c.accent);
        batch.border_rect(
            atlas,
            x,
            y,
            cw,
            ch,
            if sel {
                (2.2 * s).max(2.0)
            } else {
                (1.2 * s).max(1.0)
            },
            if sel { GOLD_HI } else { BRONZE },
        );
        batch.text(
            atlas,
            x + 9.0 * s,
            y + 10.0 * s,
            1.0 * s,
            if sel { GOLD_HI } else { TEXT_MAIN },
            c.name,
        );
        batch.text(atlas, x + 9.0 * s, y + 26.0 * s, 0.62 * s, TEXT_DIM, c.role);
        batch.text(
            atlas,
            x + 9.0 * s,
            y + 38.0 * s,
            0.60 * s,
            GOLD,
            &format!("Weapon: {}", c.weapon),
        );
        draw_stat(
            batch,
            atlas,
            x + 9.0 * s,
            y + 54.0 * s,
            "HP",
            c.hp,
            150.0,
            [0.88, 0.22, 0.22, 0.95],
        );
        draw_stat(
            batch,
            atlas,
            x + 9.0 * s,
            y + 66.0 * s,
            "MP",
            c.mp,
            130.0,
            [0.22, 0.48, 0.94, 0.95],
        );
        draw_stat(
            batch,
            atlas,
            x + 9.0 * s,
            y + 78.0 * s,
            "DMG",
            c.dmg,
            40.0,
            [0.96, 0.66, 0.22, 0.95],
        );
        draw_stat(
            batch,
            atlas,
            x + 9.0 * s,
            y + 90.0 * s,
            "SPD",
            c.spd,
            9.0,
            [0.34, 0.88, 0.48, 0.95],
        );
    }

    draw_hint_bar(
        batch,
        atlas,
        width,
        height,
        s,
        "[D-Pad] Pick Class   [A / Enter] Start Adventure   [B / Esc] Back",
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_zone_select(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    cursor: usize,
    zones: &[&str],
) {
    batch.rect(atlas, 0.0, 0.0, width, height, DIM_BG);
    let cx = width * 0.5;
    let mw = 300.0 * s;
    let row_h = 24.0 * s;
    let mh = zones.len() as f32 * row_h + 44.0 * s;
    let my = (height - mh) * 0.5 - 8.0 * s;
    batch.rect(atlas, cx - mw * 0.5, my, mw, mh, PANEL_BG);
    batch.border_rect(atlas, cx - mw * 0.5, my, mw, mh, (1.8 * s).max(1.2), GOLD);
    draw_centered_text(
        batch,
        atlas,
        cx,
        my + 10.0 * s,
        1.05 * s,
        GOLD_HI,
        "SELECT WAYPOINT ZONE",
    );
    for (i, z) in zones.iter().enumerate() {
        let ry = my + 34.0 * s + i as f32 * row_h;
        let sel = i == cursor;
        if sel {
            batch.rect(
                atlas,
                cx - mw * 0.5 + 8.0 * s,
                ry,
                mw - 16.0 * s,
                row_h - 3.0 * s,
                ROW_HI,
            );
            batch.border_rect(
                atlas,
                cx - mw * 0.5 + 8.0 * s,
                ry,
                mw - 16.0 * s,
                row_h - 3.0 * s,
                1.0,
                GOLD,
            );
        }
        let label = atlas.truncate_to_width(z, 0.78 * s, mw - 36.0 * s);
        draw_centered_text(
            batch,
            atlas,
            cx,
            ry + 6.0 * s,
            0.78 * s,
            if sel { GOLD_HI } else { TEXT_MAIN },
            &label,
        );
    }
    draw_hint_bar(
        batch,
        atlas,
        width,
        height,
        s,
        "[D-Pad] Select   [A / Enter] Travel   [B / Esc] Back",
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_pause_menu(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    cursor: usize,
    items: &[&str],
    show_controls: bool,
) {
    batch.rect(atlas, 0.0, 0.0, width, height, DIM_BG);
    let cx = width * 0.5;
    if show_controls {
        let cw = 320.0 * s;
        let ch = 176.0 * s;
        let cy = (height - ch) * 0.5;
        batch.rect(atlas, cx - cw * 0.5, cy, cw, ch, PANEL_BG);
        batch.border_rect(atlas, cx - cw * 0.5, cy, cw, ch, (1.8 * s).max(1.2), GOLD);
        draw_centered_text(
            batch,
            atlas,
            cx,
            cy + 12.0 * s,
            1.05 * s,
            GOLD_HI,
            "CONTROLS",
        );
        let rows = [
            ("Move", "Left Stick / D-Pad / WASD / Click"),
            ("Interact / Attack", "A (context) / F / E"),
            ("Melee Attack", "X / Space"),
            ("Camera Orbit / Zoom", "Right Stick / RMB / L1-R1 / Wheel"),
            ("Character / Bag", "Select / I / Tab"),
            ("Pause Menu", "Start / Esc"),
            ("Quick Quit", "Hold Start + Select"),
        ];
        for (i, (k, v)) in rows.iter().enumerate() {
            let ry = cy + 38.0 * s + i as f32 * 17.0 * s;
            batch.text(atlas, cx - cw * 0.5 + 14.0 * s, ry, 0.68 * s, GOLD, k);
            batch.text(atlas, cx - cw * 0.5 + 124.0 * s, ry, 0.64 * s, TEXT_MAIN, v);
        }
        draw_hint_bar(
            batch,
            atlas,
            width,
            height,
            s,
            "[A / B / Esc] Return to Pause Menu",
        );
        return;
    }

    let row_h = 22.0 * s;
    let mw = 210.0 * s;
    let mh = items.len() as f32 * row_h + 44.0 * s;
    let my = (height - mh) * 0.5 - 6.0 * s;
    batch.rect(atlas, cx - mw * 0.5, my, mw, mh, PANEL_BG);
    batch.border_rect(atlas, cx - mw * 0.5, my, mw, mh, (1.8 * s).max(1.2), GOLD);
    draw_centered_text(batch, atlas, cx, my + 10.0 * s, 1.10 * s, GOLD_HI, "PAUSED");
    for (i, label) in items.iter().enumerate() {
        let ry = my + 34.0 * s + i as f32 * row_h;
        let sel = i == cursor;
        if sel {
            batch.rect(
                atlas,
                cx - mw * 0.5 + 8.0 * s,
                ry,
                mw - 16.0 * s,
                row_h - 3.0 * s,
                ROW_HI,
            );
            batch.border_rect(
                atlas,
                cx - mw * 0.5 + 8.0 * s,
                ry,
                mw - 16.0 * s,
                row_h - 3.0 * s,
                1.0,
                GOLD,
            );
        }
        draw_centered_text(
            batch,
            atlas,
            cx,
            ry + 5.5 * s,
            0.80 * s,
            if sel { GOLD_HI } else { TEXT_MAIN },
            label,
        );
    }
    draw_hint_bar(
        batch,
        atlas,
        width,
        height,
        s,
        "[D-Pad] Select   [A / Enter] Confirm   [B / Start / Esc] Resume",
    );
}

const STARTER_BAG: [Option<(&str, &str, [f32; 4])>; 16] = [
    Some((
        "HP",
        "Health Potion (restores vitality)",
        [0.88, 0.20, 0.22, 0.95],
    )),
    Some((
        "MP",
        "Mana Potion (restores ember)",
        [0.22, 0.46, 0.94, 0.95],
    )),
    Some(("TP", "Town Portal Scroll", [0.36, 0.88, 1.0, 0.95])),
    Some(("ID", "Identify Scroll", [0.96, 0.78, 0.28, 0.95])),
    Some(("EM", "Rough Ember Shard", [0.76, 0.36, 0.98, 0.95])),
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
];

fn draw_inventory(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    world: &GameWorld,
    cursor: usize,
) {
    batch.rect(atlas, 0.0, 0.0, width, height, DIM_BG);
    let pw = 360.0 * s;
    let ph = 204.0 * s;
    let px = (width - pw) * 0.5;
    let py = (height - ph) * 0.5 - 6.0 * s;
    batch.rect(atlas, px, py, pw, ph, PANEL_BG);
    batch.border_rect(atlas, px, py, pw, ph, (1.8 * s).max(1.2), GOLD);
    draw_centered_text(
        batch,
        atlas,
        px + pw * 0.5,
        py + 9.0 * s,
        1.05 * s,
        GOLD_HI,
        "CHARACTER & PACK",
    );

    // Left column: character stats
    let lx = px + 14.0 * s;
    let ly = py + 32.0 * s;
    let (hp, max_hp, mp, max_mp, dmg) = world
        .player()
        .map(|p| (p.hp, p.max_hp, p.mp, p.max_mp, p.damage))
        .unwrap_or((100.0, 100.0, 50.0, 50.0, 25.0));
    let prof = &world.profile;
    let lines = [
        format!("Hero:   {}", prof.name),
        format!("Class:  {}", prof.class_name),
        format!("Level:  {}", prof.level),
        format!("XP:     {} / {}", prof.xp, prof.xp_to_next()),
        format!("HP:     {:.0} / {:.0}", hp, max_hp),
        format!("MP:     {:.0} / {:.0}", mp, max_mp),
        format!("Damage: {:.0}", dmg),
        format!("Gold:   {}", prof.gold),
        format!("Weapon: {}", prof.weapon_name),
        format!("Zones:  {} visited", prof.visited_zones.len()),
    ];
    for (i, ln) in lines.iter().enumerate() {
        let col = if i < 2 || i == 7 || i == 8 {
            GOLD
        } else {
            TEXT_MAIN
        };
        let clipped = atlas.truncate_to_width(ln, 0.68 * s, 168.0 * s);
        batch.text(atlas, lx, ly + i as f32 * 14.0 * s, 0.68 * s, col, &clipped);
    }

    // Divider
    batch.rect(
        atlas,
        px + 190.0 * s,
        ly,
        1.0,
        ph - 62.0 * s,
        [BRONZE[0], BRONZE[1], BRONZE[2], 0.5],
    );

    // Right column: 4x4 bag grid
    let rx = px + 206.0 * s;
    let slot = 30.0 * s;
    let gap = 5.0 * s;
    for (i, &item) in STARTER_BAG.iter().enumerate() {
        let c = i % 4;
        let r = i / 4;
        let sx = rx + c as f32 * (slot + gap);
        let sy = ly + r as f32 * (slot + gap);
        let sel = i == cursor % 16;
        batch.rect(
            atlas,
            sx,
            sy,
            slot,
            slot,
            if sel {
                ROW_HI
            } else {
                [0.09, 0.10, 0.16, 0.96]
            },
        );
        if let Some((tag, _, accent)) = item {
            batch.rect(
                atlas,
                sx + 4.0 * s,
                sy + 4.0 * s,
                slot - 8.0 * s,
                5.0 * s,
                accent,
            );
            draw_centered_text(
                batch,
                atlas,
                sx + slot * 0.5,
                sy + 13.0 * s,
                0.72 * s,
                TEXT_MAIN,
                tag,
            );
        }
        batch.border_rect(
            atlas,
            sx,
            sy,
            slot,
            slot,
            if sel { 2.0 } else { 1.0 },
            if sel { GOLD_HI } else { BRONZE },
        );
    }

    // Selected slot tooltip strip
    let tip = match STARTER_BAG[cursor % 16] {
        Some((_, desc, _)) => desc,
        None => "Empty pack slot",
    };
    batch.rect(
        atlas,
        px + 12.0 * s,
        py + ph - 24.0 * s,
        pw - 24.0 * s,
        16.0 * s,
        [0.03, 0.04, 0.08, 0.92],
    );
    draw_centered_text(
        batch,
        atlas,
        px + pw * 0.5,
        py + ph - 20.5 * s,
        0.66 * s,
        GOLD_HI,
        tip,
    );

    draw_hint_bar(
        batch,
        atlas,
        width,
        height,
        s,
        "[D-Pad] Inspect Slot   [B / Select / I / Esc] Close",
    );
}

fn draw_npc_dialog(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    speaker: &str,
    body: &str,
) {
    let bw = (width - 60.0 * s).min(420.0 * s);
    let bh = 74.0 * s;
    let bx = (width - bw) * 0.5;
    let by = height - bh - 76.0 * s;
    batch.rect(atlas, bx, by, bw, bh, [0.05, 0.06, 0.12, 0.94]);
    batch.border_rect(atlas, bx, by, bw, bh, (1.8 * s).max(1.2), GOLD);
    batch.text(
        atlas,
        bx + 12.0 * s,
        by + 9.0 * s,
        0.92 * s,
        GOLD_HI,
        speaker,
    );
    batch.rect(
        atlas,
        bx + 12.0 * s,
        by + 23.0 * s,
        bw - 24.0 * s,
        1.0,
        [BRONZE[0], BRONZE[1], BRONZE[2], 0.55],
    );

    // Simple word wrap for 1-3 lines.
    let max_w = bw - 24.0 * s;
    let mut line = String::new();
    let mut row = 0usize;
    for word in body.split_whitespace() {
        let cand = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if atlas.measure_text(&cand, 0.72 * s) > max_w && !line.is_empty() {
            batch.text(
                atlas,
                bx + 12.0 * s,
                by + 30.0 * s + row as f32 * 13.0 * s,
                0.72 * s,
                TEXT_MAIN,
                &line,
            );
            row += 1;
            if row >= 3 {
                line.clear();
                break;
            }
            line = word.to_string();
        } else {
            line = cand;
        }
    }
    if !line.is_empty() && row < 3 {
        batch.text(
            atlas,
            bx + 12.0 * s,
            by + 30.0 * s + row as f32 * 13.0 * s,
            0.72 * s,
            TEXT_MAIN,
            &line,
        );
    }
    let prompt = "[A / B] Close";
    let pw = atlas.measure_text(prompt, 0.62 * s);
    batch.text(
        atlas,
        bx + bw - pw - 10.0 * s,
        by + bh - 14.0 * s,
        0.62 * s,
        GOLD,
        prompt,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use openrunic_world::demo_scene::build_demo_world;

    #[test]
    fn all_ui_screens_build_valid_geometry() {
        let mut atlas = FontAtlas::bitmap_only();
        let mut batch = HudBatch::default();
        let mut world = build_demo_world();
        world.push_floating_text(Vec3::new(0.0, 2.0, 0.0), "-25", [1.0, 0.9, 0.3, 1.0]);
        let vp = world.camera.view_proj(640.0 / 480.0);
        let eye = world.camera.eye();
        let stats = FrameStats {
            backend_tag: "TEST",
            fps: 30.0,
            ..Default::default()
        };
        let menu_items = ["Continue", "New Game", "Select Zone", "Quit"];
        let cards = [ClassCard {
            name: "Berserker",
            role: "Melee",
            weapon: "Iron Axe",
            accent: [1.0, 0.3, 0.3, 1.0],
            hp: 115.0,
            mp: 65.0,
            dmg: 34.0,
            spd: 7.6,
        }];
        let zones = ["Estherian Enclave", "Crows' Pass"];
        let screens = [
            UiScreen::Playing,
            UiScreen::MainMenu {
                cursor: 0,
                items: &menu_items,
                subtitle: "ENGINE",
            },
            UiScreen::ClassSelect {
                cursor: 0,
                classes: &cards,
            },
            UiScreen::ZoneSelect {
                cursor: 1,
                zones: &zones,
            },
            UiScreen::Paused {
                cursor: 0,
                items: &menu_items,
                show_controls: false,
            },
            UiScreen::Paused {
                cursor: 0,
                items: &menu_items,
                show_controls: true,
            },
            UiScreen::Inventory { cursor: 2 },
            UiScreen::NpcDialog {
                speaker: "Commander",
                body: "Welcome back to the enclave, traveler.",
            },
        ];
        for sc in screens {
            let ov = UiOverlay {
                screen: sc,
                interact_prompt: Some("Talk: Commander"),
                toast: Some(("Game saved!", 0.9)),
            };
            build_ui_frame(
                &mut batch,
                &mut atlas,
                640.0,
                480.0,
                &vp,
                eye,
                &world,
                &stats,
                Some(&ov),
            );
            assert!(!batch.vertices.is_empty());
            assert_eq!(batch.indices.len() % 3, 0);
        }
    }
}
