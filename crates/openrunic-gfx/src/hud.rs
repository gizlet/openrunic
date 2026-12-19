//! Stylized ARPG 2D HUD, single-atlas `FontAtlas` batching, HP/MP resource globes/bars,
//! minimap radar, and telemetry badge.

use std::f32::consts::TAU;

use game_kit_gfx::TextureId;
use game_kit_host::font::FontAtlas;
use openrunic_world::entity::{EntityKind, Faction};
use openrunic_world::GameWorld;

use crate::renderer::FrameStats;
use crate::shader::HudVertex;

/// Shared layout constants (in `s = height / 360` units) kept in sync between `hud` and `ui`.
pub const HUD_TEL_H_UNIT: f32 = 56.0;
pub const HUD_BAR_W_UNIT: f32 = 202.0;
pub const HUD_BAR_H_UNIT: f32 = 34.0;
pub const HUD_SLOT_SZ_UNIT: f32 = 25.0;
pub const HUD_SLOT_GAP_UNIT: f32 = 7.0;

/// 5-tier screen-adaptive typography scales for `FontAtlas`.
/// On compact handheld screens (`height <= 540` or `width <= 800`, e.g. 640×480 3.5" LCD),
/// every readable tier is elevated to arm's-length pixel heights (`14 / 16 / 18 / 20 / 24 px`)
/// while keeping only 5 cached sizes in the dynamic glyph atlas.
#[derive(Clone, Copy, Debug)]
pub struct UiType {
    /// 1-2 char badges, keycaps, potion counts, equipped tags, debuff chips (`14 px` @ 480p).
    pub micro: f32,
    /// Secondary lines, affixes, stats, hints, quest items, NPC badges (`16 px` @ 480p).
    pub small: f32,
    /// Primary item/skill names, dialog/tutorial body, telemetry, list titles (`18 px` @ 480p).
    pub body: f32,
    /// Menu items, tabs, dialog speaker, HP/MP orb values, prompts, toasts (`20 px` @ 480p).
    pub label: f32,
    /// Modal panel headers and major titles (`24 px` @ 480p).
    pub title: f32,
}

impl UiType {
    pub fn for_viewport(width: f32, height: f32) -> Self {
        let s = (height / 360.0).clamp(0.75, 2.5);
        if height <= 540.0 || width <= 800.0 {
            let k = (height / 480.0).clamp(0.85, 1.15);
            Self {
                micro: 1.12 * k,
                small: 1.28 * k,
                body: 1.44 * k,
                label: 1.67 * k,
                title: 2.00 * k,
            }
        } else {
            Self {
                micro: 0.68 * s,
                small: 0.75 * s,
                body: 0.88 * s,
                label: 1.00 * s,
                title: 1.25 * s,
            }
        }
    }
}

/// Contiguous index-buffer slice sharing a single bound texture (`None` = `Renderer::font_tex`).
#[derive(Clone, Copy, Debug)]
pub struct HudSpan {
    pub tex: Option<TextureId>,
    pub index_start: u32,
    pub index_count: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct SpriteRef {
    pub tex: TextureId,
    pub uv: [f32; 4],
    pub w: f32,
    pub h: f32,
}

/// 9-slice stretchable UI panel frame backed by official `.imageset` corner/edge/center tiles.
#[derive(Clone, Copy, Debug)]
pub struct NineSlice {
    pub tl: SpriteRef,
    pub t: SpriteRef,
    pub tr: SpriteRef,
    pub l: SpriteRef,
    pub c: SpriteRef,
    pub r: SpriteRef,
    pub bl: SpriteRef,
    pub b: SpriteRef,
    pub br: SpriteRef,
}

/// Official Torchlight II HUD & 9-slice panel sprites loaded from `ingametexturesheets*.imageset`.
/// Every field is `Option` so `--demo-scene` gracefully falls back to clean geometric art.
#[derive(Clone, Debug, Default)]
pub struct HudArt {
    pub sphere_frame: Option<SpriteRef>,
    pub hp_well: Option<SpriteRef>,
    pub mp_well: Option<SpriteRef>,
    pub sphere_grey: Option<SpriteRef>,
    pub hp_liquid: Option<SpriteRef>,
    pub mp_liquid: Option<SpriteRef>,
    pub sphere_spec: Option<SpriteRef>,
    pub hotkeys_bar: Option<SpriteRef>,
    pub skill_slot_frame: Option<SpriteRef>,
    pub xp_bar_base: Option<SpriteRef>,
    pub xp_bar_fill: Option<SpriteRef>,
    /// Per-class charge bar art indexed by `class_id` (0=Engineer, 1=Outlander, 2=Embermage, 3=Berserker).
    pub charge_frame: [Option<SpriteRef>; 4],
    pub charge_bar: [Option<SpriteRef>; 4],
    pub charge_overlay: [Option<SpriteRef>; 4],
    pub pet_health_base: Option<SpriteRef>,
    pub pet_health_bar: Option<SpriteRef>,
    pub automap_frame: Option<SpriteRef>,
    pub boss_hp_base: Option<SpriteRef>,
    pub boss_hp_bar: Option<SpriteRef>,
    pub champ_hp_base: Option<SpriteRef>,
    pub champ_hp_bar: Option<SpriteRef>,
    pub panel_bold: Option<NineSlice>,
    pub panel_frame: Option<NineSlice>,
    pub panel_trans: Option<NineSlice>,
    pub tooltip_frame: Option<NineSlice>,
    pub row_frame: Option<NineSlice>,
}

#[derive(Default)]
pub struct HudBatch {
    pub vertices: Vec<HudVertex>,
    pub indices: Vec<u32>,
    pub spans: Vec<HudSpan>,
}

impl HudBatch {
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.spans.clear();
    }

