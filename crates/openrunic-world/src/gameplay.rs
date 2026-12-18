//! Minimal interactive ARPG loop (clearly separated from the core engine substrate so full
//! gameplay systems — skills, loot, quests, AI trees — can be built out incrementally).

use std::f32::consts::PI;

use openrunic_formats::math::Vec3;

use crate::entity::{EntityKind, EntityState, Faction};
use crate::GameWorld;

#[derive(Clone, Debug, Default)]
pub struct SimInput {
    /// Camera-relative horizontal movement vector `(right, forward)` in `[-1, 1]`.
    pub move_axis: [f32; 2],
    /// Optional free-cam vertical input (`-1` down, `+1` up).
    pub fly_y: f32,
    /// Optional world-space click-to-move destination.
    pub click_ground: Option<Vec3>,
    /// Trigger basic melee attack.
    pub attack_pressed: bool,
    /// Trigger context interact (`A` on gamepad / `F` or `E` on keyboard) when near an NPC/prop.
    pub interact_pressed: bool,
    /// Drink a health potion (`L2` / `1`).
    pub use_hp_potion: bool,
    /// Drink a mana potion (`R2` / `2`).
    pub use_mp_potion: bool,
    /// Camera zoom delta (`+` zoom in, `-` zoom out).
    pub zoom_delta: f32,
    /// Camera orbit deltas `(yaw_rad, pitch_rad)` when dragging or in free-cam.
    pub orbit_delta: [f32; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InteractTarget {
    Npc {
        entity: u32,
        name: String,
    },
    Prop {
        id: u64,
        label: String,
        action: String,
        target: String,
    },
}

impl GameWorld {
    /// Return the closest interactable prop/portal or friendly NPC within interaction range, plus
    /// a short UI prompt string (e.g. `Enter: Crows Pass`, `Open: Weapon Rack`, `Talk: Commander`).
    pub fn nearest_interact_prompt(&self) -> Option<(String, InteractTarget)> {
        let p = self.player()?;
        if !p.is_alive() {
            return None;
        }
        let pp = p.transform.position;
        let mut best_prop: Option<(f32, String, InteractTarget)> = None;
        for it in &self.scene.interactables {
            if it.used {
                continue;
            }
            let d = pp.distance(it.position);
            if d <= it.radius.max(2.6) && best_prop.as_ref().is_none_or(|b| d < b.0) {
                let clean_label = it.label.replace('\n', " ");
                let title = if clean_label.trim().is_empty() {
                    if it.target.is_empty() {
                        it.action.clone()
                    } else {
                        it.target.clone()
                    }
                } else {
                    clean_label
                };
                let verb = if it.action.eq_ignore_ascii_case("LeaveArea") {
                    "Enter"
                } else {
                    "Open"
                };
                best_prop = Some((
                    d,
                    format!("{verb}: {title}"),
                    InteractTarget::Prop {
                        id: it.id,
                        label: title,
                        action: it.action.clone(),
                        target: it.target.clone(),
                    },
                ));
            }
        }
        if let Some((_, prompt, tgt)) = best_prop {
            return Some((prompt, tgt));
        }
        let mut best_npc: Option<(f32, String, InteractTarget)> = None;
        for e in &self.entities {
            if e.id == p.id || e.kind != EntityKind::Npc || !e.can_talk || !e.is_alive() {
                continue;
            }
            let d = pp.distance(e.transform.position);
            if d <= 2.9 && best_npc.as_ref().is_none_or(|b| d < b.0) {
                let name = if e.name.trim().is_empty() {
                    "Villager".to_string()
                } else {
                    e.name.clone()
                };
                best_npc = Some((
                    d,
                    format!("Talk: {name}"),
                    InteractTarget::Npc { entity: e.id, name },
                ));
            }
        }
        best_npc.map(|(_, prompt, tgt)| (prompt, tgt))
    }
}

#[derive(Clone, Debug)]
pub enum SimEvent {
    AttackSwing {
        attacker: u32,
    },
    EntityHit {
        attacker: u32,
        target: u32,
        damage: f32,
    },
    EntityDied {
        entity: u32,
        name: String,
    },
    InteractNpc {
        entity: u32,
        name: String,
    },
    InteractProp {
        id: u64,
        label: String,
        action: String,
        target: String,
    },
    WarpEntered {
        name: String,
        target_layout: String,
    },
    PotionUsed {
        is_hp: bool,
    },
}

pub fn step_gameplay(world: &mut GameWorld, dt: f32, input: &SimInput) -> Vec<SimEvent> {
    let mut events = Vec::new();
    if world.warp_cooldown > 0.0 {
        world.warp_cooldown = (world.warp_cooldown - dt).max(0.0);
    }

    if input.zoom_delta.abs() > 1e-5 {
        world.camera.zoom(input.zoom_delta);
    }
    if input.orbit_delta[0].abs() > 1e-5 || input.orbit_delta[1].abs() > 1e-5 {
        world
            .camera
            .orbit(input.orbit_delta[0], input.orbit_delta[1]);
    }
    if world.camera.turntable_speed.abs() > 1e-5 {
        world.camera.yaw += world.camera.turntable_speed * dt;
    }

    let (fwd_xz, right_xz) = world.camera.move_basis_xz();

    if world.showcase_mode {
        return events;
    }

    if world.camera.free_cam {
        let speed = 10.0;
        let delta =
            right_xz * input.move_axis[0] + fwd_xz * input.move_axis[1] + Vec3::Y * input.fly_y;
        world.camera.target += delta * (speed * dt);
    } else if let Some(pid) = world.player_id {
        if input.interact_pressed {
            if let Some((_, target)) = world.nearest_interact_prompt() {
                match target {
                    InteractTarget::Npc { entity, name } => {
                        events.push(SimEvent::InteractNpc { entity, name });
                    }
                    InteractTarget::Prop {
                        id,
                        label,
                        action,
                        target,
                    } => {
                        events.push(SimEvent::InteractProp {
                            id,
                            label,
                            action,
                            target,
                        });
                    }
                }
            }
        }
        if let Some(click) = input.click_ground {
            world.move_target = Some(click);
            if let Some(p) = world.entities.iter().find(|e| e.id == pid) {
                let dist = p.transform.position.distance(click);
                if world.collision.has_height_grid() && dist > 2.0 {
                    world.move_path =
                        world
                            .collision
                            .find_path(p.transform.position, click, p.radius, 384);
                } else {
                    world.move_path.clear();
                }
            }
        }
        let stick = Vec3::new(input.move_axis[0], 0.0, input.move_axis[1]);
        if stick.length() > 0.12 {
            world.move_target = None;
            world.move_path.clear();
        }

        let mut pending_attack: Option<(u32, Vec3, Vec3, f32, f32)> = None;
        let mut player_pos = Vec3::ZERO;

        if let Some(p) = world.entities.iter_mut().find(|e| e.id == pid) {
            p.attack_cooldown = (p.attack_cooldown - dt).max(0.0);
            p.mp = (p.mp + dt * 4.0).min(p.max_mp);

            if p.is_alive() {
                if input.use_hp_potion && world.profile.potions_hp > 0 && p.hp < p.max_hp - 0.5 {
                    world.profile.potions_hp -= 1;
                    let heal = (p.max_hp * 0.45).max(35.0);
                    p.hp = (p.hp + heal).min(p.max_hp);
                    events.push(SimEvent::PotionUsed { is_hp: true });
                }
                if input.use_mp_potion && world.profile.potions_mp > 0 && p.mp < p.max_mp - 0.5 {
                    world.profile.potions_mp -= 1;
                    let restore = (p.max_mp * 0.55).max(30.0);
                    p.mp = (p.mp + restore).min(p.max_mp);
                    events.push(SimEvent::PotionUsed { is_hp: false });
                }
                if input.attack_pressed
                    && p.attack_cooldown <= 0.0
                    && p.state != EntityState::Attack
                {
                    p.state = EntityState::Attack;
                    p.attack_timer = 0.42;
                    p.attack_cooldown = 0.48;
                    p.attack_hit_applied = false;
                    world.move_target = None;
                    world.move_path.clear();
                    p.anim.play("Attack", false, 0.08);
                    events.push(SimEvent::AttackSwing { attacker: pid });
                }

                match p.state {
                    EntityState::Attack => {
                        p.attack_timer -= dt;
                        p.velocity = Vec3::ZERO;
                        if !p.attack_hit_applied && p.attack_timer <= 0.24 {
                            p.attack_hit_applied = true;
                            pending_attack = Some((
                                pid,
                                p.transform.position,
                                p.forward_xz(),
                                p.attack_range,
                                p.damage,
                            ));
                        }
                        if p.attack_timer <= 0.0 {
                            p.state = EntityState::Idle;
                            p.anim.play("Idle", true, 0.12);
                        }
                    }
                    EntityState::Hit => {
                        p.state_timer -= dt;
                        if p.state_timer <= 0.0 {
                            p.state = EntityState::Idle;
                            p.anim.play("Idle", true, 0.12);
                        }
                    }
                    _ => {
                        let mut wish = right_xz * input.move_axis[0] + fwd_xz * input.move_axis[1];
                        if wish.length() > 1.0 {
                            wish = wish.normalize_or_zero();
                        }
                        if wish.length() <= 0.1 {
                            if !world.move_path.is_empty() {
                                while let Some(&wp) = world.move_path.first() {
                                    let to = Vec3::new(
                                        wp.x - p.transform.position.x,
                                        0.0,
                                        wp.z - p.transform.position.z,
                                    );
                                    if to.length() < 0.42 {
                                        world.move_path.remove(0);
                                    } else {
                                        wish = to.normalize_or_zero();
                                        break;
                                    }
                                }
                                if world.move_path.is_empty() {
                                    world.move_target = None;
                                }
                            } else if let Some(goal) = world.move_target {
                                let to = Vec3::new(
                                    goal.x - p.transform.position.x,
                                    0.0,
                                    goal.z - p.transform.position.z,
                                );
                                if to.length() < 0.28 {
                                    world.move_target = None;
                                } else {
                                    wish = to.normalize_or_zero();
                                }
                            }
                        }
                        if wish.length() > 0.08 {
                            let step = [wish.x * p.move_speed * dt, wish.z * p.move_speed * dt];
                            p.transform.position = world.collision.move_and_slide(
                                p.transform.position,
                                step,
                                p.radius,
                            );
                            p.velocity = wish * p.move_speed;
                            let target_yaw = wish.x.atan2(wish.z);
                            p.facing_yaw =
                                lerp_angle(p.facing_yaw, target_yaw, (dt * 14.0).min(1.0));
                            p.sync_rotation_from_yaw();
                            p.state = EntityState::Move;
                            p.anim.play("Run", true, 0.12);
                        } else {
                            p.velocity = Vec3::ZERO;
                            p.state = EntityState::Idle;
                            p.anim.play("Idle", true, 0.14);
                        }
                    }
                }
            }
            player_pos = p.transform.position;
        }

        if let Some((attacker, origin, fwd, range, dmg)) = pending_attack {
            apply_melee_arc(
                world,
                attacker,
                Faction::Player,
                origin,
                fwd,
                range,
                dmg,
                &mut events,
            );
        }

        world
            .camera
            .follow(player_pos + Vec3::new(0.0, 0.9, 0.0), dt);

        // Note: `.LAYOUT` `0x29` Warp nodes are logic-driven (not passive walk-in bubbles; e.g.
        // `act1_town` places an `EchoPass` warp node right beside `PlayerStart`), so zone exits are
        // triggered via explicit `InteractProp` (`[A / F] Enter: ...`) rather than auto-warping.
    }

    // Pet companion AI: stay near the player and engage nearby hostile monsters.
    let pet_owner = world
        .player()
        .filter(|p| p.is_alive())
        .map(|p| (p.id, p.transform.position));
    if let Some(pet_id) = world.pet_id {
        if let Some((_, ppos)) = pet_owner {
            let nearest_foe = world
                .entities
                .iter()
                .filter(|e| e.kind == EntityKind::Monster && e.is_alive() && e.damage > 0.0)
                .map(|e| (e.transform.position.distance(ppos), e.transform.position))
                .filter(|(d, _)| *d < 6.8)
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, pos)| pos);
            let mut pet_attack: Option<(u32, Vec3, Vec3, f32, f32)> = None;
            if let Some(pet) = world.entities.iter_mut().find(|e| e.id == pet_id) {
                pet.attack_cooldown = (pet.attack_cooldown - dt).max(0.0);
                pet.hp = (pet.hp + dt * 2.0).min(pet.max_hp);
                if pet.is_alive() {
                    let dist_owner = pet.transform.position.distance(ppos);
                    if dist_owner > 16.0 {
                        // Catch up smoothly if the player warped or outran the pet.
                        let gy = world.collision.sample_ground_y_near(
                            ppos.x + 1.4,
                            ppos.z - 1.2,
                            ppos.y,
                        );
                        pet.transform.position = Vec3::new(ppos.x + 1.4, gy, ppos.z - 1.2);
                    } else if let Some(fpos) = nearest_foe {
                        let df = pet.transform.position.distance(fpos);
                        if df < 1.55 && pet.attack_cooldown <= 0.0 {
                            let to = fpos - pet.transform.position;
                            pet.facing_yaw = to.x.atan2(to.z);
                            pet.sync_rotation_from_yaw();
                            pet.attack_cooldown = 1.1;
                            pet.anim.play("Attack", false, 0.08);
                            pet_attack = Some((
                                pet.id,
                                pet.transform.position,
                                pet.forward_xz(),
                                1.8,
                                pet.damage,
                            ));
                        } else if df >= 1.3 {
                            let dir = Vec3::new(
                                fpos.x - pet.transform.position.x,
                                0.0,
                                fpos.z - pet.transform.position.z,
                            )
                            .normalize_or_zero();
                            pet.transform.position = world.collision.move_and_slide(
                                pet.transform.position,
                                [dir.x * pet.move_speed * dt, dir.z * pet.move_speed * dt],
                                pet.radius,
                            );
                            pet.facing_yaw = lerp_angle(
                                pet.facing_yaw,
                                dir.x.atan2(dir.z),
                                (dt * 10.0).min(1.0),
                            );
                            pet.sync_rotation_from_yaw();
                            pet.anim.play("Run", true, 0.12);
                        }
                    } else if dist_owner > 2.6 {
                        let follow_goal = ppos + Vec3::new(-1.8, 0.0, -1.6);
                        let dir = Vec3::new(
                            follow_goal.x - pet.transform.position.x,
                            0.0,
                            follow_goal.z - pet.transform.position.z,
                        )
                        .normalize_or_zero();
                        let spd = if dist_owner > 5.0 {
                            pet.move_speed * 1.15
                        } else {
                            pet.move_speed * 0.85
                        };
                        pet.transform.position = world.collision.move_and_slide(
                            pet.transform.position,
                            [dir.x * spd * dt, dir.z * spd * dt],
                            pet.radius,
                        );
                        pet.facing_yaw =
                            lerp_angle(pet.facing_yaw, dir.x.atan2(dir.z), (dt * 9.0).min(1.0));
                        pet.sync_rotation_from_yaw();
                        pet.anim.play("Run", true, 0.12);
                    } else {
                        pet.anim.play("Idle", true, 0.16);
                    }
                }
            }
            if let Some((aid, origin, fwd, range, dmg)) = pet_attack {
                apply_melee_arc(
                    world,
                    aid,
                    Faction::Player,
                    origin,
                    fwd,
                    range,
                    dmg,
                    &mut events,
                );
            }
        }
    }

