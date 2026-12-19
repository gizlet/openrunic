//! Stylized ARPG 2D HUD, single-atlas `FontAtlas` batching, HP/MP resource globes/bars,
//! minimap radar, and telemetry badge.

use std::f32::consts::TAU;

use game_kit_gfx::TextureId;
use game_kit_host::font::FontAtlas;
use openrunic_world::entity::{EntityKind, Faction};
use openrunic_world::GameWorld;

use crate::renderer::FrameStats;
use crate::shader::HudVertex;

/// Contiguous index-buffer slice sharing a single bound texture (`None` = `Renderer::font_tex`).
#[derive(Clone, Copy, Debug)]
pub struct HudSpan {
    pub tex: Option<TextureId>,
    pub index_start: u32,
    pub index_count: u32,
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
        // Subtle dark drop shadow for legibility
        self.ensure_span(None);
        let shadow = [0.02, 0.02, 0.04, color[3] * 0.85];
        let verts = &mut self.vertices;
        let idxs = &mut self.indices;
        atlas.layout_text(
            x + 1.0,
            y + 1.0,
            scale,
            text,
            |x0, y0, x1, y1, u0, v0, u1, v1| {
                let b = verts.len() as u32;
                verts.push(HudVertex {
                    pos: [x0, y0],
                    uv: [u0, v0],
                    color: shadow,
                });
                verts.push(HudVertex {
                    pos: [x1, y0],
                    uv: [u1, v0],
                    color: shadow,
                });
                verts.push(HudVertex {
                    pos: [x1, y1],
                    uv: [u1, v1],
                    color: shadow,
                });
                verts.push(HudVertex {
                    pos: [x0, y1],
                    uv: [u0, v1],
                    color: shadow,
                });
                idxs.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
            },
        );
        atlas.layout_text(x, y, scale, text, |x0, y0, x1, y1, u0, v0, u1, v1| {
            let b = verts.len() as u32;
            verts.push(HudVertex {
                pos: [x0, y0],
                uv: [u0, v0],
                color,
            });
            verts.push(HudVertex {
                pos: [x1, y0],
                uv: [u1, v0],
                color,
            });
            verts.push(HudVertex {
                pos: [x1, y1],
                uv: [u1, v1],
                color,
            });
            verts.push(HudVertex {
                pos: [x0, y1],
                uv: [u0, v1],
                color,
            });
            idxs.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
        });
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
    build_arpg_hud_ex(batch, atlas, width, height, world, stats, true);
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
    batch.clear();
    let s = (height / 360.0).clamp(0.75, 2.5);
    let pad = 10.0 * s;
    let bronze = [0.64, 0.49, 0.25, 0.92];
    let panel_bg = [0.05, 0.06, 0.11, 0.72];

    // 1. Top-left telemetry & scene badge (sized to fit measured telemetry text with padding)
    if show_telemetry {
        let line1 = format!(
            "{} | {:>3.0} FPS | {} dc | {} tri",
            stats.backend_tag, stats.fps, stats.draw_calls, stats.triangles
        );
        let vram_mb = stats.vram_bytes as f32 / (1024.0 * 1024.0);
        let line2 = format!("VRAM {:.1} MiB | Start:Menu Sel:Bag", vram_mb);
        let text_w = atlas
            .measure_text(&line1, 0.72 * s)
            .max(atlas.measure_text(&line2, 0.68 * s));
        let bw = (text_w + 18.0 * s).clamp(
            240.0 * s,
            (width - map_sz_hint(s) - 3.0 * pad).max(200.0 * s),
        );
        let bh = 50.0 * s;
        batch.rect(atlas, pad, pad, bw, bh, panel_bg);
        batch.border_rect(atlas, pad, pad, bw, bh, (1.2 * s).max(1.0), bronze);
        let title = atlas.truncate_to_width(&world.scene.name, 0.85 * s, bw - 14.0 * s);
        batch.text(
            atlas,
            pad + 7.0 * s,
            pad + 5.0 * s,
            0.85 * s,
            [0.96, 0.86, 0.56, 1.0],
            &title,
        );
        batch.text(
            atlas,
            pad + 7.0 * s,
            pad + 20.0 * s,
            0.72 * s,
            [0.84, 0.89, 0.96, 0.95],
            &line1,
        );
        batch.text(
            atlas,
            pad + 7.0 * s,
            pad + 34.0 * s,
            0.68 * s,
            [0.66, 0.74, 0.86, 0.9],
            &line2,
        );
    }

