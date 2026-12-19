//! 2D XZ spatial-grid collision world with smooth circle-vs-AABB/circle sliding, multi-layer
//! `0.5m` walkable ground height sampling with step-height / cliff-edge clamping, tall vertical
//! wall blocking, and bounded multi-layer A* pathfinding.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use openrunic_formats::math::{Mat4, Vec3};
use openrunic_formats::ogre_mesh::OgreVertex;

/// Resolution of the sparse multi-layer walkable height & wall grids (in world meters).
const HEIGHT_CELL: f32 = 0.5;
const INV_HEIGHT_CELL: f32 = 1.0 / HEIGHT_CELL;
/// Maximum vertical step-up allowed in a single movement cell transition (covers steep stairs).
const MAX_STEP_UP: f32 = 0.85;
/// Maximum vertical drop allowed in a single movement cell transition (blocks walking off ledges).
const MAX_STEP_DOWN: f32 = 0.72;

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

#[derive(Clone, Copy, Debug)]
pub struct DynamicCollider {
    pub id: u64,
    pub min_x: f32,
    pub max_x: f32,
    pub min_z: f32,
    pub max_z: f32,
    pub enabled: bool,
}

#[derive(Clone, Debug)]
pub struct CollisionWorld {
    cell_size: f32,
    aabbs: Vec<ColliderAabb>,
    circles: Vec<ColliderCircle>,
    dynamic_aabbs: Vec<DynamicCollider>,
    floors: Vec<FloorPatch>,
    aabb_grid: HashMap<(i32, i32), Vec<usize>>,
    circle_grid: HashMap<(i32, i32), Vec<usize>>,
    /// Sparse `0.5`-unit XZ ground-height layers sampled from walkable upward-facing triangles
    /// (sorted ascending per cell so upper/lower decks remain distinct).
    height_grid: HashMap<(i32, i32), Vec<f32>>,
    /// Sparse `0.5`-unit XZ tall vertical wall `(min_y, max_y)` intervals (`span >= 0.95m`).
    wall_grid: HashMap<(i32, i32), Vec<(f32, f32)>>,
    pub default_ground_y: f32,
}

impl CollisionWorld {
    pub fn new(cell_size: f32) -> Self {
        Self {
            cell_size: cell_size.max(0.5),
            aabbs: Vec::new(),
            circles: Vec::new(),
            dynamic_aabbs: Vec::new(),
            floors: Vec::new(),
            aabb_grid: HashMap::new(),
            circle_grid: HashMap::new(),
            height_grid: HashMap::new(),
            wall_grid: HashMap::new(),
            default_ground_y: 0.0,
        }
    }

    pub fn walkable_cell_count(&self) -> usize {
        self.height_grid.len()
    }

    pub fn has_height_grid(&self) -> bool {
        !self.height_grid.is_empty()
    }

    #[inline]
    fn hcell(v: f32) -> i32 {
        (v * INV_HEIGHT_CELL).floor() as i32
    }

