//! 2D XZ spatial-grid collision world with smooth circle-vs-AABB/circle sliding and ground height
//! sampling.

use std::collections::HashMap;

use openrunic_formats::math::{Mat4, Vec3};
use openrunic_formats::ogre_mesh::OgreVertex;

#[derive(Clone, Copy, Debug)]
pub struct ColliderAabb {
    pub min_x: f32,
    pub max_x: f32,
    pub min_z: f32,
    pub max_z: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct ColliderCircle {
    pub x: f32,
    pub z: f32,
    pub radius: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct FloorPatch {
    pub min_x: f32,
    pub max_x: f32,
    pub min_z: f32,
    pub max_z: f32,
    pub y: f32,
}

#[derive(Clone, Debug)]
pub struct CollisionWorld {
    cell_size: f32,
    aabbs: Vec<ColliderAabb>,
    circles: Vec<ColliderCircle>,
    floors: Vec<FloorPatch>,
    aabb_grid: HashMap<(i32, i32), Vec<usize>>,
    circle_grid: HashMap<(i32, i32), Vec<usize>>,
    /// Sparse 1.0-unit XZ ground-height layers sampled from walkable upward-facing triangles.
    height_grid: HashMap<(i32, i32), Vec<f32>>,
    pub default_ground_y: f32,
}

impl CollisionWorld {
    pub fn new(cell_size: f32) -> Self {
        Self {
            cell_size: cell_size.max(0.5),
            aabbs: Vec::new(),
            circles: Vec::new(),
            floors: Vec::new(),
            aabb_grid: HashMap::new(),
            circle_grid: HashMap::new(),
            height_grid: HashMap::new(),
            default_ground_y: 0.0,
        }
    }

    fn cell(&self, v: f32) -> i32 {
        (v / self.cell_size).floor() as i32
    }

    pub fn add_aabb(&mut self, min_x: f32, max_x: f32, min_z: f32, max_z: f32) {
        let idx = self.aabbs.len();
        let b = ColliderAabb {
            min_x: min_x.min(max_x),
            max_x: min_x.max(max_x),
            min_z: min_z.min(max_z),
            max_z: min_z.max(max_z),
        };
        self.aabbs.push(b);
        for cz in self.cell(b.min_z)..=self.cell(b.max_z) {
            for cx in self.cell(b.min_x)..=self.cell(b.max_x) {
                self.aabb_grid.entry((cx, cz)).or_default().push(idx);
            }
        }
    }

    pub fn add_circle(&mut self, x: f32, z: f32, radius: f32) {
        let r = radius.max(0.01);
        let idx = self.circles.len();
        self.circles.push(ColliderCircle { x, z, radius: r });
        for cz in self.cell(z - r)..=self.cell(z + r) {
            for cx in self.cell(x - r)..=self.cell(x + r) {
                self.circle_grid.entry((cx, cz)).or_default().push(idx);
            }
        }
    }

    pub fn add_floor_patch(&mut self, min_x: f32, max_x: f32, min_z: f32, max_z: f32, y: f32) {
        self.floors.push(FloorPatch {
            min_x: min_x.min(max_x),
            max_x: min_x.max(max_x),
            min_z: min_z.min(max_z),
            max_z: min_z.max(max_z),
            y,
        });
    }

    /// Rasterize upward-facing triangles (`normal.y > 0.65`) of a static/collision mesh into the
    /// sparse 1.0-unit XZ height grid for fast stair/terrain elevation sampling.
    pub fn ingest_walkable_mesh(&mut self, vertices: &[OgreVertex], indices: &[u32], world: &Mat4) {
        for tri in indices.as_chunks::<3>().0 {
            let (Some(v0), Some(v1), Some(v2)) = (
                vertices.get(tri[0] as usize),
                vertices.get(tri[1] as usize),
                vertices.get(tri[2] as usize),
            ) else {
                continue;
            };
            let p0 = world.transform_point(Vec3::from_array(v0.pos));
            let p1 = world.transform_point(Vec3::from_array(v1.pos));
            let p2 = world.transform_point(Vec3::from_array(v2.pos));
            let e1 = p1 - p0;
            let e2 = p2 - p0;
            let n = e1.cross(e2).normalize_or_zero();
            if n.y < 0.65 {
                continue;
            }
            let min_x = p0.x.min(p1.x).min(p2.x).floor() as i32;
            let max_x = p0.x.max(p1.x).max(p2.x).ceil() as i32;
            let min_z = p0.z.min(p1.z).min(p2.z).floor() as i32;
            let max_z = p0.z.max(p1.z).max(p2.z).ceil() as i32;
            // Skip absurdly huge degenerate triangles.
            if max_x - min_x > 64 || max_z - min_z > 64 {
                continue;
            }
            let denom = (p1.z - p2.z) * (p0.x - p2.x) + (p2.x - p1.x) * (p0.z - p2.z);
            if denom.abs() < 1e-6 {
                continue;
            }
            let inv_d = 1.0 / denom;
            for gz in min_z..=max_z {
                let sz = gz as f32 + 0.5;
                for gx in min_x..=max_x {
                    let sx = gx as f32 + 0.5;
                    let w0 = ((p1.z - p2.z) * (sx - p2.x) + (p2.x - p1.x) * (sz - p2.z)) * inv_d;
                    let w1 = ((p2.z - p0.z) * (sx - p2.x) + (p0.x - p2.x) * (sz - p2.z)) * inv_d;
                    let w2 = 1.0 - w0 - w1;
                    if w0 >= -0.05 && w1 >= -0.05 && w2 >= -0.05 {
                        let y = p0.y * w0 + p1.y * w1 + p2.y * w2;
                        let layers = self.height_grid.entry((gx, gz)).or_default();
                        if let Some(slot) = layers.iter_mut().find(|prev| (**prev - y).abs() < 0.75)
                        {
                            *slot = (*slot).max(y);
                        } else if layers.len() < 4 {
                            layers.push(y);
                        }
                    }
                }
            }
        }
    }

    pub fn aabbs(&self) -> &[ColliderAabb] {
        &self.aabbs
    }

    pub fn circles(&self) -> &[ColliderCircle] {
        &self.circles
    }

    /// Move a circle of `radius` from `pos` by `delta_xz`, resolving overlapping static AABBs and
    /// circles with smooth sliding (3 solver iterations).
    pub fn move_and_slide(&self, pos: Vec3, delta_xz: [f32; 2], radius: f32) -> Vec3 {
        let mut x = pos.x + delta_xz[0];
        let mut z = pos.z + delta_xz[1];
        let r = radius.max(0.05);

        for _ in 0..3 {
            let cx0 = self.cell(x - r);
            let cx1 = self.cell(x + r);
            let cz0 = self.cell(z - r);
            let cz1 = self.cell(z + r);

            for cz in cz0..=cz1 {
                for cx in cx0..=cx1 {
                    if let Some(list) = self.aabb_grid.get(&(cx, cz)) {
                        for &idx in list {
                            let b = self.aabbs[idx];
                            let qx = x.clamp(b.min_x, b.max_x);
                            let qz = z.clamp(b.min_z, b.max_z);
                            let dx = x - qx;
                            let dz = z - qz;
                            let d2 = dx * dx + dz * dz;
                            if d2 < r * r {
                                if d2 > 1e-8 {
                                    let d = d2.sqrt();
                                    let push = r - d;
                                    x += (dx / d) * push;
                                    z += (dz / d) * push;
                                } else {
                                    // Center lies inside AABB: eject along shallowest axis.
                                    let left = (x - b.min_x).abs();
                                    let right = (b.max_x - x).abs();
                                    let top = (z - b.min_z).abs();
                                    let bot = (b.max_z - z).abs();
                                    let m = left.min(right).min(top).min(bot);
                                    if m == left {
                                        x = b.min_x - r;
                                    } else if m == right {
                                        x = b.max_x + r;
                                    } else if m == top {
                                        z = b.min_z - r;
                                    } else {
                                        z = b.max_z + r;
                                    }
                                }
                            }
                        }
                    }
                    if let Some(list) = self.circle_grid.get(&(cx, cz)) {
                        for &idx in list {
                            let c = self.circles[idx];
                            let dx = x - c.x;
                            let dz = z - c.z;
                            let min_d = r + c.radius;
                            let d2 = dx * dx + dz * dz;
                            if d2 < min_d * min_d {
                                let (nx, nz, d) = if d2 > 1e-8 {
                                    let d = d2.sqrt();
                                    (dx / d, dz / d, d)
                                } else {
                                    (1.0, 0.0, 0.0)
                                };
                                let push = min_d - d;
                                x += nx * push;
                                z += nz * push;
                            }
                        }
                    }
                }
            }
        }

        let y = self.sample_ground_y_near(x, z, pos.y);
        Vec3::new(x, y, z)
    }

    /// Return the walkable floor height at `(x, z)` closest to `ref_y` (preferring step-ups within
    /// `2.2` units so characters walk smoothly up stairs without snapping onto overhead roofs).
    pub fn sample_ground_y_near(&self, x: f32, z: f32, ref_y: f32) -> f32 {
        let mut best_patch: Option<f32> = None;
        for f in &self.floors {
            if x >= f.min_x && x <= f.max_x && z >= f.min_z && z <= f.max_z {
                best_patch = Some(match best_patch {
                    Some(prev) => prev.max(f.y),
                    None => f.y,
                });
            }
        }
        if let Some(y) = best_patch {
            return y;
        }
        if self.height_grid.is_empty() {
            return self.default_ground_y;
        }
        let gx = x.floor() as i32;
        let gz = z.floor() as i32;
        let mut best: Option<f32> = None;
        let mut best_dist = f32::INFINITY;
        for dz in -1..=1 {
            for dx in -1..=1 {
                if let Some(layers) = self.height_grid.get(&(gx + dx, gz + dz)) {
                    for &y in layers {
                        let dy = (y - ref_y).abs();
                        // Slightly prefer the exact cell over neighbors.
                        let penalty = if dx == 0 && dz == 0 { 0.0 } else { 0.5 };
                        let score = dy + penalty;
                        if dy <= 2.4 && score < best_dist {
                            best_dist = score;
                            best = Some(y);
                        }
                    }
                }
            }
        }
        best.unwrap_or(ref_y)
    }

    /// Return the highest walkable floor height at `(x, z)`, or `default_ground_y`.
    pub fn sample_ground_y(&self, x: f32, z: f32) -> f32 {
        let mut best: Option<f32> = None;
        for f in &self.floors {
            if x >= f.min_x && x <= f.max_x && z >= f.min_z && z <= f.max_z {
                best = Some(match best {
                    Some(prev) => prev.max(f.y),
                    None => f.y,
                });
            }
        }
        if let Some(y) = best {
            return y;
        }
        if !self.height_grid.is_empty() {
            return self.sample_ground_y_near(x, z, self.default_ground_y);
        }
        self.default_ground_y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circle_slides_along_aabb_wall() {
        let mut cw = CollisionWorld::new(4.0);
        cw.add_aabb(1.0, 3.0, -5.0, 5.0);
        let start = Vec3::new(0.4, 0.0, 0.0);
        let next = cw.move_and_slide(start, [1.0, 2.0], 0.5);
        assert!(
            (next.x - 0.5).abs() < 1e-4,
            "expected x clamped to 0.5, got {}",
            next.x
        );
        assert!(
            (next.z - 2.0).abs() < 1e-4,
            "expected z slide to 2.0, got {}",
            next.z
        );
    }

    #[test]
    fn ground_height_picks_highest_patch() {
        let mut cw = CollisionWorld::new(4.0);
        cw.add_floor_patch(-10.0, 10.0, -10.0, 10.0, 0.0);
        cw.add_floor_patch(-2.0, 2.0, -2.0, 2.0, 0.35);
        assert!((cw.sample_ground_y(0.0, 0.0) - 0.35).abs() < 1e-5);
        assert!((cw.sample_ground_y(5.0, 0.0) - 0.0).abs() < 1e-5);
    }
}