    // 2. Top-right minimap radar
    let map_sz = 82.0 * s;
    let mx = width - pad - map_sz;
    let my = pad;
    batch.rect(atlas, mx, my, map_sz, map_sz, [0.025, 0.03, 0.055, 0.86]);
    batch.border_rect(atlas, mx, my, map_sz, map_sz, (1.5 * s).max(1.0), bronze);
    let mcx = mx + map_sz * 0.5;
    let mcy = my + map_sz * 0.5;
    let focus = world
        .player()
        .map(|p| p.transform.position)
        .unwrap_or(world.camera.target);
    let range = 20.0f32;
    let to_map = |wx: f32, wz: f32| -> Option<(f32, f32)> {
        let nx = (wx - focus.x) / range;
        let nz = (wz - focus.z) / range;
        if nx.abs() > 0.94 || nz.abs() > 0.94 {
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
    batch.rect(
        atlas,
        mx + 2.0,
        mcy,
        map_sz - 4.0,
        1.0,
        [0.3, 0.36, 0.5, 0.25],
    );
    batch.rect(
        atlas,
        mcx,
        my + 2.0,
        1.0,
        map_sz - 4.0,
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
        let nx = ((mpos.x - focus.x) / range).clamp(-0.92, 0.92);
        let nz = ((mpos.z - focus.z) / range).clamp(-0.92, 0.92);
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

    // 3. Bottom-center ARPG action bar flanked by HP & MP globes
    if let Some(p) = world.player() {
        let hp_frac = (p.hp / p.max_hp.max(1.0)).clamp(0.0, 1.0);
        let mp_frac = (p.mp / p.max_mp.max(1.0)).clamp(0.0, 1.0);
        let orb_r = 25.0 * s;
        let bar_w = 188.0 * s;
        let bar_h = 30.0 * s;
        let cx = width * 0.5;
        let bar_y = height - pad - bar_h - 4.0 * s;
        let orb_y = height - pad - orb_r - 2.0 * s;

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

        let slots = [
            ("A/X", [0.85, 0.62, 0.22, 0.9]),
            ("L2", [0.86, 0.22, 0.22, 0.85]),
            ("R2", [0.22, 0.50, 0.94, 0.85]),
            ("Y", [0.58, 0.36, 0.92, 0.85]),
            ("B", [0.28, 0.78, 0.44, 0.85]),
        ];
        let slot_sz = 22.0 * s;
        let gap = 7.0 * s;
        let total_w = slots.len() as f32 * slot_sz + (slots.len() - 1) as f32 * gap;
        let sx0 = cx - total_w * 0.5;
        let sy = bar_y + (bar_h - slot_sz) * 0.5;
        for (i, (label, accent)) in slots.iter().enumerate() {
            let sx = sx0 + i as f32 * (slot_sz + gap);
            batch.rect(atlas, sx, sy, slot_sz, slot_sz, [0.11, 0.12, 0.18, 0.96]);
            batch.rect(
                atlas,
                sx + 2.0 * s,
                sy + 2.0 * s,
                slot_sz - 4.0 * s,
                4.0 * s,
                *accent,
            );
            batch.border_rect(atlas, sx, sy, slot_sz, slot_sz, (1.0 * s).max(1.0), bronze);
            let lw = atlas.measure_text(label, 0.54 * s);
            batch.text(
                atlas,
                sx + (slot_sz - lw) * 0.5,
                sy + 9.0 * s,
                0.54 * s,
                [0.92, 0.92, 0.96, 1.0],
                label,
            );
        }

        // HP orb (left)
        let hp_x = cx - bar_w * 0.5 - orb_r - 2.0 * s;
        batch.resource_orb(
            atlas,
            hp_x,
            orb_y,
            orb_r,
            hp_frac,
            [0.82, 0.12, 0.16, 0.96],
            [1.0, 0.55, 0.52, 0.9],
        );
        let hp_txt = format!("{:.0}", p.hp);
        let htw = atlas.measure_text(&hp_txt, 0.72 * s);
        batch.text(
            atlas,
            hp_x - htw * 0.5,
            orb_y - 4.0 * s,
            0.72 * s,
            [1.0, 0.94, 0.92, 1.0],
            &hp_txt,
        );

        // MP orb (right)
        let mp_x = cx + bar_w * 0.5 + orb_r + 2.0 * s;
        batch.resource_orb(
            atlas,
            mp_x,
            orb_y,
            orb_r,
            mp_frac,
            [0.14, 0.36, 0.88, 0.96],
            [0.58, 0.82, 1.0, 0.9],
        );
        let mp_txt = format!("{:.0}", p.mp);
        let mtw = atlas.measure_text(&mp_txt, 0.72 * s);
        batch.text(
            atlas,
            mp_x - mtw * 0.5,
            orb_y - 4.0 * s,
            0.72 * s,
            [0.92, 0.96, 1.0, 1.0],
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
