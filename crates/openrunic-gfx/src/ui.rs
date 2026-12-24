//! Console-first ARPG UI screens backed by official `.imageset` sprites (with clean fallback
//! geometry when running `--demo-scene`), English & Simplified Chinese localization, world-space
//! overhead HP bars, floating combat text, pet corner widget, quest tracker, and tutorial cards.

use std::collections::HashMap;

use game_kit_host::font::FontAtlas;
use openrunic_formats::math::{Mat4, Vec3};
use openrunic_world::entity::{EntityKind, Faction};
use openrunic_world::{
    skill_tree_names, GameWorld, ItemKind, MonsterTier, SkillKind, ALL_EQUIP_SLOTS, MAX_BAG_SLOTS,
};

use crate::hud::{
    build_arpg_hud_with_art, HudArt, HudBatch, UiType, HUD_BAR_H_UNIT, HUD_BAR_W_UNIT,
    HUD_SLOT_GAP_UNIT, HUD_SLOT_SZ_UNIT, HUD_TEL_H_UNIT,
};
pub use crate::hud::{NineSlice, SpriteRef};
use crate::renderer::FrameStats;

const BRONZE: [f32; 4] = [0.68, 0.52, 0.26, 0.96];
const GOLD: [f32; 4] = [0.98, 0.86, 0.52, 1.0];
const GOLD_HI: [f32; 4] = [1.0, 0.94, 0.68, 1.0];
const TEXT_MAIN: [f32; 4] = [0.92, 0.93, 0.97, 0.98];
const TEXT_DIM: [f32; 4] = [0.68, 0.74, 0.84, 0.94];
const PANEL_BG: [f32; 4] = [0.05, 0.06, 0.11, 0.86];
const ROW_HI: [f32; 4] = [0.28, 0.21, 0.10, 0.94];
const DIM_BG: [f32; 4] = [0.02, 0.03, 0.06, 0.58];
const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

#[derive(Clone, Debug, Default)]
pub struct UiArt {
    pub hud: HudArt,
    pub runic_logo: Option<SpriteRef>,
    pub mainmenu_logo: Option<SpriteRef>,
    pub letterbox_top: Option<SpriteRef>,
    pub letterbox_bot: Option<SpriteRef>,
    pub class_icons: [[Option<SpriteRef>; 2]; 4],
    pub class_icons_sel: [[Option<SpriteRef>; 2]; 4],
    pub pet_icons: Vec<Option<SpriteRef>>,
    pub icon_hp_potion: Option<SpriteRef>,
    pub icon_mp_potion: Option<SpriteRef>,
    pub icon_tp_scroll: Option<SpriteRef>,
    pub icon_id_scroll: Option<SpriteRef>,
    pub icon_ember: Option<SpriteRef>,
    pub icon_quest_sigil: Option<SpriteRef>,
    pub loading_intro: Option<SpriteRef>,
    pub loading_town: Option<SpriteRef>,
    pub loading_pass: Option<SpriteRef>,
    pub loading_grell: Option<SpriteRef>,
    pub icons: HashMap<String, Option<SpriteRef>>,
    pub sheets_loaded: usize,
    pub sprites_indexed: usize,
}

impl UiArt {
    pub fn icon(&self, name: &str) -> Option<SpriteRef> {
        if name.is_empty() {
            return None;
        }
        self.icons
            .get(&name.to_ascii_lowercase())
            .copied()
            .flatten()
    }
}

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

#[derive(Clone, Debug)]
pub struct SaveSlotCard {
    pub slot: usize,
    pub name: String,
    pub class_id: u8,
    pub gender: u8,
    pub class_label: String,
    pub level: u32,
    pub zone: String,
    pub diff_badge: String,
    pub hardcore: bool,
    pub dead: bool,
    pub gold: u32,
    pub playtime_label: String,
}

#[derive(Clone, Debug)]
pub struct ServiceEntry {
    pub name: String,
    pub sub: String,
    pub price_label: String,
    pub color: [f32; 4],
    pub icon: String,
    pub is_gem: bool,
    pub delta: Option<(String, bool)>,
}

#[derive(Clone, Copy, Debug)]
pub struct CharCreateView<'a> {
    pub row: usize,
    pub class_id: usize,
    pub gender: usize,
    pub style_id: usize,
    pub pet_id: usize,
    pub difficulty: usize,
    pub hardcore: bool,
    pub name: &'a str,
    pub pet_name: &'a str,
    pub pet_label: &'a str,
    pub diff_label: &'a str,
    pub classes: &'a [ClassCard<'a>],
}