    // Simple monster aggro / wander / melee stub.
    let player_info = world
        .player()
        .filter(|p| p.is_alive())
        .map(|p| (p.id, p.transform.position));
    let mut monster_attacks = Vec::new();
    let entity_count = world.entities.len();
    for i in 0..entity_count {
        if world.entities[i].kind != EntityKind::Monster || !world.entities[i].is_alive() {
            continue;
        }
        let e = &mut world.entities[i];
        if e.move_speed <= 0.01 && e.damage <= 0.01 {
            // Stationary training dummy: never chases or attacks.
            continue;
        }
        e.attack_cooldown = (e.attack_cooldown - dt).max(0.0);
        e.ai_phase += dt;

        if e.state == EntityState::Hit {
            e.state_timer -= dt;
            if e.state_timer <= 0.0 {
                e.state = EntityState::Idle;
                e.anim.play("Idle", true, 0.12);
            }
            continue;
        }
        if e.state == EntityState::Attack {
            e.attack_timer -= dt;
            if !e.attack_hit_applied && e.attack_timer <= 0.28 {
                e.attack_hit_applied = true;
                monster_attacks.push((
                    e.id,
                    e.transform.position,
                    e.forward_xz(),
                    e.attack_range,
                    e.damage,
                ));
            }
            if e.attack_timer <= 0.0 {
                e.state = EntityState::Idle;
                e.anim.play("Idle", true, 0.14);
            }
            continue;
        }

        let mut goal: Option<Vec3> = None;
        let mut chase = false;
        e.ai_repath_timer = (e.ai_repath_timer - dt).max(0.0);
        if let Some((_, ppos)) = player_info {
            let d = e.transform.position.distance(ppos);
            if d < 1.65 && e.attack_cooldown <= 0.0 {
                let to = ppos - e.transform.position;
                e.facing_yaw = to.x.atan2(to.z);
                e.sync_rotation_from_yaw();
                e.state = EntityState::Attack;
                e.attack_timer = 0.6;
                e.attack_cooldown = 1.4;
                e.attack_hit_applied = false;
                e.anim.play("Attack", false, 0.1);
                continue;
            } else if d < 7.5 {
                chase = true;
                if world.collision.has_height_grid() && d > 2.2 && e.ai_repath_timer <= 0.0 {
                    e.ai_repath_timer = 0.40;
                    e.ai_path =
                        world
                            .collision
                            .find_path(e.transform.position, ppos, e.radius, 192);
                }
                while let Some(&wp) = e.ai_path.first() {
                    let dd = ((wp.x - e.transform.position.x).powi(2)
                        + (wp.z - e.transform.position.z).powi(2))
                    .sqrt();
                    if dd < 0.45 {
                        e.ai_path.remove(0);
                    } else {
                        break;
                    }
                }
                goal = e.ai_path.first().copied().or(Some(ppos));
            } else {
                e.ai_path.clear();
            }
        }
        if goal.is_none() {
            let angle = e.ai_phase * 0.55;
            goal = Some(e.ai_home + Vec3::new(angle.cos() * 1.6, 0.0, angle.sin() * 1.6));
        }
        if let Some(g) = goal {
            let to = Vec3::new(
                g.x - e.transform.position.x,
                0.0,
                g.z - e.transform.position.z,
            );
            let dist = to.length();
            if dist > 0.35 {
                let dir = to / dist;
                let spd = if chase {
                    e.move_speed
                } else {
                    e.move_speed * 0.45
                };
                e.transform.position = world.collision.move_and_slide(
                    e.transform.position,
                    [dir.x * spd * dt, dir.z * spd * dt],
                    e.radius,
                );
                e.facing_yaw = lerp_angle(e.facing_yaw, dir.x.atan2(dir.z), (dt * 8.0).min(1.0));
                e.sync_rotation_from_yaw();
                e.state = EntityState::Move;
                e.anim.play("Walk", true, 0.15);
            } else {
                e.state = EntityState::Idle;
                e.anim.play("Idle", true, 0.15);
            }
        }
    }

