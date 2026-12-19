//! Capped CPU billboard particle pool with lifetime, color/size ramps, and additive/alpha modes.

use openrunic_formats::math::Vec3;
use openrunic_formats::particle::ParticleEmitterDef;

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
    /// Optional time-to-live in seconds; timed emitters (e.g. skill VFX) expire and are removed.
    pub ttl: Option<f32>,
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
            ttl: None,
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
            ttl: None,
        }
    }

    /// Build a runtime emitter from a parsed TL2 binary particle `.LAYOUT` or OGRE `.particle` def.
    pub fn from_def(origin: Vec3, def: &ParticleEmitterDef, rate_scale: f32) -> Self {
        let dir = Vec3::from_array(def.direction).normalize_or(Vec3::Y);
        let spd = (def.velocity_min + def.velocity_max) * 0.5;
        let base_size = ((def.width + def.height) * 0.5).clamp(0.08, 3.0);
        let jitter = (def.angle_deg / 45.0).clamp(0.15, 2.0) * (spd * 0.35 + 0.25);
        Self {
            position: origin + Vec3::from_array(def.offset),
            rate: (def.rate * rate_scale).clamp(0.5, 45.0),
            accum: 0.0,
            spread: def.spread.clamp(0.04, 3.5),
            base_vel: dir * spd,
            vel_jitter: Vec3::new(
                jitter,
                (def.velocity_max - def.velocity_min) * 0.5 + 0.2,
                jitter,
            ),
            lifetime_min: def.ttl_min.clamp(0.1, 6.0),
            lifetime_max: def.ttl_max.clamp(def.ttl_min.max(0.1), 8.0),
            size_start: (base_size * def.scale_start).clamp(0.05, 3.2),
            size_end: (base_size * def.scale_end).clamp(0.01, 3.2),
            color_start: def.color_start,
            color_end: def.color_end,
            gravity: def.gravity,
            additive: def.additive,
            enabled: true,
            ttl: None,
        }
    }

    pub fn snow(position: Vec3) -> Self {
        Self {
            position,
            rate: 18.0,
            accum: 0.0,
            spread: 11.0,
            base_vel: Vec3::new(-0.6, -2.4, 0.35),
            vel_jitter: Vec3::new(0.45, 0.35, 0.45),
            lifetime_min: 2.2,
            lifetime_max: 3.6,
            size_start: 0.14,
            size_end: 0.08,
            color_start: [0.92, 0.96, 1.0, 0.65],
            color_end: [0.92, 0.96, 1.0, 0.0],
            gravity: 0.0,
            additive: false,
            enabled: true,
            ttl: None,
        }
    }

    pub fn portal(position: Vec3, color: [f32; 3]) -> Self {
        Self {
            position,
            rate: 14.0,
            accum: 0.0,
            spread: 0.9,
            base_vel: Vec3::new(0.0, 1.1, 0.0),
            vel_jitter: Vec3::new(0.4, 0.35, 0.4),
            lifetime_min: 0.7,
            lifetime_max: 1.4,
            size_start: 0.32,
            size_end: 0.04,
            color_start: [color[0], color[1], color[2], 0.9],
            color_end: [color[0] * 0.6, color[1] * 0.6, 1.0, 0.0],
            gravity: -0.2,
            additive: true,
            enabled: true,
            ttl: None,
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
        self.step_around(dt, None, f32::INFINITY);
    }

    /// Advance particles, emitting only from emitters within `max_dist` of `focus` (when set) so
    /// offscreen torches/portals do not starve the handheld particle pool.
    pub fn step_around(&mut self, dt: f32, focus: Option<Vec3>, max_dist: f32) {
        let max_d2 = max_dist * max_dist;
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

        // Emit new particles from active emitters and expire finished timed emitters
        // (using `retain` so permanent emitter indices such as `weather_emitter` never shift).
        let mut pending = Vec::new();
        let mut any_expired = false;
        for em in &mut self.emitters {
            if let Some(ref mut ttl) = em.ttl {
                *ttl -= dt;
                if *ttl <= 0.0 {
                    any_expired = true;
                }
            }
            if em.enabled && em.rate > 0.0 {
                let in_range = focus.is_none_or(|fp| em.position.distance_sq(fp) <= max_d2);
                if in_range {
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
            }
        }
        if any_expired {
            self.emitters.retain(|e| e.ttl.is_none_or(|t| t > 0.0));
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