#[derive(Clone, Copy, Debug)]
pub enum UiScreen<'a> {
    BootSplash {
        alpha: f32,
    },
    MainMenu {
        cursor: usize,
        items: &'a [&'a str],
        subtitle: &'a str,
    },
    CharCreate(CharCreateView<'a>),
    LoadGame {
        cursor: usize,
        slots: &'a [SaveSlotCard],
        confirm_delete: bool,
    },
    IntroCutscene {
        page: usize,
        total_pages: usize,
        title: &'a str,
        body: &'a str,
    },
    Loading {
        zone_title: &'a str,
        tip: &'a str,
        art_idx: usize,
    },
    Options {
        cursor: usize,
        lang_label: &'a str,
        music_pct: u32,
        sfx_pct: u32,
        render_scale_pct: u32,
        show_telemetry: bool,
    },
    ZoneSelect {
        cursor: usize,
        zones: &'a [&'a str],
    },
    Playing,
    Paused {
        cursor: usize,
        items: &'a [&'a str],
        show_controls: bool,
    },
    Inventory {
        cursor: usize,
        stash_gold: u32,
    },
    SkillTree {
        tree_idx: usize,
        cursor: usize,
    },
    NpcDialog {
        speaker: &'a str,
        body: &'a str,
        options: &'a [&'a str],
        cursor: usize,
    },
    ServiceList {
        title: &'a str,
        tabs: &'a [&'a str],
        tab: usize,
        cursor: usize,
        gold: u32,
        stash_gold: Option<u32>,
        entries: &'a [ServiceEntry],
        empty_msg: &'a str,
        hint: &'a str,
    },
    Death {
        cursor: usize,
        hardcore: bool,
        revive_cost: u32,
        gold: u32,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct UiOverlay<'a> {
    pub screen: UiScreen<'a>,
    pub art: &'a UiArt,
    pub zh: bool,
    pub show_telemetry: bool,
    pub interact_prompt: Option<&'a str>,
    pub toast: Option<(&'a str, f32)>,
}

#[inline]
fn tr<'a>(zh: bool, en: &'a str, cn: &'a str) -> &'a str {
    if zh {
        cn
    } else {
        en
    }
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
    Some(((ndc_x * 0.5 + 0.5) * width, (0.5 - ndc_y * 0.5) * height))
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
    let ty = UiType::for_viewport(width, height);
    let empty_art = UiArt::default();
    let art = overlay.map(|o| o.art).unwrap_or(&empty_art);
    let zh = overlay.is_some_and(|o| o.zh);
    let show_tel = overlay.map(|o| o.show_telemetry).unwrap_or(true);
    let screen = overlay.map(|o| o.screen).unwrap_or(UiScreen::Playing);

    let full_screen_ui = matches!(
        screen,
        UiScreen::BootSplash { .. }
            | UiScreen::MainMenu { .. }
            | UiScreen::CharCreate(_)
            | UiScreen::LoadGame { .. }
            | UiScreen::IntroCutscene { .. }
            | UiScreen::Loading { .. }
    );

    if full_screen_ui {
        batch.clear();
    } else {
        build_arpg_hud_with_art(
            batch, atlas, width, height, world, stats, show_tel, &art.hud,
        );
        draw_world_overlays(batch, atlas, width, height, s, ty, vp, cam_eye, world, zh);
        draw_playing_widgets(batch, atlas, width, height, s, ty, world, art, zh, show_tel);
    }

    match screen {
        UiScreen::BootSplash { alpha } => {
            draw_boot_splash(batch, atlas, width, height, s, ty, art, zh, alpha)
        }
        UiScreen::MainMenu {
            cursor,
            items,
            subtitle,
        } => draw_main_menu(
            batch, atlas, width, height, s, ty, art, zh, cursor, items, subtitle,
        ),
        UiScreen::CharCreate(v) => {
            draw_char_create(batch, atlas, width, height, s, ty, art, zh, &v)
        }
        UiScreen::LoadGame {
            cursor,
            slots,
            confirm_delete,
        } => draw_load_game(
            batch,
            atlas,
            width,
            height,
            s,
            ty,
            art,
            zh,
            cursor,
            slots,
            confirm_delete,
        ),
        UiScreen::IntroCutscene {
            page,
            total_pages,
            title,
            body,
        } => draw_intro_cutscene(
            batch,
            atlas,
            width,
            height,
            s,
            ty,
            art,
            zh,
            page,
            total_pages,
            title,
            body,
        ),
        UiScreen::Loading {
            zone_title,
            tip,
            art_idx,
        } => draw_loading(
            batch, atlas, width, height, s, ty, art, zh, zone_title, tip, art_idx,
        ),
        UiScreen::Options {
            cursor,
            lang_label,
            music_pct,
            sfx_pct,
            render_scale_pct,
            show_telemetry,
        } => draw_options(
            batch,
            atlas,
            width,
            height,
            s,
            ty,
            art,
            zh,
            cursor,
            lang_label,
            music_pct,
            sfx_pct,
            render_scale_pct,
            show_telemetry,
        ),
        UiScreen::ZoneSelect { cursor, zones } => {
            draw_zone_select(batch, atlas, width, height, s, ty, art, zh, cursor, zones)
        }
        UiScreen::Playing => {
            if let Some(ref tip) = world.quests.pending_tutorial {
                draw_tutorial_card(
                    batch,
                    atlas,
                    width,
                    height,
                    s,
                    ty,
                    art,
                    zh,
                    tr(zh, tip.title_en, tip.title_zh),
                    tr(zh, tip.body_en, tip.body_zh),
                );
            } else if let Some(prompt) = overlay.and_then(|o| o.interact_prompt) {
                draw_interact_prompt(batch, atlas, width, height, s, ty, art, prompt);
            }
        }
        UiScreen::Paused {
            cursor,
            items,
            show_controls,
        } => draw_pause_menu(
            batch,
            atlas,
            width,
            height,
            s,
            ty,
            art,
            zh,
            cursor,
            items,
            show_controls,
        ),
        UiScreen::Inventory { cursor, stash_gold } => draw_inventory(
            batch, atlas, width, height, s, ty, art, zh, world, cursor, stash_gold,
        ),
        UiScreen::SkillTree { tree_idx, cursor } => draw_skill_tree(
            batch, atlas, width, height, s, ty, art, zh, world, tree_idx, cursor,
        ),
        UiScreen::NpcDialog {
            speaker,
            body,
            options,
            cursor,
        } => draw_npc_dialog(
            batch, atlas, width, height, s, ty, art, zh, speaker, body, options, cursor,
        ),
        UiScreen::ServiceList {
            title,
            tabs,
            tab,
            cursor,
            gold,
            stash_gold,
            entries,
            empty_msg,
            hint,
        } => draw_service_list(
            batch, atlas, width, height, s, ty, art, zh, title, tabs, tab, cursor, gold,
            stash_gold, entries, empty_msg, hint,
        ),
        UiScreen::Death {
            cursor,
            hardcore,
            revive_cost,
            gold,
        } => draw_death(
            batch,
            atlas,
            width,
            height,
            s,
            ty,
            art,
            zh,
            cursor,
            hardcore,
            revive_cost,
            gold,
        ),
    }

    if let Some((msg, alpha)) = overlay.and_then(|o| o.toast) {
        if alpha > 0.02 {
            let toast_y =
                if matches!(screen, UiScreen::Playing | UiScreen::NpcDialog { .. }) && show_tel {
                    (HUD_TEL_H_UNIT + 14.0) * s
                } else {
                    8.0 * s
                };
            draw_toast(
                batch,
                atlas,
                width,
                s,
                ty,
                art,
                toast_y,
                msg,
                alpha.clamp(0.0, 1.0),
            );
        }
    }
}

/// Draw an official TL2 9-slice modal panel (with clean dark backdrop for crisp text legibility),
/// falling back to a bronze/gold bordered box when running `--demo-scene`.
#[allow(clippy::too_many_arguments)]
fn draw_panel_box(
    batch: &mut HudBatch,
    atlas: &FontAtlas,
    art: &UiArt,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    s: f32,
    bold: bool,
) {
    let ns_opt = art.hud.panel_bold.or(art.hud.panel_frame);
    if let Some(ns) = ns_opt {
        let corner = if bold { 18.0 * s } else { 13.0 * s };
        batch.nine_slice(&ns, x, y, w, h, corner, WHITE);
    } else {
        batch.rect(atlas, x, y, w, h, PANEL_BG);
        batch.border_rect(atlas, x, y, w, h, (1.6 * s).max(1.2), GOLD);
    }
}

/// Draw an official TL2 9-slice tooltip / HUD card box (with alpha fade for toasts).
#[allow(clippy::too_many_arguments)]
fn draw_tooltip_box(
    batch: &mut HudBatch,
    atlas: &FontAtlas,
    art: &UiArt,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    s: f32,
    alpha: f32,
) {
    if let Some(ns) = art.hud.panel_bold.or(art.hud.tooltip_frame) {
        batch.nine_slice(&ns, x, y, w, h, 10.0 * s, [1.0, 1.0, 1.0, 0.94 * alpha]);
    } else {
        batch.rect(atlas, x, y, w, h, [0.05, 0.06, 0.12, 0.90 * alpha]);
        batch.border_rect(
            atlas,
            x,
            y,
            w,
            h,
            (1.3 * s).max(1.0),
            [GOLD[0], GOLD[1], GOLD[2], 0.92 * alpha],
        );
    }
}

fn draw_centered(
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

#[allow(clippy::too_many_arguments)]
fn draw_centered_in_box(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    cx: f32,
    box_y: f32,
    box_h: f32,
    scale: f32,
    color: [f32; 4],
    text: &str,
) {
    let th = atlas.text_height(scale);
    let y = box_y + (box_h - th) * 0.5;
    draw_centered(batch, atlas, cx, y, scale, color, text);
}

#[inline]
fn fit_scale(atlas: &FontAtlas, text: &str, preferred: f32, fallback: f32, max_w: f32) -> f32 {
    if atlas.measure_text(text, preferred) <= max_w {
        preferred
    } else {
        fallback
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_wrapped(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    x: f32,
    y: f32,
    max_w: f32,
    line_h: f32,
    max_lines: usize,
    scale: f32,
    color: [f32; 4],
    text: &str,
) {
    let lines = atlas.wrap_text_px(text, scale, max_w.max(20.0));
    for (i, ln) in lines.into_iter().take(max_lines).enumerate() {
        batch.text(atlas, x, y + i as f32 * line_h, scale, color, &ln);
    }
}

fn draw_cover_sprite(batch: &mut HudBatch, sp: SpriteRef, width: f32, height: f32, tint: [f32; 4]) {
    let sa = (sp.w / sp.h.max(1.0)).max(0.1);
    let wa = (width / height.max(1.0)).max(0.1);
    let (dw, dh) = if wa > sa {
        (width, width / sa)
    } else {
        (height * sa, height)
    };
    let dx = (width - dw) * 0.5;
    let dy = (height - dh) * 0.5;
    batch.sprite(sp.tex, dx, dy, dw, dh, sp.uv, tint);
}

fn draw_hint_bar(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    text: &str,
) {
    let bh = 22.0 * s;
    let by = height - bh;
    batch.rect(atlas, 0.0, by, width, bh, [0.02, 0.03, 0.06, 0.90]);
    batch.rect(
        atlas,
        0.0,
        by,
        width,
        (1.0 * s).max(1.0),
        [BRONZE[0], BRONZE[1], BRONZE[2], 0.65],
    );
    let max_w = width - 16.0 * s;
    let sc = fit_scale(atlas, text, ty.small, ty.micro, max_w);
    let clipped = atlas.truncate_to_width(text, sc, max_w);
    draw_centered_in_box(batch, atlas, width * 0.5, by, bh, sc, TEXT_MAIN, &clipped);
}

#[allow(clippy::too_many_arguments)]
fn draw_boot_splash(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    zh: bool,
    alpha: f32,
) {
    let a = alpha.clamp(0.0, 1.0);
    batch.rect(atlas, 0.0, 0.0, width, height, [0.01, 0.01, 0.02, 1.0]);
    let cx = width * 0.5;
    let cy = height * 0.5;
    if let Some(logo) = art.runic_logo {
        let lh = 112.0 * s;
        let lw = lh * (logo.w / logo.h.max(1.0));
        batch.sprite(
            logo.tex,
            cx - lw * 0.5,
            cy - lh * 0.72,
            lw,
            lh,
            logo.uv,
            [1.0, 1.0, 1.0, a],
        );
    } else {
        draw_centered(
            batch,
            atlas,
            cx,
            cy - 32.0 * s,
            ty.title,
            [GOLD_HI[0], GOLD_HI[1], GOLD_HI[2], a],
            "RUNIC",
        );
    }
    draw_centered(
        batch,
        atlas,
        cx,
        cy + 44.0 * s,
        ty.label,
        [GOLD[0], GOLD[1], GOLD[2], a],
        "OPENRUNIC  |  CLEAN-ROOM ENGINE",
    );
    draw_centered(
        batch,
        atlas,
        cx,
        cy + 68.0 * s,
        ty.small,
        [TEXT_DIM[0], TEXT_DIM[1], TEXT_DIM[2], a * 0.92],
        tr(
            zh,
            "Powered by game-kit RHI  |  Zero-unsafe Rust",
            "基于 game-kit RHI 构建  |  零 unsafe 纯 Rust",
        ),
    );
    draw_centered(
        batch,
        atlas,
        cx,
        height - 26.0 * s,
        ty.small,
        [TEXT_DIM[0], TEXT_DIM[1], TEXT_DIM[2], 0.80],
        tr(zh, "Press A / Enter to skip", "按 A / 回车 跳过"),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_main_menu(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    zh: bool,
    cursor: usize,
    items: &[&str],
    subtitle: &str,
) {
    // Cinematic top/bottom letterboxing using official mainmenutexturesheets sprites.
    let lb_h = 46.0 * s;
    if let Some(top) = art.letterbox_top {
        batch.sprite(
            top.tex,
            0.0,
            0.0,
            width,
            lb_h,
            top.uv,
            [1.0, 1.0, 1.0, 0.90],
        );
    } else {
        batch.rect(atlas, 0.0, 0.0, width, lb_h * 0.5, [0.01, 0.01, 0.02, 0.72]);
    }
    if let Some(bot) = art.letterbox_bot {
        batch.sprite(
            bot.tex,
            0.0,
            height - lb_h,
            width,
            lb_h,
            bot.uv,
            [1.0, 1.0, 1.0, 0.90],
        );
    }
    // Soft graduated left-side scrim so the menu reads crisply without a hard vertical edge.
    let left_w = 248.0 * s;
    let strips = 8usize;
    let total_scrim = left_w + 56.0 * s;
    let sw = total_scrim / strips as f32;
    for i in 0..strips {
        let t = 1.0 - (i as f32 / strips as f32);
        let a = 0.52 * t * t;
        batch.rect(
            atlas,
            i as f32 * sw,
            0.0,
            sw + 0.5,
            height,
            [0.02, 0.02, 0.05, a],
        );
    }

    // Official Torchlight II logo (or clean OpenRunic plaque in demo mode).
    let logo_cx = left_w * 0.50;
    let logo_y = 18.0 * s;
    let menu_y = if let Some(logo) = art.mainmenu_logo {
        let lw = 216.0 * s;
        let lh = lw * (logo.h / logo.w.max(1.0));
        batch.sprite(logo.tex, logo_cx - lw * 0.5, logo_y, lw, lh, logo.uv, WHITE);
        logo_y + lh + 10.0 * s
    } else {
        let ew = 208.0 * s;
        let eh = 52.0 * s;
        batch.rect(
            atlas,
            logo_cx - ew * 0.5,
            logo_y + 8.0 * s,
            ew,
            eh,
            [0.05, 0.05, 0.10, 0.88],
        );
        batch.border_rect(
            atlas,
            logo_cx - ew * 0.5,
            logo_y + 8.0 * s,
            ew,
            eh,
            1.5,
            GOLD,
        );
        draw_centered(
            batch,
            atlas,
            logo_cx,
            logo_y + 15.0 * s,
            ty.title,
            GOLD_HI,
            "OPENRUNIC",
        );
        draw_centered(
            batch,
            atlas,
            logo_cx,
            logo_y + 42.0 * s,
            ty.small,
            TEXT_DIM,
            subtitle,
        );
        logo_y + eh + 20.0 * s
    };

    // Vertical menu panel anchored on the left.
    let row_h = 28.0 * s;
    let mw = 208.0 * s;
    let mh = items.len() as f32 * row_h + 18.0 * s;
    let mx = logo_cx - mw * 0.5;
    draw_panel_box(batch, atlas, art, mx, menu_y, mw, mh, s, false);
    for (i, label) in items.iter().enumerate() {
        let ry = menu_y + 9.0 * s + i as f32 * row_h;
        let sel = i == cursor;
        if sel {
            batch.rect(
                atlas,
                mx + 7.0 * s,
                ry,
                mw - 14.0 * s,
                row_h - 3.0 * s,
                ROW_HI,
            );
            batch.border_rect(
                atlas,
                mx + 7.0 * s,
                ry,
                mw - 14.0 * s,
                row_h - 3.0 * s,
                1.2,
                GOLD,
            );
        }
        let col = if sel { GOLD_HI } else { TEXT_MAIN };
        let txt = if sel {
            format!("> {label} <")
        } else {
            (*label).to_string()
        };
        let sc = fit_scale(atlas, &txt, ty.label, ty.body, mw - 20.0 * s);
        let clipped = atlas.truncate_to_width(&txt, sc, mw - 20.0 * s);
        draw_centered_in_box(
            batch,
            atlas,
            logo_cx,
            ry,
            row_h - 3.0 * s,
            sc,
            col,
            &clipped,
        );
    }

    // Subtle version badge at bottom-right above hint bar.
    let ver = "OpenRunic v0.7.2";
    let vw = atlas.measure_text(ver, ty.small);
    batch.text(
        atlas,
        width - vw - 10.0 * s,
        height - 38.0 * s,
        ty.small,
        TEXT_DIM,
        ver,
    );

    draw_hint_bar(
        batch,
        atlas,
        width,
        height,
        s,
        ty,
        tr(
            zh,
            "[D-Pad/Stick] Navigate  [A/Enter] Select  [Start+Sel] Quit",
            "[十字键/摇杆] 选择  [A/回车] 确认  [Start+Sel] 退出",
        ),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_char_create(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    zh: bool,
    v: &CharCreateView<'_>,
) {
    // Left-anchored panel so the live 3D hero & pet remain visible on the right.
    let px = 8.0 * s;
    let py = 6.0 * s;
    let pw = (256.0 * s).min(width * 0.54);
    let ph = height - 32.0 * s;
    draw_panel_box(batch, atlas, art, px, py, pw, ph, s, true);

    draw_centered(
        batch,
        atlas,
        px + pw * 0.5,
        py + 6.0 * s,
        ty.title,
        GOLD_HI,
        tr(zh, "CREATE CHARACTER", "创建新角色"),
    );

    // Row 0: 4 official class portrait icons
    let icon_sz = 38.0 * s;
    let gap = 6.0 * s;
    let ix0 = px + (pw - (icon_sz * 4.0 + gap * 3.0)) * 0.5;
    let iy = py + 28.0 * s;
    let g = v.gender.min(1);
    for (i, c) in v.classes.iter().take(4).enumerate() {
        let ix = ix0 + i as f32 * (icon_sz + gap);
        let sel = i == v.class_id;
        batch.rect(
            atlas,
            ix,
            iy,
            icon_sz,
            icon_sz,
            if sel {
                ROW_HI
            } else {
                [0.08, 0.09, 0.15, 0.95]
            },
        );
        let sp = if sel {
            art.class_icons_sel[i][g].or(art.class_icons[i][g])
        } else {
            art.class_icons[i][g]
        };
        if let Some(sp) = sp {
            batch.sprite(
                sp.tex,
                ix + 2.0,
                iy + 2.0,
                icon_sz - 4.0,
                icon_sz - 4.0,
                sp.uv,
                WHITE,
            );
        } else {
            batch.rect(atlas, ix + 3.0, iy + 3.0, icon_sz - 6.0, 5.0 * s, c.accent);
            let abbr: String = c.name.chars().take(3).collect();
            draw_centered_in_box(
                batch,
                atlas,
                ix + icon_sz * 0.5,
                iy,
                icon_sz,
                ty.micro,
                TEXT_MAIN,
                &abbr,
            );
        }
        let bcol = if sel && v.row == 0 {
            GOLD_HI
        } else if sel {
            GOLD
        } else {
            BRONZE
        };
        batch.border_rect(
            atlas,
            ix,
            iy,
            icon_sz,
            icon_sz,
            if sel { 2.0 } else { 1.0 },
            bcol,
        );
    }

    let cls = v.classes.get(v.class_id).unwrap_or(&v.classes[0]);
    draw_centered(
        batch,
        atlas,
        px + pw * 0.5,
        iy + icon_sz + 3.0 * s,
        ty.label,
        cls.accent,
        cls.name,
    );
    draw_wrapped(
        batch,
        atlas,
        px + 10.0 * s,
        iy + icon_sz + 20.0 * s,
        pw - 20.0 * s,
        13.5 * s,
        2,
        ty.small,
        TEXT_DIM,
        cls.role,
    );

    // Selectable option rows (1..=6)
    let start_y = iy + icon_sz + 49.0 * s;
    let rh = 23.0 * s;
    let gender_str = if v.gender == 0 {
        tr(zh, "Male", "男性")
    } else {
        tr(zh, "Female", "女性")
    };
    let style_str = format!("{} {}", tr(zh, "Style", "外观"), v.style_id + 1);
    let hc_str = if v.hardcore {
        tr(zh, "ON (1 Life)", "开启（一命）")
    } else {
        tr(zh, "Off", "关闭")
    };
    let pet_str = format!("{} ({})", v.pet_label, v.pet_name);
    let rows: [(&str, &str); 6] = [
        (tr(zh, "Gender", "性别"), gender_str),
        (tr(zh, "Appearance", "外观"), &style_str),
        (tr(zh, "Pet", "宠物"), &pet_str),
        (tr(zh, "Name", "名字"), v.name),
        (tr(zh, "Difficulty", "难度"), v.diff_label),
        (tr(zh, "Hardcore", "硬核"), hc_str),
    ];
    let row_th = atlas.text_height(ty.small);
    for (idx, (k, val)) in rows.iter().enumerate() {
        let r_id = idx + 1;
        let ry = start_y + idx as f32 * rh;
        let sel = v.row == r_id;
        let box_h = rh - 2.0 * s;
        if sel {
            batch.rect(atlas, px + 8.0 * s, ry, pw - 16.0 * s, box_h, ROW_HI);
            batch.border_rect(atlas, px + 8.0 * s, ry, pw - 16.0 * s, box_h, 1.0, GOLD);
        }
        let text_y = ry + (box_h - row_th) * 0.5;
        batch.text(atlas, px + 13.0 * s, text_y, ty.small, GOLD, k);
        let disp = if sel {
            format!("< {val} >")
        } else {
            (*val).to_string()
        };
        let clipped = atlas.truncate_to_width(&disp, ty.small, pw * 0.56);
        let vw = atlas.measure_text(&clipped, ty.small);
        let vcol = if r_id == 6 && v.hardcore {
            [1.0, 0.36, 0.32, 1.0]
        } else if sel {
            GOLD_HI
        } else {
            TEXT_MAIN
        };
        batch.text(
            atlas,
            px + pw - vw - 13.0 * s,
            text_y,
            ty.small,
            vcol,
            &clipped,
        );
    }

    // Pet portrait mini preview badge on top-right
    if let Some(Some(psp)) = art.pet_icons.get(v.pet_id) {
        let psz = 42.0 * s;
        let pbx = width - psz - 12.0 * s;
        let pby = 12.0 * s;
        batch.rect(atlas, pbx, pby, psz, psz, PANEL_BG);
        batch.sprite(
            psp.tex,
            pbx + 2.0,
            pby + 2.0,
            psz - 4.0,
            psz - 4.0,
            psp.uv,
            WHITE,
        );
        batch.border_rect(atlas, pbx, pby, psz, psz, 1.4, GOLD);
    }

    // Stat summary
    let sy = start_y + 6.0 * rh + 4.0 * s;
    let stats_line = format!(
        "HP {:.0}  MP {:.0}  DMG {:.0}  SPD {:.1}",
        cls.hp, cls.mp, cls.dmg, cls.spd
    );
    let stats_sc = fit_scale(atlas, &stats_line, ty.small, ty.micro, pw - 18.0 * s);
    draw_centered(
        batch,
        atlas,
        px + pw * 0.5,
        sy,
        stats_sc,
        TEXT_MAIN,
        &stats_line,
    );
    let wep_line = format!("{}: {}", tr(zh, "Weapon", "武器"), cls.weapon);
    draw_centered(
        batch,
        atlas,
        px + pw * 0.5,
        sy + 14.0 * s,
        ty.small,
        GOLD,
        &atlas.truncate_to_width(&wep_line, ty.small, pw - 18.0 * s),
    );

    // Row 7: Start Adventure button
    let btn_h = 25.0 * s;
    let by = py + ph - btn_h - 6.0 * s;
    let sel_go = v.row == 7;
    batch.rect(
        atlas,
        px + 18.0 * s,
        by,
        pw - 36.0 * s,
        btn_h,
        if sel_go {
            [0.46, 0.30, 0.10, 0.96]
        } else {
            [0.14, 0.12, 0.16, 0.92]
        },
    );
    batch.border_rect(
        atlas,
        px + 18.0 * s,
        by,
        pw - 36.0 * s,
        btn_h,
        if sel_go { 2.0 } else { 1.2 },
        if sel_go { GOLD_HI } else { BRONZE },
    );
    draw_centered_in_box(
        batch,
        atlas,
        px + pw * 0.5,
        by,
        btn_h,
        ty.label,
        if sel_go { GOLD_HI } else { TEXT_MAIN },
        tr(zh, "BEGIN ADVENTURE", "开始冒险"),
    );

    draw_hint_bar(
        batch,
        atlas,
        width,
        height,
        s,
        ty,
        tr(
            zh,
            "[Up/Dn] Row  [Left/Right] Change  [A] Start  [B] Back",
            "[上/下] 切换项  [左/右] 修改  [A] 开始冒险  [B] 返回",
        ),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_load_game(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    zh: bool,
    cursor: usize,
    slots: &[SaveSlotCard],
    confirm_delete: bool,
) {
    batch.rect(atlas, 0.0, 0.0, width, height, [0.02, 0.03, 0.06, 0.68]);
    let cx = width * 0.5;
    let pw = 452.0 * s;
    let ph = 304.0 * s;
    let px = cx - pw * 0.5;
    let py = (height - ph - 20.0 * s) * 0.5;
    draw_panel_box(batch, atlas, art, px, py, pw, ph, s, true);
    draw_centered(
        batch,
        atlas,
        cx,
        py + 8.0 * s,
        ty.title,
        GOLD_HI,
        tr(zh, "LOAD CHARACTER", "读取存档"),
    );

    if slots.is_empty() {
        draw_centered(
            batch,
            atlas,
            cx,
            py + ph * 0.48,
            ty.label,
            TEXT_DIM,
            tr(zh, "No saved characters yet.", "暂无已保存的角色。"),
        );
    } else {
        let rh = 46.0 * s;
        let gap = 4.5 * s;
        let visible = 5usize;
        let scroll = cursor.saturating_sub(visible - 1);
        for (vi, idx) in (scroll..slots.len().min(scroll + visible)).enumerate() {
            let sl = &slots[idx];
            let ry = py + 36.0 * s + vi as f32 * (rh + gap);
            let sel = idx == cursor;
            batch.rect(
                atlas,
                px + 12.0 * s,
                ry,
                pw - 24.0 * s,
                rh,
                if sel {
                    ROW_HI
                } else {
                    [0.08, 0.09, 0.14, 0.92]
                },
            );
            let isz = rh - 6.0 * s;
            let ci = (sl.class_id as usize).min(3);
            let gi = (sl.gender as usize).min(1);
            if let Some(sp) = art.class_icons_sel[ci][gi].or(art.class_icons[ci][gi]) {
                batch.sprite(sp.tex, px + 15.0 * s, ry + 3.0 * s, isz, isz, sp.uv, WHITE);
            }
            let tx = px + 22.0 * s + isz;
            let badge = match (sl.hardcore, sl.dead) {
                (true, true) => tr(zh, " [HC DEAD]", " [专家·已阵亡]"),
                (true, false) => tr(zh, " [HC]", " [专家]"),
                _ => "",
            };
            let header = format!(
                "{}  -  Lv.{} {}{}",
                sl.name, sl.level, sl.class_label, badge
            );
            let hclip = atlas.truncate_to_width(&header, ty.body, pw - 42.0 * s - isz);
            let hcol = if sl.hardcore && sl.dead {
                [0.92, 0.34, 0.30, 0.95]
            } else if sel {
                GOLD_HI
            } else {
                TEXT_MAIN
            };
            batch.text(atlas, tx, ry + 5.0 * s, ty.body, hcol, &hclip);
            let sub = format!(
                "{}  |  {}  |  {} G  |  {}",
                sl.zone, sl.diff_badge, sl.gold, sl.playtime_label
            );
            let sclip = atlas.truncate_to_width(&sub, ty.small, pw - 42.0 * s - isz);
            batch.text(atlas, tx, ry + 25.0 * s, ty.small, TEXT_DIM, &sclip);
            batch.border_rect(
                atlas,
                px + 12.0 * s,
                ry,
                pw - 24.0 * s,
                rh,
                if sel { 1.6 } else { 1.0 },
                if sel { GOLD_HI } else { BRONZE },
            );
        }
    }

    if confirm_delete {
        let bw = 310.0 * s;
        let bh = 74.0 * s;
        let by = py + ph * 0.5 - bh * 0.5;
        batch.rect(atlas, cx - bw * 0.5, by, bw, bh, [0.12, 0.04, 0.05, 0.96]);
        batch.border_rect(atlas, cx - bw * 0.5, by, bw, bh, 2.0, [1.0, 0.35, 0.3, 1.0]);
        draw_centered(
            batch,
            atlas,
            cx,
            by + 14.0 * s,
            ty.label,
            GOLD_HI,
            tr(zh, "Delete this character?", "确认删除该角色？"),
        );
        draw_centered(
            batch,
            atlas,
            cx,
            by + 42.0 * s,
            ty.body,
            TEXT_MAIN,
            tr(zh, "[A] Delete   [B] Cancel", "[A] 确认删除   [B] 取消"),
        );
    }

    draw_hint_bar(
        batch,
        atlas,
        width,
        height,
        s,
        ty,
        tr(
            zh,
            "[D-Pad] Select  [A] Load  [Y] Delete  [B] Back",
            "[十字键] 选择  [A] 读取  [Y] 删除  [B] 返回",
        ),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_intro_cutscene(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    zh: bool,
    page: usize,
    total_pages: usize,
    title: &str,
    body: &str,
) {
    batch.rect(atlas, 0.0, 0.0, width, height, [0.01, 0.01, 0.02, 1.0]);
    let bg = match page % 3 {
        0 => art.loading_intro.or(art.loading_pass),
        1 => art.loading_town.or(art.loading_pass),
        _ => art.loading_grell.or(art.loading_pass),
    };
    if let Some(sp) = bg {
        draw_cover_sprite(batch, sp, width, height, [0.82, 0.80, 0.78, 1.0]);
    }
    let bh = 132.0 * s;
    let by = height - bh;
    batch.rect(atlas, 0.0, by, width, bh, [0.02, 0.02, 0.05, 0.90]);
    batch.rect(atlas, 0.0, by, width, 1.5, GOLD);
    let cx = width * 0.5;
    draw_centered(batch, atlas, cx, by + 10.0 * s, ty.title, GOLD_HI, title);
    draw_wrapped(
        batch,
        atlas,
        24.0 * s,
        by + 36.0 * s,
        width - 48.0 * s,
        18.0 * s,
        4,
        ty.body,
        TEXT_MAIN,
        body,
    );
    let dot_gap = 12.0 * s;
    let dx0 = cx - (total_pages.saturating_sub(1) as f32 * dot_gap) * 0.5;
    let dy = height - 12.0 * s;
    for i in 0..total_pages {
        let dcol = if i == page {
            GOLD_HI
        } else {
            [BRONZE[0], BRONZE[1], BRONZE[2], 0.55]
        };
        let dr = if i == page { 3.5 * s } else { 2.4 * s };
        batch.circle(atlas, dx0 + i as f32 * dot_gap, dy, dr, 10, dcol);
    }
    let skip = tr(zh, "[A] Next  [B/Start] Skip", "[A] 下一页  [B/Start] 跳过");
    let sw = atlas.measure_text(skip, ty.small);
    batch.text(
        atlas,
        width - sw - 12.0 * s,
        height - 20.0 * s,
        ty.small,
        TEXT_DIM,
        skip,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_loading(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    zh: bool,
    zone_title: &str,
    tip: &str,
    art_idx: usize,
) {
    batch.rect(atlas, 0.0, 0.0, width, height, [0.02, 0.02, 0.04, 1.0]);
    let bg = match art_idx % 3 {
        0 => art.loading_pass.or(art.loading_town),
        1 => art.loading_town.or(art.loading_pass),
        _ => art.loading_grell.or(art.loading_intro),
    };
    if let Some(sp) = bg {
        draw_cover_sprite(batch, sp, width, height, [0.75, 0.75, 0.78, 1.0]);
    }
    let bh = 96.0 * s;
    let by = height - bh;
    batch.rect(atlas, 0.0, by, width, bh, [0.02, 0.02, 0.05, 0.90]);
    batch.rect(atlas, 0.0, by, width, 1.5, GOLD);
    let cx = width * 0.5;
    let heading = format!("{}  {}", tr(zh, "LOADING", "正在加载"), zone_title);
    let hsc = fit_scale(atlas, &heading, ty.title, ty.label, width - 24.0 * s);
    draw_centered(batch, atlas, cx, by + 10.0 * s, hsc, GOLD_HI, &heading);
    let bw = 280.0 * s;
    batch.rect(
        atlas,
        cx - bw * 0.5,
        by + 38.0 * s,
        bw,
        7.0 * s,
        [0.10, 0.11, 0.16, 0.95],
    );
    batch.rect(
        atlas,
        cx - bw * 0.5,
        by + 38.0 * s,
        bw * 0.65,
        7.0 * s,
        GOLD,
    );
    let tsc = fit_scale(atlas, tip, ty.body, ty.small, width - 32.0 * s);
    draw_centered(
        batch,
        atlas,
        cx,
        by + 54.0 * s,
        tsc,
        TEXT_MAIN,
        &atlas.truncate_to_width(tip, tsc, width - 32.0 * s),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_options(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    zh: bool,
    cursor: usize,
    lang_label: &str,
    music_pct: u32,
    sfx_pct: u32,
    render_scale_pct: u32,
    show_telemetry: bool,
) {
    batch.rect(atlas, 0.0, 0.0, width, height, DIM_BG);
    let cx = width * 0.5;
    let pw = 408.0 * s;
    let rh = 32.0 * s;
    let rows_count = 6usize;
    let ph = rows_count as f32 * rh + 54.0 * s;
    let px = cx - pw * 0.5;
    let py = (height - ph - 20.0 * s) * 0.5;
    draw_panel_box(batch, atlas, art, px, py, pw, ph, s, true);
    draw_centered(
        batch,
        atlas,
        cx,
        py + 9.0 * s,
        ty.title,
        GOLD_HI,
        tr(zh, "OPTIONS", "游戏设置"),
    );
    let mus = format!("{music_pct}%");
    let sfx = format!("{sfx_pct}%");
    let rscale = format!("{render_scale_pct}%");
    let tel = if show_telemetry {
        tr(zh, "On", "开启")
    } else {
        tr(zh, "Off", "关闭")
    };
    let rows: [(&str, &str); 6] = [
        (tr(zh, "Language", "语言"), lang_label),
        (tr(zh, "Music Volume", "音乐音量"), &mus),
        (tr(zh, "SFX Volume", "音效音量"), &sfx),
        (tr(zh, "3D Render Scale", "3D 渲染比例"), &rscale),
        (tr(zh, "FPS / VRAM Badge", "性能角标"), tel),
        (tr(zh, "Back", "返回"), ""),
    ];
    let text_h = atlas.text_height(ty.body);
    for (i, (k, v)) in rows.iter().enumerate() {
        let ry = py + 38.0 * s + i as f32 * rh;
        let box_h = rh - 3.5 * s;
        let sel = i == cursor;
        if sel {
            batch.rect(atlas, px + 12.0 * s, ry, pw - 24.0 * s, box_h, ROW_HI);
            batch.border_rect(atlas, px + 12.0 * s, ry, pw - 24.0 * s, box_h, 1.2, GOLD);
        }
        let text_y = ry + (box_h - text_h) * 0.5;
        batch.text(
            atlas,
            px + 20.0 * s,
            text_y,
            ty.body,
            if sel { GOLD_HI } else { GOLD },
            k,
        );
        if !v.is_empty() {
            let disp = if sel {
                format!("< {v} >")
            } else {
                (*v).to_string()
            };
            let vw = atlas.measure_text(&disp, ty.body);
            batch.text(
                atlas,
                px + pw - vw - 20.0 * s,
                text_y,
                ty.body,
                if sel { GOLD_HI } else { TEXT_MAIN },
                &disp,
            );
        }
    }
    draw_hint_bar(
        batch,
        atlas,
        width,
        height,
        s,
        ty,
        tr(
            zh,
            "[Left/Right] Adjust  [A] Toggle  [B] Save & Back",
            "[左/右] 调整  [A] 切换  [B] 保存并返回",
        ),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_world_overlays(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    vp: &Mat4,
    cam_eye: Vec3,
    world: &GameWorld,
    zh: bool,
) {
    for e in &world.entities {
        if !e.is_alive()
            || matches!(
                e.kind,
                EntityKind::Player | EntityKind::Pet | EntityKind::Prop
            )
        {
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
        let bw = 42.0 * s;
        let bh = 5.0 * s;
        let frac = (e.hp / e.max_hp.max(1.0)).clamp(0.0, 1.0);
        batch.rect(
            atlas,
            sx - bw * 0.5 - 1.0,
            sy - 1.0,
            bw + 2.0,
            bh + 2.0,
            [0.02, 0.02, 0.04, 0.88],
        );
        let col = if e.faction == Faction::Hostile {
            [0.92, 0.20, 0.18, 0.96]
        } else {
            [0.30, 0.86, 0.42, 0.96]
        };
        batch.rect(atlas, sx - bw * 0.5, sy, bw * frac, bh, col);
        // Active elemental status chips next to hostile HP bars.
        if e.faction == Faction::Hostile && !e.buffs.is_empty() {
            let mut ox = sx + bw * 0.5 + 3.0 * s;
            for b in e.buffs.iter().filter(|b| b.kind.is_debuff()).take(3) {
                let tag = b.kind.short_label();
                batch.text(atlas, ox, sy - 4.0 * s, ty.micro, b.kind.color(), tag);
                ox += atlas.measure_text(tag, ty.micro) + 3.0 * s;
            }
        }
        if (damaged || dist < 12.0) && !e.name.trim().is_empty() {
            let short = atlas.truncate_to_width(&e.name, ty.micro, 118.0 * s);
            let nth = atlas.text_height(ty.micro);
            draw_centered(
                batch,
                atlas,
                sx,
                sy - nth - 2.0 * s,
                ty.micro,
                TEXT_MAIN,
                &short,
            );
        }
    }
    // Floating overhead `!` / `?` quest markers and town service badges above friendly NPCs.
    let need_guard = world.quests.active.iter().any(|q| {
        q.objectives
            .iter()
            .any(|o| o.id == "talk_guard" && !o.done())
    });
    let need_regent = world.quests.active.iter().any(|q| {
        q.objectives
            .iter()
            .any(|o| o.id == "talk_regent" && !o.done())
    });
    let player_pos = world
        .player()
        .map(|p| p.transform.position)
        .unwrap_or(world.camera.target);
    for e in &world.entities {
        if e.kind != EntityKind::Npc || !e.can_talk || e.hidden || !e.is_alive() {
            continue;
        }
        let pdist = e.transform.position.distance(player_pos);
        if pdist > 22.0 {
            continue;
        }
        let lc = e.name.to_ascii_lowercase();
        let is_quest_npc = (need_guard
            && (lc.contains("guard") || lc.contains("commander") || lc.contains("vanquisher")))
            || (need_regent
                && (lc.contains("regent") || lc.contains("syl") || lc.contains("elder")));
        let service_tag = if lc.contains("gambler") || lc.contains("basko") {
            Some(if zh { "赌博" } else { "GAMBLE" })
        } else if lc.contains("transmut") || lc.contains("stoker") {
            Some(if zh { "合成" } else { "TRANSMUTE" })
        } else if lc.contains("respec") || lc.contains("mystic") {
            Some(if zh { "洗点" } else { "RESPEC" })
        } else if lc.contains("enchanter") || lc.contains("borris") {
            Some(if zh { "附魔" } else { "ENCHANT" })
        } else if lc.contains("quartermaster")
            || lc.contains("merchant")
            || lc.contains("vendor")
            || lc.contains("trader")
            || lc.contains("smith")
        {
            Some(if zh { "商店" } else { "SHOP" })
        } else {
            None
        };
        if !is_quest_npc && (service_tag.is_none() || pdist > 15.0) {
            continue;
        }
        let bob = (world.time * 4.2).sin() * 0.10;
        let head = e.transform.position + Vec3::new(0.0, 2.35 + bob, 0.0);
        let Some((sx, sy)) = project_world(head, vp, width, height) else {
            continue;
        };
        if is_quest_npc {
            let marker = if need_regent { "?" } else { "!" };
            let r = 10.5 * s;
            batch.rect(
                atlas,
                sx - r,
                sy - r,
                r * 2.0,
                r * 2.0,
                [0.12, 0.07, 0.02, 0.92],
            );
            batch.border_rect(atlas, sx - r, sy - r, r * 2.0, r * 2.0, 1.4, GOLD);
            draw_centered_in_box(batch, atlas, sx, sy - r, r * 2.0, ty.label, GOLD_HI, marker);
        } else if let Some(tag) = service_tag {
            let sc = ty.small;
            let tw = atlas.measure_text(tag, sc);
            let th = atlas.text_height(sc);
            let pw = tw + 10.0 * s;
            let ph = (th + 5.0 * s).max(16.0 * s);
            batch.rect(
                atlas,
                sx - pw * 0.5,
                sy - ph * 0.5,
                pw,
                ph,
                [0.03, 0.05, 0.10, 0.88],
            );
            batch.border_rect(
                atlas,
                sx - pw * 0.5,
                sy - ph * 0.5,
                pw,
                ph,
                1.0,
                [0.92, 0.78, 0.40, 0.88],
            );
            draw_centered_in_box(batch, atlas, sx, sy - ph * 0.5, ph, sc, GOLD_HI, tag);
        }
    }
    // Floating label above active bidirectional Town Portal.
    if let Some(ref tp) = world.town_portal {
        if tp.pos.distance(cam_eye) <= 28.0 {
            let bob = (world.time * 3.2).sin() * 0.12;
            if let Some((sx, sy)) =
                project_world(tp.pos + Vec3::new(0.0, 3.1 + bob, 0.0), vp, width, height)
            {
                let label = if zh { &tp.label_zh } else { &tp.label_en };
                let sc = ty.small;
                let tw = atlas.measure_text(label, sc);
                let th = atlas.text_height(sc);
                let pw = tw + 12.0 * s;
                let ph = (th + 6.0 * s).max(17.0 * s);
                batch.rect(
                    atlas,
                    sx - pw * 0.5,
                    sy - ph * 0.5,
                    pw,
                    ph,
                    [0.02, 0.08, 0.16, 0.92],
                );
                batch.border_rect(
                    atlas,
                    sx - pw * 0.5,
                    sy - ph * 0.5,
                    pw,
                    ph,
                    1.2,
                    [0.34, 0.86, 1.0, 0.95],
                );
                draw_centered_in_box(
                    batch,
                    atlas,
                    sx,
                    sy - ph * 0.5,
                    ph,
                    sc,
                    [0.72, 0.96, 1.0, 1.0],
                    label,
                );
            }
        }
    }
    for gl in &world.ground_loot {
        if gl.pos.distance(cam_eye) > 22.0 {
            continue;
        }
        let bob = (gl.age * 3.0).sin() * 0.08;
        let Some((sx, sy)) =
            project_world(gl.pos + Vec3::new(0.0, 0.55 + bob, 0.0), vp, width, height)
        else {
            continue;
        };
        let label = match &gl.item {
            Some(it) => it.display_name(zh),
            None if zh => format!("{} 金币", gl.gold),
            None => format!("{} Gold", gl.gold),
        };
        let sc = ty.small;
        let short = atlas.truncate_to_width(&label, sc, 156.0 * s);
        let tw = atlas.measure_text(&short, sc);
        let th = atlas.text_height(sc);
        let pw = tw + 10.0 * s;
        let ph = (th + 5.0 * s).max(16.0 * s);
        batch.rect(
            atlas,
            sx - pw * 0.5,
            sy - ph * 0.5,
            pw,
            ph,
            [0.02, 0.03, 0.07, 0.90],
        );
        batch.border_rect(
            atlas,
            sx - pw * 0.5,
            sy - ph * 0.5,
            pw,
            ph,
            1.0,
            [gl.color[0], gl.color[1], gl.color[2], 0.88],
        );
        draw_centered_in_box(batch, atlas, sx, sy - ph * 0.5, ph, sc, gl.color, &short);
    }
    for ft in &world.floating_texts {
        let Some((sx, sy)) = project_world(ft.pos, vp, width, height) else {
            continue;
        };
        let t = (ft.age / ft.lifetime.max(0.1)).clamp(0.0, 1.0);
        let alpha = (1.0 - t * t).clamp(0.0, 1.0);
        let col = [ft.color[0], ft.color[1], ft.color[2], ft.color[3] * alpha];
        draw_centered(batch, atlas, sx, sy, ty.label, col, &ft.text);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_playing_widgets(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    world: &GameWorld,
    art: &UiArt,
    zh: bool,
    show_telemetry: bool,
) {
    let pad = 8.0 * s;

    // Pet companion mini-portrait & HP bar at top-left (below telemetry badge when visible).
    if let Some(pet) = world.pet() {
        let py = if show_telemetry {
            pad + (HUD_TEL_H_UNIT + 5.0) * s
        } else {
            pad
        };
        let frac = (pet.hp / pet.max_hp.max(1.0)).clamp(0.0, 1.0);
        if let Some(pbase) = art.hud.pet_health_base {
            let pw = 118.0 * s;
            let ph = 60.0 * s;
            // Official `ig_pet_health_base` is a solid backplate: draw frame FIRST, then icon + bar!
            batch.sprite_ref(pbase, pad, py, pw, ph, WHITE);
            let isz = 23.0 * s;
            if let Some(Some(psp)) = art.pet_icons.get(world.profile.pet_id as usize) {
                batch.sprite_ref(*psp, pad + 5.0 * s, py + 5.0 * s, isz, isz, WHITE);
            }
            if let Some(pbar) = art.hud.pet_health_bar {
                batch.sprite_crop_right(
                    pbar,
                    pad + 38.0 * s,
                    py + 21.5 * s,
                    72.0 * s,
                    7.5 * s,
                    frac,
                    WHITE,
                );
            } else {
                batch.rect(
                    atlas,
                    pad + 38.0 * s,
                    py + 21.5 * s,
                    72.0 * s * frac,
                    7.5 * s,
                    [0.28, 0.84, 0.44, 0.95],
                );
            }
            let pname = atlas.truncate_to_width(&world.profile.pet_name, ty.small, 74.0 * s);
            batch.text(
                atlas,
                pad + 39.0 * s,
                py + 3.0 * s,
                ty.small,
                GOLD_HI,
                &pname,
            );
        } else {
            let pw = 116.0 * s;
            let ph = 34.0 * s;
            batch.rect(atlas, pad, py, pw, ph, [0.05, 0.06, 0.11, 0.82]);
            batch.border_rect(atlas, pad, py, pw, ph, 1.0, BRONZE);
            let isz = 26.0 * s;
            if let Some(Some(psp)) = art.pet_icons.get(world.profile.pet_id as usize) {
                batch.sprite(
                    psp.tex,
                    pad + 4.0 * s,
                    py + 4.0 * s,
                    isz,
                    isz,
                    psp.uv,
                    WHITE,
                );
            } else {
                batch.circle(
                    atlas,
                    pad + 17.0 * s,
                    py + 17.0 * s,
                    10.0 * s,
                    12,
                    [0.32, 0.68, 0.94, 0.9],
                );
            }
            let pname = atlas.truncate_to_width(&world.profile.pet_name, ty.small, pw - 38.0 * s);
            batch.text(atlas, pad + 34.0 * s, py + 4.0 * s, ty.small, GOLD, &pname);
            let bw = pw - 40.0 * s;
            batch.rect(
                atlas,
                pad + 34.0 * s,
                py + 22.0 * s,
                bw,
                6.0 * s,
                [0.10, 0.08, 0.12, 0.92],
            );
            batch.rect(
                atlas,
                pad + 34.0 * s,
                py + 22.0 * s,
                bw * frac,
                6.0 * s,
                [0.28, 0.84, 0.44, 0.95],
            );
        }
    }

    // Quest Tracker below top-right minimap.
    if let Some(q) = world.quests.active.first() {
        let qw = 204.0 * s;
        let qx = width - pad - qw;
        let qy = pad + 90.0 * s;
        let obj_step = 16.0 * s;
        let qh = 26.0 * s + q.objectives.len() as f32 * obj_step + 4.0 * s;
        draw_tooltip_box(batch, atlas, art, qx, qy, qw, qh, s, 0.94);
        let mut tx = qx + 7.0 * s;
        if let Some(sig) = art.icon_quest_sigil {
            let ssz = 13.0 * s;
            batch.sprite(sig.tex, tx, qy + 5.0 * s, ssz, ssz, sig.uv, WHITE);
            tx += ssz + 4.0 * s;
        }
        let qtitle = tr(zh, &q.title_en, &q.title_zh);
        let qsc = fit_scale(atlas, qtitle, ty.body, ty.small, qx + qw - tx - 6.0 * s);
        let clipped = atlas.truncate_to_width(qtitle, qsc, qx + qw - tx - 6.0 * s);
        batch.text(atlas, tx, qy + 4.5 * s, qsc, GOLD_HI, &clipped);
        for (i, obj) in q.objectives.iter().enumerate() {
            let oy = qy + 23.0 * s + i as f32 * obj_step;
            let done = obj.done();
            let bcol = if done { [0.46, 0.90, 0.52, 0.96] } else { GOLD };
            batch.rect(atlas, qx + 8.0 * s, oy + 4.0 * s, 4.2 * s, 4.2 * s, bcol);
            let lbl = tr(zh, &obj.label_en, &obj.label_zh);
            let line = if obj.target > 1 {
                format!("{lbl} ({}/{})", obj.current, obj.target)
            } else {
                lbl.to_string()
            };
            let osc = fit_scale(atlas, &line, ty.small, ty.micro, qw - 22.0 * s);
            let oclip = atlas.truncate_to_width(&line, osc, qw - 22.0 * s);
            let col = if done {
                [0.46, 0.94, 0.54, 0.98]
            } else {
                TEXT_MAIN
            };
            batch.text(atlas, qx + 16.0 * s, oy, osc, col, &oclip);
        }
    }

    // Bottom XP bar, potion counts/icons, and profile strip.
    if world.player().is_some() {
        let bar_w = HUD_BAR_W_UNIT * s;
        let bar_h = HUD_BAR_H_UNIT * s;
        let cx = width * 0.5;
        let bar_y = height - pad - bar_h - 4.0 * s;

        // Draw official potion icons inside slots 1 (L2) and 2 (R2) with counts.
        let slot_sz = HUD_SLOT_SZ_UNIT * s;
        let gap = HUD_SLOT_GAP_UNIT * s;
        let total_w = 5.0 * slot_sz + 4.0 * gap;
        let sx0 = cx - total_w * 0.5;
        let sy = bar_y + (bar_h - slot_sz) * 0.5;
        let cnt_th = atlas.text_height(ty.micro);
        for (idx, icon, count) in [
            (1usize, art.icon_hp_potion, world.profile.potions_hp),
            (2usize, art.icon_mp_potion, world.profile.potions_mp),
        ] {
            let sx = sx0 + idx as f32 * (slot_sz + gap);
            if let Some(sp) = icon {
                batch.sprite(
                    sp.tex,
                    sx + 2.0,
                    sy + 2.0,
                    slot_sz - 4.0,
                    slot_sz - 4.0,
                    sp.uv,
                    WHITE,
                );
            }
            let cnt = format!("{count}");
            let cw = atlas.measure_text(&cnt, ty.micro);
            let bx = sx + slot_sz - cw - 2.0 * s;
            let by = sy + slot_sz - cnt_th - 0.5 * s;
            batch.rect(
                atlas,
                bx - 1.5 * s,
                by,
                cw + 3.0 * s,
                cnt_th,
                [0.02, 0.02, 0.04, 0.72],
            );
            batch.text(atlas, bx, by, ty.micro, GOLD_HI, &cnt);
        }
        // Draw bound hotbar skill icons & cooldown countdowns inside slots 3 (Y), 4 (B), and optional 3rd slot (5/R1+Y).
        for (hb_idx, bar_idx) in [(0usize, 3usize), (1usize, 4usize)] {
            let sid = &world.skills.hotbar[hb_idx];
            if sid.is_empty() {
                continue;
            }
            let sx = sx0 + bar_idx as f32 * (slot_sz + gap);
            if let Some(def) = world.skills.get_def(sid) {
                if let Some(sp) = art.icon(&def.icon) {
                    batch.sprite(
                        sp.tex,
                        sx + 2.0,
                        sy + 2.0,
                        slot_sz - 4.0,
                        slot_sz - 4.0,
                        sp.uv,
                        WHITE,
                    );
                } else {
                    let ec = def.element.color();
                    batch.rect(
                        atlas,
                        sx + 2.0,
                        sy + 2.0,
                        slot_sz - 4.0,
                        slot_sz - 4.0,
                        [ec[0] * 0.45, ec[1] * 0.45, ec[2] * 0.45, 0.95],
                    );
                    let abbr: String = def.name_en.chars().take(2).collect();
                    draw_centered_in_box(
                        batch,
                        atlas,
                        sx + slot_sz * 0.5,
                        sy,
                        slot_sz,
                        ty.micro,
                        ec,
                        &abbr,
                    );
                }
                let cd = world.skills.cooldown_remaining(sid);
                if cd > 0.05 {
                    batch.rect(
                        atlas,
                        sx + 1.0,
                        sy + 1.0,
                        slot_sz - 2.0,
                        slot_sz - 2.0,
                        [0.02, 0.02, 0.05, 0.76],
                    );
                    draw_centered_in_box(
                        batch,
                        atlas,
                        sx + slot_sz * 0.5,
                        sy,
                        slot_sz,
                        ty.body,
                        GOLD_HI,
                        &format!("{cd:.0}"),
                    );
                }
                let key_lbl = if hb_idx == 0 { "Y" } else { "B" };
                batch.text(atlas, sx + 2.0, sy + 1.0, ty.micro, TEXT_MAIN, key_lbl);
            }
        }
        // Optional 3rd bound skill / Hero Spell slot (`[5]` / `R1+Y`) neatly beside the hotbar.
        let sid2 = &world.skills.hotbar[2];
        if !sid2.is_empty() {
            if let Some(def) = world.skills.get_def(sid2) {
                let sx = sx0 + 5.0 * (slot_sz + gap) + 4.0 * s;
                batch.rect(atlas, sx, sy, slot_sz, slot_sz, [0.07, 0.08, 0.13, 0.92]);
                batch.border_rect(atlas, sx, sy, slot_sz, slot_sz, 1.2, GOLD);
                if let Some(sp) = art.icon(&def.icon) {
                    batch.sprite(
                        sp.tex,
                        sx + 2.0,
                        sy + 2.0,
                        slot_sz - 4.0,
                        slot_sz - 4.0,
                        sp.uv,
                        WHITE,
                    );
                } else {
                    let ec = def.element.color();
                    batch.rect(
                        atlas,
                        sx + 2.0,
                        sy + 2.0,
                        slot_sz - 4.0,
                        slot_sz - 4.0,
                        [ec[0] * 0.45, ec[1] * 0.45, ec[2] * 0.45, 0.95],
                    );
                    let abbr: String = def.name_en.chars().take(2).collect();
                    draw_centered_in_box(
                        batch,
                        atlas,
                        sx + slot_sz * 0.5,
                        sy,
                        slot_sz,
                        ty.micro,
                        ec,
                        &abbr,
                    );
                }
                let cd = world.skills.cooldown_remaining(sid2);
                if cd > 0.05 {
                    batch.rect(
                        atlas,
                        sx + 1.0,
                        sy + 1.0,
                        slot_sz - 2.0,
                        slot_sz - 2.0,
                        [0.02, 0.02, 0.05, 0.76],
                    );
                    draw_centered_in_box(
                        batch,
                        atlas,
                        sx + slot_sz * 0.5,
                        sy,
                        slot_sz,
                        ty.body,
                        GOLD_HI,
                        &format!("{cd:.0}"),
                    );
                }
                batch.text(atlas, sx + 2.0, sy + 1.0, ty.micro, GOLD_HI, "5");
            }
        }

        // Active player buff pills above HP globe.
        if let Some(p) = world.player() {
            let mut bx = cx - bar_w * 0.5 - 56.0 * s;
            let by = bar_y - 22.0 * s;
            for b in p.buffs.iter().take(4) {
                let bc = b.kind.color();
                let btxt = format!("{}{:.0}", b.kind.short_label(), b.remaining.ceil());
                let bbw = (atlas.measure_text(&btxt, ty.micro) + 8.0 * s).max(28.0 * s);
                let bbh = 15.0 * s;
                batch.rect(atlas, bx, by, bbw, bbh, [0.04, 0.05, 0.10, 0.88]);
                batch.border_rect(atlas, bx, by, bbw, bbh, 0.9, bc);
                draw_centered_in_box(batch, atlas, bx + bbw * 0.5, by, bbh, ty.micro, bc, &btxt);
                bx += bbw + 3.0 * s;
            }
        }

        // Class Charge Bar right above the bottom action bar (official per-class TL2 art).
        let ch_frac = (world.skills.charge / 100.0).clamp(0.0, 1.0);
        let ci = (world.profile.class_id as usize).min(3);
        let info_anchor_y = if let Some(cf) = art.hud.charge_frame[ci] {
            let cw = 114.0 * s;
            let ch = cw * (cf.h / cf.w.max(1.0));
            let cx0 = cx - cw * 0.5;
            let cy0 = bar_y - ch + 2.0 * s;
            batch.sprite_ref(cf, cx0, cy0, cw, ch, WHITE);
            if let Some(cb) = art.hud.charge_bar[ci] {
                let bw_in = cw * (cb.w / cf.w.max(1.0));
                let bh_in = ch * (cb.h / cf.h.max(1.0));
                let bx_in = cx - bw_in * 0.5;
                let by_in = cy0 + (ch - bh_in) * 0.52;
                let tint = if world.skills.is_frenzied() {
                    [1.0, 0.45, 0.35, 1.0]
                } else {
                    WHITE
                };
                batch.sprite_crop_right(cb, bx_in, by_in, bw_in, bh_in, ch_frac, tint);
            }
            if let Some(co) = art.hud.charge_overlay[ci] {
                batch.sprite_ref(co, cx0, cy0, cw, ch, WHITE);
            }
            // P5: Per-class Charge identity readout (Engineer 5 orbs, Embermage Overcharge, Berserker Frenzy).
            if world.profile.class_id == 0 {
                let orbs = world.skills.engineer_charge_orbs();
                for oi in 0..5u8 {
                    let ox = cx - 22.0 * s + oi as f32 * 11.0 * s;
                    let oy = cy0 - 5.5 * s;
                    let col = if oi < orbs {
                        [1.0, 0.78, 0.22, 0.98]
                    } else {
                        [0.22, 0.24, 0.30, 0.80]
                    };
                    batch.circle(atlas, ox, oy, 3.2 * s, 8, col);
                }
            } else if world.skills.embermage_overcharged() {
                draw_centered(
                    batch,
                    atlas,
                    cx,
                    cy0 - 12.0 * s,
                    ty.micro,
                    [0.42, 0.92, 1.0, 1.0],
                    tr(zh, "0 MP OVERCHARGE!", "零蓝过载！"),
                );
            } else if world.skills.berserker_frenzied() {
                draw_centered(
                    batch,
                    atlas,
                    cx,
                    cy0 - 12.0 * s,
                    ty.micro,
                    [1.0, 0.34, 0.24, 1.0],
                    tr(zh, "100% CRIT FRENZY!", "百暴狂怒！"),
                );
            }
            cy0 - 1.0 * s
        } else {
            let ch_y = bar_y - 6.0 * s;
            batch.rect(
                atlas,
                cx - bar_w * 0.5,
                ch_y,
                bar_w,
                4.0 * s,
                [0.05, 0.05, 0.09, 0.9],
            );
            let ch_col = if world.skills.is_frenzied() {
                [1.0, 0.30, 0.22, 1.0]
            } else {
                [1.0, 0.68, 0.18, 0.96]
            };
            if ch_frac > 0.005 {
                batch.rect(
                    atlas,
                    cx - bar_w * 0.5,
                    ch_y,
                    bar_w * ch_frac,
                    4.0 * s,
                    ch_col,
                );
            }
            bar_y - 8.5 * s
        };

        let xp_frac =
            (world.profile.xp as f32 / world.profile.xp_to_next().max(1) as f32).clamp(0.0, 1.0);
        let xp_y = bar_y + bar_h + 1.0 * s;
        if let Some(xbase) = art.hud.xp_bar_base {
            let xw = bar_w + 10.0 * s;
            let xh = 8.5 * s;
            batch.sprite_ref(xbase, cx - xw * 0.5, xp_y, xw, xh, WHITE);
            if let Some(xfill) = art.hud.xp_bar_fill {
                let fw = xw * 0.93;
                batch.sprite_crop_right(
                    xfill,
                    cx - fw * 0.5,
                    xp_y + 2.4 * s,
                    fw,
                    3.6 * s,
                    xp_frac,
                    WHITE,
                );
            }
        } else {
            batch.rect(
                atlas,
                cx - bar_w * 0.5,
                xp_y + 0.5 * s,
                bar_w,
                3.0 * s,
                [0.06, 0.06, 0.10, 0.9],
            );
            batch.rect(
                atlas,
                cx - bar_w * 0.5,
                xp_y + 0.5 * s,
                bar_w * xp_frac,
                3.0 * s,
                [0.92, 0.74, 0.24, 0.96],
            );
        }

        let info = format!(
            "Lv.{} {}  |  {} G",
            world.profile.level, world.profile.class_name, world.profile.gold
        );
        let tw = atlas.measure_text(&info, ty.small);
        let th = atlas.text_height(ty.small);
        let pw = tw + 14.0 * s;
        let ph = (th + 5.0 * s).max(16.0 * s);
        let py = info_anchor_y - ph;
        batch.rect(atlas, cx - pw * 0.5, py, pw, ph, [0.03, 0.04, 0.09, 0.84]);
        draw_centered_in_box(batch, atlas, cx, py, ph, ty.small, GOLD_HI, &info);
    }

    // Top-center Boss HP bar when a living Boss is within 28m.
    if let Some(ppos) = world.player().map(|p| p.transform.position) {
        if let Some(boss) = world
            .entities
            .iter()
            .filter(|e| {
                e.tier == MonsterTier::Boss
                    && e.is_alive()
                    && e.transform.position.distance(ppos) <= 28.0
            })
            .min_by(|a, b| {
                a.transform
                    .position
                    .distance(ppos)
                    .total_cmp(&b.transform.position.distance(ppos))
            })
        {
            let frac = (boss.hp / boss.max_hp.max(1.0)).clamp(0.0, 1.0);
            let by = if show_telemetry {
                (HUD_TEL_H_UNIT + 12.0) * s
            } else {
                12.0 * s
            };
            if let Some(bbase) = art.hud.boss_hp_base {
                let bw = 236.0 * s;
                let bh = bw * (bbase.h / bbase.w.max(1.0));
                let bx = (width - bw) * 0.5;
                // Official `ig_boss_health_base` is a backplate: draw base FIRST, then fill bar ON TOP!
                batch.sprite_ref(bbase, bx, by, bw, bh, WHITE);
                if let Some(bbar) = art.hud.boss_hp_bar {
                    let fw = bw * (bbar.w / bbase.w.max(1.0));
                    let fh = bh * (bbar.h / bbase.h.max(1.0));
                    batch.sprite_crop_right(
                        bbar,
                        width * 0.5 - fw * 0.5,
                        by + bh * 0.46,
                        fw,
                        fh,
                        frac,
                        WHITE,
                    );
                } else {
                    batch.rect(
                        atlas,
                        bx + bw * 0.17,
                        by + bh * 0.46,
                        bw * 0.66 * frac,
                        bh * 0.34,
                        [0.84, 0.14, 0.16, 0.98],
                    );
                }
                let btitle = match boss.boss_phase {
                    2 => format!("{} [P3]", boss.name),
                    1 => format!("{} [P2]", boss.name),
                    _ => boss.name.clone(),
                };
                let bsc = fit_scale(atlas, &btitle, ty.body, ty.small, bw * 0.85);
                draw_centered(
                    batch,
                    atlas,
                    width * 0.5,
                    by + bh * 0.08,
                    bsc,
                    [1.0, 0.84, 0.42, 1.0],
                    &btitle,
                );
                draw_centered_in_box(
                    batch,
                    atlas,
                    width * 0.5,
                    by + bh * 0.46,
                    bh * 0.34,
                    ty.micro,
                    WHITE,
                    &format!("{:.0} / {:.0}", boss.hp, boss.max_hp),
                );
            } else {
                let bw = 224.0 * s;
                let bh = 15.0 * s;
                let bx = (width - bw) * 0.5;
                let by_fb = by + 16.0 * s;
                draw_centered(
                    batch,
                    atlas,
                    width * 0.5,
                    by,
                    ty.body,
                    [1.0, 0.80, 0.38, 1.0],
                    &boss.name,
                );
                batch.rect(
                    atlas,
                    bx - 1.5,
                    by_fb - 1.5,
                    bw + 3.0,
                    bh + 3.0,
                    [0.04, 0.02, 0.04, 0.92],
                );
                batch.rect(atlas, bx, by_fb, bw * frac, bh, [0.84, 0.14, 0.16, 0.98]);
                batch.border_rect(atlas, bx - 1.5, by_fb - 1.5, bw + 3.0, bh + 3.0, 1.2, GOLD);
                draw_centered_in_box(
                    batch,
                    atlas,
                    width * 0.5,
                    by_fb,
                    bh,
                    ty.micro,
                    WHITE,
                    &format!("{:.0} / {:.0}", boss.hp, boss.max_hp),
                );
            }
        } else if let Some(champ) = world
            .entities
            .iter()
            .filter(|e| {
                e.tier == MonsterTier::Champion
                    && e.is_alive()
                    && e.transform.position.distance(ppos) <= 16.0
            })
            .min_by(|a, b| {
                a.transform
                    .position
                    .distance(ppos)
                    .total_cmp(&b.transform.position.distance(ppos))
            })
        {
            let frac = (champ.hp / champ.max_hp.max(1.0)).clamp(0.0, 1.0);
            let by = if show_telemetry {
                (HUD_TEL_H_UNIT + 12.0) * s
            } else {
                12.0 * s
            };
            let bw = 196.0 * s;
            let bh = 12.0 * s;
            let bx = (width - bw) * 0.5;
            let by_fb = by + 15.0 * s;
            let title = if let Some(aff) = champ.elite_affix {
                format!("{} [{}]", champ.name, aff.label(zh))
            } else {
                champ.name.clone()
            };
            let tsc = fit_scale(atlas, &title, ty.small, ty.micro, bw * 1.15);
            draw_centered(
                batch,
                atlas,
                width * 0.5,
                by,
                tsc,
                [0.84, 0.56, 1.0, 1.0],
                &title,
            );
            batch.rect(
                atlas,
                bx - 1.5,
                by_fb - 1.5,
                bw + 3.0,
                bh + 3.0,
                [0.04, 0.02, 0.08, 0.90],
            );
            batch.rect(atlas, bx, by_fb, bw * frac, bh, [0.56, 0.24, 0.88, 0.96]);
            batch.border_rect(
                atlas,
                bx - 1.5,
                by_fb - 1.5,
                bw + 3.0,
                bh + 3.0,
                1.0,
                [0.82, 0.52, 1.0, 0.95],
            );
            draw_centered_in_box(
                batch,
                atlas,
                width * 0.5,
                by_fb,
                bh,
                ty.micro,
                WHITE,
                &format!("{:.0} / {:.0}", champ.hp, champ.max_hp),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_tutorial_card(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    zh: bool,
    title: &str,
    body: &str,
) {
    let bw = (380.0 * s).min(width - 20.0 * s);
    let bh = 84.0 * s;
    let bx = (width - bw) * 0.5;
    let by = height - bh - 92.0 * s;
    draw_panel_box(batch, atlas, art, bx, by, bw, bh, s, false);
    batch.text(atlas, bx + 14.0 * s, by + 7.0 * s, ty.label, GOLD_HI, title);
    draw_wrapped(
        batch,
        atlas,
        bx + 14.0 * s,
        by + 27.0 * s,
        bw - 28.0 * s,
        15.0 * s,
        3,
        ty.small,
        TEXT_MAIN,
        body,
    );
    let ok = tr(zh, "[A / B] Got it", "[A / B] 知道了");
    let ow = atlas.measure_text(ok, ty.small);
    batch.text(
        atlas,
        bx + bw - ow - 12.0 * s,
        by + bh - 17.0 * s,
        ty.small,
        GOLD_HI,
        ok,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_interact_prompt(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    prompt: &str,
) {
    let label = format!("[A / F] {prompt}");
    let sc = fit_scale(atlas, &label, ty.body, ty.small, width - 48.0 * s);
    let tw = atlas.measure_text(&label, sc);
    let pw = (tw + 24.0 * s).min(width - 20.0 * s);
    let ph = 24.0 * s;
    let cx = width * 0.5;
    let py = height - 102.0 * s;
    draw_tooltip_box(batch, atlas, art, cx - pw * 0.5, py, pw, ph, s, 0.96);
    let clipped = atlas.truncate_to_width(&label, sc, pw - 14.0 * s);
    draw_centered_in_box(batch, atlas, cx, py, ph, sc, GOLD_HI, &clipped);
}

#[allow(clippy::too_many_arguments)]
fn draw_toast(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    py: f32,
    msg: &str,
    alpha: f32,
) {
    let sc = fit_scale(atlas, msg, ty.body, ty.small, width - 48.0 * s);
    let tw = atlas.measure_text(msg, sc);
    let pw = (tw + 26.0 * s).min(width - 24.0 * s);
    let ph = 25.0 * s;
    let cx = width * 0.5;
    draw_tooltip_box(batch, atlas, art, cx - pw * 0.5, py, pw, ph, s, alpha);
    let clipped = atlas.truncate_to_width(msg, sc, pw - 14.0 * s);
    draw_centered_in_box(
        batch,
        atlas,
        cx,
        py,
        ph,
        sc,
        [GOLD_HI[0], GOLD_HI[1], GOLD_HI[2], alpha],
        &clipped,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_zone_select(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    zh: bool,
    cursor: usize,
    zones: &[&str],
) {
    batch.rect(atlas, 0.0, 0.0, width, height, DIM_BG);
    let cx = width * 0.5;
    let mw = 416.0 * s;
    let row_h = 30.0 * s;
    let visible = zones.len().min(7);
    let mh = visible as f32 * row_h + 54.0 * s;
    let my = (height - mh - 20.0 * s) * 0.5;
    draw_panel_box(batch, atlas, art, cx - mw * 0.5, my, mw, mh, s, true);
    draw_centered(
        batch,
        atlas,
        cx,
        my + 9.0 * s,
        ty.title,
        GOLD_HI,
        tr(zh, "WAYPOINT TRAVEL", "传送点旅行"),
    );
    let scroll = if visible > 0 {
        cursor.saturating_sub(visible - 1)
    } else {
        0
    };
    for (vi, idx) in (scroll..zones.len().min(scroll + visible)).enumerate() {
        let z = zones[idx];
        let ry = my + 38.0 * s + vi as f32 * row_h;
        let box_h = row_h - 3.5 * s;
        let sel = idx == cursor;
        if sel {
            batch.rect(
                atlas,
                cx - mw * 0.5 + 10.0 * s,
                ry,
                mw - 20.0 * s,
                box_h,
                ROW_HI,
            );
            batch.border_rect(
                atlas,
                cx - mw * 0.5 + 10.0 * s,
                ry,
                mw - 20.0 * s,
                box_h,
                1.2,
                GOLD,
            );
        }
        let label = atlas.truncate_to_width(z, ty.body, mw - 36.0 * s);
        draw_centered_in_box(
            batch,
            atlas,
            cx,
            ry,
            box_h,
            ty.body,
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
        ty,
        tr(
            zh,
            "[D-Pad] Select  [A] Travel  [B] Back",
            "[十字键] 选择  [A] 传送  [B] 返回",
        ),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_pause_menu(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    zh: bool,
    cursor: usize,
    items: &[&str],
    show_controls: bool,
) {
    batch.rect(atlas, 0.0, 0.0, width, height, DIM_BG);
    let cx = width * 0.5;
    if show_controls {
        let cw = 452.0 * s;
        let ch = 250.0 * s;
        let cy = (height - ch - 20.0 * s) * 0.5;
        draw_panel_box(batch, atlas, art, cx - cw * 0.5, cy, cw, ch, s, true);
        draw_centered(
            batch,
            atlas,
            cx,
            cy + 10.0 * s,
            ty.title,
            GOLD_HI,
            tr(zh, "CONTROLS", "操作说明"),
        );
        let rows = [
            (tr(zh, "Move", "移动"), "L-Stick / D-Pad / WASD / Click"),
            (tr(zh, "Interact / Attack", "交互/攻击"), "A / F / E"),
            (tr(zh, "Melee Attack", "近战攻击"), "X / Space"),
            (
                tr(zh, "HP / MP Potion", "生命/法力药水"),
                "L2 / R2  (1 / 2)",
            ),
            (
                tr(zh, "Camera Orbit/Zoom", "视角旋转/缩放"),
                "R-Stick / RMB / L1-R1",
            ),
            (tr(zh, "Character / Pack", "角色与背包"), "Select / I / Tab"),
            (tr(zh, "Pause Menu", "暂停菜单"), "Start / Esc"),
            (tr(zh, "Quick Quit", "快速退出"), "Hold Start + Select"),
        ];
        for (i, (k, v)) in rows.iter().enumerate() {
            let ry = cy + 40.0 * s + i as f32 * 24.0 * s;
            batch.text(atlas, cx - cw * 0.5 + 16.0 * s, ry, ty.small, GOLD, k);
            let vc = atlas.truncate_to_width(v, ty.small, cw - 196.0 * s);
            batch.text(
                atlas,
                cx - cw * 0.5 + 178.0 * s,
                ry,
                ty.small,
                TEXT_MAIN,
                &vc,
            );
        }
        draw_hint_bar(
            batch,
            atlas,
            width,
            height,
            s,
            ty,
            tr(zh, "[A / B / Esc] Return", "[A / B / Esc] 返回"),
        );
        return;
    }

    let row_h = 28.5 * s;
    let mw = 292.0 * s;
    let mh = items.len() as f32 * row_h + 52.0 * s;
    let my = (height - mh - 20.0 * s) * 0.5;
    draw_panel_box(batch, atlas, art, cx - mw * 0.5, my, mw, mh, s, true);
    draw_centered(
        batch,
        atlas,
        cx,
        my + 9.0 * s,
        ty.title,
        GOLD_HI,
        tr(zh, "PAUSED", "游戏暂停"),
    );
    for (i, label) in items.iter().enumerate() {
        let ry = my + 38.0 * s + i as f32 * row_h;
        let box_h = row_h - 3.5 * s;
        let sel = i == cursor;
        if sel {
            batch.rect(
                atlas,
                cx - mw * 0.5 + 10.0 * s,
                ry,
                mw - 20.0 * s,
                box_h,
                ROW_HI,
            );
            batch.border_rect(
                atlas,
                cx - mw * 0.5 + 10.0 * s,
                ry,
                mw - 20.0 * s,
                box_h,
                1.2,
                GOLD,
            );
        }
        let sc = fit_scale(atlas, label, ty.label, ty.body, mw - 28.0 * s);
        draw_centered_in_box(
            batch,
            atlas,
            cx,
            ry,
            box_h,
            sc,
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
        ty,
        tr(
            zh,
            "[D-Pad] Select  [A] Confirm  [B/Start] Resume",
            "[十字键] 选择  [A] 确认  [B/Start] 继续",
        ),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_inventory(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    zh: bool,
    world: &GameWorld,
    cursor: usize,
    stash_gold: u32,
) {
    batch.rect(atlas, 0.0, 0.0, width, height, DIM_BG);
    let pw = 462.0 * s;
    let ph = 314.0 * s;
    let px = (width - pw) * 0.5;
    let py = (height - ph - 20.0 * s) * 0.5;
    draw_panel_box(batch, atlas, art, px, py, pw, ph, s, true);
    draw_centered(
        batch,
        atlas,
        px + pw * 0.5,
        py + 6.0 * s,
        ty.title,
        GOLD_HI,
        tr(zh, "CHARACTER & PACK", "角色与背包"),
    );

    let lx = px + 10.0 * s;
    let ly = py + 29.0 * s;
    let left_w = 222.0 * s;
    let (hp, max_hp, mp, max_mp) = world
        .player()
        .map(|p| (p.hp, p.max_hp, p.mp, p.max_mp))
        .unwrap_or((100.0, 100.0, 50.0, 50.0));
    let prof = &world.profile;
    let inv = &world.inventory;
    let d = &world.derived;
    let pts_tag = if prof.stat_points > 0 {
        format!(" (+{})", prof.stat_points)
    } else {
        String::new()
    };
    let gold_line = if stash_gold > 0 {
        format!(
            "{}: {}G · {}: {}G",
            tr(zh, "Gold", "金币"),
            prof.gold,
            tr(zh, "Stash", "共享箱"),
            stash_gold
        )
    } else {
        format!(
            "{}: {}G · XP {}/{}",
            tr(zh, "Gold", "金币"),
            prof.gold,
            prof.xp,
            prof.xp_to_next()
        )
    };
    let ng_tag = prof.ng_plus_label();
    let ng_suffix = if ng_tag.is_empty() {
        String::new()
    } else {
        format!(" [{ng_tag}]")
    };
    let live_dodge = world.effective_dodge_chance();
    let live_crit = world.effective_crit_chance();
    let combat_extra = if d.dual_wielding {
        format!(
            "  {} {:.0}%  {} {:.0}%",
            tr(zh, "DOD", "闪避"),
            live_dodge,
            tr(zh, "EXE", "处决"),
            d.execute_chance
        )
    } else if d.has_shield {
        format!(
            "  {} {:.0}%  {} {:.0}%",
            tr(zh, "DOD", "闪避"),
            live_dodge,
            tr(zh, "BLK", "格挡"),
            d.block_chance
        )
    } else {
        format!("  {} {:.0}%", tr(zh, "DOD", "闪避"), live_dodge)
    };
    let mut set_line = if let Some((sid, cnt)) = d.active_sets.first() {
        let sname = world.sets.display_name(sid, zh);
        format!("{}  [SET: {} x{}]", gold_line, sname, cnt)
    } else {
        gold_line
    };
    if !d.active_procs.is_empty() {
        set_line.push_str(&format!("  ★{}", d.active_procs[0].label(zh)));
    } else if let Some((fid, rem)) = world.fish_buff {
        let (en, cn, _, _, _) = openrunic_world::fish_form_info(fid);
        set_line.push_str(&format!("  [{} {:.0}s]", tr(zh, en, cn), rem));
    }
    let live_armor = world.effective_player_armor();
    let stats_lines = [
        (
            format!(
                "{} · {} Lv.{}{}",
                prof.name, prof.class_name, prof.level, ng_suffix
            ),
            GOLD_HI,
        ),
        (
            format!("HP {:.0}/{:.0}   MP {:.0}/{:.0}", hp, max_hp, mp, max_mp),
            TEXT_MAIN,
        ),
        (
            format!(
                "{} {:.0}-{:.0} {} {:.0} {} {:.0}%{}",
                tr(zh, "DMG", "伤"),
                d.min_dmg,
                d.max_dmg,
                tr(zh, "ARM", "甲"),
                live_armor,
                tr(zh, "CRT", "暴"),
                live_crit,
                combat_extra
            ),
            TEXT_MAIN,
        ),
        (
            format!(
                "STR {} DEX {} FOC {} VIT {}{}",
                d.strength, d.dexterity, d.focus, d.vitality, pts_tag
            ),
            if prof.stat_points > 0 {
                GOLD_HI
            } else {
                TEXT_DIM
            },
        ),
        (set_line, GOLD),
    ];
    for (i, (ln, col)) in stats_lines.iter().enumerate() {
        let sc = fit_scale(atlas, ln, ty.small, ty.micro, left_w);
        let clipped = atlas.truncate_to_width(ln, sc, left_w);
        batch.text(atlas, lx, ly + i as f32 * 15.0 * s, sc, *col, &clipped);
    }

    let eq_top = ly + 79.0 * s;
    batch.rect(
        atlas,
        lx,
        eq_top - 3.0 * s,
        left_w,
        1.0,
        [BRONZE[0], BRONZE[1], BRONZE[2], 0.50],
    );
    batch.text(
        atlas,
        lx,
        eq_top + 1.0 * s,
        ty.small,
        GOLD_HI,
        tr(zh, "EQUIPPED", "已装备"),
    );
    for (i, &eslot) in ALL_EQUIP_SLOTS.iter().enumerate() {
        let col_i = i / 6;
        let row_i = i % 6;
        let ex = lx + col_i as f32 * 112.0 * s;
        let ey = eq_top + 18.0 * s + row_i as f32 * 17.5 * s;
        let (txt, col) = if let Some(it) = inv.get_equipped(eslot) {
            (
                format!("{}: {}", eslot.short_tag(), it.display_name(zh)),
                it.rarity.color(),
            )
        } else {
            (
                format!("{}: --", eslot.short_tag()),
                [0.48, 0.52, 0.62, 0.88],
            )
        };
        let clipped = atlas.truncate_to_width(&txt, ty.micro, 108.0 * s);
        batch.text(atlas, ex, ey, ty.micro, col, &clipped);
    }

    // Vertical divider
    let div_x = px + 237.0 * s;
    batch.rect(
        atlas,
        div_x,
        ly,
        1.0,
        ph - 92.0 * s,
        [BRONZE[0], BRONZE[1], BRONZE[2], 0.55],
    );

    // Right column: 24-slot (6x4) pack grid
    let rx = div_x + 9.0 * s;
    let right_w = px + pw - rx - 10.0 * s;
    let pack_hdr = format!(
        "{} ({}/{})",
        tr(zh, "PACK", "行囊"),
        inv.bag.len(),
        MAX_BAG_SLOTS
    );
    batch.text(atlas, rx, ly - 1.0 * s, ty.body, GOLD_HI, &pack_hdr);
    let gy = ly + 19.0 * s;
    let slot = 30.5 * s;
    let gap = 4.2 * s;
    let sel_idx = cursor % MAX_BAG_SLOTS;
    for i in 0..MAX_BAG_SLOTS {
        let c = i % 6;
        let r = i / 6;
        let sx = rx + c as f32 * (slot + gap);
        let sy = gy + r as f32 * (slot + gap);
        let sel = i == sel_idx;
        let item = inv.bag.get(i);
        batch.rect(
            atlas,
            sx,
            sy,
            slot,
            slot,
            if sel {
                ROW_HI
            } else if let Some(it) = item {
                let rc = it.rarity.color();
                [
                    0.08 + rc[0] * 0.08,
                    0.09 + rc[1] * 0.08,
                    0.14 + rc[2] * 0.08,
                    0.96,
                ]
            } else {
                [0.08, 0.09, 0.15, 0.92]
            },
        );
        if let Some(it) = item {
            let sp = art.icon(&it.icon).or(match it.kind {
                ItemKind::Gem { .. } => art.icon_ember,
                ItemKind::Fish { .. } => art.icon_hp_potion,
                ItemKind::SpellScroll { .. } => art.icon_mp_potion,
                _ => None,
            });
            if let Some(sp) = sp {
                batch.sprite(
                    sp.tex,
                    sx + 2.0,
                    sy + 2.0,
                    slot - 4.0,
                    slot - 4.0,
                    sp.uv,
                    WHITE,
                );
            } else {
                let rc = it.rarity.color();
                batch.rect(
                    atlas,
                    sx + 3.0 * s,
                    sy + 3.0 * s,
                    slot - 6.0 * s,
                    3.5 * s,
                    rc,
                );
                draw_centered_in_box(
                    batch,
                    atlas,
                    sx + slot * 0.5,
                    sy,
                    slot,
                    ty.micro,
                    rc,
                    it.short_tag(),
                );
            }
            if !it.identified && it.rarity != openrunic_world::Rarity::Normal {
                batch.text(atlas, sx + 2.5 * s, sy + 1.5 * s, ty.micro, GOLD_HI, "?");
            }
            for si in 0..it.sockets.min(3) {
                let filled = (si as usize) < it.socketed_gems.len();
                let dx = sx + 3.0 * s + si as f32 * 5.0 * s;
                let dy = sy + slot - 6.0 * s;
                let col = if filled {
                    [0.36, 0.94, 1.0, 1.0]
                } else {
                    [0.24, 0.30, 0.40, 0.9]
                };
                batch.rect(atlas, dx, dy, 3.5 * s, 3.5 * s, col);
            }
            if it.enchants > 0 {
                batch.text(
                    atlas,
                    sx + slot - 9.0 * s,
                    sy + slot - 11.5 * s,
                    ty.micro,
                    [0.86, 0.56, 1.0, 1.0],
                    "+",
                );
            }
        }
        let bcol = if sel {
            GOLD_HI
        } else if let Some(it) = item {
            let rc = it.rarity.color();
            [rc[0], rc[1], rc[2], 0.85]
        } else {
            [BRONZE[0], BRONZE[1], BRONZE[2], 0.55]
        };
        batch.border_rect(atlas, sx, sy, slot, slot, if sel { 2.0 } else { 1.0 }, bcol);
    }

    let cons_y = gy + 4.0 * (slot + gap) + 5.0 * s;
    let cons_line = format!(
        "HP×{}  MP×{}  ID×{}  TP×{}",
        prof.potions_hp, prof.potions_mp, inv.id_scrolls, inv.tp_scrolls
    );
    let csc = fit_scale(atlas, &cons_line, ty.small, ty.micro, right_w);
    batch.text(
        atlas,
        rx,
        cons_y,
        csc,
        [0.68, 0.90, 1.0, 0.98],
        &atlas.truncate_to_width(&cons_line, csc, right_w),
    );
    let note = if inv.bag.is_empty() {
        tr(
            zh,
            "Defeat foes or open chests for loot",
            "击败敌人或开启宝箱获取战利品",
        )
    } else {
        tr(
            zh,
            "L2/R2 Potions · [A] Equip/ID/Socket",
            "L2/R2 喝药 · [A] 装备/鉴定/镶嵌",
        )
    };
    batch.text(
        atlas,
        rx,
        cons_y + 17.0 * s,
        ty.micro,
        TEXT_DIM,
        &atlas.truncate_to_width(note, ty.micro, right_w),
    );

    // Bottom full-width 2-line tooltip card with stat delta vs equipped
    let tx = px + 10.0 * s;
    let th = 46.0 * s;
    let ty_box = py + ph - th - 8.0 * s;
    let tw = pw - 20.0 * s;
    draw_tooltip_box(batch, atlas, art, tx, ty_box, tw, th, s, 0.97);
    if let Some(it) = inv.bag.get(sel_idx) {
        let head = format!(
            "{}  [Lv.{} {}]  {}G",
            it.display_name(zh),
            it.level,
            it.rarity.label(zh),
            (it.value / 2).max(1)
        );
        let hsc = fit_scale(atlas, &head, ty.body, ty.small, tw - 16.0 * s);
        batch.text(
            atlas,
            tx + 8.0 * s,
            ty_box + 5.0 * s,
            hsc,
            it.rarity.color(),
            &atlas.truncate_to_width(&head, hsc, tw - 16.0 * s),
        );
        let mut sub = it.summary_line(zh);
        if let Some(pk) = it.proc_kind {
            sub.push_str(&format!("  ★{}", pk.label(zh)));
        }
        let multi_deltas = inv.compare_delta_lines(it, zh);
        let delta_parts: Vec<(String, bool)> = if !multi_deltas.is_empty() {
            multi_deltas.into_iter().take(2).collect()
        } else {
            it.compare_against_equipped(inv, zh).into_iter().collect()
        };
        let delta_w: f32 = if delta_parts.is_empty() {
            0.0
        } else {
            delta_parts
                .iter()
                .map(|(t, _)| atlas.measure_text(t, ty.small) + 8.0 * s)
                .sum::<f32>()
                + 6.0 * s
        };
        batch.text(
            atlas,
            tx + 8.0 * s,
            ty_box + 25.0 * s,
            ty.small,
            TEXT_MAIN,
            &atlas.truncate_to_width(&sub, ty.small, (tw - 18.0 * s - delta_w).max(80.0 * s)),
        );
        if !delta_parts.is_empty() {
            let mut rx_d = tx + tw - 8.0 * s;
            for (dtxt, is_up) in delta_parts.iter().rev() {
                let dcol = if *is_up {
                    [0.38, 0.98, 0.48, 1.0]
                } else {
                    [1.0, 0.46, 0.42, 1.0]
                };
                let dw = atlas.measure_text(dtxt, ty.small);
                rx_d -= dw;
                batch.text(atlas, rx_d, ty_box + 25.0 * s, ty.small, dcol, dtxt);
                rx_d -= 8.0 * s;
            }
        }
    } else {
        draw_centered_in_box(
            batch,
            atlas,
            tx + tw * 0.5,
            ty_box,
            th,
            ty.body,
            TEXT_DIM,
            tr(
                zh,
                "Empty slot — press [X] to cast Town Portal",
                "空槽位 — 按 [X] 使用回城卷轴返回城镇",
            ),
        );
    }

    draw_hint_bar(
        batch,
        atlas,
        width,
        height,
        s,
        ty,
        tr(
            zh,
            "[D-Pad] Slot  [A] Equip/ID  [X] Drop/TP  [Y] +Stat  [B] Close",
            "[十字键] 选槽  [A] 装备/鉴定  [X] 丢弃/回城  [Y] 加点  [B] 关闭",
        ),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_skill_tree(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    zh: bool,
    world: &GameWorld,
    tree_idx: usize,
    cursor: usize,
) {
    batch.rect(atlas, 0.0, 0.0, width, height, DIM_BG);
    let pw = 462.0 * s;
    let ph = 314.0 * s;
    let px = (width - pw) * 0.5;
    let py = (height - ph - 20.0 * s) * 0.5;
    draw_panel_box(batch, atlas, art, px, py, pw, ph, s, true);
    let title = format!(
        "{}  ·  {} ({}: {})",
        world.profile.class_name,
        tr(zh, "SKILLS", "技能树"),
        tr(zh, "Pts", "点数"),
        world.skills.skill_points
    );
    let tsc = fit_scale(atlas, &title, ty.title, ty.label, pw - 24.0 * s);
    draw_centered(
        batch,
        atlas,
        px + pw * 0.5,
        py + 7.0 * s,
        tsc,
        GOLD_HI,
        &title,
    );

    // 3 class skill trees + 4th tab for Universal Learned Spells
    let active_tree = tree_idx % 4;
    let base_tabs = skill_tree_names(world.profile.class_id);
    let tabs: [(&str, &str); 4] = [
        base_tabs[0],
        base_tabs[1],
        base_tabs[2],
        ("Spells", "通用法术"),
    ];
    let tab_w = (pw - 24.0 * s) / 4.0;
    let tab_y = py + 31.0 * s;
    let tab_h = 22.0 * s;
    for (i, (en, cn)) in tabs.iter().enumerate() {
        let tx = px + 12.0 * s + i as f32 * tab_w;
        let sel = i == active_tree;
        batch.rect(
            atlas,
            tx + 2.0 * s,
            tab_y,
            tab_w - 4.0 * s,
            tab_h,
            if sel {
                ROW_HI
            } else {
                [0.08, 0.09, 0.15, 0.92]
            },
        );
        batch.border_rect(
            atlas,
            tx + 2.0 * s,
            tab_y,
            tab_w - 4.0 * s,
            tab_h,
            if sel { 1.6 } else { 0.9 },
            if sel { GOLD_HI } else { BRONZE },
        );
        let tlbl = tr(zh, en, cn);
        let t_sc = fit_scale(atlas, tlbl, ty.body, ty.small, tab_w - 10.0 * s);
        draw_centered_in_box(
            batch,
            atlas,
            tx + tab_w * 0.5,
            tab_y,
            tab_h,
            t_sc,
            if sel { GOLD_HI } else { TEXT_DIM },
            tlbl,
        );
    }

    let list: Vec<_> = if active_tree == 3 {
        world.skills.spell_defs.iter().collect()
    } else {
        world
            .skills
            .defs
            .iter()
            .filter(|d| d.tree_idx == active_tree)
            .collect()
    };
    let sel_row = if list.is_empty() {
        0
    } else {
        cursor % list.len()
    };
    let visible = 4usize;
    let scroll = sel_row.saturating_sub(visible - 1);
    let ry0 = tab_y + tab_h + 7.0 * s;
    let row_h = 56.0 * s;
    let row_gap = 5.0 * s;
    for (vi, idx) in (scroll..list.len().min(scroll + visible)).enumerate() {
        let def = list[idx];
        let ry = ry0 + vi as f32 * (row_h + row_gap);
        let sel = idx == sel_row;
        let rank = world.skills.rank(&def.id);
        let rx = px + 12.0 * s;
        let rw = pw - 24.0 * s;
        batch.rect(
            atlas,
            rx,
            ry,
            rw,
            row_h,
            if sel {
                ROW_HI
            } else {
                [0.08, 0.09, 0.15, 0.92]
            },
        );
        batch.border_rect(
            atlas,
            rx,
            ry,
            rw,
            row_h,
            if sel { 1.8 } else { 0.9 },
            if sel {
                GOLD_HI
            } else if rank > 0 {
                def.element.color()
            } else {
                BRONZE
            },
        );
        let isz = 38.0 * s;
        let ix = rx + 7.0 * s;
        let iy = ry + (row_h - isz) * 0.5;
        if let Some(sp) = art.icon(&def.icon) {
            batch.sprite(sp.tex, ix, iy, isz, isz, sp.uv, WHITE);
        } else {
            let ec = def.element.color();
            batch.rect(
                atlas,
                ix,
                iy,
                isz,
                isz,
                [ec[0] * 0.35, ec[1] * 0.35, ec[2] * 0.35, 0.95],
            );
            let abbr: String = def.name_en.chars().take(2).collect();
            draw_centered_in_box(batch, atlas, ix + isz * 0.5, iy, isz, ty.body, ec, &abbr);
        }
        batch.border_rect(atlas, ix, iy, isz, isz, 1.0, def.element.color());

        let tx = ix + isz + 10.0 * s;
        let meta = if def.kind == SkillKind::Passive {
            tr(zh, "Passive", "被动").to_string()
        } else {
            let r_eff = rank.max(1);
            format!("MP {:.0}  CD {:.1}s", def.scaled_mana(r_eff), def.cooldown)
        };
        let meta_w = atlas.measure_text(&meta, ty.small);
        batch.text(
            atlas,
            rx + rw - meta_w - 8.0 * s,
            ry + 4.5 * s,
            ty.small,
            [0.58, 0.88, 1.0, 0.98],
            &meta,
        );

        let bind_tag = match world.skills.hotbar_slot_of(&def.id) {
            Some(0) => " [Y]",
            Some(1) => " [B]",
            Some(2) => " [5]",
            _ => "",
        };
        let tier_tag = if active_tree == 3 {
            ""
        } else {
            openrunic_world::SkillDef::tier_badge(rank)
        };
        let hdr = if active_tree == 3 {
            let status = if rank > 0 {
                tr(zh, "Learned", "已习得")
            } else {
                tr(zh, "Scroll Needed", "需卷轴")
            };
            format!("{} ({status}){bind_tag}", def.display_name(zh))
        } else {
            format!(
                "{} ({}/{}){tier_tag}{bind_tag}",
                def.display_name(zh),
                rank,
                def.max_level
            )
        };
        let hdr_budget = (rx + rw - meta_w - 16.0 * s - tx).max(80.0 * s);
        let hsc = fit_scale(atlas, &hdr, ty.body, ty.small, hdr_budget);
        batch.text(
            atlas,
            tx,
            ry + 3.5 * s,
            hsc,
            if rank > 0 { GOLD_HI } else { TEXT_MAIN },
            &atlas.truncate_to_width(&hdr, hsc, hdr_budget),
        );
        draw_wrapped(
            batch,
            atlas,
            tx,
            ry + 22.0 * s,
            rw - isz - 26.0 * s,
            14.5 * s,
            2,
            ty.small,
            TEXT_DIM,
            def.description(zh),
        );
    }

    draw_hint_bar(
        batch,
        atlas,
        width,
        height,
        s,
        ty,
        tr(
            zh,
            "[Up/Dn] Skill  [L1/R1] Tree  [A] Learn  [X] Bind  [B] Close",
            "[上下] 选技能  [L1/R1] 切换系  [A] 升级  [X] 绑定  [B] 关闭",
        ),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_death(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    zh: bool,
    cursor: usize,
    hardcore: bool,
    revive_cost: u32,
    gold: u32,
) {
    batch.rect(atlas, 0.0, 0.0, width, height, [0.08, 0.01, 0.01, 0.74]);
    let cx = width * 0.5;
    let pw = 384.0 * s;
    let rows: Vec<String> = if hardcore {
        vec![tr(zh, "Return to Title", "返回主菜单").into()]
    } else {
        let here = if revive_cost == 0 {
            tr(zh, "Revive Here (Free)", "原地复活（免费）").into()
        } else {
            format!("{} ({revive_cost} G)", tr(zh, "Revive Here", "原地复活"))
        };
        vec![
            tr(zh, "Revive in Town (Free)", "回城复活（免费）").into(),
            here,
            tr(zh, "Return to Title", "返回主菜单").into(),
        ]
    };
    let rh = 34.0 * s;
    let ph = rows.len() as f32 * rh + 92.0 * s;
    let px = cx - pw * 0.5;
    let py = (height - ph) * 0.5;
    let crimson = [0.84, 0.24, 0.22, 0.98];
    if let Some(ns) = art.hud.panel_bold {
        batch.rect(
            atlas,
            px + 6.0 * s,
            py + 6.0 * s,
            pw - 12.0 * s,
            ph - 12.0 * s,
            [0.06, 0.02, 0.03, 0.94],
        );
        batch.nine_slice(&ns, px, py, pw, ph, 18.0 * s, [1.0, 0.72, 0.70, 1.0]);
    } else {
        batch.rect(atlas, px, py, pw, ph, [0.06, 0.02, 0.03, 0.95]);
        batch.border_rect(atlas, px, py, pw, ph, 1.8, crimson);
    }
    draw_centered(
        batch,
        atlas,
        cx,
        py + 14.0 * s,
        ty.title,
        [1.0, 0.38, 0.34, 1.0],
        tr(zh, "YOU HAVE FALLEN", "你已阵亡"),
    );
    let sub = if hardcore {
        tr(
            zh,
            "Hardcore hero permanently lost.",
            "专家模式角色已永久阵亡，无法继续读取。",
        )
        .to_string()
    } else {
        format!("{}: {gold} G", tr(zh, "Gold", "金币"))
    };
    draw_centered(batch, atlas, cx, py + 44.0 * s, ty.body, TEXT_DIM, &sub);
    for (i, label) in rows.iter().enumerate() {
        let ry = py + 72.0 * s + i as f32 * rh;
        let box_h = rh - 5.0 * s;
        let sel = i == cursor;
        if sel {
            batch.rect(
                atlas,
                px + 14.0 * s,
                ry,
                pw - 28.0 * s,
                box_h,
                [0.28, 0.08, 0.08, 0.92],
            );
            batch.border_rect(atlas, px + 14.0 * s, ry, pw - 28.0 * s, box_h, 1.2, GOLD);
        }
        draw_centered_in_box(
            batch,
            atlas,
            cx,
            ry,
            box_h,
            ty.label,
            if sel { GOLD_HI } else { TEXT_MAIN },
            label,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_service_list(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    zh: bool,
    title: &str,
    tabs: &[&str],
    tab: usize,
    cursor: usize,
    gold: u32,
    stash_gold: Option<u32>,
    entries: &[ServiceEntry],
    empty_msg: &str,
    hint: &str,
) {
    batch.rect(atlas, 0.0, 0.0, width, height, DIM_BG);
    let pw = 462.0 * s;
    let ph = 314.0 * s;
    let px = (width - pw) * 0.5;
    let py = (height - ph - 20.0 * s) * 0.5;
    draw_panel_box(batch, atlas, art, px, py, pw, ph, s, true);

    let visible = 5usize;
    let sel_idx = if entries.is_empty() {
        0
    } else {
        cursor % entries.len()
    };
    let pager = if entries.len() > visible {
        format!("  ({}/{})", sel_idx + 1, entries.len())
    } else {
        String::new()
    };
    let gold_str = if let Some(sg) = stash_gold {
        format!(
            "{}: {gold}G · {}: {sg}G{pager}",
            tr(zh, "Gold", "金币"),
            tr(zh, "Stash", "共享箱")
        )
    } else {
        format!("{}: {gold}G{pager}", tr(zh, "Gold", "金币"))
    };
    let gsc = fit_scale(atlas, &gold_str, ty.body, ty.small, pw * 0.50);
    let gw = atlas.measure_text(&gold_str, gsc);
    let tsc = fit_scale(atlas, title, ty.title, ty.label, pw - gw - 34.0 * s);
    batch.text(
        atlas,
        px + 12.0 * s,
        py + 7.0 * s,
        tsc,
        GOLD_HI,
        &atlas.truncate_to_width(title, tsc, (pw - gw - 30.0 * s).max(120.0 * s)),
    );
    batch.text(
        atlas,
        px + pw - gw - 12.0 * s,
        py + 10.0 * s,
        gsc,
        GOLD,
        &gold_str,
    );

    let mut list_y = py + 32.0 * s;
    if !tabs.is_empty() {
        let tw = (pw - 24.0 * s) / tabs.len() as f32;
        let tab_h = 22.0 * s;
        for (i, tlbl) in tabs.iter().enumerate() {
            let tx = px + 12.0 * s + i as f32 * tw;
            let sel = i == tab % tabs.len();
            batch.rect(
                atlas,
                tx + 2.0 * s,
                list_y,
                tw - 4.0 * s,
                tab_h,
                if sel {
                    ROW_HI
                } else {
                    [0.08, 0.09, 0.15, 0.92]
                },
            );
            batch.border_rect(
                atlas,
                tx + 2.0 * s,
                list_y,
                tw - 4.0 * s,
                tab_h,
                if sel { 1.6 } else { 0.9 },
                if sel { GOLD_HI } else { BRONZE },
            );
            let t_sc = fit_scale(atlas, tlbl, ty.body, ty.small, tw - 10.0 * s);
            draw_centered_in_box(
                batch,
                atlas,
                tx + tw * 0.5,
                list_y,
                tab_h,
                t_sc,
                if sel { GOLD_HI } else { TEXT_DIM },
                tlbl,
            );
        }
        list_y += tab_h + 6.0 * s;
    }

    let row_h = if tabs.is_empty() { 48.0 * s } else { 44.0 * s };
    let gap = 4.0 * s;
    if entries.is_empty() {
        draw_centered(
            batch,
            atlas,
            px + pw * 0.5,
            list_y + 84.0 * s,
            ty.label,
            TEXT_DIM,
            empty_msg,
        );
    } else {
        let scroll = sel_idx.saturating_sub(visible - 1);
        let pr_th = atlas.text_height(ty.body);
        for (vi, idx) in (scroll..entries.len().min(scroll + visible)).enumerate() {
            let e = &entries[idx];
            let sel = idx == sel_idx;
            let rx = px + 12.0 * s;
            let rw = pw - 24.0 * s;
            let ry = list_y + vi as f32 * (row_h + gap);
            batch.rect(
                atlas,
                rx,
                ry,
                rw,
                row_h,
                if sel {
                    ROW_HI
                } else {
                    [0.08, 0.09, 0.15, 0.92]
                },
            );
            batch.border_rect(
                atlas,
                rx,
                ry,
                rw,
                row_h,
                if sel { 1.8 } else { 0.9 },
                if sel {
                    GOLD_HI
                } else {
                    [e.color[0], e.color[1], e.color[2], 0.72]
                },
            );
            let isz = 30.0 * s;
            let ix = rx + 6.0 * s;
            let iy = ry + (row_h - isz) * 0.5;
            let sp = art.icon(&e.icon).or(match e.icon.as_str() {
                "hp" => art.icon_hp_potion,
                "mp" => art.icon_mp_potion,
                "id" => art.icon_id_scroll,
                "tp" | "map" => art.icon_tp_scroll,
                "quest" => art.icon_quest_sigil,
                _ if e.is_gem => art.icon_ember,
                _ => None,
            });
            if let Some(sp) = sp {
                batch.sprite(sp.tex, ix, iy, isz, isz, sp.uv, WHITE);
            } else {
                batch.rect(
                    atlas,
                    ix,
                    iy,
                    isz,
                    isz,
                    [
                        e.color[0] * 0.28,
                        e.color[1] * 0.28,
                        e.color[2] * 0.28,
                        0.92,
                    ],
                );
                let glyph = match e.icon.as_str() {
                    "?" => "?",
                    "reforge" => "RF",
                    "respec" => "SP",
                    "set" => "ST",
                    "ngplus" => "NG",
                    _ => "•",
                };
                draw_centered_in_box(
                    batch,
                    atlas,
                    ix + isz * 0.5,
                    iy,
                    isz,
                    ty.body,
                    e.color,
                    glyph,
                );
            }
            batch.border_rect(atlas, ix, iy, isz, isz, 0.9, e.color);
            let tx = ix + isz + 9.0 * s;
            let pr_w = atlas.measure_text(&e.price_label, ty.body);
            let delta_w = e
                .delta
                .as_ref()
                .map(|(txt, _)| atlas.measure_text(txt, ty.small) + 10.0 * s)
                .unwrap_or(0.0);
            let name_budget = (rw - isz - pr_w - 30.0 * s).max(80.0 * s);
            let nsc = fit_scale(atlas, &e.name, ty.body, ty.small, name_budget);
            batch.text(
                atlas,
                tx,
                ry + 5.0 * s,
                nsc,
                e.color,
                &atlas.truncate_to_width(&e.name, nsc, name_budget),
            );
            let sub_y = ry + if tabs.is_empty() { 26.0 * s } else { 24.0 * s };
            let sub_budget = (rw - isz - pr_w - delta_w - 30.0 * s).max(70.0 * s);
            batch.text(
                atlas,
                tx,
                sub_y,
                ty.small,
                TEXT_DIM,
                &atlas.truncate_to_width(&e.sub, ty.small, sub_budget),
            );
            if let Some((ref dtxt, is_up)) = e.delta {
                let dcol = if is_up {
                    [0.38, 0.98, 0.48, 1.0]
                } else {
                    [1.0, 0.46, 0.42, 1.0]
                };
                let dw = atlas.measure_text(dtxt, ty.small);
                batch.text(
                    atlas,
                    rx + rw - pr_w - dw - 16.0 * s,
                    sub_y,
                    ty.small,
                    dcol,
                    dtxt,
                );
            }
            batch.text(
                atlas,
                rx + rw - pr_w - 9.0 * s,
                ry + (row_h - pr_th) * 0.5,
                ty.body,
                GOLD_HI,
                &e.price_label,
            );
        }
    }

    draw_hint_bar(batch, atlas, width, height, s, ty, hint);
}

#[allow(clippy::too_many_arguments)]
fn draw_npc_dialog(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    s: f32,
    ty: UiType,
    art: &UiArt,
    zh: bool,
    speaker: &str,
    body: &str,
    options: &[&str],
    cursor: usize,
) {
    let bw = (width - 20.0 * s).min(460.0 * s);
    let bh = if options.len() > 1 {
        138.0 * s
    } else {
        116.0 * s
    };
    let bx = (width - bw) * 0.5;
    let by = height - bh - 92.0 * s;
    draw_panel_box(batch, atlas, art, bx, by, bw, bh, s, false);
    batch.text(
        atlas,
        bx + 13.0 * s,
        by + 8.0 * s,
        ty.label,
        GOLD_HI,
        &atlas.truncate_to_width(speaker, ty.label, bw - 26.0 * s),
    );
    batch.rect(
        atlas,
        bx + 13.0 * s,
        by + 27.0 * s,
        bw - 26.0 * s,
        1.0,
        [BRONZE[0], BRONZE[1], BRONZE[2], 0.60],
    );
    draw_wrapped(
        batch,
        atlas,
        bx + 13.0 * s,
        by + 33.0 * s,
        bw - 26.0 * s,
        17.5 * s,
        3,
        ty.body,
        TEXT_MAIN,
        body,
    );
    if !options.is_empty() {
        let oh = 24.0 * s;
        let oy = by + bh - oh - 7.0 * s;
        let n = options.len().max(1);
        let gap = 6.0 * s;
        let ow = ((bw - 26.0 * s - gap * n.saturating_sub(1) as f32) / n as f32).min(130.0 * s);
        let total = ow * n as f32 + gap * n.saturating_sub(1) as f32;
        let mut ox = bx + (bw - total) * 0.5;
        let sel_idx = cursor % options.len();
        for (i, opt) in options.iter().enumerate() {
            let sel = i == sel_idx;
            batch.rect(
                atlas,
                ox,
                oy,
                ow,
                oh,
                if sel {
                    ROW_HI
                } else {
                    [0.09, 0.10, 0.16, 0.94]
                },
            );
            batch.border_rect(
                atlas,
                ox,
                oy,
                ow,
                oh,
                if sel { 1.6 } else { 0.9 },
                if sel { GOLD_HI } else { BRONZE },
            );
            let osc = fit_scale(atlas, opt, ty.body, ty.small, ow - 8.0 * s);
            let oclip = atlas.truncate_to_width(opt, osc, ow - 8.0 * s);
            draw_centered_in_box(
                batch,
                atlas,
                ox + ow * 0.5,
                oy,
                oh,
                osc,
                if sel { GOLD_HI } else { TEXT_MAIN },
                &oclip,
            );
            ox += ow + gap;
        }
    } else {
        let prompt = tr(zh, "[A / B] Close", "[A / B] 关闭");
        let pw = atlas.measure_text(prompt, ty.small);
        batch.text(
            atlas,
            bx + bw - pw - 12.0 * s,
            by + bh - 19.0 * s,
            ty.small,
            GOLD_HI,
            prompt,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openrunic_world::demo_scene::build_demo_world;

    #[test]
    fn all_m3_ui_screens_build_valid_geometry() {
        let mut atlas = FontAtlas::bitmap_only();
        let mut batch = HudBatch::default();
        let mut world = build_demo_world();
        world.quests.ensure_starter_quest();
        world.push_floating_text(Vec3::new(0.0, 2.0, 0.0), "-25", [1.0, 0.9, 0.3, 1.0]);
        let vp = world.camera.view_proj(640.0 / 480.0);
        let eye = world.camera.eye();
        let stats = FrameStats {
            backend_tag: "TEST",
            fps: 30.0,
            ..Default::default()
        };
        let art = UiArt::default();
        let items = ["Continue", "New Game", "Load Game", "Options", "Quit"];
        let cards = [
            ClassCard {
                name: "Engineer",
                role: "Heavy",
                weapon: "Hammer",
                accent: [1.0, 0.6, 0.2, 1.0],
                hp: 140.0,
                mp: 60.0,
                dmg: 28.0,
                spd: 6.9,
            },
            ClassCard {
                name: "Outlander",
                role: "Fast",
                weapon: "Pistol",
                accent: [0.3, 0.9, 0.5, 1.0],
                hp: 105.0,
                mp: 75.0,
                dmg: 26.0,
                spd: 7.8,
            },
            ClassCard {
                name: "Embermage",
                role: "Caster",
                weapon: "Staff",
                accent: [0.3, 0.7, 1.0, 1.0],
                hp: 95.0,
                mp: 120.0,
                dmg: 30.0,
                spd: 7.2,
            },
            ClassCard {
                name: "Berserker",
                role: "Fierce",
                weapon: "Axe",
                accent: [1.0, 0.3, 0.3, 1.0],
                hp: 115.0,
                mp: 65.0,
                dmg: 34.0,
                spd: 7.6,
            },
        ];
        let slots = [SaveSlotCard {
            slot: 0,
            name: "Hero".into(),
            class_id: 3,
            gender: 0,
            class_label: "Berserker".into(),
            level: 3,
            zone: "act1_town".into(),
            diff_badge: "Normal".into(),
            hardcore: false,
            dead: false,
            gold: 120,
            playtime_label: "00:05".into(),
        }];
        let zones = ["Echo Pass", "Estherian Enclave"];
        let screens = [
            UiScreen::BootSplash { alpha: 0.9 },
            UiScreen::MainMenu {
                cursor: 0,
                items: &items,
                subtitle: "ENGINE",
            },
            UiScreen::CharCreate(CharCreateView {
                row: 0,
                class_id: 3,
                gender: 0,
                style_id: 0,
                pet_id: 0,
                difficulty: 1,
                hardcore: false,
                name: "Torvald",
                pet_name: "Fang",
                pet_label: "Wolf",
                diff_label: "Normal",
                classes: &cards,
            }),
            UiScreen::LoadGame {
                cursor: 0,
                slots: &slots,
                confirm_delete: false,
            },
            UiScreen::IntroCutscene {
                page: 0,
                total_pages: 3,
                title: "Intro",
                body: "Long ago...",
            },
            UiScreen::Loading {
                zone_title: "Echo Pass",
                tip: "Drink potions with L2.",
                art_idx: 0,
            },
            UiScreen::Options {
                cursor: 0,
                lang_label: "English",
                music_pct: 35,
                sfx_pct: 55,
                render_scale_pct: 75,
                show_telemetry: true,
            },
            UiScreen::ZoneSelect {
                cursor: 0,
                zones: &zones,
            },
            UiScreen::Playing,
            UiScreen::Paused {
                cursor: 0,
                items: &items,
                show_controls: false,
            },
            UiScreen::Paused {
                cursor: 0,
                items: &items,
                show_controls: true,
            },
            UiScreen::Inventory {
                cursor: 0,
                stash_gold: 250,
            },
            UiScreen::SkillTree {
                tree_idx: 0,
                cursor: 0,
            },
            UiScreen::NpcDialog {
                speaker: "Guard",
                body: "Welcome to the Enclave.",
                options: &["Shop", "Close"],
                cursor: 0,
            },
            UiScreen::ServiceList {
                title: "SHOP",
                tabs: &["Buy", "Sell"],
                tab: 0,
                cursor: 0,
                gold: 120,
                stash_gold: None,
                entries: &[ServiceEntry {
                    name: "Tempered Blade".into(),
                    sub: "22-30 DMG".into(),
                    price_label: "90G".into(),
                    color: [0.40, 0.74, 1.0, 1.0],
                    icon: String::new(),
                    is_gem: false,
                    delta: Some(("+12 DMG".into(), true)),
                }],
                empty_msg: "Empty",
                hint: "[B] Close",
            },
            UiScreen::Death {
                cursor: 0,
                hardcore: false,
                revive_cost: 25,
                gold: 250,
            },
        ];
        for sc in screens {
            let ov = UiOverlay {
                screen: sc,
                art: &art,
                zh: false,
                show_telemetry: true,
                interact_prompt: Some("Talk: Guard"),
                toast: Some(("Saved!", 0.9)),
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
            let span_sum: u32 = batch.spans.iter().map(|sp| sp.index_count).sum();
            assert_eq!(span_sum as usize, batch.indices.len());
        }
    }
}