    #[inline]
    pub fn ensure_span(&mut self, tex: Option<TextureId>) {
        if self.spans.last().is_some_and(|s| s.tex == tex) {
            return;
        }
        self.spans.push(HudSpan {
            tex,
            index_start: self.indices.len() as u32,
            index_count: 0,
        });
    }

    #[inline]
    pub fn finish_span(&mut self) {
        let len = self.indices.len() as u32;
        if let Some(last) = self.spans.last_mut() {
            last.index_count = len - last.index_start;
        }
    }

    /// Emit a textured quad bound to `tex` (or the font atlas when `tex` is `None`).
    #[allow(clippy::too_many_arguments)]
    pub fn sprite(
        &mut self,
        tex: TextureId,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        uv: [f32; 4],
        color: [f32; 4],
    ) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        self.ensure_span(Some(tex));
        let b = self.vertices.len() as u32;
        let [u0, v0, u1, v1] = uv;
        self.vertices.push(HudVertex {
            pos: [x, y],
            uv: [u0, v0],
            color,
        });
        self.vertices.push(HudVertex {
            pos: [x + w, y],
            uv: [u1, v0],
            color,
        });
        self.vertices.push(HudVertex {
            pos: [x + w, y + h],
            uv: [u1, v1],
            color,
        });
        self.vertices.push(HudVertex {
            pos: [x, y + h],
            uv: [u0, v1],
            color,
        });
        self.indices
            .extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
        self.finish_span();
    }

    #[inline]
    pub fn sprite_ref(&mut self, sp: SpriteRef, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
        self.sprite(sp.tex, x, y, w, h, sp.uv, color);
    }

    /// Draw the bottom `fill ∈ [0, 1]` portion of `sp` (clips top UVs cleanly for HP/MP globes).
    #[allow(clippy::too_many_arguments)]
    pub fn sprite_crop_bottom(
        &mut self,
        sp: SpriteRef,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: f32,
        color: [f32; 4],
    ) {
        let f = fill.clamp(0.0, 1.0);
        if f <= 0.002 || w <= 0.0 || h <= 0.0 {
            return;
        }
        let [u0, v0, u1, v1] = sp.uv;
        let vis_h = h * f;
        let ny = y + (h - vis_h);
        let nv0 = v1 - (v1 - v0) * f;
        self.sprite(sp.tex, x, ny, w, vis_h, [u0, nv0, u1, v1], color);
    }

    /// Draw the left `fill ∈ [0, 1]` portion of `sp` (clips right UVs cleanly for XP/Charge/HP bars).
    #[allow(clippy::too_many_arguments)]
    pub fn sprite_crop_right(
        &mut self,
        sp: SpriteRef,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: f32,
        color: [f32; 4],
    ) {
        let f = fill.clamp(0.0, 1.0);
        if f <= 0.002 || w <= 0.0 || h <= 0.0 {
            return;
        }
        let [u0, v0, u1, v1] = sp.uv;
        let vis_w = w * f;
        let nu1 = u0 + (u1 - u0) * f;
        self.sprite(sp.tex, x, y, vis_w, h, [u0, v0, nu1, v1], color);
    }

    /// Draw a 9-slice stretchable UI panel frame using `corner` pixels for each corner tile.
    #[allow(clippy::too_many_arguments)]
    pub fn nine_slice(
        &mut self,
        ns: &NineSlice,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        corner: f32,
        color: [f32; 4],
    ) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let c = corner.clamp(4.0, (w * 0.45).min(h * 0.45));
        let mw = (w - 2.0 * c).max(0.0);
        let mh = (h - 2.0 * c).max(0.0);
        let x1 = x + c;
        let x2 = x + w - c;
        let y1 = y + c;
        let y2 = y + h - c;
        // Center & edges first, then crisp corners
        if mw > 0.0 && mh > 0.0 {
            self.sprite_ref(ns.c, x1, y1, mw, mh, color);
        }
        if mw > 0.0 {
            self.sprite_ref(ns.t, x1, y, mw, c, color);
            self.sprite_ref(ns.b, x1, y2, mw, c, color);
        }
        if mh > 0.0 {
            self.sprite_ref(ns.l, x, y1, c, mh, color);
            self.sprite_ref(ns.r, x2, y1, c, mh, color);
        }
        self.sprite_ref(ns.tl, x, y, c, c, color);
        self.sprite_ref(ns.tr, x2, y, c, c, color);
        self.sprite_ref(ns.bl, x, y2, c, c, color);
        self.sprite_ref(ns.br, x2, y2, c, c, color);
    }

    pub fn rect(&mut self, atlas: &FontAtlas, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        self.ensure_span(None);
        let (wu, wv) = atlas.white_uv();
        let b = self.vertices.len() as u32;
        self.vertices.push(HudVertex {
            pos: [x, y],
            uv: [wu, wv],
            color,
        });
        self.vertices.push(HudVertex {
            pos: [x + w, y],
            uv: [wu, wv],
            color,
        });
        self.vertices.push(HudVertex {
            pos: [x + w, y + h],
            uv: [wu, wv],
            color,
        });
        self.vertices.push(HudVertex {
            pos: [x, y + h],
            uv: [wu, wv],
            color,
        });
        self.indices
            .extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
        self.finish_span();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn border_rect(
        &mut self,
        atlas: &FontAtlas,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        t: f32,
        color: [f32; 4],
    ) {
        self.rect(atlas, x, y, w, t, color);
        self.rect(atlas, x, y + h - t, w, t, color);
        self.rect(atlas, x, y + t, t, h - 2.0 * t, color);
        self.rect(atlas, x + w - t, y + t, t, h - 2.0 * t, color);
    }

    /// Draw a filled disc approximated as a triangle fan (`segments` slices).
    pub fn circle(
        &mut self,
        atlas: &FontAtlas,
        cx: f32,
        cy: f32,
        radius: f32,
        segments: usize,
        color: [f32; 4],
    ) {
        if radius <= 0.0 || segments < 6 {
            return;
        }
        self.ensure_span(None);
        let (wu, wv) = atlas.white_uv();
        let center = self.vertices.len() as u32;
        self.vertices.push(HudVertex {
            pos: [cx, cy],
            uv: [wu, wv],
            color,
        });
        for i in 0..=segments {
            let a = (i as f32 / segments as f32) * TAU;
            self.vertices.push(HudVertex {
                pos: [cx + a.cos() * radius, cy + a.sin() * radius],
                uv: [wu, wv],
                color,
            });
        }
        for i in 0..segments as u32 {
            self.indices
                .extend_from_slice(&[center, center + 1 + i, center + 2 + i]);
        }
        self.finish_span();
    }

    /// Draw a circular resource orb clipped horizontally at `fill in [0, 1]` from the bottom.
    #[allow(clippy::too_many_arguments)]
    pub fn resource_orb(
        &mut self,
        atlas: &FontAtlas,
        cx: f32,
        cy: f32,
        r: f32,
        fill: f32,
        liquid: [f32; 4],
        liquid_hi: [f32; 4],
    ) {
        // Outer bronze rim & dark glass well
        self.circle(atlas, cx, cy, r + 3.0, 24, [0.58, 0.44, 0.22, 0.96]);
        self.circle(atlas, cx, cy, r + 1.0, 24, [0.16, 0.12, 0.09, 0.98]);
        self.circle(atlas, cx, cy, r - 1.0, 24, [0.06, 0.06, 0.10, 0.92]);

        // Horizontal scan-strips clipped to `fill` for smooth curved liquid fill
        let f = fill.clamp(0.0, 1.0);
        let ir = r - 2.0;
        let slices = 16usize;
        let top_y = cy + ir - f * (2.0 * ir);
        for i in 0..slices {
            let y0 = cy - ir + (i as f32 / slices as f32) * (2.0 * ir);
            let y1 = cy - ir + ((i + 1) as f32 / slices as f32) * (2.0 * ir);
            if y1 <= top_y {
                continue;
            }
            let sy0 = y0.max(top_y);
            let ym = (sy0 + y1) * 0.5;
            let dy = (ym - cy) / ir;
            let half_w = (1.0 - dy * dy).max(0.0).sqrt() * ir;
            let shade = 0.72 + 0.28 * (1.0 - (ym - top_y) / (2.0 * ir).max(1.0));
            let col = [
                (liquid[0] * shade).min(1.0),
                (liquid[1] * shade).min(1.0),
                (liquid[2] * shade).min(1.0),
                liquid[3],
            ];
            self.rect(
                atlas,
                cx - half_w,
                sy0,
                half_w * 2.0,
                (y1 - sy0).max(0.5),
                col,
            );
        }
        // Subtle meniscus highlight & glass specular gleam
        if f > 0.05 && f < 0.98 {
            let dy = (top_y - cy) / ir;
            let hw = (1.0 - dy * dy).max(0.0).sqrt() * ir * 0.92;
            self.rect(atlas, cx - hw, top_y, hw * 2.0, 1.6, liquid_hi);
        }
        self.circle(
            atlas,
            cx - r * 0.30,
            cy - r * 0.32,
            r * 0.22,
            12,
            [1.0, 1.0, 1.0, 0.24],
        );
    }

    pub fn text(
        &mut self,
        atlas: &mut FontAtlas,
        x: f32,
        y: f32,
        scale: f32,
        color: [f32; 4],
        text: &str,
    ) {
        // High-contrast 2-tap dark drop shadow so bright/colored glyphs pop cleanly over
        // both dark UI frames and bright sunlit 3D terrain without horizontal widening.
        self.ensure_span(None);
        let shadow_diag = [0.01, 0.01, 0.03, color[3] * 0.95];
        let shadow_down = [0.01, 0.01, 0.03, color[3] * 0.65];
        let verts = &mut self.vertices;
        let idxs = &mut self.indices;
        let mut emit_pass = |ox: f32, oy: f32, col: [f32; 4]| {
            atlas.layout_text(
                x + ox,
                y + oy,
                scale,
                text,
                |x0, y0, x1, y1, u0, v0, u1, v1| {
                    let b = verts.len() as u32;
                    verts.push(HudVertex {
                        pos: [x0, y0],
                        uv: [u0, v0],
                        color: col,
                    });
                    verts.push(HudVertex {
                        pos: [x1, y0],
                        uv: [u1, v0],
                        color: col,
                    });
                    verts.push(HudVertex {
                        pos: [x1, y1],
                        uv: [u1, v1],
                        color: col,
                    });
                    verts.push(HudVertex {
                        pos: [x0, y1],
                        uv: [u0, v1],
                        color: col,
                    });
                    idxs.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
                },
            );
        };
        emit_pass(1.0, 1.0, shadow_diag);
        emit_pass(0.0, 1.0, shadow_down);
        emit_pass(0.0, 0.0, color);
        self.finish_span();
    }
}

