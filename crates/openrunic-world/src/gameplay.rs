//! Minimal interactive ARPG loop (clearly separated from the core engine substrate so full
//! gameplay systems — skills, loot, quests, AI trees — can be built out incrementally).

use std::f32::consts::PI;

use openrunic_formats::math::Vec3;

use crate::entity::{EntityKind, EntityState, Faction, PetState};
use crate::{GameWorld, Projectile};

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
    Loot {
        id: u64,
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
        if let Some((_, prompt, id)) = self
            .ground_loot
            .iter()
            .filter_map(|gl| {
                let d = pp.distance(gl.pos);
                (d <= 2.4).then_some((d, format!("Take: {}", gl.label), gl.id))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
        {
            return Some((prompt, InteractTarget::Loot { id }));
        }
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
            if e.id == p.id || e.kind != EntityKind::Npc || !e.can_talk || e.hidden || !e.is_alive()
            {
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
    PickupLoot {
        id: u64,
    },
    WarpEntered {
        name: String,
        target_layout: String,
    },
    PotionUsed {
        is_hp: bool,
    },
    PlayerDied,
    PetReturned,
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
                    InteractTarget::Loot { id } => {
                        events.push(SimEvent::PickupLoot { id });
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
            if p.knockback_vel.length_sq() > 0.04 {
                p.transform.position = world.collision.move_and_slide(
                    p.transform.position,
                    [p.knockback_vel.x * dt, p.knockback_vel.z * dt],
                    p.radius,
                );
                let damp = (-9.5 * dt).exp();
                p.knockback_vel *= damp;
            } else {
                p.knockback_vel = Vec3::ZERO;
            }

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
                    p.attack_cooldown = if p.weapon_style.is_ranged() {
                        0.40
                    } else {
                        0.46
                    };
                    p.attack_hit_applied = false;
                    world.move_target = None;
                    world.move_path.clear();
                    let req_clip = p.weapon_style.attack_clip();
                    let chosen_clip = p
                        .skeleton_key
                        .as_ref()
                        .and_then(|k| world.skeletons.get(k))
                        .and_then(|sk| sk.find_animation(req_clip).map(|_| req_clip))
                        .unwrap_or("Attack");
                    p.anim.play(chosen_clip, false, 0.08);
                    events.push(SimEvent::AttackSwing { attacker: pid });
                }

                match p.state {
                    EntityState::Attack => {
                        p.attack_timer -= dt;
                        p.velocity = Vec3::ZERO;
                        let hit_rem = (0.42 - p.attack_hit_time.clamp(0.06, 0.34)).max(0.05);
                        if !p.attack_hit_applied && p.attack_timer <= hit_rem {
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
            let style = world.player().map(|p| p.weapon_style).unwrap_or_default();
            if style.is_ranged() {
                let is_cannon = style == crate::entity::WeaponAnimStyle::Cannon;
                world.spawn_projectile(Projectile {
                    id: 0,
                    owner: attacker,
                    faction: Faction::Player,
                    pos: origin + Vec3::new(0.0, 1.05, 0.0) + fwd * 0.65,
                    vel: fwd * if is_cannon { 14.0 } else { 18.0 },
                    radius: if is_cannon { 0.45 } else { 0.32 },
                    damage: dmg,
                    knockback: if is_cannon { 6.5 } else { 3.0 },
                    lifetime: 1.15,
                    piercing: false,
                    aoe_radius: if is_cannon { 2.2 } else { 0.0 },
                    color: style.projectile_color(),
                    hit_ids: Vec::new(),
                });
            } else {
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
                if let PetState::ReturningToTown { ref mut remaining } = pet.pet_state {
                    pet.hidden = true;
                    *remaining -= dt;
                    if *remaining <= 0.0 {
                        pet.pet_state = PetState::Follow;
                        pet.hidden = false;
                        let gy = world.collision.sample_ground_y_near(
                            ppos.x + 1.4,
                            ppos.z - 1.2,
                            ppos.y,
                        );
                        pet.transform.position = Vec3::new(ppos.x + 1.4, gy, ppos.z - 1.2);
                        events.push(SimEvent::PetReturned);
                    }
                } else if pet.is_alive() {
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
        if world.entities[i].kind != EntityKind::Monster
            || !world.entities[i].is_alive()
            || world.entities[i].hidden
        {
            continue;
        }
        let e = &mut world.entities[i];
        if e.knockback_vel.length_sq() > 0.04 {
            e.transform.position = world.collision.move_and_slide(
                e.transform.position,
                [e.knockback_vel.x * dt, e.knockback_vel.z * dt],
                e.radius,
            );
            e.knockback_vel *= (-9.5 * dt).exp();
        } else {
            e.knockback_vel = Vec3::ZERO;
        }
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
                let mut dir = to / dist;
                let spd = if chase {
                    e.move_speed
                } else {
                    e.move_speed * 0.45
                };
                if e.ai_stuck_timer > 0.0 {
                    e.ai_stuck_timer = (e.ai_stuck_timer - dt).max(0.0);
                    let perp = Vec3::new(-dir.z * e.ai_strafe_sign, 0.0, dir.x * e.ai_strafe_sign);
                    dir = (dir * 0.35 + perp * 0.94).normalize_or(dir);
                }
                let prev_p = e.transform.position;
                e.transform.position = world.collision.move_and_slide(
                    e.transform.position,
                    [dir.x * spd * dt, dir.z * spd * dt],
                    e.radius,
                );
                if chase
                    && dt > 1e-4
                    && e.transform.position.distance(prev_p) < spd * dt * 0.18
                    && e.ai_stuck_timer <= 0.0
                {
                    e.ai_stuck_timer = 0.55;
                    e.ai_strafe_sign = -e.ai_strafe_sign;
                }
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

    step_projectiles(world, dt, &mut events);

    events
}

fn step_projectiles(world: &mut GameWorld, dt: f32, events: &mut Vec<SimEvent>) {
    if world.projectiles.is_empty() {
        return;
    }
    let mut projectiles = std::mem::take(&mut world.projectiles);
    let mut keep = Vec::with_capacity(projectiles.len());
    for mut pr in projectiles.drain(..) {
        pr.lifetime -= dt;
        if pr.lifetime <= 0.0 {
            continue;
        }
        pr.pos += pr.vel * dt;
        world.particles.spawn_burst(pr.pos, 1, pr.color, 0.8);
        if world
            .collision
            .is_point_blocked(pr.pos.x, pr.pos.y, pr.pos.z)
        {
            world.particles.spawn_burst(pr.pos, 8, pr.color, 3.6);
            if pr.aoe_radius > 0.1 {
                apply_aoe_damage(
                    world,
                    pr.owner,
                    pr.faction,
                    pr.pos,
                    pr.aoe_radius,
                    pr.damage,
                    pr.knockback,
                    events,
                );
            }
            continue;
        }
        let mut hit_any = false;
        let mut hit_targets = Vec::new();
        for e in &world.entities {
            if e.id == pr.owner
                || !e.is_alive()
                || e.hidden
                || e.invulnerable
                || e.faction == pr.faction
                || e.faction == Faction::Neutral
                || pr.hit_ids.contains(&e.id)
            {
                continue;
            }
            let dx = e.transform.position.x - pr.pos.x;
            let dz = e.transform.position.z - pr.pos.z;
            let r = pr.radius + e.radius;
            if dx * dx + dz * dz <= r * r {
                hit_targets.push(e.id);
                hit_any = true;
                if !pr.piercing {
                    break;
                }
            }
        }
        if hit_any {
            if pr.aoe_radius > 0.1 {
                apply_aoe_damage(
                    world,
                    pr.owner,
                    pr.faction,
                    pr.pos,
                    pr.aoe_radius,
                    pr.damage,
                    pr.knockback,
                    events,
                );
                world.particles.spawn_burst(pr.pos, 14, pr.color, 4.8);
                if !pr.piercing {
                    continue;
                }
            } else {
                let dir = Vec3::new(pr.vel.x, 0.0, pr.vel.z).normalize_or(Vec3::Z);
                for tid in hit_targets {
                    pr.hit_ids.push(tid);
                    apply_direct_damage(
                        world,
                        pr.owner,
                        tid,
                        pr.damage,
                        dir * pr.knockback,
                        false,
                        events,
                    );
                }
                world.particles.spawn_burst(pr.pos, 10, pr.color, 3.8);
                if !pr.piercing {
                    continue;
                }
            }
        }
        keep.push(pr);
    }
    world.projectiles = keep;
}

#[allow(clippy::too_many_arguments)]
pub fn apply_aoe_damage(
    world: &mut GameWorld,
    attacker: u32,
    attacker_faction: Faction,
    center: Vec3,
    radius: f32,
    damage: f32,
    knockback: f32,
    events: &mut Vec<SimEvent>,
) {
    let targets: Vec<(u32, Vec3)> = world
        .entities
        .iter()
        .filter(|e| {
            e.id != attacker
                && e.is_alive()
                && !e.hidden
                && !e.invulnerable
                && e.faction != attacker_faction
                && e.faction != Faction::Neutral
        })
        .filter_map(|e| {
            let to = Vec3::new(
                e.transform.position.x - center.x,
                0.0,
                e.transform.position.z - center.z,
            );
            if to.length() <= radius + e.radius {
                Some((e.id, to.normalize_or(Vec3::Z) * knockback))
            } else {
                None
            }
        })
        .collect();
    for (tid, kb) in targets {
        apply_direct_damage(world, attacker, tid, damage, kb, false, events);
    }
}

pub fn apply_direct_damage(
    world: &mut GameWorld,
    attacker: u32,
    target: u32,
    damage: f32,
    knockback_vel: Vec3,
    is_crit: bool,
    events: &mut Vec<SimEvent>,
) {
    let Some(idx) = world.entities.iter().position(|e| e.id == target) else {
        return;
    };
    if !world.entities[idx].is_alive() || world.entities[idx].invulnerable {
        return;
    }
    let mut final_dmg = damage.max(1.0);
    let mut rolled_crit = is_crit;
    if !is_crit && world.player_id == Some(attacker) && world.derived.crit_chance > 0.0 {
        let roll = ((world.time.to_bits() ^ target.wrapping_mul(2654435761)) % 100) as f32;
        if roll < world.derived.crit_chance {
            rolled_crit = true;
            final_dmg *= world.derived.crit_mult.max(1.5);
        }
    }
    if world.entities[idx].kind == EntityKind::Player && world.derived.armor > 0.0 {
        let mit = (world.derived.armor / (world.derived.armor + 100.0)).clamp(0.0, 0.72);
        final_dmg = (final_dmg * (1.0 - mit)).max(1.0);
    }
    let e = &mut world.entities[idx];
    e.hp = (e.hp - final_dmg).max(0.0);
    e.hit_flash = 1.0;
    if e.move_speed > 0.01 {
        e.knockback_vel = knockback_vel;
    }
    let pos = e.transform.position;
    let is_player = e.kind == EntityKind::Player;
    let died = e.hp <= 0.0;
    let name = e.name.clone();
    let guid = e.layout_guid;
    if died {
        e.state = EntityState::Dead;
        e.anim.play("Die", false, 0.15);
    } else if e.state != EntityState::Attack {
        e.state = EntityState::Hit;
        e.state_timer = 0.20;
        let has_hit = e
            .skeleton_key
            .as_ref()
            .and_then(|k| world.skeletons.get(k))
            .is_some_and(|sk| sk.find_animation("Hit").is_some());
        if has_hit {
            e.anim.play("Hit", false, 0.06);
        }
    }
    let col = if is_player {
        [1.0, 0.28, 0.26, 1.0]
    } else if rolled_crit {
        [1.0, 0.62, 0.16, 1.0]
    } else {
        [1.0, 0.92, 0.38, 1.0]
    };
    let label = if rolled_crit {
        format!("-{:.0}!", final_dmg.round())
    } else {
        format!("-{:.0}", final_dmg.round())
    };
    world.push_floating_text(pos + Vec3::new(0.0, 1.85, 0.0), label, col);
    events.push(SimEvent::EntityHit {
        attacker,
        target,
        damage: final_dmg,
    });
    if died {
        if is_player {
            events.push(SimEvent::PlayerDied);
        } else {
            events.push(SimEvent::EntityDied {
                entity: target,
                name,
            });
            if guid != 0 {
                world.logic.emit_event(guid, "Monster Killed");
                let any_left = world
                    .entities
                    .iter()
                    .any(|o| o.layout_guid == guid && o.is_alive());
                if !any_left {
                    world.logic.emit_event(guid, "All Monsters Dead");
                }
            }
        }
    }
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
            || e.hidden
            || e.invulnerable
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
                let mut dmg_out = damage.max(1.0);
                let mut crit = false;
                if world.player_id == Some(attacker) && world.derived.crit_chance > 0.0 {
                    let r = ((world.time.to_bits() ^ e.id.wrapping_mul(2654435761)) % 100) as f32;
                    if r < world.derived.crit_chance {
                        crit = true;
                        dmg_out *= world.derived.crit_mult.max(1.5);
                    }
                }
                if e.kind == EntityKind::Player && world.derived.armor > 0.0 {
                    let mit =
                        (world.derived.armor / (world.derived.armor + 100.0)).clamp(0.0, 0.72);
                    dmg_out = (dmg_out * (1.0 - mit)).max(1.0);
                }
                e.hp = (e.hp - dmg_out).max(0.0);
                e.hit_flash = 1.0;
                if e.move_speed > 0.01 {
                    let push_dir = if dist > 1e-4 { to / dist } else { fwd };
                    e.knockback_vel = push_dir * 4.5;
                }
                hit_positions.push(e.transform.position + Vec3::new(0.0, 0.9, 0.0));
                let col = if e.faction == Faction::Player {
                    [1.0, 0.30, 0.28, 1.0]
                } else if crit {
                    [1.0, 0.62, 0.16, 1.0]
                } else {
                    [1.0, 0.92, 0.38, 1.0]
                };
                floaters.push((
                    e.transform.position + Vec3::new(0.0, 1.85, 0.0),
                    if crit {
                        format!("-{:.0}!", dmg_out.round())
                    } else {
                        format!("-{:.0}", dmg_out.round())
                    },
                    col,
                ));
                events.push(SimEvent::EntityHit {
                    attacker,
                    target: e.id,
                    damage: dmg_out,
                });
                if e.hp <= 0.0 {
                    e.state = EntityState::Dead;
                    e.anim.play("Die", false, 0.15);
                    if e.kind == EntityKind::Player {
                        events.push(SimEvent::PlayerDied);
                    } else {
                        events.push(SimEvent::EntityDied {
                            entity: e.id,
                            name: e.name.clone(),
                        });
                    }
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

    #[test]
    fn ranged_projectile_hits_and_applies_knockback() {
        let mut world = GameWorld::new();
        let mut hero = Entity::new("Ranger", EntityKind::Player, Faction::Player, Vec3::ZERO);
        hero.facing_yaw = 0.0;
        hero.weapon_style = crate::entity::WeaponAnimStyle::Pistol;
        hero.damage = 25.0;
        world.spawn_entity(hero);

        let mut foe = Entity::new(
            "Target",
            EntityKind::Monster,
            Faction::Hostile,
            Vec3::new(0.0, 0.0, 5.0),
        );
        foe.hp = 100.0;
        foe.max_hp = 100.0;
        let foe_id = world.spawn_entity(foe);

        let mut z_at_hit = None;
        for i in 0..45 {
            let evs = world.step(
                1.0 / 60.0,
                &SimInput {
                    attack_pressed: i == 0,
                    ..Default::default()
                },
            );
            if z_at_hit.is_none()
                && evs
                    .iter()
                    .any(|e| matches!(e, SimEvent::EntityHit { target, .. } if *target == foe_id))
            {
                z_at_hit = world
                    .entities
                    .iter()
                    .find(|e| e.id == foe_id)
                    .map(|e| e.transform.position.z);
            }
            if let Some(zh) = z_at_hit {
                let cur_z = world
                    .entities
                    .iter()
                    .find(|e| e.id == foe_id)
                    .unwrap()
                    .transform
                    .position
                    .z;
                if cur_z > zh + 0.05 {
                    break;
                }
            }
        }
        let zh = z_at_hit.expect("projectile should have hit foe");
        let f = world.entities.iter().find(|e| e.id == foe_id).unwrap();
        assert!(f.hp < 100.0, "projectile should have damaged foe");
        assert!(
            f.transform.position.z > zh + 0.05,
            "knockback should push foe back ({zh:.3} -> {:.3})",
            f.transform.position.z
        );
    }
}
