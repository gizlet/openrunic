//! Compact bitset minimap fog-of-war grid (at most `256x256` = 8 KiB per zone).

use openrunic_formats::math::{Aabb, Vec3};

const MAX_DIM: usize = 256;

#[derive(Clone, Debug, Default)]
pub struct FogOfWar {
    origin_x: f32,
    origin_z: f32,
    cell_size: f32,
    width: usize,
    height: usize,
    bits: Vec<u8>,
    last_reveal: Option<Vec3>,
}

impl FogOfWar {
    /// Allocate a fog grid covering `bounds` padded by `16m`, clamped to `256x256` cells.
    pub fn from_bounds(bounds: &Aabb, cell_size: f32) -> Self {
        if !bounds.is_valid() {
            return Self::default();
        }
        let pad = 16.0;
        let min_x = bounds.min.x - pad;
        let min_z = bounds.min.z - pad;
        let span_x = (bounds.max.x - bounds.min.x + pad * 2.0).max(cell_size);
        let span_z = (bounds.max.z - bounds.min.z + pad * 2.0).max(cell_size);
        let mut cs = cell_size.max(1.0);
        let max_span = span_x.max(span_z);
        if (max_span / cs).ceil() as usize > MAX_DIM {
            cs = max_span / (MAX_DIM as f32);
        }
        let width = ((span_x / cs).ceil() as usize).clamp(1, MAX_DIM);
        let height = ((span_z / cs).ceil() as usize).clamp(1, MAX_DIM);
        Self {
            origin_x: min_x,
            origin_z: min_z,
            cell_size: cs,
            width,
            height,
            bits: vec![0u8; (width * height).div_ceil(8)],
            last_reveal: None,
        }
    }

    pub fn is_active(&self) -> bool {
        !self.bits.is_empty()
    }

    pub fn cell_size(&self) -> f32 {
        self.cell_size
    }

    /// Reveal all cells within `radius` (XZ meters) of `pos`. Skips work when the player has
    /// moved less than half a cell since the last reveal.
    pub fn reveal(&mut self, pos: Vec3, radius: f32) {
        if self.bits.is_empty() || radius <= 0.0 {
            return;
        }
        if let Some(prev) = self.last_reveal {
            let dx = pos.x - prev.x;
            let dz = pos.z - prev.z;
            if dx * dx + dz * dz < (self.cell_size * 0.45).powi(2) {
                return;
            }
        }
        self.last_reveal = Some(pos);
        let r2 = radius * radius;
        let cx0 = (((pos.x - radius - self.origin_x) / self.cell_size).floor() as isize)
            .clamp(0, self.width as isize - 1) as usize;
        let cx1 = (((pos.x + radius - self.origin_x) / self.cell_size).floor() as isize)
            .clamp(0, self.width as isize - 1) as usize;
        let cz0 = (((pos.z - radius - self.origin_z) / self.cell_size).floor() as isize)
            .clamp(0, self.height as isize - 1) as usize;
        let cz1 = (((pos.z + radius - self.origin_z) / self.cell_size).floor() as isize)
            .clamp(0, self.height as isize - 1) as usize;
        for cz in cz0..=cz1 {
            let wz = self.origin_z + (cz as f32 + 0.5) * self.cell_size;
            let dz = wz - pos.z;
            let row = cz * self.width;
            for cx in cx0..=cx1 {
                let wx = self.origin_x + (cx as f32 + 0.5) * self.cell_size;
                let dx = wx - pos.x;
                if dx * dx + dz * dz <= r2 {
                    let bit = row + cx;
                    self.bits[bit >> 3] |= 1u8 << (bit & 7);
                }
            }
        }
    }

    #[inline]
    pub fn is_explored(&self, x: f32, z: f32) -> bool {
        if self.bits.is_empty() {
            return true;
        }
        let cx = ((x - self.origin_x) / self.cell_size).floor() as isize;
        let cz = ((z - self.origin_z) / self.cell_size).floor() as isize;
        if cx < 0 || cz < 0 || cx >= self.width as isize || cz >= self.height as isize {
            return false;
        }
        let bit = (cz as usize) * self.width + (cx as usize);
        (self.bits[bit >> 3] & (1u8 << (bit & 7))) != 0
    }

    pub fn explored_count(&self) -> usize {
        self.bits.iter().map(|b| b.count_ones() as usize).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fog_reveals_radius_and_clamps_large_bounds() {
        let b = Aabb::new(Vec3::new(-50.0, 0.0, -50.0), Vec3::new(50.0, 10.0, 50.0));
        let mut fog = FogOfWar::from_bounds(&b, 4.0);
        assert!(fog.is_active());
        assert!(!fog.is_explored(0.0, 0.0));
        fog.reveal(Vec3::ZERO, 10.0);
        assert!(fog.is_explored(0.0, 0.0));
        assert!(fog.is_explored(6.0, 0.0));
        assert!(!fog.is_explored(30.0, 30.0));
        assert!(fog.explored_count() >= 12);

        let huge = Aabb::new(
            Vec3::new(-5000.0, 0.0, -5000.0),
            Vec3::new(5000.0, 0.0, 5000.0),
        );
        let f2 = FogOfWar::from_bounds(&huge, 2.0);
        assert!(f2.bits.len() <= MAX_DIM * MAX_DIM / 8);
    }
}