    #[inline]
    fn hcell_center(c: i32) -> f32 {
        (c as f32 + 0.5) * HEIGHT_CELL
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

    /// Add a toggleable AABB obstacle (door, gate, barrier) identified by layout GUID `id`.
    pub fn add_dynamic_aabb(&mut self, id: u64, min_x: f32, max_x: f32, min_z: f32, max_z: f32) {
        self.dynamic_aabbs.push(DynamicCollider {
            id,
            min_x: min_x.min(max_x),
            max_x: min_x.max(max_x),
            min_z: min_z.min(max_z),
            max_z: min_z.max(max_z),
            enabled: true,
        });
    }

    /// Enable or disable all dynamic colliders with layout GUID `id`.
    pub fn set_dynamic_enabled(&mut self, id: u64, enabled: bool) -> bool {
        let mut changed = false;
        for d in &mut self.dynamic_aabbs {
            if d.id == id {
                d.enabled = enabled;
                changed = true;
            }
        }
        changed
    }

    /// Returns `true` if a projectile/ray point `(x, y, z)` hits a solid collider or vertical wall.
    pub fn is_point_blocked(&self, x: f32, y: f32, z: f32) -> bool {
        for d in &self.dynamic_aabbs {
            if d.enabled && x >= d.min_x && x <= d.max_x && z >= d.min_z && z <= d.max_z {
                return true;
            }
        }
        let cx = self.cell(x);
        let cz = self.cell(z);
        if let Some(list) = self.aabb_grid.get(&(cx, cz)) {
            for &idx in list {
                let b = self.aabbs[idx];
                if x >= b.min_x && x <= b.max_x && z >= b.min_z && z <= b.max_z {
                    return true;
                }
            }
        }
        let gx = Self::hcell(x);
        let gz = Self::hcell(z);
        if let Some(spans) = self.wall_grid.get(&(gx, gz)) {
            if spans.iter().any(|&(lo, hi)| y >= lo && y <= hi) {
                return true;
            }
        }
        false
    }

    fn insert_wall_interval(&mut self, gx: i32, gz: i32, lo: f32, hi: f32) {
        let slots = self.wall_grid.entry((gx, gz)).or_default();
        for (elo, ehi) in slots.iter_mut() {
            if lo <= *ehi + 0.15 && hi >= *elo - 0.15 {
                *elo = (*elo).min(lo);
                *ehi = (*ehi).max(hi);
                return;
            }
        }
        if slots.len() < 6 {
            slots.push((lo, hi));
        }
    }

    /// Rasterize upward-facing triangles (`normal.y >= 0.52`) of a static/collision mesh into the
    /// sparse `0.5`-unit XZ height grid, and tall steep/vertical wall triangles (`|normal.y| < 0.40`,
    /// height span `>= 0.95m`) into `wall_grid` so buildings and cliff faces block passage.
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
            if n.y < 0.52 {
                // Record tall vertical walls so characters cannot walk straight through building
                // walls or cliff faces (short stair risers < 0.95m are ignored).
                if n.y.abs() < 0.40 {
                    let lo_y = p0.y.min(p1.y).min(p2.y);
                    let hi_y = p0.y.max(p1.y).max(p2.y);
                    if hi_y - lo_y >= 0.95 {
                        for (a, b) in [(p0, p1), (p1, p2), (p2, p0)] {
                            let dx = b.x - a.x;
                            let dz = b.z - a.z;
                            let len = (dx * dx + dz * dz).sqrt();
                            if len < 0.05 || len > 32.0 {
                                continue;
                            }
                            let steps = ((len * INV_HEIGHT_CELL).ceil() as usize).clamp(1, 64);
                            for s in 0..=steps {
                                let t = s as f32 / steps as f32;
                                let wx = a.x + dx * t;
                                let wz = a.z + dz * t;
                                self.insert_wall_interval(
                                    Self::hcell(wx),
                                    Self::hcell(wz),
                                    lo_y,
                                    hi_y,
                                );
                            }
                        }
                    }
                }
                continue;
            }
            let min_x = Self::hcell(p0.x.min(p1.x).min(p2.x));
            let max_x = Self::hcell(p0.x.max(p1.x).max(p2.x));
            let min_z = Self::hcell(p0.z.min(p1.z).min(p2.z));
            let max_z = Self::hcell(p0.z.max(p1.z).max(p2.z));
            // Skip absurdly huge degenerate triangles.
            if max_x - min_x > 128 || max_z - min_z > 128 {
                continue;
            }
            let denom = (p1.z - p2.z) * (p0.x - p2.x) + (p2.x - p1.x) * (p0.z - p2.z);
            if denom.abs() < 1e-6 {
                continue;
            }
            let inv_d = 1.0 / denom;
            for gz in min_z..=max_z {
                let sz = Self::hcell_center(gz);
                for gx in min_x..=max_x {
                    let sx = Self::hcell_center(gx);
                    let w0 = ((p1.z - p2.z) * (sx - p2.x) + (p2.x - p1.x) * (sz - p2.z)) * inv_d;
                    let w1 = ((p2.z - p0.z) * (sx - p2.x) + (p0.x - p2.x) * (sz - p2.z)) * inv_d;
                    let w2 = 1.0 - w0 - w1;
                    if w0 >= -0.01 && w1 >= -0.01 && w2 >= -0.01 {
                        let y = p0.y * w0 + p1.y * w1 + p2.y * w2;
                        let layers = self.height_grid.entry((gx, gz)).or_default();
                        if let Some(slot) = layers.iter_mut().find(|prev| (**prev - y).abs() < 0.55)
                        {
                            *slot = (*slot).max(y);
                        } else if layers.len() < 6 {
                            layers.push(y);
                            layers.sort_by(|a, b| a.total_cmp(b));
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

    pub fn cell_size(&self) -> f32 {
        self.cell_size
    }

    pub fn height_grid(&self) -> &HashMap<(i32, i32), Vec<f32>> {
        &self.height_grid
    }

    pub fn wall_grid(&self) -> &HashMap<(i32, i32), Vec<(f32, f32)>> {
        &self.wall_grid
    }

    /// Replace the sparse walkable height & vertical wall grids from a binary cache.
    pub fn restore_grids(
        &mut self,
        height_grid: HashMap<(i32, i32), Vec<f32>>,
        wall_grid: HashMap<(i32, i32), Vec<(f32, f32)>>,
    ) {
        self.height_grid = height_grid;
        self.wall_grid = wall_grid;
    }

    fn push_out_solids(&self, mut x: f32, mut z: f32, r: f32) -> (f32, f32) {
        for _ in 0..3 {
            for d in &self.dynamic_aabbs {
                if !d.enabled {
                    continue;
                }
                let qx = x.clamp(d.min_x, d.max_x);
                let qz = z.clamp(d.min_z, d.max_z);
                let dx = x - qx;
                let dz = z - qz;
                let d2 = dx * dx + dz * dz;
                if d2 < r * r {
                    if d2 > 1e-8 {
                        let dist = d2.sqrt();
                        let push = r - dist;
                        x += (dx / dist) * push;
                        z += (dz / dist) * push;
                    } else {
                        x = if (x - d.min_x).abs() < (d.max_x - x).abs() {
                            d.min_x - r
                        } else {
                            d.max_x + r
                        };
                    }
                }
            }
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
        (x, z)
    }

    fn is_solid_overlap(&self, x: f32, z: f32, r: f32) -> bool {
        let (px, pz) = self.push_out_solids(x, z, r);
        (px - x) * (px - x) + (pz - z) * (pz - z) > 0.01
    }

    fn is_wall_blocked(&self, x: f32, z: f32, ref_y: f32) -> bool {
        let Some(intervals) = self.wall_grid.get(&(Self::hcell(x), Self::hcell(z))) else {
            return false;
        };
        // Only block if a vertical wall cuts across the actor's torso (ignores low curbs below
        // `ref_y + 0.72`, cliff skirts beneath the actor's feet, and high arches/ceilings).
        intervals
            .iter()
            .any(|&(lo, hi)| lo < ref_y + 1.35 && hi > ref_y + 0.72)
    }

    /// Query a walkable floor layer at `(x, z)` strictly within `[ref_y - max_down, ref_y + max_up]`.
    /// Prefers the exact cell and applies a slight upward tie-break so actors stay on an upper
    /// bridge/terrace instead of snapping to a lower layer below it.
    pub fn try_sample_walkable(
        &self,
        x: f32,
        z: f32,
        ref_y: f32,
        max_up: f32,
        max_down: f32,
    ) -> Option<f32> {
        let gx = Self::hcell(x);
        let gz = Self::hcell(z);
        if let Some(layers) = self.height_grid.get(&(gx, gz)) {
            let mut best: Option<f32> = None;
            let mut best_score = f32::INFINITY;
            for &y in layers {
                let diff = y - ref_y;
                if diff <= max_up && -diff <= max_down {
                    let score = diff.abs() + if diff < 0.0 { 0.08 } else { 0.0 };
                    if score < best_score {
                        best_score = score;
                        best = Some(y);
                    }
                }
            }
            if best.is_some() {
                return best;
            }
        }
        // Hairline interior-seam fallback: only bridge a missing cell if two *opposite* cardinal
        // neighbors share a walkable surface near `ref_y` (prevents 1-cell floating overhangs past
        // a real cliff or terrace edge).
        let seam_up = max_up.min(0.45);
        let seam_down = max_down.min(0.32);
        let pick_cell = |cx: i32, cz: i32| -> Option<f32> {
            self.height_grid.get(&(cx, cz)).and_then(|layers| {
                layers
                    .iter()
                    .copied()
                    .filter(|&y| y - ref_y <= seam_up && ref_y - y <= seam_down)
                    .min_by(|a, b| (a - ref_y).abs().total_cmp(&(b - ref_y).abs()))
            })
        };
        for ((ax, az), (bx, bz)) in [((gx - 1, gz), (gx + 1, gz)), ((gx, gz - 1), (gx, gz + 1))] {
            if let (Some(ya), Some(yb)) = (pick_cell(ax, az), pick_cell(bx, bz)) {
                return Some((ya + yb) * 0.5);
            }
        }
        None
    }

    /// Move a circle of `radius` from `pos` by `delta_xz`, resolving static AABBs/circles, tall
    /// vertical walls, and walkable step-height boundaries with smooth sliding. Sub-steps long
    /// motions so actors cannot tunnel across narrow walls or cliff ledges on a lag spike.
    pub fn move_and_slide(&self, pos: Vec3, delta_xz: [f32; 2], radius: f32) -> Vec3 {
        let total = (delta_xz[0] * delta_xz[0] + delta_xz[1] * delta_xz[1]).sqrt();
        if total < 1e-6 {
            return pos;
        }
        let steps = ((total / 0.30).ceil() as usize).clamp(1, 8);
        let sx = delta_xz[0] / steps as f32;
        let sz = delta_xz[1] / steps as f32;
        let mut cur = pos;
        for _ in 0..steps {
            cur = self.move_and_slide_step(cur, sx, sz, radius);
        }
        cur
    }

    fn move_and_slide_step(&self, pos: Vec3, dx: f32, dz: f32, radius: f32) -> Vec3 {
        let r = radius.max(0.05);
        let (cx, cz) = self.push_out_solids(pos.x + dx, pos.z + dz, r);

        if !self.floors.is_empty() || self.height_grid.is_empty() {
            let y = self.sample_ground_y_near(cx, cz, pos.y);
            return Vec3::new(cx, y, cz);
        }

        let started_walkable = self
            .try_sample_walkable(pos.x, pos.z, pos.y, MAX_STEP_UP, MAX_STEP_DOWN)
            .is_some();
        let started_in_wall = self.is_wall_blocked(pos.x, pos.z, pos.y);

        let try_accept = |tx: f32, tz: f32| -> Option<Vec3> {
            let (px, pz) = self.push_out_solids(tx, tz, r);
            if !started_in_wall && self.is_wall_blocked(px, pz, pos.y) {
                return None;
            }
            if let Some(ny) = self.try_sample_walkable(px, pz, pos.y, MAX_STEP_UP, MAX_STEP_DOWN) {
                // Smoothly keep vertical change bounded to avoid jitter across cell centers.
                let smooth_y = pos.y + (ny - pos.y).clamp(-MAX_STEP_DOWN, MAX_STEP_UP);
                Some(Vec3::new(px, smooth_y, pz))
            } else if !started_walkable {
                // Allow escaping back onto walkable geometry if spawned on an un-meshed tile.
                Some(Vec3::new(px, pos.y, pz))
            } else {
                None
            }
        };

        if let Some(ok) = try_accept(cx, cz) {
            return ok;
        }
        // Slide along cardinal and 45-degree tangent projections so isometric diagonal ledges feel
        // responsive instead of snagging.
        let rdx = cx - pos.x;
        let rdz = cz - pos.z;
        let candidates = [
            (cx, pos.z),
            (pos.x, cz),
            (pos.x + (rdx - rdz) * 0.5, pos.z + (rdx + rdz) * 0.5),
            (pos.x + (rdx + rdz) * 0.5, pos.z + (-rdx + rdz) * 0.5),
        ];
        for (tx, tz) in candidates {
            if (tx - pos.x).abs() < 1e-5 && (tz - pos.z).abs() < 1e-5 {
                continue;
            }
            if let Some(ok) = try_accept(tx, tz) {
                return ok;
            }
        }
        pos
    }

    /// Find the walkable cell closest to `target` (preferring heights near `target.y`), useful as
    /// a spawn fallback in layouts without an explicit `PlayerStart`.
    pub fn nearest_walkable_to(&self, target: Vec3) -> Option<Vec3> {
        let mut best: Option<Vec3> = None;
        let mut best_score = f32::INFINITY;
        for (&(gx, gz), layers) in &self.height_grid {
            let wx = Self::hcell_center(gx);
            let wz = Self::hcell_center(gz);
            let d2 = (wx - target.x) * (wx - target.x) + (wz - target.z) * (wz - target.z);
            for &y in layers {
                if self.is_wall_blocked(wx, wz, y) {
                    continue;
                }
                let dy = (y - target.y).abs();
                let score = d2 + dy * dy * 4.0;
                if score < best_score {
                    best_score = score;
                    best = Some(Vec3::new(wx, y, wz));
                }
            }
        }
        best
    }

    fn nearest_layer_index(
        &self,
        gx: i32,
        gz: i32,
        ref_y: f32,
        max_up: f32,
        max_down: f32,
    ) -> Option<(u8, f32)> {
        let layers = self.height_grid.get(&(gx, gz))?;
        let mut best: Option<(u8, f32, f32)> = None;
        for (i, &y) in layers.iter().enumerate() {
            let diff = y - ref_y;
            if diff <= max_up && -diff <= max_down {
                let score = diff.abs() + if diff < 0.0 { 0.08 } else { 0.0 };
                if best.is_none_or(|b| score < b.2) {
                    best = Some((i as u8, y, score));
                }
            }
        }
        best.map(|(i, y, _)| (i, y))
    }

    /// Bounded multi-layer 8-neighbor A* pathfinding over the `0.5m` height grid. Returns world
    /// waypoints ending at `goal` (or the closest reachable node), or `[goal]` when no height grid
    /// is present.
    pub fn find_path(&self, start: Vec3, goal: Vec3, radius: f32, max_nodes: usize) -> Vec<Vec3> {
        if self.height_grid.is_empty() || max_nodes < 8 {
            return vec![goal];
        }
        let sg = (Self::hcell(start.x), Self::hcell(start.z));
        let gg = (Self::hcell(goal.x), Self::hcell(goal.z));
        if sg == gg {
            return vec![goal];
        }
        let Some((sl, sy)) = self.nearest_layer_index(sg.0, sg.1, start.y, 1.5, 1.5) else {
            return vec![goal];
        };
        let start_node = (sg.0, sg.1, sl);

        #[derive(Clone, Copy)]
        struct OpenNode {
            f: i32,
            g: i32,
            node: (i32, i32, u8),
            y: f32,
        }
        impl PartialEq for OpenNode {
            fn eq(&self, o: &Self) -> bool {
                self.f == o.f && self.node == o.node
            }
        }
        impl Eq for OpenNode {}
        impl Ord for OpenNode {
            fn cmp(&self, o: &Self) -> Ordering {
                o.f.cmp(&self.f).then_with(|| o.g.cmp(&self.g))
            }
        }
        impl PartialOrd for OpenNode {
            fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
                Some(self.cmp(o))
            }
        }

        let heur = |x: i32, z: i32| -> i32 {
            let dx = (x - gg.0).abs();
            let dz = (z - gg.1).abs();
            let diag = dx.min(dz);
            let straight = dx.max(dz) - diag;
            diag * 14 + straight * 10
        };

        let mut open = BinaryHeap::new();
        let mut g_score: HashMap<(i32, i32, u8), i32> = HashMap::new();
        let mut came_from: HashMap<(i32, i32, u8), (i32, i32, u8)> = HashMap::new();
        g_score.insert(start_node, 0);
        open.push(OpenNode {
            f: heur(sg.0, sg.1),
            g: 0,
            node: start_node,
            y: sy,
        });

        let mut best_node = start_node;
        let mut best_h = heur(sg.0, sg.1);
        let mut expanded = 0usize;
        let dirs: [(i32, i32, i32); 8] = [
            (1, 0, 10),
            (-1, 0, 10),
            (0, 1, 10),
            (0, -1, 10),
            (1, 1, 14),
            (1, -1, 14),
            (-1, 1, 14),
            (-1, -1, 14),
        ];

        while let Some(cur) = open.pop() {
            if cur.node.0 == gg.0 && cur.node.1 == gg.1 {
                best_node = cur.node;
                break;
            }
            if expanded >= max_nodes {
                break;
            }
            expanded += 1;
            if let Some(&prev_g) = g_score.get(&cur.node) {
                if cur.g > prev_g {
                    continue;
                }
            }
            for (dx, dz, cost) in dirs {
                let nx = cur.node.0 + dx;
                let nz = cur.node.1 + dz;
                if dx != 0
                    && dz != 0
                    && (self
                        .nearest_layer_index(
                            cur.node.0 + dx,
                            cur.node.1,
                            cur.y,
                            MAX_STEP_UP,
                            MAX_STEP_DOWN,
                        )
                        .is_none()
                        || self
                            .nearest_layer_index(
                                cur.node.0,
                                cur.node.1 + dz,
                                cur.y,
                                MAX_STEP_UP,
                                MAX_STEP_DOWN,
                            )
                            .is_none())
                {
                    continue;
                }
                let Some((nl, ny)) =
                    self.nearest_layer_index(nx, nz, cur.y, MAX_STEP_UP, MAX_STEP_DOWN)
                else {
                    continue;
                };
                let wx = Self::hcell_center(nx);
                let wz = Self::hcell_center(nz);
                if self.is_wall_blocked(wx, wz, ny) || self.is_solid_overlap(wx, wz, radius * 0.75)
                {
                    continue;
                }
                let nnode = (nx, nz, nl);
                let ng = cur.g + cost;
                if g_score.get(&nnode).is_none_or(|&old| ng < old) {
                    g_score.insert(nnode, ng);
                    came_from.insert(nnode, cur.node);
                    let h = heur(nx, nz);
                    if h < best_h {
                        best_h = h;
                        best_node = nnode;
                    }
                    open.push(OpenNode {
                        f: ng + h,
                        g: ng,
                        node: nnode,
                        y: ny,
                    });
                }
            }
        }

        if best_node == start_node {
            return Vec::new();
        }
        let mut rev = Vec::new();
        let mut cur = best_node;
        while cur != start_node {
            let y = self
                .height_grid
                .get(&(cur.0, cur.1))
                .and_then(|l| l.get(cur.2 as usize))
                .copied()
                .unwrap_or(start.y);
            rev.push(Vec3::new(
                Self::hcell_center(cur.0),
                y,
                Self::hcell_center(cur.1),
            ));
            match came_from.get(&cur) {
                Some(&p) => cur = p,
                None => break,
            }
        }
        rev.reverse();
        // Thin out dense collinear 0.5m cells while keeping every corner where direction changes.
        let mut out = Vec::with_capacity(rev.len());
        let step_dir = |a: Vec3, b: Vec3| -> (i32, i32) {
            let dx = b.x - a.x;
            let dz = b.z - a.z;
            (
                if dx.abs() < 1e-3 {
                    0
                } else {
                    dx.signum() as i32
                },
                if dz.abs() < 1e-3 {
                    0
                } else {
                    dz.signum() as i32
                },
            )
        };
        for i in 0..rev.len() {
            if i == rev.len() - 1 {
                out.push(rev[i]);
            } else {
                let prev = if i == 0 { start } else { rev[i - 1] };
                if step_dir(prev, rev[i]) != step_dir(rev[i], rev[i + 1]) {
                    out.push(rev[i]);
                }
            }
        }
        if best_node.0 == gg.0 && best_node.1 == gg.1 {
            if let Some(last) = out.last_mut() {
                last.x = goal.x;
                last.z = goal.z;
            }
        }
        out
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
        let gx = Self::hcell(x);
        let gz = Self::hcell(z);
        let mut best: Option<f32> = None;
        let mut best_dist = f32::INFINITY;
        for dz in -2..=2 {
            for dx in -2..=2 {
                if let Some(layers) = self.height_grid.get(&(gx + dx, gz + dz)) {
                    for &y in layers {
                        let diff = y - ref_y;
                        let dy = diff.abs();
                        let penalty = ((dx * dx + dz * dz) as f32).sqrt() * 0.45
                            + if diff < 0.0 { 0.08 } else { 0.0 };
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

    fn push_quad(cw: &mut CollisionWorld, x0: f32, z0: f32, x1: f32, z1: f32, y: f32) {
        let verts = [
            OgreVertex {
                pos: [x0, y, z0],
                ..Default::default()
            },
            OgreVertex {
                pos: [x0, y, z1],
                ..Default::default()
            },
            OgreVertex {
                pos: [x1, y, z1],
                ..Default::default()
            },
            OgreVertex {
                pos: [x1, y, z0],
                ..Default::default()
            },
        ];
        cw.ingest_walkable_mesh(&verts, &[0, 1, 2, 0, 2, 3], &Mat4::IDENTITY);
    }

    #[test]
    fn multi_layer_terrace_does_not_drop_to_lower_floor() {
        let mut cw = CollisionWorld::new(4.0);
        // Lower plaza everywhere at y=0, upper terrace [0..4, 0..4] at y=2.0 (2m drop).
        push_quad(&mut cw, -4.0, -4.0, 8.0, 8.0, 0.0);
        push_quad(&mut cw, 0.0, 0.0, 4.0, 4.0, 2.0);
        let start = Vec3::new(3.2, 2.0, 2.0);
        let mut pos = start;
        for _ in 0..20 {
            pos = cw.move_and_slide(pos, [0.25, 0.0], 0.4);
        }
        assert!(
            pos.y > 1.8,
            "hero should remain on upper terrace (y≈2.0), dropped to {:?}",
            pos
        );
        assert!(pos.x <= 4.05, "hero crossed terrace edge: {:?}", pos);
    }

    #[test]
    fn stairs_remain_walkable_both_up_and_down() {
        let mut cw = CollisionWorld::new(4.0);
        // Ramp climbing 2.0m over 4.0m (~26.5 deg).
        let verts = [
            OgreVertex {
                pos: [0.0, 0.0, 0.0],
                ..Default::default()
            },
            OgreVertex {
                pos: [0.0, 0.0, 2.0],
                ..Default::default()
            },
            OgreVertex {
                pos: [4.0, 2.0, 2.0],
                ..Default::default()
            },
            OgreVertex {
                pos: [4.0, 2.0, 0.0],
                ..Default::default()
            },
        ];
        cw.ingest_walkable_mesh(&verts, &[0, 1, 2, 0, 2, 3], &Mat4::IDENTITY);
        let mut pos = Vec3::new(0.25, 0.1, 1.0);
        for _ in 0..20 {
            pos = cw.move_and_slide(pos, [0.2, 0.0], 0.35);
        }
        assert!(
            pos.x > 3.3 && pos.y > 1.5,
            "failed to climb ramp: {:?}",
            pos
        );
    }

    #[test]
    fn astar_routes_around_cliff_gap() {
        let mut cw = CollisionWorld::new(4.0);
        // U-shaped platform with a gap in the middle.
        push_quad(&mut cw, 0.0, 0.0, 2.0, 6.0, 2.0);
        push_quad(&mut cw, 0.0, 4.0, 6.0, 6.0, 2.0);
        push_quad(&mut cw, 4.0, 0.0, 6.0, 6.0, 2.0);
        let path = cw.find_path(Vec3::new(1.0, 2.0, 1.0), Vec3::new(5.0, 2.0, 1.0), 0.3, 512);
        assert!(!path.is_empty(), "expected non-empty A* path around gap");
        assert!(
            path.iter().any(|p| p.z >= 3.9),
            "path did not route via bridge: {:?}",
            path
        );
        assert!((path.last().unwrap().x - 5.0).abs() < 0.6);
    }

    #[test]
    fn tall_vertical_wall_blocks_movement() {
        let mut cw = CollisionWorld::new(4.0);
        push_quad(&mut cw, -4.0, -4.0, 4.0, 4.0, 0.0);
        // Vertical wall at x=1.0 spanning y=0..3m across z=-3..3m.
        let wall = [
            OgreVertex {
                pos: [1.0, 0.0, -3.0],
                ..Default::default()
            },
            OgreVertex {
                pos: [1.0, 3.0, -3.0],
                ..Default::default()
            },
            OgreVertex {
                pos: [1.0, 3.0, 3.0],
                ..Default::default()
            },
            OgreVertex {
                pos: [1.0, 0.0, 3.0],
                ..Default::default()
            },
        ];
        cw.ingest_walkable_mesh(&wall, &[0, 1, 2, 0, 2, 3], &Mat4::IDENTITY);
        let mut pos = Vec3::new(0.0, 0.0, 0.0);
        for _ in 0..15 {
            pos = cw.move_and_slide(pos, [0.25, 0.0], 0.35);
        }
        assert!(
            pos.x < 1.0,
            "hero walked through tall vertical wall: {:?}",
            pos
        );
    }

    #[test]
    fn dynamic_collider_toggles_and_blocks_projectiles() {
        let mut cw = CollisionWorld::new(4.0);
        cw.add_dynamic_aabb(42, 1.0, 2.0, -1.0, 1.0);
        assert!(cw.is_point_blocked(1.5, 0.5, 0.0));
        assert!(cw.set_dynamic_enabled(42, false));
        assert!(!cw.is_point_blocked(1.5, 0.5, 0.0));
    }
}