#[inline]
fn map_sz_hint(s: f32) -> f32 {
    82.0 * s
}

/// Build the full styled ARPG HUD (telemetry badge, top-right minimap radar, bottom HP/MP orbs
/// & bronze action bar).
pub fn build_arpg_hud(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    world: &GameWorld,
    stats: &FrameStats,
) {
    let empty = HudArt::default();
    build_arpg_hud_with_art(batch, atlas, width, height, world, stats, true, &empty);
}

#[allow(clippy::too_many_arguments)]
pub fn build_arpg_hud_ex(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    world: &GameWorld,
    stats: &FrameStats,
    show_telemetry: bool,
) {
    let empty = HudArt::default();
    build_arpg_hud_with_art(
        batch,
        atlas,
        width,
        height,
        world,
        stats,
        show_telemetry,
        &empty,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn build_arpg_hud_with_art(
    batch: &mut HudBatch,
    atlas: &mut FontAtlas,
    width: f32,
    height: f32,
    world: &GameWorld,
    stats: &FrameStats,
    show_telemetry: bool,
    art: &HudArt,
) {
    batch.clear();
    let s = (height / 360.0).clamp(0.75, 2.5);
    let ty = UiType::for_viewport(width, height);
    let pad = 8.0 * s;
    let bronze = [0.64, 0.49, 0.25, 0.92];
    let panel_bg = [0.05, 0.06, 0.11, 0.78];
    let white = [1.0, 1.0, 1.0, 1.0];

    // 1. Top-left telemetry & scene badge (sized to fit measured telemetry text with padding)
    if show_telemetry {
        let line1 = format!(
            "{} | {:>2.0} FPS | {}dc | {}k",
            stats.backend_tag,
            stats.fps,
            stats.draw_calls,
            (stats.triangles + 500) / 1000
        );
        let vram_mb = stats.vram_bytes as f32 / (1024.0 * 1024.0);
        let line2 = format!("VRAM {:.1}M | Start:Menu Sel:Bag", vram_mb);
        let text_w = atlas
            .measure_text(&world.scene.name, ty.body)
            .max(atlas.measure_text(&line1, ty.small))
            .max(atlas.measure_text(&line2, ty.micro));
        let max_bw = (width - map_sz_hint(s) - 3.0 * pad).max(200.0 * s);
        let bw = (text_w + 18.0 * s).clamp(210.0 * s, max_bw);
        let bh = HUD_TEL_H_UNIT * s;
        if let Some(ref ns) = art.panel_bold.or(art.tooltip_frame) {
            batch.nine_slice(ns, pad, pad, bw, bh, 9.0 * s, [1.0, 1.0, 1.0, 0.92]);
        } else {
            batch.rect(atlas, pad, pad, bw, bh, panel_bg);
            batch.border_rect(atlas, pad, pad, bw, bh, (1.2 * s).max(1.0), bronze);
        }
        let title = atlas.truncate_to_width(&world.scene.name, ty.body, bw - 14.0 * s);
        let line1_c = atlas.truncate_to_width(&line1, ty.small, bw - 14.0 * s);
        let line2_c = atlas.truncate_to_width(&line2, ty.micro, bw - 14.0 * s);
        batch.text(
            atlas,
            pad + 7.0 * s,
            pad + 5.0 * s,
            ty.body,
            [0.98, 0.88, 0.58, 1.0],
            &title,
        );
        batch.text(
            atlas,
            pad + 7.0 * s,
            pad + 22.0 * s,
            ty.small,
            [0.88, 0.92, 0.98, 0.98],
            &line1_c,
        );
        batch.text(
            atlas,
            pad + 7.0 * s,
            pad + 38.0 * s,
            ty.micro,
            [0.72, 0.80, 0.92, 0.95],
            &line2_c,
        );
    }

    // 2. Top-right minimap radar (circular well inside official brass compass bezel when present)
    let map_sz = 82.0 * s;
    let mx = width - pad - map_sz;
    let my = pad;
    let mcx = mx + map_sz * 0.5;
    let mcy = my + map_sz * 0.5;
    let circular_map = art.automap_frame.is_some();
    if circular_map {
        batch.circle(
            atlas,
            mcx,
            mcy,
            map_sz * 0.49,
            28,
            [0.025, 0.03, 0.055, 0.86],
        );
    } else {
        batch.rect(atlas, mx, my, map_sz, map_sz, [0.025, 0.03, 0.055, 0.86]);
        batch.border_rect(atlas, mx, my, map_sz, map_sz, (1.5 * s).max(1.0), bronze);
    }
    let focus = world
        .player()
        .map(|p| p.transform.position)
        .unwrap_or(world.camera.target);
    let range = 20.0f32;
    let to_map = |wx: f32, wz: f32| -> Option<(f32, f32)> {
        let nx = (wx - focus.x) / range;
        let nz = (wz - focus.z) / range;
        if circular_map {
            if nx * nx + nz * nz > 0.82 {
                return None;
            }
        } else if nx.abs() > 0.94 || nz.abs() > 0.94 {
            return None;
        }
        Some((mcx + nx * (map_sz * 0.46), mcy + nz * (map_sz * 0.46)))
    };
    // Explored fog-of-war cells (rendered as lighter slate-blue tiles inside the dark shroud).
    if world.fog.is_active() {
        let cs = world.fog.cell_size().max(2.0);
        let cell_px = (cs / range * map_sz * 0.46).clamp(2.0, map_sz * 0.25);
        let gx0 = ((focus.x - range) / cs).floor() as i32;
        let gx1 = ((focus.x + range) / cs).ceil() as i32;
        let gz0 = ((focus.z - range) / cs).floor() as i32;
        let gz1 = ((focus.z + range) / cs).ceil() as i32;
        for gz in gz0..=gz1 {
            let wz = (gz as f32 + 0.5) * cs;
            for gx in gx0..=gx1 {
                let wx = (gx as f32 + 0.5) * cs;
                if !world.fog.is_explored(wx, wz) {
                    continue;
                }
                if let Some((px, py)) = to_map(wx, wz) {
                    let x0 = (px - cell_px * 0.5).max(mx + 2.0);
                    let y0 = (py - cell_px * 0.5).max(my + 2.0);
                    let x1 = (px + cell_px * 0.5).min(mx + map_sz - 2.0);
                    let y1 = (py + cell_px * 0.5).min(my + map_sz - 2.0);
                    if x1 > x0 && y1 > y0 {
                        let walkable = world.collision.has_height_grid()
                            && world
                                .collision
                                .try_sample_walkable(wx, wz, focus.y, 4.0, 4.0)
                                .is_some();
                        let col = if walkable {
                            [0.16, 0.22, 0.34, 0.72]
                        } else {
                            [0.09, 0.12, 0.19, 0.55]
                        };
                        batch.rect(atlas, x0, y0, x1 - x0, y1 - y0, col);
                    }
                }
            }
        }
    }
    // Subtle crosshairs
    let ch_half = if circular_map {
        map_sz * 0.42
    } else {
        map_sz * 0.5 - 2.0
    };
    batch.rect(
        atlas,
        mcx - ch_half,
        mcy,
        ch_half * 2.0,
        1.0,
        [0.3, 0.36, 0.5, 0.25],
    );
    batch.rect(
        atlas,
        mcx,
        mcy - ch_half,
        1.0,
        ch_half * 2.0,
        [0.3, 0.36, 0.5, 0.25],
    );
    // Static collider pillars/walls
    for b in world.collision.aabbs() {
        let cx = (b.min_x + b.max_x) * 0.5;
        let cz = (b.min_z + b.max_z) * 0.5;
        if let Some((px, py)) = to_map(cx, cz) {
            let pw = ((b.max_x - b.min_x) / range * map_sz * 0.46).clamp(2.0, map_sz * 0.9);
            let ph = ((b.max_z - b.min_z) / range * map_sz * 0.46).clamp(2.0, map_sz * 0.9);
            let x0 = (px - pw * 0.5).max(mx + 2.0);
            let y0 = (py - ph * 0.5).max(my + 2.0);
            let x1 = (px + pw * 0.5).min(mx + map_sz - 2.0);
            let y1 = (py + ph * 0.5).min(my + map_sz - 2.0);
            batch.rect(atlas, x0, y0, x1 - x0, y1 - y0, [0.42, 0.46, 0.58, 0.7]);
        }
    }
    // Torches / lights
    for l in &world.scene.point_lights {
        if let Some((px, py)) = to_map(l.position.x, l.position.z) {
            batch.circle(
                atlas,
                px,
                py,
                1.8 * s,
                8,
                [l.color[0], l.color[1], l.color[2], 0.85],
            );
        }
    }
    // Objective quest marker on minimap (clamped to radar edge as a golden beacon)
    if let Some(mpos) = world.quests.objective_marker {
        let mut nx = (mpos.x - focus.x) / range;
        let mut nz = (mpos.z - focus.z) / range;
        if circular_map {
            let d = (nx * nx + nz * nz).sqrt();
            if d > 0.88 {
                nx = nx / d * 0.88;
                nz = nz / d * 0.88;
            }
        } else {
            nx = nx.clamp(-0.92, 0.92);
            nz = nz.clamp(-0.92, 0.92);
        }
        let px = mcx + nx * (map_sz * 0.46);
        let py = mcy + nz * (map_sz * 0.46);
        batch.circle(atlas, px, py, 3.6 * s, 8, [0.04, 0.04, 0.06, 0.95]);
        batch.circle(atlas, px, py, 2.6 * s, 8, [1.0, 0.86, 0.22, 1.0]);
    }
    // Entities
    for e in &world.entities {
        if !e.is_alive() {
            continue;
        }
        if e.faction == Faction::Hostile
            && !world
                .fog
                .is_explored(e.transform.position.x, e.transform.position.z)
        {
            continue;
        }
        if let Some((px, py)) = to_map(e.transform.position.x, e.transform.position.z) {
            let (rad, col) = match (e.kind, e.faction) {
                (EntityKind::Player, _) => (3.0 * s, [0.25, 0.95, 1.0, 1.0]),
                (EntityKind::Pet, _) => (2.4 * s, [0.45, 0.82, 1.0, 1.0]),
                (EntityKind::Prop, _) => continue,
                (_, Faction::Hostile) => (2.5 * s, [1.0, 0.28, 0.24, 1.0]),
                _ => (2.2 * s, [0.45, 0.92, 0.48, 1.0]),
            };
            batch.circle(atlas, px, py, rad, 10, col);
        }
    }
    if let Some(frame) = art.automap_frame {
        let pad_f = 5.5 * s;
        batch.sprite_ref(
            frame,
            mx - pad_f,
            my - pad_f,
            map_sz + pad_f * 2.0,
            map_sz + pad_f * 2.0,
            white,
        );
    }

    // 3. Bottom-center ARPG action bar flanked by HP & MP globes
    if let Some(p) = world.player() {
        let hp_frac = (p.hp / p.max_hp.max(1.0)).clamp(0.0, 1.0);
        let mp_frac = (p.mp / p.max_mp.max(1.0)).clamp(0.0, 1.0);
        let orb_r = 28.0 * s;
        let bar_w = HUD_BAR_W_UNIT * s;
        let bar_h = HUD_BAR_H_UNIT * s;
        let cx = width * 0.5;
        let bar_y = height - pad - bar_h - 4.0 * s;
        let orb_y = height - pad - orb_r - 1.0 * s;

        if let Some(hkb) = art.hotkeys_bar {
            batch.rect(
                atlas,
                cx - bar_w * 0.5,
                bar_y,
                bar_w,
                bar_h,
                [0.05, 0.05, 0.08, 0.86],
            );
            batch.sprite_ref(
                hkb,
                cx - bar_w * 0.5 - 8.0 * s,
                bar_y - 2.5 * s,
                bar_w + 16.0 * s,
                bar_h + 5.0 * s,
                white,
            );
        } else {
            batch.rect(
                atlas,
                cx - bar_w * 0.5,
                bar_y,
                bar_w,
                bar_h,
                [0.06, 0.06, 0.10, 0.88],
            );
            batch.border_rect(
                atlas,
                cx - bar_w * 0.5,
                bar_y,
                bar_w,
                bar_h,
                (1.5 * s).max(1.0),
                bronze,
            );
        }

        let slots = [
            ("A/X", [0.85, 0.62, 0.22, 0.9]),
            ("L2", [0.86, 0.22, 0.22, 0.85]),
            ("R2", [0.22, 0.50, 0.94, 0.85]),
            ("Y", [0.58, 0.36, 0.92, 0.85]),
            ("B", [0.28, 0.78, 0.44, 0.85]),
        ];
        let slot_sz = HUD_SLOT_SZ_UNIT * s;
        let gap = HUD_SLOT_GAP_UNIT * s;
        let total_w = slots.len() as f32 * slot_sz + (slots.len() - 1) as f32 * gap;
        let sx0 = cx - total_w * 0.5;
        let sy = bar_y + (bar_h - slot_sz) * 0.5;
        let key_h = atlas.text_height(ty.micro);
        for (i, (label, accent)) in slots.iter().enumerate() {
            let sx = sx0 + i as f32 * (slot_sz + gap);
            batch.rect(atlas, sx, sy, slot_sz, slot_sz, [0.09, 0.10, 0.14, 0.96]);
            if art.skill_slot_frame.is_none() {
                batch.rect(
                    atlas,
                    sx + 2.0 * s,
                    sy + 2.0 * s,
                    slot_sz - 4.0 * s,
                    4.0 * s,
                    *accent,
                );
                batch.border_rect(atlas, sx, sy, slot_sz, slot_sz, (1.0 * s).max(1.0), bronze);
            } else if i == 0 {
                batch.rect(
                    atlas,
                    sx + 2.0 * s,
                    sy + 2.0 * s,
                    slot_sz - 4.0 * s,
                    3.5 * s,
                    *accent,
                );
            }
            let lw = atlas.measure_text(label, ty.micro);
            batch.text(
                atlas,
                sx + (slot_sz - lw) * 0.5,
                sy + (slot_sz - key_h) * 0.5 + 1.0 * s,
                ty.micro,
                [0.95, 0.95, 0.99, 1.0],
                label,
            );
            if let Some(sf) = art.skill_slot_frame {
                let pad_s = 2.0 * s;
                batch.sprite_ref(
                    sf,
                    sx - pad_s,
                    sy - pad_s,
                    slot_sz + pad_s * 2.0,
                    slot_sz + pad_s * 2.0,
                    white,
                );
            }
        }

        // HP orb (left): backplate ring FIRST, then empty well, UV-cropped crimson liquid, glossy spec!
        let hp_x = cx - bar_w * 0.5 - orb_r - 3.0 * s;
        if let Some(hp_liq) = art.hp_liquid {
            let frame_sz = orb_r * 2.28;
            let well_sz = orb_r * 2.04;
            let liq_sz = orb_r * 1.92;
            if let Some(frame) = art.sphere_frame {
                batch.sprite_ref(
                    frame,
                    hp_x - frame_sz * 0.5,
                    orb_y - frame_sz * 0.5,
                    frame_sz,
                    frame_sz,
                    white,
                );
            }
            if let Some(grey) = art.sphere_grey {
                batch.sprite_ref(
                    grey,
                    hp_x - liq_sz * 0.5,
                    orb_y - liq_sz * 0.5,
                    liq_sz,
                    liq_sz,
                    [0.30, 0.16, 0.18, 0.95],
                );
            }
            batch.sprite_crop_bottom(
                hp_liq,
                hp_x - liq_sz * 0.5,
                orb_y - liq_sz * 0.5,
                liq_sz,
                liq_sz,
                hp_frac,
                white,
            );
            if let Some(spec) = art.sphere_spec {
                batch.sprite_ref(
                    spec,
                    hp_x - well_sz * 0.5,
                    orb_y - well_sz * 0.5,
                    well_sz,
                    well_sz,
                    [1.0, 1.0, 1.0, 0.65],
                );
            }
        } else {
            batch.resource_orb(
                atlas,
                hp_x,
                orb_y,
                orb_r,
                hp_frac,
                [0.82, 0.12, 0.16, 0.96],
                [1.0, 0.55, 0.52, 0.9],
            );
        }
        let hp_txt = format!("{:.0}", p.hp);
        let orb_th = atlas.text_height(ty.label);
        let htw = atlas.measure_text(&hp_txt, ty.label);
        batch.text(
            atlas,
            hp_x - htw * 0.5,
            orb_y - orb_th * 0.5,
            ty.label,
            [1.0, 0.96, 0.94, 1.0],
            &hp_txt,
        );

        // MP orb (right): backplate ring FIRST, then empty well, UV-cropped azure liquid, glossy spec!
        let mp_x = cx + bar_w * 0.5 + orb_r + 3.0 * s;
        if let Some(mp_liq) = art.mp_liquid {
            let frame_sz = orb_r * 2.28;
            let well_sz = orb_r * 2.04;
            let liq_sz = orb_r * 1.92;
            if let Some(frame) = art.sphere_frame {
                batch.sprite_ref(
                    frame,
                    mp_x - frame_sz * 0.5,
                    orb_y - frame_sz * 0.5,
                    frame_sz,
                    frame_sz,
                    white,
                );
            }
            if let Some(grey) = art.sphere_grey {
                batch.sprite_ref(
                    grey,
                    mp_x - liq_sz * 0.5,
                    orb_y - liq_sz * 0.5,
                    liq_sz,
                    liq_sz,
                    [0.14, 0.20, 0.34, 0.95],
                );
            }
            batch.sprite_crop_bottom(
                mp_liq,
                mp_x - liq_sz * 0.5,
                orb_y - liq_sz * 0.5,
                liq_sz,
                liq_sz,
                mp_frac,
                white,
            );
            if let Some(spec) = art.sphere_spec {
                batch.sprite_ref(
                    spec,
                    mp_x - well_sz * 0.5,
                    orb_y - well_sz * 0.5,
                    well_sz,
                    well_sz,
                    [1.0, 1.0, 1.0, 0.65],
                );
            }
        } else {
            batch.resource_orb(
                atlas,
                mp_x,
                orb_y,
                orb_r,
                mp_frac,
                [0.14, 0.36, 0.88, 0.96],
                [0.58, 0.82, 1.0, 0.9],
            );
        }
        let mp_txt = format!("{:.0}", p.mp);
        let mtw = atlas.measure_text(&mp_txt, ty.label);
        batch.text(
            atlas,
            mp_x - mtw * 0.5,
            orb_y - orb_th * 0.5,
            ty.label,
            [0.94, 0.97, 1.0, 1.0],
            &mp_txt,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openrunic_world::demo_scene::build_demo_world;

    #[test]
    fn hud_builds_non_empty_geometry_for_demo_world() {
        let mut atlas = FontAtlas::bitmap_only();
        let mut batch = HudBatch::default();
        let world = build_demo_world();
        let stats = FrameStats {
            backend_tag: "TEST",
            fps: 60.0,
            ..Default::default()
        };
        build_arpg_hud(&mut batch, &mut atlas, 640.0, 360.0, &world, &stats);
        assert!(!batch.vertices.is_empty());
        assert_eq!(batch.indices.len() % 3, 0);
    }
}