    for (aid, origin, fwd, range, dmg) in monster_attacks {
        apply_melee_arc(
            world,
            aid,
            Faction::Hostile,
            origin,
            fwd,
            range,
            dmg,
            &mut events,
        );
    }

    events
}

#[allow(clippy::too_many_arguments)]
fn apply_melee_arc(
    world: &mut GameWorld,
    attacker: u32,
    attacker_faction: Faction,
    origin: Vec3,
    fwd: Vec3,
    range: f32,
    damage: f32,
    events: &mut Vec<SimEvent>,
) {
    let mut hit_positions = Vec::new();
    let mut floaters: Vec<(Vec3, String, [f32; 4])> = Vec::new();
    for e in &mut world.entities {
        if e.id == attacker
            || !e.is_alive()
            || e.faction == attacker_faction
            || e.faction == Faction::Neutral
        {
            continue;
        }
        let to = Vec3::new(
            e.transform.position.x - origin.x,
            0.0,
            e.transform.position.z - origin.z,
        );
        let dist = to.length();
        if dist <= range + e.radius {
            let dot = if dist > 1e-4 {
                (to / dist).dot(fwd)
            } else {
                1.0
            };
            if dot >= 0.25 {
                e.hp = (e.hp - damage).max(0.0);
                e.hit_flash = 1.0;
                hit_positions.push(e.transform.position + Vec3::new(0.0, 0.9, 0.0));
                let col = if e.faction == Faction::Player {
                    [1.0, 0.30, 0.28, 1.0]
                } else {
                    [1.0, 0.92, 0.38, 1.0]
                };
                floaters.push((
                    e.transform.position + Vec3::new(0.0, 1.85, 0.0),
                    format!("-{:.0}", damage.round()),
                    col,
                ));
                events.push(SimEvent::EntityHit {
                    attacker,
                    target: e.id,
                    damage,
                });
                if e.hp <= 0.0 {
                    e.state = EntityState::Dead;
                    e.anim.play("Dead", false, 0.15);
                    events.push(SimEvent::EntityDied {
                        entity: e.id,
                        name: e.name.clone(),
                    });
                } else if e.state != EntityState::Attack {
                    e.state = EntityState::Hit;
                    e.state_timer = 0.22;
                }
            }
        }
    }
    for (fp, txt, col) in floaters {
        world.push_floating_text(fp, txt, col);
    }
    for hp in hit_positions {
        world
            .particles
            .spawn_burst(hp, 14, [1.0, 0.78, 0.25, 1.0], 4.2);
    }
}

fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let mut diff = (b - a) % (2.0 * PI);
    if diff > PI {
        diff -= 2.0 * PI;
    } else if diff < -PI {
        diff += 2.0 * PI;
    }
    a + diff * t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::Entity;

    #[test]
    fn player_melee_arc_hits_and_kills_enemy() {
        let mut world = GameWorld::new();
        let mut hero = Entity::new("Hero", EntityKind::Player, Faction::Player, Vec3::ZERO);
        hero.facing_yaw = 0.0; // +Z
        hero.damage = 50.0;
        hero.attack_range = 2.0;
        world.spawn_entity(hero);

        let mut foe = Entity::new(
            "Foe",
            EntityKind::Monster,
            Faction::Hostile,
            Vec3::new(0.0, 0.0, 1.2),
        );
        foe.hp = 40.0;
        foe.max_hp = 40.0;
        let foe_id = world.spawn_entity(foe);

        let mut hit = false;
        let mut died = false;
        for i in 0..25 {
            let evs = world.step(
                1.0 / 60.0,
                &SimInput {
                    attack_pressed: i == 0,
                    ..Default::default()
                },
            );
            for e in evs {
                match e {
                    SimEvent::EntityHit { target, .. } if target == foe_id => hit = true,
                    SimEvent::EntityDied { entity, .. } if entity == foe_id => died = true,
                    _ => {}
                }
            }
        }
        assert!(hit && died);
        assert!(!world
            .entities
            .iter()
            .find(|e| e.id == foe_id)
            .unwrap()
            .is_alive());
    }
}
