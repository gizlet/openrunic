//! Capped CPU billboard particle pool with lifetime, color/size ramps, and additive/alpha modes.

use openrunic_formats::math::Vec3;

#[derive(Clone, Copy, Debug)]
pub struct Particle {
    pub pos: Vec3,
    pub vel: Vec3,
    pub age: f32,
    pub lifetime: f32,
    pub size_start: f32,
    pub size_end: f32,
    pub color_start: [f32; 4],
    pub color_end: [f32; 4],
    pub gravity: f32,
    pub additive: bool,
}

impl Particle {
    #[inline]
    pub fn t(&self) -> f32 {
        (self.age / self.lifetime.max(1e-4)).clamp(0.0, 1.0)
    }

    #[inline]
    pub fn current_size(&self) -> f32 {
        let t = self.t();
        self.size_start + (self.size_end - self.size_start) * t
    }

    #[inline]
    pub fn current_color(&self) -> [f32; 4] {
        let t = self.t();
        [
            self.color_start[0] + (self.color_end[0] - self.color_start[0]) * t,
            self.color_start[1] + (self.color_end[1] - self.color_start[1]) * t,
            self.color_start[2] + (self.color_end[2] - self.color_start[2]) * t,
            self.color_start[3] + (self.color_end[3] - self.color_start[3]) * t,
        ]
    }
}

#[derive(Clone, Debug)]
pub struct ParticleEmitter {
    pub position: Vec3,
    pub rate: f32,
    pub accum: f32,
    pub spread: f32,
    pub base_vel: Vec3,
    pub vel_jitter: Vec3,
    pub lifetime_min: f32,
    pub lifetime_max: f32,
    pub size_start: f32,
    pub size_end: f32,
    pub color_start: [f32; 4],
    pub color_end: [f32; 4],
    pub gravity: f32,
    pub additive: bool,
    pub enabled: bool,
}

impl ParticleEmitter {
    pub fn torch_fire(position: Vec3) -> Self {
        Self {
            position,
            rate: 28.0,
            accum: 0.0,
            spread: 0.18,
            base_vel: Vec3::new(0.0, 1.45, 0.0),
            vel_jitter: Vec3::new(0.45, 0.55, 0.45),
            lifetime_min: 0.45,
            lifetime_max: 0.95,
            size_start: 0.42,
            size_end: 0.06,
            color_start: [1.0, 0.86, 0.36, 0.95],
            color_end: [0.95, 0.22, 0.04, 0.0],
            gravity: -0.3,
            additive: true,
            enabled: true,
        }
    }

    pub fn arcane_wisps(position: Vec3) -> Self {
        Self {
            position,
            rate: 16.0,
            accum: 0.0,
            spread: 1.05,
            base_vel: Vec3::new(0.0, 0.75, 0.0),
            vel_jitter: Vec3::new(0.35, 0.3, 0.35),
            lifetime_min: 0.8,
            lifetime_max: 1.6,
            size_start: 0.22,
            size_end: 0.04,
            color_start: [0.35, 0.92, 1.0, 0.9],
            color_end: [0.55, 0.32, 1.0, 0.0],
            gravity: -0.1,
            additive: true,
            enabled: true,
        }
    }
}

pub struct ParticleSystem {
    capacity: usize,
    particles: Vec<Particle>,
    pub emitters: Vec<ParticleEmitter>,
    rng_state: u32,
}

impl ParticleSystem {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(16),
            particles: Vec::with_capacity(capacity.min(2048)),
            emitters: Vec::new(),
            rng_state: 0x1234_5678,
        }
    }

    pub fn particles(&self) -> &[Particle] {
        &self.particles
    }

    pub fn len(&self) -> usize {
        self.particles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.particles.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    fn rand01(&mut self) -> f32 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng_state = x;
        (x >> 8) as f32 / ((1u32 << 24) as f32)
    }

    fn rand_signed(&mut self) -> f32 {
        self.rand01() * 2.0 - 1.0
    }

    pub fn spawn(&mut self, p: Particle) {
        if self.particles.len() < self.capacity {
            self.particles.push(p);
        } else {
            // Replace oldest particle to stay strictly capped.
            if let Some((oldest, _)) = self
                .particles
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.age.total_cmp(&b.1.age))
            {
                self.particles[oldest] = p;
            }
        }
    }

    pub fn spawn_burst(&mut self, origin: Vec3, count: usize, color: [f32; 4], speed: f32) {
        for _ in 0..count {
            let dir = Vec3::new(
                self.rand_signed(),
                self.rand01() * 0.9 + 0.2,
                self.rand_signed(),
            )
            .normalize_or(Vec3::Y);
            let spd = speed * (0.5 + 0.5 * self.rand01());
            let lifetime = 0.25 + 0.25 * self.rand01();
            self.spawn(Particle {
                pos: origin,
                vel: dir * spd,
                age: 0.0,
                lifetime,
                size_start: 0.26,
                size_end: 0.03,
                color_start: color,
                color_end: [color[0], color[1] * 0.35, color[2] * 0.15, 0.0],
                gravity: 6.5,
                additive: true,
            });
        }
    }

    /// Pre-warm all emitters so frame 0 already displays rich fire & arcane wisps.
    pub fn prewarm(&mut self, seconds: f32, dt: f32) {
        let steps = (seconds / dt.max(0.01)).ceil() as usize;
        for _ in 0..steps.min(120) {
            self.step(dt);
        }
    }

    pub fn step(&mut self, dt: f32) {
        // Advance and expire existing particles.
        let mut i = 0;
        while i < self.particles.len() {
            let p = &mut self.particles[i];
            p.age += dt;
            if p.age >= p.lifetime {
                self.particles.swap_remove(i);
            } else {
                p.vel.y -= p.gravity * dt;
                p.pos += p.vel * dt;
                i += 1;
            }
        }

        // Emit new particles from active emitters.
        let mut pending = Vec::new();
        for em in &mut self.emitters {
            if !em.enabled || em.rate <= 0.0 {
                continue;
            }
            em.accum += em.rate * dt;
            while em.accum >= 1.0 {
                em.accum -= 1.0;
                pending.push((
                    em.position,
                    em.spread,
                    em.base_vel,
                    em.vel_jitter,
                    em.lifetime_min,
                    em.lifetime_max,
                    em.size_start,
                    em.size_end,
                    em.color_start,
                    em.color_end,
                    em.gravity,
                    em.additive,
                ));
            }
        }
        for (pos, spread, bvel, vj, lmin, lmax, s0, s1, c0, c1, grav, add) in pending {
            let jitter_pos = Vec3::new(
                self.rand_signed() * spread,
                self.rand_signed() * spread * 0.25,
                self.rand_signed() * spread,
            );
            let vel = bvel
                + Vec3::new(
                    self.rand_signed() * vj.x,
                    self.rand_signed() * vj.y,
                    self.rand_signed() * vj.z,
                );
            let life = lmin + (lmax - lmin) * self.rand01();
            self.spawn(Particle {
                pos: pos + jitter_pos,
                vel,
                age: 0.0,
                lifetime: life.max(0.05),
                size_start: s0,
                size_end: s1,
                color_start: c0,
                color_end: c1,
                gravity: grav,
                additive: add,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particle_pool_respects_capacity_and_expires() {
        let mut ps = ParticleSystem::new(20);
        ps.spawn_burst(Vec3::ZERO, 50, [1.0; 4], 2.0);
        assert_eq!(ps.len(), 20);
        ps.step(2.0);
        assert!(ps.is_empty());
    }
}
