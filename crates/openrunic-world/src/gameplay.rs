//! Minimal interactive ARPG loop (clearly separated from the core engine substrate so full
//! gameplay systems — skills, loot, quests, AI trees — can be built out incrementally).

use std::f32::consts::PI;

use openrunic_formats::math::Vec3;

use crate::entity::{EntityKind, EntityState, Faction, PetStance, PetState};
use crate::skills::{BuffKind, MonsterTier, SkillKind};
use crate::{AoETelegraph, GameWorld, GroundHazard, Projectile};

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
    /// Optional hotbar skill slot (`0..=2`, bound to `Y` / `B` / `3` / `4` / `5`).
    pub cast_skill: Option<usize>,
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
    TownPortal,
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
        if let Some(ref tp) = self.town_portal {
            if pp.distance(tp.pos) <= 2.7 {
                return Some((
                    format!("Enter: {}", tp.label_en),
                    InteractTarget::TownPortal,
                ));
            }
        }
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
    SkillCast {
        skill_id: String,
        rank: u8,
        pos: Vec3,
        color: [f32; 4],
    },
    PlayerDied,
    PetReturned,
    /// Timed fish transformation expired and pet appearance reverted to its original mesh/skeleton.
    PetTransformExpired {
        pet_id: u32,
    },
    UseTownPortal,
    BossEnraged {
        boss_id: u32,
        name: String,
    },
    BossSummonAdds {
        pos: Vec3,
        count: usize,
    },
}

pub fn step_gameplay(world: &mut GameWorld, raw_dt: f32, input: &SimInput) -> Vec<SimEvent> {
    let mut events = Vec::new();
    world.camera.tick_shake(raw_dt);
    let dt = if world.hitstop_timer > 0.0 {
        world.hitstop_timer = (world.hitstop_timer - raw_dt).max(0.0);
        raw_dt * 0.14
    } else {
        raw_dt
    };
    if world.combo_reset_timer > 0.0 {
        world.combo_reset_timer = (world.combo_reset_timer - dt).max(0.0);
        if world.combo_reset_timer <= 0.0 {
            world.combo_step = 0;
        }
    }
    if world.warp_cooldown > 0.0 {
        world.warp_cooldown = (world.warp_cooldown - dt).max(0.0);
    }
    if !world.showcase_mode {
        world.skills.tick(dt);
        if let Some((_, ref mut rem)) = world.fish_buff {
            *rem -= dt;
            if *rem <= 0.0 {
                world.fish_buff = None;
            }
        }
        for e in &mut world.entities {
            if e.armor_shred_timer > 0.0 {
                e.armor_shred_timer = (e.armor_shred_timer - dt).max(0.0);
                if e.armor_shred_timer <= 0.0 {
                    e.armor_shred_pct = 0.0;
                }
            }
        }
        step_buffs(world, dt, &mut events);
        step_telegraphs(world, dt, &mut events);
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
                    InteractTarget::TownPortal => {
                        events.push(SimEvent::UseTownPortal);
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

        let mut pending_attack: Option<(u32, Vec3, Vec3, f32, f32, u8)> = None;
        let mut player_pos = Vec3::ZERO;
        let mut player_fwd = Vec3::Z;
        let mut player_alive = false;
        let mp_regen = world.derived.mp_regen.max(4.0);
        let hp_regen = world.derived.hp_regen.max(0.0);
        let frenzied = world.skills.is_frenzied();
        let out_spd = world.effective_charge_speed_bonus();
        let active_combo = world.combo_step;

        if let Some(p) = world.entities.iter_mut().find(|e| e.id == pid) {
            p.attack_cooldown = (p.attack_cooldown - dt).max(0.0);
            if p.is_alive() {
                p.mp = (p.mp + dt * mp_regen).min(p.max_mp);
                if hp_regen > 0.0 && p.hp < p.max_hp {
                    p.hp = (p.hp + dt * hp_regen).min(p.max_hp);
                }
            }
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
                    let is_ranged = p.weapon_style.is_ranged();
                    let next_step = if is_ranged {
                        0
                    } else if world.combo_reset_timer > 0.0 {
                        (world.combo_step + 1) % 3
                    } else {
                        0
                    };
                    world.combo_step = next_step;
                    world.combo_reset_timer = 1.35;
                    p.attack_timer = if next_step == 2 { 0.44 } else { 0.38 };
                    let base_cd = if is_ranged {
                        0.40
                    } else if next_step == 2 {
                        0.50
                    } else {
                        0.39
                    };
                    p.attack_cooldown = base_cd / (1.0 + out_spd);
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
                        let hit_rem = (0.40 - p.attack_hit_time.clamp(0.06, 0.32)).max(0.05);
                        if !p.attack_hit_applied && p.attack_timer <= hit_rem {
                            p.attack_hit_applied = true;
                            pending_attack = Some((
                                pid,
                                p.transform.position,
                                p.forward_xz(),
                                p.attack_range,
                                p.damage,
                                world.combo_step.max(active_combo),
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
                            let spd_mult = (1.0
                                + p.buff_magnitude(BuffKind::Haste)
                                + out_spd
                                + if frenzied { 0.15 } else { 0.0 }
                                - p.buff_magnitude(BuffKind::Freeze))
                            .clamp(0.45, 1.85);
                            let eff_spd = p.move_speed * spd_mult;
                            let step = [wish.x * eff_spd * dt, wish.z * eff_spd * dt];
                            p.transform.position = world.collision.move_and_slide(
                                p.transform.position,
                                step,
                                p.radius,
                            );
                            p.velocity = wish * eff_spd;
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
            player_fwd = p.forward_xz();
            player_alive = p.is_alive();
        }

        if let Some(slot) = input.cast_skill {
            if player_alive {
                try_cast_player_skill(world, pid, slot, player_pos, player_fwd, &mut events);
            }
        }

        if let Some((attacker, origin, fwd, range, dmg, combo_idx)) = pending_attack {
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
                    debuff: None,
                    color: style.projectile_color(),
                    hit_ids: Vec::new(),
                    ..Default::default()
                });
            } else {
                // 3-hit melee combo cadence: Hit 1 (1.0x), Hit 2 (1.1x), Hit 3 Finisher (1.45x wide cleave).
                let is_finisher = combo_idx >= 2;
                let (mult, eff_range, min_dot, kb) = if is_finisher {
                    (1.45, range + 0.55, -0.20, 7.2)
                } else if combo_idx == 1 {
                    (1.10, range + 0.15, 0.20, 4.8)
                } else {
                    (1.0, range, 0.25, 4.4)
                };
                if is_finisher {
                    world.particles.spawn_burst(
                        origin + Vec3::new(0.0, 1.0, 0.0) + fwd * 1.1,
                        16,
                        [1.0, 0.84, 0.32, 1.0],
                        5.2,
                    );
                }
                apply_melee_arc_ex(
                    world,
                    attacker,
                    Faction::Player,
                    origin,
                    fwd,
                    eff_range,
                    dmg * mult,
                    min_dot,
                    kb,
                    is_finisher,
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

    // Pet companion AI: honor PetStance (Aggressive/Defensive/Passive), fish transforms, and auto-cast pet spells.
    let pet_owner = world
        .player()
        .filter(|p| p.is_alive())
        .map(|p| (p.id, p.transform.position, p.hp / p.max_hp.max(1.0)));
    if let Some(pet_id) = world.pet_id {
        if let Some((pid_owner, ppos, owner_hp_frac)) = pet_owner {
            let pet_stance = world
                .entities
                .iter()
                .find(|e| e.id == pet_id)
                .map(|e| e.pet_stance)
                .unwrap_or(PetStance::Aggressive);
            let engage_radius = match pet_stance {
                PetStance::Aggressive => 7.8,
                PetStance::Defensive => 3.8,
                PetStance::Passive => 0.0,
            };
            let nearest_foe = if engage_radius > 0.1 {
                world
                    .entities
                    .iter()
                    .filter(|e| e.kind == EntityKind::Monster && e.is_alive() && e.damage > 0.0)
                    .map(|e| (e.transform.position.distance(ppos), e.transform.position))
                    .filter(|(d, _)| *d < engage_radius)
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, pos)| pos)
            } else {
                None
            };
            let pet_passive_dmg = 1.0 + world.skills.all_passive_bonuses().pet_dmg_pct;
            let pet_spells = world.skills.pet_spells.clone();
            let owner_has_haste = world
                .player()
                .is_some_and(|p| p.buffs.iter().any(|b| b.kind == BuffKind::Haste));
            let owner_has_overload = world
                .player()
                .is_some_and(|p| p.buffs.iter().any(|b| b.kind == BuffKind::DamageUp));
            let active_summons = world
                .entities
                .iter()
                .filter(|e| e.summon_ttl.is_some() && e.is_alive())
                .count();
            let mut pet_attack: Option<(u32, Vec3, Vec3, f32, f32)> = None;
            let mut pet_spell_heal = false;
            let mut pet_spell_haste = false;
            let mut pet_spell_overload = false;
            let mut pet_spell_skeleton: Option<Vec3> = None;
            let mut pet_spell_proj: Option<Projectile> = None;
            let mut pet_reverted_pos: Option<Vec3> = None;
            if let Some(pet) = world.entities.iter_mut().find(|e| e.id == pet_id) {
                pet.attack_cooldown = (pet.attack_cooldown - dt).max(0.0);
                pet.heal_pulse_timer = (pet.heal_pulse_timer - dt).max(0.0);
                pet.hp = (pet.hp + dt * 2.0).min(pet.max_hp);
                let mut revert_to: Option<(String, Option<String>)> = None;
                if let Some(ref mut tf) = pet.pet_transform {
                    if let Some(ref mut rem) = tf.remaining {
                        *rem -= dt;
                        if *rem <= 0.0 {
                            revert_to =
                                Some((tf.orig_mesh_key.clone(), tf.orig_skeleton_key.clone()));
                        }
                    }
                }
                if let Some((orig_mesh, orig_skel)) = revert_to {
                    if !orig_mesh.is_empty() {
                        pet.mesh_key = orig_mesh;
                    }
                    pet.skeleton_key = orig_skel;
                    pet.pet_transform = None;
                    pet.anim.play("Idle", true, 0.0);
                    pet_reverted_pos = Some(pet.transform.position);
                    events.push(SimEvent::PetTransformExpired { pet_id });
                }
                let (tf_dmg, tf_spd) = pet
                    .pet_transform
                    .as_ref()
                    .map(|t| (t.dmg_mult, t.speed_mult))
                    .unwrap_or((1.0, 1.0));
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
                    // Auto-cast all 6 learned Pet Spell Scrolls (Heal All, Haste, Elemental Overload, Summon Skeleton, Fireball, Frostball).
                    if pet.heal_pulse_timer <= 0.0 && !pet_spells.is_empty() {
                        if owner_hp_frac < 0.78 && pet_spells.iter().any(|s| s == "healall") {
                            pet_spell_heal = true;
                            pet.heal_pulse_timer = 7.5;
                        } else if let Some(fpos) = nearest_foe {
                            if !owner_has_haste && pet_spells.iter().any(|s| s == "haste") {
                                pet_spell_haste = true;
                                pet.apply_buff(BuffKind::Haste, 10.0, 0.25);
                                pet.heal_pulse_timer = 11.0;
                            } else if !owner_has_overload
                                && pet_spells.iter().any(|s| s == "elementaloverload")
                            {
                                pet_spell_overload = true;
                                pet.heal_pulse_timer = 12.0;
                            } else if active_summons < 2
                                && pet_spells.iter().any(|s| s == "skeleton")
                            {
                                pet_spell_skeleton = Some(pet.transform.position);
                                pet.heal_pulse_timer = 11.0;
                            } else if let Some(sp) = pet_spells
                                .iter()
                                .find(|s| s.as_str() == "fireball" || s.as_str() == "frostball")
                            {
                                let dir = Vec3::new(
                                    fpos.x - pet.transform.position.x,
                                    0.0,
                                    fpos.z - pet.transform.position.z,
                                )
                                .normalize_or_zero();
                                let is_ice = sp == "frostball";
                                pet_spell_proj = Some(Projectile {
                                    id: 0,
                                    owner: pet.id,
                                    faction: Faction::Player,
                                    pos: pet.transform.position + Vec3::new(0.0, 0.9, 0.0),
                                    vel: dir * 15.0,
                                    radius: 0.4,
                                    damage: pet.damage * 1.45 * tf_dmg * pet_passive_dmg,
                                    knockback: 2.5,
                                    lifetime: 0.9,
                                    piercing: false,
                                    aoe_radius: 1.6,
                                    debuff: Some(if is_ice {
                                        (BuffKind::Freeze, 2.5, 0.35)
                                    } else {
                                        (BuffKind::Burn, 3.0, 6.0)
                                    }),
                                    color: if is_ice {
                                        [0.42, 0.86, 1.0, 1.0]
                                    } else {
                                        [1.0, 0.45, 0.14, 1.0]
                                    },
                                    hit_ids: Vec::new(),
                                    element: if is_ice {
                                        crate::Element::Ice
                                    } else {
                                        crate::Element::Fire
                                    },
                                    ..Default::default()
                                });
                                pet.heal_pulse_timer = 4.5;
                            }
                        }
                    }
                    let dist_owner = pet.transform.position.distance(ppos);
                    if dist_owner > 16.0 {
                        let gy = world.collision.sample_ground_y_near(
                            ppos.x + 1.4,
                            ppos.z - 1.2,
                            ppos.y,
                        );
                        pet.transform.position = Vec3::new(ppos.x + 1.4, gy, ppos.z - 1.2);
                    } else if let Some(fpos) = nearest_foe {
                        let df = pet.transform.position.distance(fpos);
                        if df < 1.65 && pet.attack_cooldown <= 0.0 {
                            let to = fpos - pet.transform.position;
                            pet.facing_yaw = to.x.atan2(to.z);
                            pet.sync_rotation_from_yaw();
                            pet.attack_cooldown = (1.1 / tf_spd).clamp(0.55, 1.2);
                            pet.anim.play("Attack", false, 0.08);
                            pet_attack = Some((
                                pet.id,
                                pet.transform.position,
                                pet.forward_xz(),
                                1.9,
                                pet.damage * tf_dmg * pet_passive_dmg,
                            ));
                        } else if df >= 1.3 {
                            let dir = Vec3::new(
                                fpos.x - pet.transform.position.x,
                                0.0,
                                fpos.z - pet.transform.position.z,
                            )
                            .normalize_or_zero();
                            let spd = pet.move_speed * tf_spd;
                            pet.transform.position = world.collision.move_and_slide(
                                pet.transform.position,
                                [dir.x * spd * dt, dir.z * spd * dt],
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
                            pet.move_speed * 1.15 * tf_spd
                        } else {
                            pet.move_speed * 0.85 * tf_spd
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
            if let Some(rp) = pet_reverted_pos {
                world.particles.spawn_burst(
                    rp + Vec3::new(0.0, 0.85, 0.0),
                    16,
                    [0.62, 0.88, 1.0, 1.0],
                    3.8,
                );
            }
            if pet_spell_heal {
                if let Some(p) = world.entities.iter_mut().find(|e| e.id == pid_owner) {
                    let heal = p.max_hp * 0.18;
                    p.hp = (p.hp + heal).min(p.max_hp);
                    world.particles.spawn_burst(
                        ppos + Vec3::new(0.0, 1.0, 0.0),
                        12,
                        [0.36, 0.98, 0.56, 1.0],
                        3.2,
                    );
                    world.push_floating_text(
                        ppos + Vec3::new(0.0, 2.2, 0.0),
                        format!("+{:.0} (Pet)", heal.round()),
                        [0.36, 0.98, 0.56, 1.0],
                    );
                }
            }
            if let Some(pr) = pet_spell_proj {
                world.spawn_projectile(pr);
            }
            if pet_spell_haste {
                if let Some(p) = world.player_mut() {
                    p.apply_buff(BuffKind::Haste, 10.0, 0.25);
                }
                world.particles.spawn_burst(
                    ppos + Vec3::new(0.0, 1.0, 0.0),
                    14,
                    [0.46, 0.96, 0.84, 1.0],
                    3.8,
                );
                world.push_floating_text(
                    ppos + Vec3::new(0.0, 2.1, 0.0),
                    "PET: HASTE",
                    [0.46, 0.96, 0.84, 1.0],
                );
            }
            if pet_spell_overload {
                if let Some(p) = world.player_mut() {
                    p.apply_buff(BuffKind::DamageUp, 10.0, 0.20);
                }
                world.particles.spawn_burst(
                    ppos + Vec3::new(0.0, 1.0, 0.0),
                    14,
                    [1.0, 0.72, 0.24, 1.0],
                    3.8,
                );
                world.push_floating_text(
                    ppos + Vec3::new(0.0, 2.1, 0.0),
                    "PET: OVERLOAD",
                    [1.0, 0.72, 0.24, 1.0],
                );
            }
            if let Some(spos) = pet_spell_skeleton {
                let col = [0.44, 0.94, 0.44, 1.0];
                world
                    .particles
                    .spawn_burst(spos + Vec3::new(0.0, 0.9, 0.0), 16, col, 4.0);
                events.push(SimEvent::SkillCast {
                    skill_id: "spell:skeleton".into(),
                    rank: 1,
                    pos: spos,
                    color: col,
                });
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

    // Monster AI: 8 specialized MonsterAiRoles, 6 EliteAffixes, and 12 multi-phase Boss scripts.
    let player_info = world
        .player()
        .filter(|p| p.is_alive())
        .map(|p| (p.id, p.transform.position));
    let mut monster_attacks = Vec::new();
    let mut monster_projectiles: Vec<Projectile> = Vec::new();
    let mut monster_telegraphs: Vec<AoETelegraph> = Vec::new();
    let mut boss_enrages: Vec<(u32, String, Vec3, bool)> = Vec::new();
    let mut monster_callouts: Vec<(Vec3, &'static str, [f32; 4])> = Vec::new();
    let mut monster_heals: Vec<(Vec3, f32)> = Vec::new();
    let mut monster_summons: Vec<(Vec3, usize)> = Vec::new();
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
            continue;
        }
        let haste_rate = if e.elite_affix == Some(crate::EliteAffix::Hasted) {
            1.35
        } else {
            1.0
        };
        e.attack_cooldown = (e.attack_cooldown - dt * haste_rate).max(0.0);
        e.ai_skill_cooldown = (e.ai_skill_cooldown - dt * haste_rate).max(0.0);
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
            let to_player = Vec3::new(
                ppos.x - e.transform.position.x,
                0.0,
                ppos.z - e.transform.position.z,
            )
            .normalize_or(Vec3::Z);

            // Multi-phase Boss phase transitions (Phase 1 < 65% HP, Final Phase 2 < 30% HP).
            if e.tier == MonsterTier::Boss {
                if e.boss_phase == 0 && e.hp < e.max_hp * 0.65 {
                    e.boss_phase = 1;
                    e.boss_skill_step = 0;
                    let summon = !e.boss_summoned;
                    e.boss_summoned = true;
                    e.ai_skill_cooldown = e.ai_skill_cooldown.min(0.45);
                    boss_enrages.push((e.id, e.name.clone(), e.transform.position, summon));
                } else if e.boss_phase == 1 && e.hp < e.max_hp * 0.30 {
                    e.boss_phase = 2;
                    e.boss_skill_step = 0;
                    e.ai_skill_cooldown = e.ai_skill_cooldown.min(0.35);
                    boss_enrages.push((e.id, e.name.clone(), e.transform.position, true));
                }
            }

            // 1. Specialized 12-Boss multi-phase combat script rotation!
            if e.tier == MonsterTier::Boss && e.ai_skill_cooldown <= 0.0 && d < 14.5 {
                e.facing_yaw = to_player.x.atan2(to_player.z);
                e.sync_rotation_from_yaw();
                let step = e.boss_skill_step;
                e.boss_skill_step = (step + 1) % 4;
                execute_boss_skill(
                    e,
                    ppos,
                    to_player,
                    d,
                    step,
                    &mut monster_projectiles,
                    &mut monster_telegraphs,
                    &mut monster_callouts,
                    &mut monster_summons,
                );
                e.anim.play("Attack", false, 0.08);
            } else if e.tier != MonsterTier::Boss && e.ai_skill_cooldown <= 0.0 && d < 12.0 {
                // 2. Specialized MonsterAiRole + EliteAffix abilities!
                let acted = execute_monster_role_skill(
                    e,
                    ppos,
                    to_player,
                    d,
                    &world.collision,
                    &mut monster_projectiles,
                    &mut monster_telegraphs,
                    &mut monster_callouts,
                    &mut monster_heals,
                    &mut monster_summons,
                );
                if acted {
                    e.anim.play("Attack", false, 0.08);
                }
            }

            // Ranged casters & summoners prefer keeping distance instead of rushing into melee.
            let is_ranged_role = matches!(
                e.ai_role,
                crate::MonsterAiRole::RangedCaster
                    | crate::MonsterAiRole::Summoner
                    | crate::MonsterAiRole::Healer
            ) && e.tier != MonsterTier::Boss;
            if !is_ranged_role
                && d < 1.65
                    + if e.tier == MonsterTier::Boss {
                        0.65
                    } else {
                        0.0
                    }
                && e.attack_cooldown <= 0.0
            {
                let to = ppos - e.transform.position;
                e.facing_yaw = to.x.atan2(to.z);
                e.sync_rotation_from_yaw();
                e.state = EntityState::Attack;
                e.attack_timer = 0.6;
                e.attack_cooldown = 1.4 / haste_rate;
                e.attack_hit_applied = false;
                e.anim.play("Attack", false, 0.1);
                continue;
            } else if is_ranged_role && d < 3.6 {
                // Kite back away from hero to keep casting range!
                chase = true;
                goal = Some(e.transform.position - to_player * 3.0);
            } else if is_ranged_role && d < 9.5 {
                // Hold casting position facing hero.
                e.facing_yaw = to_player.x.atan2(to_player.z);
                e.sync_rotation_from_yaw();
                goal = Some(e.transform.position);
            } else if d < if e.tier == MonsterTier::Boss {
                13.0
            } else {
                8.5
            } {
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
                let chill = (1.0 - e.buff_magnitude(BuffKind::Freeze)).clamp(0.45, 1.0);
                let role_spd = if e.ai_role == crate::MonsterAiRole::Bomber {
                    1.32
                } else {
                    1.0
                };
                let spd = (if chase {
                    e.move_speed * haste_rate * role_spd
                } else {
                    e.move_speed * 0.45
                }) * chill;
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

    for (cpos, txt, col) in monster_callouts {
        world.push_floating_text(cpos + Vec3::new(0.0, 2.5, 0.0), txt, col);
        world
            .particles
            .spawn_burst(cpos + Vec3::new(0.0, 1.0, 0.0), 14, col, 4.4);
    }
    for (hpos, frac) in monster_heals {
        world.particles.spawn_burst(
            hpos + Vec3::new(0.0, 1.0, 0.0),
            16,
            [0.34, 0.96, 0.50, 1.0],
            4.2,
        );
        for m in &mut world.entities {
            if m.kind == EntityKind::Monster
                && m.faction == Faction::Hostile
                && m.is_alive()
                && m.transform.position.distance(hpos) <= 7.5
            {
                m.hp = (m.hp + m.max_hp * frac).min(m.max_hp);
            }
        }
    }
    for (spos, count) in monster_summons {
        let hostile_n = world
            .entities
            .iter()
            .filter(|e| {
                e.kind == EntityKind::Monster && e.faction == Faction::Hostile && e.is_alive()
            })
            .count();
        if hostile_n < 14 {
            events.push(SimEvent::BossSummonAdds { pos: spos, count });
        }
    }

    for (boss_id, bname, bpos, summon) in boss_enrages {
        world.camera.add_shake(0.48);
        world.push_floating_text(
            bpos + Vec3::new(0.0, 2.8, 0.0),
            "ENRAGED!",
            [1.0, 0.24, 0.18, 1.0],
        );
        world.particles.spawn_burst(
            bpos + Vec3::new(0.0, 1.2, 0.0),
            28,
            [1.0, 0.26, 0.16, 1.0],
            6.5,
        );
        events.push(SimEvent::BossEnraged {
            boss_id,
            name: bname,
        });
        if summon {
            events.push(SimEvent::BossSummonAdds {
                pos: bpos,
                count: 2,
            });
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
    for pr in monster_projectiles {
        world.spawn_projectile(pr);
    }
    for tg in monster_telegraphs {
        world.spawn_telegraph(tg);
    }

    step_summons(world, dt, &mut events);
    step_hazards(world, dt, &mut events);
    step_projectiles(world, dt, &mut events);

    events
}

/// Step persistent ground elemental hazards / pact fields (`SkillKind::Hazard`).
fn step_hazards(world: &mut GameWorld, dt: f32, events: &mut Vec<SimEvent>) {
    if world.hazards.is_empty() {
        return;
    }
    let mut pulses: Vec<(u32, Vec3, f32, f32, crate::Element, [f32; 4])> = Vec::new();
    for h in &mut world.hazards {
        h.remaining -= dt;
        h.tick_accum += dt;
        if h.tick_accum >= 0.65 && h.remaining > 0.0 {
            h.tick_accum -= 0.65;
            pulses.push((h.owner, h.pos, h.radius, h.damage, h.element, h.color));
        }
    }
    world.hazards.retain(|h| h.remaining > 0.0);
    for (owner, pos, radius, dmg, elem, col) in pulses {
        world
            .particles
            .spawn_burst(pos + Vec3::new(0.0, 0.5, 0.0), 10, col, 3.8);
        if dmg > 0.5 {
            apply_aoe_damage_elem(
                world,
                owner,
                Faction::Player,
                pos,
                radius,
                dmg,
                1.5,
                elem,
                events,
            );
            if let Some(bk) = elem.debuff() {
                for e in &mut world.entities {
                    if e.is_alive()
                        && e.faction == Faction::Hostile
                        && e.transform.position.distance(pos) <= radius + e.radius
                    {
                        e.apply_buff(bk, 2.2, (dmg * 0.15).max(3.0));
                    }
                }
            }
        }
    }
}

/// Step temporary summoned companions (Healing Bot, Gun Bot, Spider Mines, Sledgebot, Wolf Shade,
/// Astral Ally, Shadowling Brute): support summons heal player/pet; combat summons hunt hostiles!
fn step_summons(world: &mut GameWorld, dt: f32, events: &mut Vec<SimEvent>) {
    let Some(ppos) = world.player().map(|p| p.transform.position) else {
        return;
    };
    let hostiles: Vec<(u32, Vec3)> = world
        .entities
        .iter()
        .filter(|e| e.kind == EntityKind::Monster && e.faction == Faction::Hostile && e.is_alive())
        .map(|e| (e.id, e.transform.position))
        .collect();
    let mut heal_pulses: Vec<Vec3> = Vec::new();
    let mut combat_strikes: Vec<(u32, u32, Vec3, f32, bool)> = Vec::new();
    let mut summon_projectiles: Vec<Projectile> = Vec::new();
    let mut expired = false;
    for e in &mut world.entities {
        let Some(ttl_val) = e.summon_ttl else {
            continue;
        };
        let next_ttl = ttl_val - dt;
        e.summon_ttl = Some(next_ttl);
        if next_ttl <= 0.0 {
            expired = true;
            continue;
        }
        e.heal_pulse_timer -= dt;
        let foe = if e.summon_is_combat {
            hostiles
                .iter()
                .map(|&(hid, hpos)| (e.transform.position.distance(hpos), hid, hpos))
                .filter(|(d, _, _)| *d < 13.0)
                .min_by(|a, b| a.0.total_cmp(&b.0))
        } else {
            None
        };

        if let Some((df, hid, hpos)) = foe {
            let engage_r = if e.summon_is_ranged {
                8.8
            } else if e.summon_explodes {
                1.4
            } else {
                2.2
            };
            if df <= engage_r && e.heal_pulse_timer <= 0.0 {
                let to = hpos - e.transform.position;
                e.facing_yaw = to.x.atan2(to.z);
                e.sync_rotation_from_yaw();
                e.anim.play("Attack", false, 0.06);
                if e.summon_is_ranged {
                    let dir = Vec3::new(to.x, 0.0, to.z).normalize_or(Vec3::Z);
                    e.heal_pulse_timer = 0.85;
                    summon_projectiles.push(Projectile {
                        owner: e.id,
                        faction: Faction::Player,
                        pos: e.transform.position + Vec3::new(0.0, 0.95, 0.0) + dir * 0.5,
                        vel: dir * 16.5,
                        radius: 0.32,
                        damage: e.damage.max(14.0),
                        knockback: 2.0,
                        lifetime: 0.85,
                        color: [0.52, 0.88, 1.0, 1.0],
                        element: crate::Element::Electric,
                        ..Default::default()
                    });
                } else {
                    e.heal_pulse_timer = 1.05;
                    combat_strikes.push((e.id, hid, hpos, e.damage.max(14.0), e.summon_explodes));
                    if e.summon_explodes {
                        e.summon_ttl = Some(0.0);
                        expired = true;
                    }
                }
            } else if !e.summon_is_ranged || df > engage_r {
                let dir = Vec3::new(
                    hpos.x - e.transform.position.x,
                    0.0,
                    hpos.z - e.transform.position.z,
                )
                .normalize_or_zero();
                let spd = e.move_speed.max(6.8);
                e.transform.position = world.collision.move_and_slide(
                    e.transform.position,
                    [dir.x * spd * dt, dir.z * spd * dt],
                    e.radius,
                );
                e.facing_yaw = lerp_angle(e.facing_yaw, dir.x.atan2(dir.z), (dt * 10.0).min(1.0));
                e.sync_rotation_from_yaw();
                e.state = EntityState::Move;
                e.anim.play("Run", true, 0.12);
            }
            continue;
        }

        // Follow behind/beside the hero when idle or support summon.
        let target = ppos + Vec3::new(-1.35, 0.0, -1.15);
        let to = Vec3::new(
            target.x - e.transform.position.x,
            0.0,
            target.z - e.transform.position.z,
        );
        let dist = to.length();
        if dist > 12.0 {
            e.transform.position = world.collision.move_and_slide(target, [0.0, 0.0], e.radius);
        } else if dist > 0.65 {
            let dir = to / dist;
            let spd = e.move_speed.max(6.8);
            e.transform.position = world.collision.move_and_slide(
                e.transform.position,
                [dir.x * spd * dt, dir.z * spd * dt],
                e.radius,
            );
            e.facing_yaw = lerp_angle(e.facing_yaw, dir.x.atan2(dir.z), (dt * 10.0).min(1.0));
            e.sync_rotation_from_yaw();
            e.state = EntityState::Move;
            e.anim.play("Run", true, 0.12);
        } else {
            e.state = EntityState::Idle;
            e.anim.play("Idle", true, 0.15);
        }
        if !e.summon_is_combat && e.heal_pulse_timer <= 0.0 {
            e.heal_pulse_timer = 3.0;
            heal_pulses.push(e.transform.position);
        }
    }
    for (sid, hid, hpos, dmg, explode) in combat_strikes {
        if explode {
            world.particles.spawn_burst(
                hpos + Vec3::new(0.0, 0.7, 0.0),
                20,
                [1.0, 0.45, 0.14, 1.0],
                5.5,
            );
            apply_aoe_damage(world, sid, Faction::Player, hpos, 3.0, dmg, 4.5, events);
        } else {
            apply_direct_damage(world, sid, hid, dmg, Vec3::ZERO, false, events);
        }
    }
    for pr in summon_projectiles {
        world.spawn_projectile(pr);
    }
    for bpos in heal_pulses {
        world.particles.spawn_burst(
            bpos + Vec3::new(0.0, 0.9, 0.0),
            14,
            [0.32, 0.96, 0.56, 1.0],
            3.4,
        );
        if let Some(p) = world.player_mut() {
            if p.is_alive() {
                let heal = (p.max_hp * 0.08).max(6.0);
                let before = p.hp;
                p.hp = (p.hp + heal).min(p.max_hp);
                p.mp = (p.mp + (p.max_mp * 0.06).max(4.0)).min(p.max_mp);
                let gained = p.hp - before;
                if gained > 0.5 {
                    let fp = p.transform.position + Vec3::new(0.0, 2.0, 0.0);
                    world.push_floating_text(
                        fp,
                        format!("+{:.0}", gained.round()),
                        [0.36, 0.98, 0.52, 1.0],
                    );
                }
            }
        }
        if let Some(pet_id) = world.pet_id {
            if let Some(pet) = world.entities.iter_mut().find(|e| e.id == pet_id) {
                if pet.is_alive() {
                    pet.hp = (pet.hp + pet.max_hp * 0.10).min(pet.max_hp);
                }
            }
        }
    }
    if expired {
        world
            .entities
            .retain(|e| e.summon_ttl.is_none_or(|t| t > 0.0));
    }
}

/// Execute one step of a 12-Boss multi-phase combat script rotation.
#[allow(clippy::too_many_arguments)]
fn execute_boss_skill(
    e: &mut crate::Entity,
    ppos: Vec3,
    to_player: Vec3,
    d: f32,
    step: u8,
    projectiles: &mut Vec<Projectile>,
    telegraphs: &mut Vec<AoETelegraph>,
    callouts: &mut Vec<(Vec3, &'static str, [f32; 4])>,
    summons: &mut Vec<(Vec3, usize)>,
) {
    let profile = if e.boss_profile == crate::BossProfile::Generic {
        crate::BossProfile::from_name(&e.name)
    } else {
        e.boss_profile
    };
    let phase = e.boss_phase;
    let base_cd = match phase {
        0 => 3.2,
        1 => 2.5,
        _ => 1.95,
    };
    let yaw = to_player.x.atan2(to_player.z);
    let dmg = e.damage.max(12.0);
    let origin = e.transform.position;

    match profile {
        crate::BossProfile::Generic | crate::BossProfile::GeneralGrell => {
            if step.is_multiple_of(2) {
                callouts.push((origin, "SMASH!", [1.0, 0.36, 0.16, 1.0]));
                telegraphs.push(AoETelegraph {
                    owner: e.id,
                    faction: Faction::Hostile,
                    center: ppos,
                    radius: if phase >= 1 { 3.4 } else { 2.7 },
                    elapsed: 0.0,
                    duration: if phase >= 1 { 0.85 } else { 1.05 },
                    damage: dmg * 1.45,
                    color: [1.0, 0.34, 0.14, 1.0],
                    debuff: Some((BuffKind::Burn, 2.5, 4.0)),
                });
            } else {
                callouts.push((origin, "SHOCKWAVE!", [1.0, 0.56, 0.18, 1.0]));
                let half = if phase >= 1 { 2 } else { 1 };
                for i in -half..=half {
                    let a = yaw + i as f32 * 0.28;
                    let dir = Vec3::new(a.sin(), 0.0, a.cos());
                    projectiles.push(Projectile {
                        owner: e.id,
                        faction: Faction::Hostile,
                        pos: origin + Vec3::new(0.0, 1.1, 0.0) + dir * 0.9,
                        vel: dir * 12.5,
                        radius: 0.45,
                        damage: dmg * 0.95,
                        knockback: 4.5,
                        lifetime: 1.35,
                        color: [1.0, 0.48, 0.16, 1.0],
                        element: crate::Element::Fire,
                        ..Default::default()
                    });
                }
            }
            if phase >= 2 && step == 3 {
                summons.push((origin, 2));
            }
            e.ai_skill_cooldown = base_cd;
        }
        crate::BossProfile::CorruptedRegent => {
            if step == 0 || step == 2 {
                callouts.push((origin, "BLIGHT NOVA!", [0.36, 0.96, 0.42, 1.0]));
                let n = if phase >= 1 { 8 } else { 6 };
                for i in 0..n {
                    let a = yaw + i as f32 * (2.0 * PI / n as f32);
                    let dir = Vec3::new(a.sin(), 0.0, a.cos());
                    projectiles.push(Projectile {
                        owner: e.id,
                        faction: Faction::Hostile,
                        pos: origin + Vec3::new(0.0, 1.0, 0.0) + dir * 0.8,
                        vel: dir * 10.5,
                        radius: 0.42,
                        damage: dmg * 0.85,
                        knockback: 3.0,
                        lifetime: 1.5,
                        debuff: Some((BuffKind::Poison, 3.5, 4.5)),
                        color: [0.32, 0.94, 0.40, 1.0],
                        element: crate::Element::Poison,
                        ..Default::default()
                    });
                }
            } else {
                callouts.push((origin, "SHADOW TELEPORT!", [0.76, 0.32, 1.0, 1.0]));
                telegraphs.push(AoETelegraph {
                    owner: e.id,
                    faction: Faction::Hostile,
                    center: ppos,
                    radius: 3.0,
                    elapsed: 0.0,
                    duration: 0.9,
                    damage: dmg * 1.3,
                    color: [0.70, 0.28, 0.98, 1.0],
                    debuff: Some((BuffKind::Poison, 3.0, 5.0)),
                });
            }
            e.ai_skill_cooldown = base_cd;
        }
        crate::BossProfile::WellspringGuardian | crate::BossProfile::ManaGuardian => {
            if step.is_multiple_of(2) {
                callouts.push((origin, "ARCANE SURGE!", [0.38, 0.88, 1.0, 1.0]));
                let count = if phase >= 1 { 5 } else { 3 };
                for i in 0..count {
                    let a = yaw + (i as f32 - (count as f32 - 1.0) * 0.5) * 0.24;
                    let dir = Vec3::new(a.sin(), 0.0, a.cos());
                    projectiles.push(Projectile {
                        owner: e.id,
                        faction: Faction::Hostile,
                        pos: origin + Vec3::new(0.0, 1.2, 0.0) + dir * 0.8,
                        vel: dir * 13.0,
                        radius: 0.42,
                        damage: dmg * 0.95,
                        knockback: 3.5,
                        lifetime: 1.5,
                        debuff: Some((BuffKind::Freeze, 2.2, 0.30)),
                        color: [0.36, 0.86, 1.0, 1.0],
                        element: crate::Element::Ice,
                        ..Default::default()
                    });
                }
            } else {
                callouts.push((origin, "FROST WELL!", [0.44, 0.82, 1.0, 1.0]));
                telegraphs.push(AoETelegraph {
                    owner: e.id,
                    faction: Faction::Hostile,
                    center: ppos,
                    radius: 3.2,
                    elapsed: 0.0,
                    duration: 0.95,
                    damage: dmg * 1.35,
                    color: [0.40, 0.84, 1.0, 1.0],
                    debuff: Some((BuffKind::Freeze, 2.5, 0.38)),
                });
            }
            e.ai_skill_cooldown = base_cd;
        }
        crate::BossProfile::Manticore => {
            if step == 0 || step == 2 {
                callouts.push((origin, "VENOM SPINE VOLLEY!", [0.46, 0.96, 0.28, 1.0]));
                let count = if phase >= 1 { 7 } else { 5 };
                for i in 0..count {
                    let a = yaw + (i as f32 - (count as f32 - 1.0) * 0.5) * 0.19;
                    let dir = Vec3::new(a.sin(), 0.0, a.cos());
                    projectiles.push(Projectile {
                        owner: e.id,
                        faction: Faction::Hostile,
                        pos: origin + Vec3::new(0.0, 1.1, 0.0) + dir * 0.9,
                        vel: dir * 14.5,
                        radius: 0.36,
                        damage: dmg * 0.85,
                        knockback: 2.8,
                        lifetime: 1.4,
                        debuff: Some((BuffKind::Poison, 3.0, 4.5)),
                        color: [0.44, 0.96, 0.28, 1.0],
                        element: crate::Element::Poison,
                        ..Default::default()
                    });
                }
            } else if step == 1 {
                callouts.push((origin, "POUNCE!", [1.0, 0.56, 0.18, 1.0]));
                telegraphs.push(AoETelegraph {
                    owner: e.id,
                    faction: Faction::Hostile,
                    center: ppos,
                    radius: 3.3,
                    elapsed: 0.0,
                    duration: 0.80,
                    damage: dmg * 1.55,
                    color: [1.0, 0.44, 0.16, 1.0],
                    debuff: None,
                });
            } else {
                callouts.push((origin, "ROAR OF THE SANDS!", [0.98, 0.78, 0.26, 1.0]));
                summons.push((origin, 2));
            }
            e.ai_skill_cooldown = base_cd * 0.95;
        }
        crate::BossProfile::SiegeArtificer | crate::BossProfile::ClockworkGolem => {
            if step.is_multiple_of(2) {
                callouts.push((origin, "MORTAR BARRAGE!", [1.0, 0.46, 0.14, 1.0]));
                let drops = if phase >= 1 { 3 } else { 2 };
                for i in 0..drops {
                    let off = if i == 0 {
                        Vec3::ZERO
                    } else {
                        let ang = yaw + i as f32 * 2.1;
                        Vec3::new(ang.cos() * 2.8, 0.0, ang.sin() * 2.8)
                    };
                    telegraphs.push(AoETelegraph {
                        owner: e.id,
                        faction: Faction::Hostile,
                        center: ppos + off,
                        radius: 2.5,
                        elapsed: 0.0,
                        duration: 0.95 + i as f32 * 0.15,
                        damage: dmg * 1.30,
                        color: [1.0, 0.42, 0.14, 1.0],
                        debuff: Some((BuffKind::Burn, 2.5, 4.0)),
                    });
                }
            } else {
                callouts.push((origin, "ARC CANNON!", [0.56, 0.88, 1.0, 1.0]));
                for i in -1..=1 {
                    let a = yaw + i as f32 * 0.22;
                    let dir = Vec3::new(a.sin(), 0.0, a.cos());
                    projectiles.push(Projectile {
                        owner: e.id,
                        faction: Faction::Hostile,
                        pos: origin + Vec3::new(0.0, 1.2, 0.0) + dir * 0.9,
                        vel: dir * 14.0,
                        radius: 0.45,
                        damage: dmg * 1.05,
                        knockback: 4.0,
                        lifetime: 1.4,
                        debuff: Some((BuffKind::Shock, 2.8, 4.0)),
                        color: [0.56, 0.88, 1.0, 1.0],
                        element: crate::Element::Electric,
                        ..Default::default()
                    });
                }
            }
            e.ai_skill_cooldown = base_cd;
        }
        crate::BossProfile::EmberColossus => {
            if step.is_multiple_of(2) {
                callouts.push((origin, "MAGMA FISSURE!", [1.0, 0.32, 0.10, 1.0]));
                let rings = if phase >= 1 { 8 } else { 6 };
                for i in 0..rings {
                    let a = yaw + i as f32 * (2.0 * PI / rings as f32);
                    let dir = Vec3::new(a.sin(), 0.0, a.cos());
                    projectiles.push(Projectile {
                        owner: e.id,
                        faction: Faction::Hostile,
                        pos: origin + Vec3::new(0.0, 1.1, 0.0) + dir * 1.0,
                        vel: dir * 11.5,
                        radius: 0.50,
                        damage: dmg * 1.0,
                        knockback: 4.5,
                        lifetime: 1.4,
                        aoe_radius: 1.2,
                        debuff: Some((BuffKind::Burn, 3.0, 5.0)),
                        color: [1.0, 0.34, 0.12, 1.0],
                        element: crate::Element::Fire,
                        ..Default::default()
                    });
                }
            } else {
                callouts.push((origin, "TITAN QUAKE!", [1.0, 0.46, 0.12, 1.0]));
                telegraphs.push(AoETelegraph {
                    owner: e.id,
                    faction: Faction::Hostile,
                    center: origin,
                    radius: if d < 4.5 { 4.8 } else { 3.5 },
                    elapsed: 0.0,
                    duration: 1.0,
                    damage: dmg * 1.65,
                    color: [1.0, 0.34, 0.12, 1.0],
                    debuff: Some((BuffKind::Burn, 3.0, 5.0)),
                });
            }
            e.ai_skill_cooldown = base_cd;
        }
        crate::BossProfile::DarkAlchemist => {
            if step == 0 || step == 2 {
                callouts.push((origin, "CORRUPTED EMBER!", [0.76, 0.34, 1.0, 1.0]));
                let count = if phase >= 1 { 5 } else { 3 };
                for i in 0..count {
                    let a = yaw + (i as f32 - (count as f32 - 1.0) * 0.5) * 0.25;
                    let dir = Vec3::new(a.sin(), 0.0, a.cos());
                    projectiles.push(Projectile {
                        owner: e.id,
                        faction: Faction::Hostile,
                        pos: origin + Vec3::new(0.0, 1.1, 0.0) + dir * 0.8,
                        vel: dir * 13.5,
                        radius: 0.42,
                        damage: dmg * 1.0,
                        knockback: 3.2,
                        lifetime: 1.5,
                        debuff: Some((BuffKind::Shock, 3.0, 5.0)),
                        color: [0.74, 0.34, 1.0, 1.0],
                        element: crate::Element::Electric,
                        ..Default::default()
                    });
                }
            } else {
                callouts.push((origin, "EMBER LIGHTNING!", [0.58, 0.84, 1.0, 1.0]));
                telegraphs.push(AoETelegraph {
                    owner: e.id,
                    faction: Faction::Hostile,
                    center: ppos,
                    radius: 3.1,
                    elapsed: 0.0,
                    duration: 0.82,
                    damage: dmg * 1.50,
                    color: [0.72, 0.36, 1.0, 1.0],
                    debuff: Some((BuffKind::Shock, 3.0, 5.0)),
                });
                if phase >= 1 && step == 3 {
                    summons.push((origin, 2));
                }
            }
            e.ai_skill_cooldown = base_cd * 0.92;
        }
        crate::BossProfile::Netherlord => {
            // Iconic 3-phase final Boss of Torchlight II!
            if step == 0 {
                callouts.push((origin, "NETHER BREATH!", [0.86, 0.22, 1.0, 1.0]));
                let count = match phase {
                    0 => 5,
                    1 => 7,
                    _ => 9,
                };
                for i in 0..count {
                    let a = yaw + (i as f32 - (count as f32 - 1.0) * 0.5) * 0.17;
                    let dir = Vec3::new(a.sin(), 0.0, a.cos());
                    projectiles.push(Projectile {
                        owner: e.id,
                        faction: Faction::Hostile,
                        pos: origin + Vec3::new(0.0, 1.25, 0.0) + dir * 1.0,
                        vel: dir * 14.0,
                        radius: 0.46,
                        damage: dmg * 1.05,
                        knockback: 4.0,
                        lifetime: 1.6,
                        debuff: Some((BuffKind::Burn, 3.0, 5.5)),
                        color: [0.88, 0.22, 1.0, 1.0],
                        element: crate::Element::Fire,
                        ..Default::default()
                    });
                }
            } else if step == 1 {
                callouts.push((origin, "VOID METEORS!", [1.0, 0.20, 0.65, 1.0]));
                let meteors = match phase {
                    0 => 2,
                    1 => 3,
                    _ => 4,
                };
                for i in 0..meteors {
                    let off = if i == 0 {
                        Vec3::ZERO
                    } else {
                        let a = yaw + i as f32 * 2.05;
                        Vec3::new(a.cos() * 3.1, 0.0, a.sin() * 3.1)
                    };
                    telegraphs.push(AoETelegraph {
                        owner: e.id,
                        faction: Faction::Hostile,
                        center: ppos + off,
                        radius: 2.7,
                        elapsed: 0.0,
                        duration: 0.85 + i as f32 * 0.14,
                        damage: dmg * 1.55,
                        color: [0.96, 0.22, 0.72, 1.0],
                        debuff: Some((BuffKind::Shock, 3.0, 5.0)),
                    });
                }
            } else if step == 2 {
                callouts.push((origin, "NETHER RIFT!", [0.64, 0.20, 1.0, 1.0]));
                let bolts = if phase >= 2 { 10 } else { 8 };
                for i in 0..bolts {
                    let a = yaw + i as f32 * (2.0 * PI / bolts as f32);
                    let dir = Vec3::new(a.sin(), 0.0, a.cos());
                    projectiles.push(Projectile {
                        owner: e.id,
                        faction: Faction::Hostile,
                        pos: origin + Vec3::new(0.0, 1.15, 0.0) + dir * 0.9,
                        vel: dir * 11.5,
                        radius: 0.44,
                        damage: dmg * 0.95,
                        knockback: 3.5,
                        lifetime: 1.65,
                        debuff: Some((BuffKind::Poison, 3.0, 4.5)),
                        color: [0.62, 0.22, 1.0, 1.0],
                        element: crate::Element::Poison,
                        ..Default::default()
                    });
                }
            } else {
                callouts.push((origin, "ARISE, NETHERIM!", [0.84, 0.18, 0.92, 1.0]));
                summons.push((origin, if phase >= 2 { 3 } else { 2 }));
            }
            e.ai_skill_cooldown = base_cd * 0.90;
        }
        crate::BossProfile::Tarroch | crate::BossProfile::WraithKing => {
            if step.is_multiple_of(2) {
                callouts.push((origin, "SOUL REAP!", [0.46, 0.94, 0.78, 1.0]));
                telegraphs.push(AoETelegraph {
                    owner: e.id,
                    faction: Faction::Hostile,
                    center: ppos,
                    radius: 3.2,
                    elapsed: 0.0,
                    duration: 0.85,
                    damage: dmg * 1.50,
                    color: [0.42, 0.92, 0.76, 1.0],
                    debuff: Some((BuffKind::Freeze, 2.6, 0.35)),
                });
            } else {
                callouts.push((origin, "PHANTOM VOLLEY!", [0.54, 0.90, 0.96, 1.0]));
                for i in -2..=2 {
                    let a = yaw + i as f32 * 0.22;
                    let dir = Vec3::new(a.sin(), 0.0, a.cos());
                    projectiles.push(Projectile {
                        owner: e.id,
                        faction: Faction::Hostile,
                        pos: origin + Vec3::new(0.0, 1.1, 0.0) + dir * 0.8,
                        vel: dir * 13.0,
                        radius: 0.40,
                        damage: dmg * 0.90,
                        knockback: 3.0,
                        lifetime: 1.45,
                        debuff: Some((BuffKind::Poison, 3.0, 4.0)),
                        color: [0.48, 0.92, 0.82, 1.0],
                        element: crate::Element::Ice,
                        ..Default::default()
                    });
                }
                if phase >= 1 && step == 3 {
                    summons.push((origin, 2));
                }
            }
            e.ai_skill_cooldown = base_cd;
        }
    }
}

/// Validate and ground a monster blink destination so Teleporter champions and Assassins
/// never teleport inside solid walls or off ledges.
fn validated_blink_pos(
    collision: &crate::collision::CollisionWorld,
    origin: Vec3,
    ppos: Vec3,
    to_player: Vec3,
    behind_dist: f32,
    radius: f32,
) -> Option<Vec3> {
    let perp = Vec3::new(-to_player.z, 0.0, to_player.x);
    let candidates = [
        ppos - to_player * behind_dist,
        ppos + perp * behind_dist,
        ppos - perp * behind_dist,
        ppos + to_player * behind_dist,
    ];
    for cand in candidates {
        let Some(gy) = collision.try_sample_walkable(cand.x, cand.z, ppos.y, 1.4, 1.4) else {
            continue;
        };
        if collision.is_point_blocked(cand.x, gy + 0.5, cand.z) {
            continue;
        }
        // Step lightly from a tiny offset so circle-vs-AABB/wall pushes clear of edges.
        let grounded = Vec3::new(cand.x, gy, cand.z);
        let settled = collision.move_and_slide(grounded, [0.001, 0.0], radius);
        if !collision.is_point_blocked(settled.x, settled.y + 0.5, settled.z)
            && settled.distance(origin) > 1.0
        {
            return Some(settled);
        }
    }
    None
}

/// Execute specialized AI role & Champion EliteAffix abilities for regular/Champion monsters.
#[allow(clippy::too_many_arguments)]
fn execute_monster_role_skill(
    e: &mut crate::Entity,
    ppos: Vec3,
    to_player: Vec3,
    d: f32,
    collision: &crate::collision::CollisionWorld,
    projectiles: &mut Vec<Projectile>,
    telegraphs: &mut Vec<AoETelegraph>,
    callouts: &mut Vec<(Vec3, &'static str, [f32; 4])>,
    heals: &mut Vec<(Vec3, f32)>,
    summons: &mut Vec<(Vec3, usize)>,
) -> bool {
    let origin = e.transform.position;
    let dmg = e.damage.max(8.0);

    // Teleporter champion affix: blinks to a validated walkable tile beside/behind hero!
    if e.elite_affix == Some(crate::EliteAffix::Teleporter) && d > 3.2 && d < 11.0 {
        if let Some(safe) = validated_blink_pos(collision, origin, ppos, to_player, 2.1, e.radius) {
            e.transform.position = safe;
            callouts.push((safe, "BLINK!", [0.68, 0.46, 1.0, 1.0]));
            e.ai_skill_cooldown = 5.2;
            return true;
        }
    }

    match e.ai_role {
        crate::MonsterAiRole::RangedCaster => {
            if d < 11.5 {
                let is_ice = e.elite_affix == Some(crate::EliteAffix::Frostbound)
                    || e.elem_armor[1] > e.elem_armor[0];
                let (elem, col, debuff) = if is_ice {
                    (
                        crate::Element::Ice,
                        [0.42, 0.86, 1.0, 1.0],
                        Some((BuffKind::Freeze, 2.2, 0.30)),
                    )
                } else {
                    (
                        crate::Element::Fire,
                        [1.0, 0.48, 0.16, 1.0],
                        Some((BuffKind::Burn, 2.5, 3.5)),
                    )
                };
                projectiles.push(Projectile {
                    owner: e.id,
                    faction: Faction::Hostile,
                    pos: origin + Vec3::new(0.0, 1.05, 0.0) + to_player * 0.65,
                    vel: to_player * 12.2,
                    radius: 0.36,
                    damage: dmg * 0.95,
                    knockback: 2.2,
                    lifetime: 1.35,
                    debuff,
                    color: col,
                    element: elem,
                    ..Default::default()
                });
                e.ai_skill_cooldown = if e.tier == MonsterTier::Champion {
                    2.2
                } else {
                    2.85
                };
                return true;
            }
        }
        crate::MonsterAiRole::Charger => {
            if d > 3.0 && d < 9.5 {
                e.knockback_vel = to_player * 14.0;
                callouts.push((origin, "CHARGE!", [1.0, 0.64, 0.20, 1.0]));
                e.ai_skill_cooldown = 4.4;
                return true;
            }
        }
        crate::MonsterAiRole::Bomber => {
            if d < 2.3 {
                callouts.push((origin, "DETONATE!", [1.0, 0.34, 0.12, 1.0]));
                telegraphs.push(AoETelegraph {
                    owner: e.id,
                    faction: Faction::Hostile,
                    center: origin,
                    radius: 2.8,
                    elapsed: 0.0,
                    duration: 0.65,
                    damage: dmg * 1.9,
                    color: [1.0, 0.32, 0.10, 1.0],
                    debuff: Some((BuffKind::Burn, 2.5, 4.0)),
                });
                e.ai_skill_cooldown = 5.0;
                return true;
            }
        }
        crate::MonsterAiRole::Summoner => {
            if d < 10.5 {
                callouts.push((origin, "SUMMON!", [0.76, 0.40, 1.0, 1.0]));
                summons.push((origin, 1));
                e.ai_skill_cooldown = 7.5;
                return true;
            }
        }
        crate::MonsterAiRole::Assassin => {
            if d > 3.4 && d < 9.5 {
                if let Some(safe) =
                    validated_blink_pos(collision, origin, ppos, to_player, 1.65, e.radius)
                {
                    e.transform.position = safe;
                    callouts.push((safe, "AMBUSH!", [0.92, 0.34, 0.96, 1.0]));
                    e.ai_skill_cooldown = 5.0;
                    return true;
                }
            }
        }
        crate::MonsterAiRole::Healer => {
            if d < 10.5 {
                callouts.push((origin, "MEND!", [0.36, 0.98, 0.52, 1.0]));
                heals.push((origin, 0.20));
                e.ai_skill_cooldown = 5.5;
                return true;
            }
        }
        crate::MonsterAiRole::Melee | crate::MonsterAiRole::Shielded => {
            if e.tier == MonsterTier::Champion && d < 9.0 {
                let is_frost = e.elite_affix == Some(crate::EliteAffix::Frostbound);
                let col = if is_frost {
                    [0.42, 0.86, 1.0, 1.0]
                } else {
                    [1.0, 0.56, 0.20, 1.0]
                };
                projectiles.push(Projectile {
                    owner: e.id,
                    faction: Faction::Hostile,
                    pos: origin + Vec3::new(0.0, 1.05, 0.0) + to_player * 0.7,
                    vel: to_player * 12.0,
                    radius: 0.4,
                    damage: dmg * 0.9,
                    knockback: 3.0,
                    lifetime: 1.2,
                    debuff: if is_frost {
                        Some((BuffKind::Freeze, 2.2, 0.32))
                    } else {
                        None
                    },
                    color: col,
                    element: if is_frost {
                        crate::Element::Ice
                    } else {
                        crate::Element::Fire
                    },
                    ..Default::default()
                });
                e.ai_skill_cooldown = 3.8;
                return true;
            }
        }
    }
    false
}

/// Trigger equipped Legendary / Unique / Set `ProcKind` effects on hit, on kill, or when struck.
#[allow(clippy::too_many_arguments)]
fn fire_combat_procs(
    world: &mut GameWorld,
    is_offense: bool,
    died: bool,
    attacker: u32,
    target_pos: Vec3,
    base_dmg: f32,
    rng_bits: u32,
    events: &mut Vec<SimEvent>,
) {
    if world.in_proc || world.derived.active_procs.is_empty() {
        return;
    }
    let Some(pid) = world.player_id else {
        return;
    };
    let procs = world.derived.active_procs.clone();
    world.in_proc = true;
    for (idx, pk) in procs.into_iter().enumerate() {
        let roll =
            ((rng_bits.wrapping_add((idx as u32).wrapping_mul(2654435761)) >> 5) % 100) as f32;
        if is_offense {
            match pk {
                crate::ProcKind::MeteorStrike if roll < 18.0 => {
                    world.push_floating_text(
                        target_pos + Vec3::new(0.0, 2.4, 0.0),
                        "METEOR!",
                        [1.0, 0.40, 0.12, 1.0],
                    );
                    world.particles.spawn_burst(
                        target_pos + Vec3::new(0.0, 0.8, 0.0),
                        24,
                        [1.0, 0.40, 0.12, 1.0],
                        6.2,
                    );
                    apply_aoe_damage_elem(
                        world,
                        pid,
                        Faction::Player,
                        target_pos,
                        3.4,
                        (base_dmg * 1.25).max(16.0),
                        4.5,
                        crate::Element::Fire,
                        events,
                    );
                }
                crate::ProcKind::ChainLightning if roll < 22.0 => {
                    world.push_floating_text(
                        target_pos + Vec3::new(0.0, 2.3, 0.0),
                        "CHAIN!",
                        [0.46, 0.88, 1.0, 1.0],
                    );
                    let nearby: Vec<(u32, Vec3)> = world
                        .entities
                        .iter()
                        .filter(|e| {
                            e.is_alive()
                                && e.faction == Faction::Hostile
                                && e.transform.position.distance(target_pos) <= 6.2
                        })
                        .take(3)
                        .map(|e| (e.id, e.transform.position))
                        .collect();
                    for (nid, npos) in nearby {
                        world.particles.spawn_burst(
                            npos + Vec3::new(0.0, 0.9, 0.0),
                            10,
                            [0.46, 0.88, 1.0, 1.0],
                            4.0,
                        );
                        apply_direct_damage_elem(
                            world,
                            pid,
                            nid,
                            (base_dmg * 0.65).max(10.0),
                            Vec3::ZERO,
                            false,
                            crate::Element::Electric,
                            events,
                        );
                    }
                }
                crate::ProcKind::FrostNova if roll < 18.0 => {
                    world.push_floating_text(
                        target_pos + Vec3::new(0.0, 2.3, 0.0),
                        "FROST NOVA!",
                        [0.42, 0.88, 1.0, 1.0],
                    );
                    world.particles.spawn_burst(
                        target_pos + Vec3::new(0.0, 0.7, 0.0),
                        20,
                        [0.42, 0.88, 1.0, 1.0],
                        5.4,
                    );
                    apply_aoe_damage_elem(
                        world,
                        pid,
                        Faction::Player,
                        target_pos,
                        3.6,
                        (base_dmg * 0.70).max(10.0),
                        2.5,
                        crate::Element::Ice,
                        events,
                    );
                    for e in &mut world.entities {
                        if e.is_alive()
                            && e.faction == Faction::Hostile
                            && e.transform.position.distance(target_pos) <= 3.6 + e.radius
                        {
                            e.apply_buff(BuffKind::Freeze, 2.6, 0.40);
                        }
                    }
                }
                crate::ProcKind::VenomCloud if died && roll < 38.0 => {
                    world.push_floating_text(
                        target_pos + Vec3::new(0.0, 2.3, 0.0),
                        "VENOM CLOUD!",
                        [0.36, 0.96, 0.36, 1.0],
                    );
                    if world.hazards.len() >= 6 {
                        world.hazards.remove(0);
                    }
                    world.hazards.push(GroundHazard {
                        owner: pid,
                        pos: target_pos,
                        radius: 3.0,
                        remaining: 4.0,
                        tick_accum: 0.65,
                        damage: (base_dmg * 0.42).max(8.0),
                        element: crate::Element::Poison,
                        color: [0.36, 0.96, 0.36, 1.0],
                    });
                }
                crate::ProcKind::LifeLeechBurst if roll < 24.0 => {
                    if let Some(p) = world.player_mut() {
                        let heal = (p.max_hp * 0.07).max(8.0);
                        p.hp = (p.hp + heal).min(p.max_hp);
                        let pp = p.transform.position;
                        world.push_floating_text(
                            pp + Vec3::new(0.0, 2.3, 0.0),
                            format!("+{:.0} LEECH", heal.round()),
                            [0.98, 0.32, 0.56, 1.0],
                        );
                    }
                }
                crate::ProcKind::SummonSpirit if died && roll < 28.0 => {
                    let active_summons = world
                        .entities
                        .iter()
                        .filter(|e| e.summon_ttl.is_some() && e.is_alive())
                        .count();
                    if active_summons < 4 {
                        world.push_floating_text(
                            target_pos + Vec3::new(0.0, 2.3, 0.0),
                            "SPIRIT!",
                            [0.72, 0.94, 1.0, 1.0],
                        );
                        events.push(SimEvent::SkillCast {
                            skill_id: "wolfshade".into(),
                            rank: 1,
                            pos: target_pos,
                            color: [0.72, 0.94, 1.0, 1.0],
                        });
                    }
                }
                crate::ProcKind::ChaosRift if roll < 16.0 => {
                    world.push_floating_text(
                        target_pos + Vec3::new(0.0, 2.4, 0.0),
                        "CHAOS RIFT!",
                        [0.86, 0.36, 1.0, 1.0],
                    );
                    for i in 0..4 {
                        let a = (i as f32) * (PI * 0.5) + (rng_bits as f32) * 0.01;
                        let dir = Vec3::new(a.sin(), 0.0, a.cos());
                        world.spawn_projectile(Projectile {
                            owner: pid,
                            faction: Faction::Player,
                            pos: target_pos + Vec3::new(0.0, 0.95, 0.0) + dir * 0.5,
                            vel: dir * 15.0,
                            radius: 0.36,
                            damage: (base_dmg * 0.65).max(10.0),
                            knockback: 2.5,
                            lifetime: 0.9,
                            homing: true,
                            color: [0.86, 0.36, 1.0, 1.0],
                            element: crate::Element::Electric,
                            ..Default::default()
                        });
                    }
                }
                _ => {}
            }
        } else {
            // Defensive trigger procs when the player takes damage!
            match pk {
                crate::ProcKind::ThornsReflect => {
                    let reflect = (base_dmg * 0.55).max(8.0);
                    apply_direct_damage_elem(
                        world,
                        pid,
                        attacker,
                        reflect,
                        Vec3::ZERO,
                        false,
                        crate::Element::Physical,
                        events,
                    );
                }
                crate::ProcKind::FrostNova if roll < 22.0 => {
                    world.particles.spawn_burst(
                        target_pos + Vec3::new(0.0, 0.8, 0.0),
                        16,
                        [0.42, 0.88, 1.0, 1.0],
                        5.0,
                    );
                    apply_aoe_damage_elem(
                        world,
                        pid,
                        Faction::Player,
                        target_pos,
                        3.4,
                        (base_dmg * 0.65).max(8.0),
                        3.0,
                        crate::Element::Ice,
                        events,
                    );
                }
                _ => {}
            }
        }
    }
    world.in_proc = false;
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
        // Boomerang return arc (e.g., Outlander Shadowshot): reverses velocity back toward owner!
        if pr.boomerang_return_at > 0.0 && pr.lifetime <= pr.boomerang_return_at {
            pr.boomerang_return_at = 0.0;
            pr.hit_ids.clear();
            let spd = pr.vel.length().max(12.0);
            if let Some(op) = world
                .entities
                .iter()
                .find(|e| e.id == pr.owner)
                .map(|e| e.transform.position)
            {
                let back = Vec3::new(op.x - pr.pos.x, 0.0, op.z - pr.pos.z)
                    .normalize_or(-Vec3::new(pr.vel.x, 0.0, pr.vel.z).normalize_or(Vec3::Z));
                pr.vel = back * spd;
            } else {
                pr.vel = -pr.vel;
            }
        }
        // Homing steering (Prismatic Bolt, Wolfpack, Chaos Rift)!
        if pr.homing {
            let speed = pr.vel.length().max(10.0);
            if let Some(tpos) = world
                .entities
                .iter()
                .filter(|e| {
                    e.id != pr.owner
                        && e.is_alive()
                        && !e.hidden
                        && !e.invulnerable
                        && e.faction != pr.faction
                        && e.faction != Faction::Neutral
                        && !pr.hit_ids.contains(&e.id)
                })
                .map(|e| (e.transform.position.distance(pr.pos), e.transform.position))
                .filter(|(d, _)| *d < 12.5)
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, p)| p)
            {
                let cur_dir = Vec3::new(pr.vel.x, 0.0, pr.vel.z).normalize_or(Vec3::Z);
                let want =
                    Vec3::new(tpos.x - pr.pos.x, 0.0, tpos.z - pr.pos.z).normalize_or(cur_dir);
                let steered = (cur_dir + want * (dt * 7.5)).normalize_or(want);
                pr.vel = steered * speed;
            }
        }

        pr.pos += pr.vel * dt;
        world.particles.spawn_burst(pr.pos, 1, pr.color, 0.8);
        if world
            .collision
            .is_point_blocked(pr.pos.x, pr.pos.y, pr.pos.z)
        {
            world.particles.spawn_burst(pr.pos, 8, pr.color, 3.6);
            if pr.aoe_radius > 0.1 {
                apply_aoe_damage_filtered(
                    world,
                    pr.owner,
                    pr.faction,
                    pr.pos,
                    pr.aoe_radius,
                    pr.damage,
                    pr.knockback,
                    pr.debuff,
                    pr.element,
                    &mut pr.hit_ids,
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
                apply_aoe_damage_filtered(
                    world,
                    pr.owner,
                    pr.faction,
                    pr.pos,
                    pr.aoe_radius,
                    pr.damage,
                    pr.knockback,
                    pr.debuff,
                    pr.element,
                    &mut pr.hit_ids,
                    events,
                );
                for tid in hit_targets {
                    if !pr.hit_ids.contains(&tid) {
                        pr.hit_ids.push(tid);
                    }
                }
                world.particles.spawn_burst(pr.pos, 14, pr.color, 4.8);
                if !pr.piercing && pr.bounces == 0 {
                    continue;
                }
            } else {
                let dir = Vec3::new(pr.vel.x, 0.0, pr.vel.z).normalize_or(Vec3::Z);
                for tid in hit_targets {
                    pr.hit_ids.push(tid);
                    apply_direct_damage_elem(
                        world,
                        pr.owner,
                        tid,
                        pr.damage,
                        dir * pr.knockback,
                        false,
                        pr.element,
                        events,
                    );
                    if let Some((bk, dur, mag)) = pr.debuff {
                        if let Some(te) = world
                            .entities
                            .iter_mut()
                            .find(|e| e.id == tid && e.is_alive())
                        {
                            te.apply_buff(bk, dur, mag);
                        }
                    }
                }
                world.particles.spawn_burst(pr.pos, 10, pr.color, 3.8);
            }

            // Ricochet / Glaive Throw bouncing to next living enemy within 8.5m!
            if pr.bounces > 0 {
                let next_target = world
                    .entities
                    .iter()
                    .filter(|e| {
                        e.id != pr.owner
                            && e.is_alive()
                            && !e.hidden
                            && !e.invulnerable
                            && e.faction != pr.faction
                            && e.faction != Faction::Neutral
                            && !pr.hit_ids.contains(&e.id)
                    })
                    .map(|e| (e.transform.position.distance(pr.pos), e.transform.position))
                    .filter(|(d, _)| *d <= 8.5)
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, p)| p);
                if let Some(npos) = next_target {
                    let spd = pr.vel.length().max(14.0);
                    let dir =
                        Vec3::new(npos.x - pr.pos.x, 0.0, npos.z - pr.pos.z).normalize_or(Vec3::Z);
                    pr.vel = dir * spd;
                    pr.bounces -= 1;
                    pr.damage *= 0.90;
                    pr.lifetime = pr.lifetime.max(0.65);
                    keep.push(pr);
                    continue;
                } else if !pr.piercing {
                    continue;
                }
            } else if !pr.piercing && pr.boomerang_return_at <= 0.0 {
                continue;
            }
        }
        keep.push(pr);
    }
    // Preserve any newly spawned projectiles (e.g., Chaos Rift procs fired during hit resolution).
    keep.append(&mut world.projectiles);
    world.projectiles = keep;
}

#[allow(clippy::too_many_arguments)]
fn apply_aoe_damage_filtered(
    world: &mut GameWorld,
    attacker: u32,
    attacker_faction: Faction,
    center: Vec3,
    radius: f32,
    damage: f32,
    knockback: f32,
    debuff: Option<(BuffKind, f32, f32)>,
    element: crate::Element,
    seen_ids: &mut Vec<u32>,
    events: &mut Vec<SimEvent>,
) {
    let targets: Vec<(u32, Vec3)> = world
        .entities
        .iter()
        .filter_map(|e| {
            if e.id == attacker
                || !e.is_alive()
                || e.hidden
                || e.invulnerable
                || e.faction == attacker_faction
                || e.faction == Faction::Neutral
                || seen_ids.contains(&e.id)
            {
                return None;
            }
            let to = Vec3::new(
                e.transform.position.x - center.x,
                0.0,
                e.transform.position.z - center.z,
            );
            let d = to.length();
            if d <= radius + e.radius {
                let dir = if d > 1e-4 { to / d } else { Vec3::Z };
                Some((e.id, dir * knockback))
            } else {
                None
            }
        })
        .collect();
    for (tid, kb) in targets {
        seen_ids.push(tid);
        apply_direct_damage_elem(world, attacker, tid, damage, kb, false, element, events);
        if let Some((bk, dur, mag)) = debuff {
            if let Some(te) = world
                .entities
                .iter_mut()
                .find(|e| e.id == tid && e.is_alive())
            {
                te.apply_buff(bk, dur, mag);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn apply_aoe_damage_elem(
    world: &mut GameWorld,
    attacker: u32,
    attacker_faction: Faction,
    center: Vec3,
    radius: f32,
    damage: f32,
    knockback: f32,
    element: crate::Element,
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
        apply_direct_damage_elem(world, attacker, tid, damage, kb, false, element, events);
    }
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
    apply_aoe_damage_elem(
        world,
        attacker,
        attacker_faction,
        center,
        radius,
        damage,
        knockback,
        crate::Element::Physical,
        events,
    );
}

pub fn apply_direct_damage(
    world: &mut GameWorld,
    attacker: u32,
    target: u32,
    damage: f32,
    knockback_vel: Vec3,
    is_crit: bool,
    events: &mut Vec<SimEvent>,
) -> bool {
    apply_direct_damage_elem(
        world,
        attacker,
        target,
        damage,
        knockback_vel,
        is_crit,
        crate::Element::Physical,
        events,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn apply_direct_damage_elem(
    world: &mut GameWorld,
    attacker: u32,
    target: u32,
    damage: f32,
    knockback_vel: Vec3,
    is_crit: bool,
    element: crate::Element,
    events: &mut Vec<SimEvent>,
) -> bool {
    let Some(idx) = world.entities.iter().position(|e| e.id == target) else {
        return false;
    };
    if !world.entities[idx].is_alive() || world.entities[idx].invulnerable {
        return false;
    }
    let mut final_dmg = damage.max(1.0);
    let was_shocked = world.entities[idx].buff_magnitude(BuffKind::Shock) > 0.0
        || world.entities[idx]
            .buffs
            .iter()
            .any(|b| b.kind == BuffKind::Shock);
    let was_frozen = world.entities[idx]
        .buffs
        .iter()
        .any(|b| b.kind == BuffKind::Freeze);
    // Shocked targets take +25% bonus damage from all sources.
    if was_shocked {
        final_dmg *= 1.25;
    }
    let mut rolled_crit = is_crit;
    let mut rolled_exec = false;
    let mut rolled_shatter = false;
    let is_player_atk = world.player_id == Some(attacker);
    let rng_bits = world.time.to_bits().wrapping_mul(0x9e37_79b9)
        ^ target.wrapping_mul(2654435761)
        ^ attacker.wrapping_mul(2246822519);

    // Authentic Torchlight II Dodge & Shield Block when the hero is hit.
    if world.entities[idx].kind == EntityKind::Player {
        let dodge_roll = (rng_bits % 100) as f32;
        if dodge_roll < world.effective_dodge_chance() {
            let ppos = world.entities[idx].transform.position;
            world.push_floating_text(
                ppos + Vec3::new(0.0, 2.0, 0.0),
                "DODGE!",
                [0.45, 0.92, 1.0, 1.0],
            );
            return false;
        }
        if world.derived.has_shield && world.derived.block_chance > 0.0 {
            let block_roll = ((rng_bits >> 8) % 100) as f32;
            if block_roll < world.derived.block_chance {
                final_dmg = (final_dmg * 0.30).max(1.0);
                let ppos = world.entities[idx].transform.position;
                world.push_floating_text(
                    ppos + Vec3::new(0.0, 2.1, 0.0),
                    "BLOCKED",
                    [0.65, 0.85, 1.0, 1.0],
                );
            }
        }
    }

    if is_player_atk {
        let atk_buff = world
            .player()
            .map(|p| p.buff_magnitude(BuffKind::DamageUp))
            .unwrap_or(0.0);
        let charge_dmg = if world.skills.embermage_overcharged() {
            0.25
        } else if world.skills.berserker_frenzied() {
            0.30
        } else if world.skills.is_frenzied() {
            0.18
        } else {
            0.0
        };
        final_dmg *= 1.0 + atk_buff + charge_dmg;
        // Dual-wield Execute roll (simultaneous twin-weapon strike!).
        if world.derived.dual_wielding && world.derived.execute_chance > 0.0 {
            let exec_roll = ((rng_bits >> 16) % 100) as f32;
            if exec_roll < world.derived.execute_chance {
                rolled_exec = true;
                final_dmg *= 1.65;
            }
        }
    }
    let eff_crit = if is_player_atk && world.skills.berserker_frenzied() {
        100.0
    } else {
        world.effective_crit_chance()
            + if is_player_atk && world.skills.is_frenzied() {
                20.0
            } else {
                0.0
            }
    };
    if !is_crit && is_player_atk && eff_crit > 0.0 {
        let roll = (rng_bits % 100) as f32;
        if roll < eff_crit {
            rolled_crit = true;
            final_dmg *= world.derived.crit_mult.max(1.5);
        } else {
            // Glancing Fumble roll (mitigated by Dexterity).
            let fumble_roll = ((rng_bits >> 12) % 100) as f32;
            if fumble_roll < world.derived.fumble_chance {
                final_dmg = (final_dmg * world.derived.fumble_penalty).max(1.0);
            }
        }
    }
    // Freeze SHATTER: critical strikes on Frozen enemies deal +35% bonus shatter damage!
    if is_player_atk && rolled_crit && was_frozen {
        rolled_shatter = true;
        final_dmg *= 1.35;
    }
    // Blood Hunger / Berserker Frenzy life-on-crit healing!
    if is_player_atk && rolled_crit {
        let leech = world.derived.life_steal
            + if world.skills.berserker_frenzied() {
                0.05
            } else {
                0.0
            };
        if leech > 0.001 {
            if let Some(p) = world.player_mut() {
                let gain = (p.max_hp * leech).max(2.0);
                p.hp = (p.hp + gain).min(p.max_hp);
            }
        }
    }
    // Berserker Shred Armor passive reduces enemy armor on hit!
    if is_player_atk && world.entities[idx].kind == EntityKind::Monster {
        let shred_rank = world.skills.rank("shredarmor");
        if shred_rank > 0 {
            let add_shred = (0.08 + shred_rank as f32 * 0.025).min(0.45);
            let t = &mut world.entities[idx];
            t.armor_shred_pct = (t.armor_shred_pct + add_shred).min(0.65);
            t.armor_shred_timer = 5.0;
        }
    }
    // 5-element armor mitigation on monsters + Shielded frontal block.
    if world.entities[idx].kind == EntityKind::Monster {
        let t = &world.entities[idx];
        let raw_arm = match element {
            crate::Element::Physical => t.phys_armor,
            crate::Element::Fire => t.elem_armor[0],
            crate::Element::Ice => t.elem_armor[1],
            crate::Element::Electric => t.elem_armor[2],
            crate::Element::Poison => t.elem_armor[3],
        };
        let eff_arm = raw_arm * (1.0 - t.armor_shred_pct.clamp(0.0, 0.80));
        if eff_arm > 0.5 {
            let mit = (eff_arm / (eff_arm + 120.0)).clamp(0.0, 0.72);
            final_dmg = (final_dmg * (1.0 - mit)).max(1.0);
        }
        // Shielded monsters block 35% of frontal attacks!
        if t.ai_role == crate::MonsterAiRole::Shielded {
            if let Some(apos) = world
                .entities
                .iter()
                .find(|e| e.id == attacker)
                .map(|e| e.transform.position)
            {
                let to_atk = Vec3::new(
                    apos.x - t.transform.position.x,
                    0.0,
                    apos.z - t.transform.position.z,
                )
                .normalize_or_zero();
                if to_atk.dot(t.forward_xz()) > 0.35 {
                    final_dmg = (final_dmg * 0.65).max(1.0);
                }
            }
        }
    }
    if matches!(
        world.entities[idx].kind,
        EntityKind::Player | EntityKind::Pet
    ) {
        if world.entities[idx].kind == EntityKind::Player {
            let poison_shred = if world.entities[idx]
                .buffs
                .iter()
                .any(|b| b.kind == BuffKind::Poison)
            {
                0.80
            } else {
                1.0
            };
            let eff_player_armor = world.effective_player_armor();
            if eff_player_armor > 0.0 {
                let eff_arm = eff_player_armor * poison_shred;
                let mit = (eff_arm / (eff_arm + 100.0)).clamp(0.0, 0.72);
                final_dmg = (final_dmg * (1.0 - mit)).max(1.0);
            }
        }
        let arm_up = world.entities[idx].buff_magnitude(BuffKind::ArmorUp);
        if arm_up > 0.0 {
            final_dmg = (final_dmg * (1.0 - arm_up.clamp(0.0, 0.65))).max(1.0);
        }
    }
    let target_tier = world.entities[idx].tier;
    let target_affix = world.entities[idx].elite_affix;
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
        e.state_timer = if rolled_crit { 0.26 } else { 0.20 };
        let has_hit = e
            .skeleton_key
            .as_ref()
            .and_then(|k| world.skeletons.get(k))
            .is_some_and(|sk| sk.find_animation("Hit").is_some());
        if has_hit {
            e.anim.play("Hit", false, 0.06);
        }
    }
    if is_player_atk && !is_player {
        if died && target_tier == MonsterTier::Boss {
            world.camera.add_shake(0.62);
            world.hitstop_timer = world.hitstop_timer.max(0.060);
            world.particles.spawn_burst(
                pos + Vec3::new(0.0, 1.2, 0.0),
                32,
                [1.0, 0.78, 0.22, 1.0],
                7.2,
            );
        } else if rolled_crit {
            world.camera.add_shake(0.24);
            world.hitstop_timer = world.hitstop_timer.max(0.038);
        }
    } else if is_player {
        world.camera.add_shake(0.16);
    }
    let col = if is_player {
        [1.0, 0.28, 0.26, 1.0]
    } else if rolled_shatter {
        [0.44, 0.90, 1.0, 1.0]
    } else if rolled_crit {
        [1.0, 0.62, 0.16, 1.0]
    } else {
        [1.0, 0.92, 0.38, 1.0]
    };
    let label = if rolled_shatter {
        format!("-{:.0}! SHATTER", final_dmg.round())
    } else if rolled_exec && rolled_crit {
        format!("-{:.0}!! EXEC", final_dmg.round())
    } else if rolled_exec {
        format!("-{:.0} EXEC", final_dmg.round())
    } else if rolled_crit {
        format!("-{:.0}!", final_dmg.round())
    } else {
        format!("-{:.0}", final_dmg.round())
    };
    world.push_floating_text(pos + Vec3::new(0.0, 1.85, 0.0), label, col);
    if rolled_shatter {
        world.particles.spawn_burst(
            pos + Vec3::new(0.0, 1.0, 0.0),
            16,
            [0.46, 0.92, 1.0, 1.0],
            5.2,
        );
    }
    if is_player_atk && !is_player && world.skills.add_charge(10.0) {
        if let Some(pp) = world.player().map(|p| p.transform.position) {
            world.push_floating_text(
                pp + Vec3::new(0.0, 2.3, 0.0),
                "FRENZY!",
                [1.0, 0.34, 0.24, 1.0],
            );
            world.particles.spawn_burst(
                pp + Vec3::new(0.0, 1.0, 0.0),
                20,
                [1.0, 0.42, 0.16, 1.0],
                5.2,
            );
        }
    }
    events.push(SimEvent::EntityHit {
        attacker,
        target,
        damage: final_dmg,
    });

    // EliteAffix on-hit / on-struck interactions!
    if is_player && !is_player_atk {
        let atk_affix = world
            .entities
            .iter()
            .find(|e| e.id == attacker)
            .and_then(|e| e.elite_affix);
        if atk_affix == Some(crate::EliteAffix::Vampiric) {
            if let Some(m) = world
                .entities
                .iter_mut()
                .find(|e| e.id == attacker && e.is_alive())
            {
                m.hp = (m.hp + final_dmg * 0.30).min(m.max_hp);
            }
        } else if atk_affix == Some(crate::EliteAffix::Frostbound) {
            if let Some(p) = world.player_mut() {
                p.apply_buff(BuffKind::Freeze, 2.0, 0.25);
            }
        }
        fire_combat_procs(
            world, false, died, attacker, pos, final_dmg, rng_bits, events,
        );
    } else if is_player_atk && !is_player {
        // Reflective champion returns 14% damage to player (guarded by `in_proc`).
        if !world.in_proc && target_affix == Some(crate::EliteAffix::Reflective) {
            if let Some(pid) = world.player_id {
                world.in_proc = true;
                apply_direct_damage_elem(
                    world,
                    target,
                    pid,
                    (final_dmg * 0.14).max(2.0),
                    Vec3::ZERO,
                    false,
                    crate::Element::Electric,
                    events,
                );
                world.in_proc = false;
            }
        }
        // Shock-Chain crit: critical strike on a Shocked target arcs 35% Electric damage to 2 nearby foes!
        if !world.in_proc && rolled_crit && was_shocked {
            let chain_ids: Vec<(u32, Vec3)> = world
                .entities
                .iter()
                .filter(|e| {
                    e.id != target
                        && e.is_alive()
                        && e.faction == Faction::Hostile
                        && e.transform.position.distance(pos) <= 4.5
                })
                .take(2)
                .map(|e| (e.id, e.transform.position))
                .collect();
            if !chain_ids.is_empty() {
                world.in_proc = true;
                for (cid, cpos) in chain_ids {
                    world.particles.spawn_burst(
                        cpos + Vec3::new(0.0, 0.9, 0.0),
                        8,
                        [0.52, 0.90, 1.0, 1.0],
                        3.6,
                    );
                    apply_direct_damage_elem(
                        world,
                        attacker,
                        cid,
                        (final_dmg * 0.35).max(4.0),
                        Vec3::ZERO,
                        false,
                        crate::Element::Electric,
                        events,
                    );
                }
                world.in_proc = false;
            }
        }
        fire_combat_procs(
            world, true, died, attacker, pos, final_dmg, rng_bits, events,
        );
    }

    if died {
        if is_player {
            events.push(SimEvent::PlayerDied);
        } else {
            // Molten champion death drops a delayed fiery crater telegraph!
            if target_affix == Some(crate::EliteAffix::Molten) {
                world.spawn_telegraph(AoETelegraph {
                    owner: target,
                    faction: Faction::Hostile,
                    center: pos,
                    radius: 2.8,
                    elapsed: 0.0,
                    duration: 1.05,
                    damage: (final_dmg * 0.55).clamp(14.0, 90.0),
                    color: [1.0, 0.36, 0.12, 1.0],
                    debuff: Some((BuffKind::Burn, 2.5, 4.0)),
                });
            }
            // Outlander Poison Burst passive: slain foes explode in a toxic cloud!
            if is_player_atk {
                let pb = world.skills.all_passive_bonuses();
                if pb.poison_burst_chance > 0.01 {
                    let r = ((rng_bits >> 20) % 100) as f32 * 0.01;
                    if r < pb.poison_burst_chance {
                        world.particles.spawn_burst(
                            pos + Vec3::new(0.0, 0.8, 0.0),
                            18,
                            [0.36, 0.94, 0.36, 1.0],
                            4.8,
                        );
                        let burst_dmg =
                            (world.player().map(|p| p.damage).unwrap_or(20.0) * 0.75).max(8.0);
                        for m in &mut world.entities {
                            if m.id != target
                                && m.is_alive()
                                && m.faction == Faction::Hostile
                                && m.transform.position.distance(pos) <= 3.6 + m.radius
                            {
                                m.apply_buff(BuffKind::Poison, 3.0, burst_dmg * 0.35);
                            }
                        }
                    }
                }
            }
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
    true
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
    apply_melee_arc_ex(
        world,
        attacker,
        attacker_faction,
        origin,
        fwd,
        range,
        damage,
        0.25,
        4.5,
        false,
        events,
    );
}

#[allow(clippy::too_many_arguments)]
fn apply_melee_arc_ex(
    world: &mut GameWorld,
    attacker: u32,
    attacker_faction: Faction,
    origin: Vec3,
    fwd: Vec3,
    range: f32,
    damage: f32,
    min_dot: f32,
    knockback_strength: f32,
    is_finisher: bool,
    events: &mut Vec<SimEvent>,
) {
    let is_player_atk = world.player_id == Some(attacker);
    // Collect targets within the melee arc, then resolve EVERY hit through `apply_direct_damage`
    // so Dodge, Shield Block, Execute, Fumble, Berserker Frenzy 100% crits, life-on-crit,
    // Armor/ArmorUp, Poison Burst, and Charge generation are 100% unified across melee & ranged.
    let targets: Vec<(u32, Vec3, Vec3)> = world
        .entities
        .iter()
        .filter_map(|e| {
            if e.id == attacker
                || !e.is_alive()
                || e.hidden
                || e.invulnerable
                || e.faction == attacker_faction
                || e.faction == Faction::Neutral
            {
                return None;
            }
            let to = Vec3::new(
                e.transform.position.x - origin.x,
                0.0,
                e.transform.position.z - origin.z,
            );
            let dist = to.length();
            if dist > range + e.radius {
                return None;
            }
            let dot = if dist > 1e-4 {
                (to / dist).dot(fwd)
            } else {
                1.0
            };
            if dot < min_dot {
                return None;
            }
            let push_dir = if dist > 1e-4 { to / dist } else { fwd };
            Some((
                e.id,
                push_dir * knockback_strength,
                e.transform.position + Vec3::new(0.0, 0.9, 0.0),
            ))
        })
        .collect();

    let mut landed_positions = Vec::new();
    for (tid, kb, hit_pos) in targets {
        if apply_direct_damage(world, attacker, tid, damage, kb, false, events) {
            landed_positions.push(hit_pos);
        }
    }
    if is_player_atk && !landed_positions.is_empty() && is_finisher {
        world.camera.add_shake(0.20);
        world.hitstop_timer = world.hitstop_timer.max(0.028);
    }
    for hp in landed_positions {
        world.particles.spawn_burst(
            hp,
            if is_finisher { 20 } else { 14 },
            if is_finisher {
                [1.0, 0.86, 0.30, 1.0]
            } else {
                [1.0, 0.78, 0.25, 1.0]
            },
            if is_finisher { 5.4 } else { 4.2 },
        );
    }
}

fn step_telegraphs(world: &mut GameWorld, dt: f32, events: &mut Vec<SimEvent>) {
    if world.telegraphs.is_empty() {
        return;
    }
    let mut ready = Vec::new();
    let mut keep = Vec::with_capacity(world.telegraphs.len());
    for mut tg in std::mem::take(&mut world.telegraphs) {
        tg.elapsed += dt;
        if tg.elapsed >= tg.duration {
            ready.push(tg);
        } else {
            keep.push(tg);
        }
    }
    world.telegraphs = keep;
    for tg in ready {
        world
            .particles
            .spawn_burst(tg.center + Vec3::new(0.0, 0.6, 0.0), 26, tg.color, 6.8);
        world.camera.add_shake(0.36);
        apply_aoe_damage(
            world, tg.owner, tg.faction, tg.center, tg.radius, tg.damage, 6.5, events,
        );
        if let Some((bk, dur, mag)) = tg.debuff {
            for e in &mut world.entities {
                if e.id != tg.owner
                    && e.is_alive()
                    && !e.hidden
                    && !e.invulnerable
                    && e.faction != tg.faction
                    && e.faction != Faction::Neutral
                    && e.transform.position.distance(tg.center) <= tg.radius + e.radius
                {
                    e.apply_buff(bk, dur, mag);
                }
            }
        }
    }
}

fn step_buffs(world: &mut GameWorld, dt: f32, events: &mut Vec<SimEvent>) {
    let mut dot_hits: Vec<(u32, f32, crate::Element)> = Vec::new();
    let mut status_vfx: Vec<(Vec3, [f32; 4])> = Vec::new();
    for e in &mut world.entities {
        if !e.is_alive() || e.buffs.is_empty() {
            continue;
        }
        let epos = e.transform.position + Vec3::new(0.0, 1.05, 0.0);
        e.buffs.retain_mut(|b| {
            b.remaining -= dt;
            if matches!(
                b.kind,
                BuffKind::Burn | BuffKind::Poison | BuffKind::Shock | BuffKind::Freeze
            ) {
                b.tick_accum += dt;
                if b.tick_accum >= 0.65 {
                    b.tick_accum -= 0.65;
                    status_vfx.push((epos, b.kind.color()));
                    if b.magnitude > 0.0 {
                        match b.kind {
                            BuffKind::Burn => {
                                dot_hits.push((e.id, b.magnitude, crate::Element::Fire))
                            }
                            BuffKind::Poison => {
                                dot_hits.push((e.id, b.magnitude, crate::Element::Poison))
                            }
                            BuffKind::Shock => {
                                dot_hits.push((e.id, b.magnitude, crate::Element::Electric))
                            }
                            _ => {}
                        }
                    }
                }
            }
            b.remaining > 0.0
        });
    }
    for (pos, col) in status_vfx {
        world.particles.spawn_burst(pos, 4, col, 2.2);
    }
    let atk = world.player_id.unwrap_or(0);
    for (tid, dmg, elem) in dot_hits {
        apply_direct_damage_elem(world, atk, tid, dmg, Vec3::ZERO, false, elem, events);
    }
}

fn try_cast_player_skill(
    world: &mut GameWorld,
    pid: u32,
    slot: usize,
    origin: Vec3,
    fwd: Vec3,
    events: &mut Vec<SimEvent>,
) {
    let Some(sid) = world
        .skills
        .hotbar
        .get(slot)
        .cloned()
        .filter(|s| !s.is_empty())
    else {
        return;
    };
    let rank = world.skills.rank(&sid);
    if rank == 0 || world.skills.cooldown_remaining(&sid) > 0.0 {
        return;
    }
    let Some(def) = world.skills.get_def(&sid).cloned() else {
        return;
    };
    if def.kind == SkillKind::Passive {
        return;
    }
    let mana = if world.skills.embermage_overcharged() {
        0.0
    } else {
        def.scaled_mana(rank)
    };
    let base_dmg = world.player().map(|p| p.damage).unwrap_or(25.0);
    let has_mp = world.player().is_some_and(|p| p.mp >= mana);
    if !has_mp {
        return;
    }
    // Engineer Charge Orb empowerment:
    // - Forcefield consumes 1..5 Charge Orbs for multi-orb shield scaling (up to 63% mitigation & 27s)
    // - Other consumers spend 1 Charge Orb for +45% empowered blast/splinters.
    let forcefield_orbs = if sid == "forcefield" {
        world.skills.consume_all_engineer_orbs()
    } else {
        0
    };
    let engineer_empowered = if sid == "forcefield" {
        forcefield_orbs > 0
    } else {
        def.consumes_engineer_charge() && world.skills.consume_engineer_orb()
    };
    let charge_mult = if sid == "forcefield" && forcefield_orbs > 0 {
        match forcefield_orbs {
            1 => 1.28,
            2 => 1.42,
            3 => 1.54,
            4 => 1.66,
            _ => 1.77,
        }
    } else if engineer_empowered {
        1.45
    } else {
        1.0
    };

    let mut heal_amt = 0.0f32;
    if let Some(p) = world.player_mut() {
        p.mp = (p.mp - mana).max(0.0);
        p.anim.play("Attack", false, 0.06);
        if def.heal_frac > 0.0 {
            let heal = p.max_hp * def.heal_frac * (1.0 + (rank - 1) as f32 * 0.08) * charge_mult;
            p.hp = (p.hp + heal).min(p.max_hp);
            heal_amt = heal;
        }
        if let Some((bk, dur, mag)) = def.buff {
            let scaled_dur = if sid == "forcefield" {
                dur + forcefield_orbs as f32 * 3.0
            } else {
                dur
            };
            let scaled_mag = if bk == BuffKind::ArmorUp {
                (mag * charge_mult).min(0.64)
            } else {
                mag * charge_mult
            };
            p.apply_buff(bk, scaled_dur, scaled_mag);
        }
    }
    // Charged Forcefield also shields the player's Pet!
    if sid == "forcefield" && forcefield_orbs > 0 {
        if let Some(pet_id) = world.pet_id {
            if let Some(pet) = world.entities.iter_mut().find(|e| e.id == pet_id) {
                pet.apply_buff(
                    BuffKind::ArmorUp,
                    12.0 + forcefield_orbs as f32 * 3.0,
                    (0.36 * charge_mult).min(0.64),
                );
            }
        }
    }
    if engineer_empowered {
        let lbl = if sid == "forcefield" {
            format!("FORCEFIELD x{forcefield_orbs}!")
        } else {
            "CHARGED!".into()
        };
        world.push_floating_text(
            origin + Vec3::new(0.0, 2.3, 0.0),
            lbl,
            [1.0, 0.68, 0.18, 1.0],
        );
    }
    if heal_amt > 0.5 {
        world.push_floating_text(
            origin + Vec3::new(0.0, 2.0, 0.0),
            format!("+{:.0}", heal_amt.round()),
            [0.42, 0.96, 0.48, 1.0],
        );
    }
    world.skills.start_cooldown(&sid, def.scaled_cooldown(rank));
    let col = def.element.color();
    let tier = crate::skills::SkillDef::tier_level(rank);
    // Mobility / Blink skills physically dash/teleport through walkable terrain before triggering impact.
    let dash_dir_dist: Option<(Vec3, f32)> = if def.kind == SkillKind::Blink {
        if sid == "dash" {
            Some((-fwd, def.range.clamp(3.6, 5.5))) // Outlander Rune Vault backflip
        } else {
            Some((fwd, def.range.clamp(4.2, 7.2)))
        }
    } else {
        None
    };
    let mut cast_origin = origin;
    if let Some((ddir, total_dist)) = dash_dir_dist {
        let steps = 6usize;
        let step_len = total_dist / steps as f32;
        let mut cur = origin;
        for s_i in 0..steps {
            cur = world
                .collision
                .move_and_slide(cur, [ddir.x * step_len, ddir.z * step_len], 0.45);
            if s_i % 2 == 0 {
                world
                    .particles
                    .spawn_burst(cur + Vec3::new(0.0, 0.85, 0.0), 6, col, 2.8);
            }
        }
        if let Some(p) = world.player_mut() {
            p.transform.position = cur;
        }
        cast_origin = cur;
    }
    let elem_bonus = if def.element != crate::Element::Physical {
        1.0 + world.derived.elem_bonus * 0.005
    } else {
        1.0
    };
    let dmg = base_dmg * def.scaled_mult(rank) * elem_bonus * charge_mult;
    let eff_rad = def.scaled_radius(rank);
    let debuff = def.element.debuff().map(|bk| match bk {
        BuffKind::Freeze => (bk, 2.8, 0.38),
        _ => (bk, 3.0, (dmg * 0.18).max(4.0)),
    });
    let yaw = fwd.x.atan2(fwd.z);
    let armor_shred_skill = matches!(sid.as_str(), "howl" | "raze" | "eviscerate" | "sunder");
    match def.kind {
        SkillKind::MeleeArc => {
            let impact_center = cast_origin + fwd * (def.range * 0.55);
            let impact_rad = eff_rad.max(2.0);
            world.particles.spawn_burst(
                cast_origin + fwd * 1.4 + Vec3::new(0.0, 0.9, 0.0),
                18,
                col,
                5.2,
            );
            apply_aoe_damage_elem(
                world,
                pid,
                Faction::Player,
                impact_center,
                impact_rad,
                dmg,
                5.5,
                def.element,
                events,
            );
            if armor_shred_skill {
                for e in &mut world.entities {
                    if e.is_alive()
                        && e.faction == Faction::Hostile
                        && e.transform.position.distance(impact_center) <= impact_rad + e.radius
                    {
                        e.armor_shred_pct = (e.armor_shred_pct + 0.35).min(0.75);
                        e.armor_shred_timer = 6.0;
                    }
                }
            }
            if sid == "flamehammer" {
                // Flame Hammer spawns tier-scaled flaming splinters (extra when Charged!).
                let splinter_n = if engineer_empowered {
                    3 + tier as i32 * 2
                } else if tier >= 1 {
                    1 + tier as i32
                } else {
                    0
                };
                for i in 0..splinter_n {
                    let a = yaw + (i as f32 - (splinter_n as f32 - 1.0) * 0.5) * 0.24;
                    let dir = Vec3::new(a.sin(), 0.0, a.cos());
                    world.spawn_projectile(Projectile {
                        owner: pid,
                        faction: Faction::Player,
                        pos: cast_origin + Vec3::new(0.0, 0.9, 0.0) + dir * 0.8,
                        vel: dir * 15.0,
                        radius: 0.45,
                        damage: dmg * 0.55,
                        knockback: 2.5,
                        lifetime: 0.65,
                        piercing: true,
                        aoe_radius: 1.2,
                        debuff,
                        color: col,
                        element: crate::Element::Fire,
                        ..Default::default()
                    });
                }
            }
        }
        SkillKind::Projectile => {
            let is_glaive = matches!(sid.as_str(), "glaivethrow" | "ricochet" | "glaivesweep");
            let is_boomerang = sid == "shadowshot";
            let is_homing = matches!(sid.as_str(), "prismaticbolt" | "wolfpack");
            let life = (def.range / 17.5).clamp(0.55, 1.6);
            world.spawn_projectile(Projectile {
                owner: pid,
                faction: Faction::Player,
                pos: cast_origin + Vec3::new(0.0, 1.05, 0.0) + fwd * 0.7,
                vel: fwd * 17.5,
                radius: 0.42,
                damage: dmg,
                knockback: 4.5,
                lifetime: life,
                piercing: def.aoe_is_piercing(rank) || is_boomerang,
                aoe_radius: eff_rad,
                debuff,
                color: col,
                element: def.element,
                bounces: if is_glaive { 3 + tier } else { 0 },
                homing: is_homing,
                boomerang_return_at: if is_boomerang { life * 0.52 } else { 0.0 },
                ..Default::default()
            });
        }
        SkillKind::MultiShot => {
            let is_prismatic = sid == "prismaticbolt";
            let is_wolfpack = sid == "wolfpack";
            let is_boomerang = sid == "shadowshot";
            let is_bouncing = matches!(
                sid.as_str(),
                "shockbolts" | "arcbeam" | "glaivethrow" | "ricochet"
            );
            let n = if is_prismatic {
                5
            } else {
                def.scaled_count(rank).max(3) as i32
            };
            let spread = (0.20f32 * 5.0 / (n as f32).max(3.0)).clamp(0.11, 0.24);
            let prism_elems = [
                crate::Element::Fire,
                crate::Element::Ice,
                crate::Element::Electric,
                crate::Element::Poison,
                crate::Element::Physical,
            ];
            let life = (def.range / 16.5).clamp(0.55, 1.45);
            for i in 0..n {
                let a = yaw + (i - n / 2) as f32 * spread;
                let dir = Vec3::new(a.sin(), 0.0, a.cos());
                let pelem = if is_prismatic {
                    prism_elems[(i as usize) % prism_elems.len()]
                } else {
                    def.element
                };
                let pcol = if is_prismatic { pelem.color() } else { col };
                let pdeb = if is_prismatic {
                    pelem.debuff().map(|bk| match bk {
                        BuffKind::Freeze => (bk, 2.2, 0.30),
                        _ => (bk, 2.5, (dmg * 0.14).max(3.0)),
                    })
                } else {
                    debuff
                };
                world.spawn_projectile(Projectile {
                    owner: pid,
                    faction: Faction::Player,
                    pos: cast_origin + Vec3::new(0.0, 1.05, 0.0) + dir * 0.65,
                    vel: dir * 16.5,
                    radius: 0.34,
                    damage: dmg,
                    knockback: 2.5,
                    lifetime: life,
                    piercing: def.aoe_is_piercing(rank)
                        || is_boomerang
                        || (eff_rad <= 0.05 && pelem == crate::Element::Ice),
                    aoe_radius: eff_rad,
                    debuff: pdeb,
                    color: pcol,
                    element: pelem,
                    homing: is_prismatic || is_wolfpack,
                    bounces: if is_bouncing { 2 + tier } else { 0 },
                    boomerang_return_at: if is_boomerang { life * 0.52 } else { 0.0 },
                    ..Default::default()
                });
            }
            // Emberquake also leaves a burning magma fissure hazard around the caster!
            if sid == "emberquake" {
                if world.hazards.len() >= 6 {
                    world.hazards.remove(0);
                }
                world.hazards.push(GroundHazard {
                    owner: pid,
                    pos: cast_origin,
                    radius: 3.8,
                    remaining: 4.5,
                    tick_accum: 0.65,
                    damage: dmg * 0.45,
                    element: crate::Element::Fire,
                    color: [1.0, 0.38, 0.12, 1.0],
                });
            }
        }
        SkillKind::AoE | SkillKind::Blink => {
            let center = if def.kind == SkillKind::Blink {
                cast_origin
            } else {
                cast_origin + fwd * (def.range * 0.6).min(6.5)
            };
            let rad = eff_rad.max(2.6);
            world
                .particles
                .spawn_burst(center + Vec3::new(0.0, 0.6, 0.0), 26, col, 6.0);
            apply_aoe_damage_elem(
                world,
                pid,
                Faction::Player,
                center,
                rad,
                dmg,
                5.0,
                def.element,
                events,
            );
            if let Some((bk, dur, mag)) = debuff {
                for e in &mut world.entities {
                    if e.is_alive()
                        && e.faction == Faction::Hostile
                        && e.transform.position.distance(center) <= rad + e.radius
                    {
                        e.apply_buff(bk, dur, mag);
                    }
                }
            }
            if armor_shred_skill {
                for e in &mut world.entities {
                    if e.is_alive()
                        && e.faction == Faction::Hostile
                        && e.transform.position.distance(center) <= rad + e.radius
                    {
                        e.armor_shred_pct = (e.armor_shred_pct + 0.35).min(0.75);
                        e.armor_shred_timer = 6.0;
                    }
                }
            }
        }
        SkillKind::Nova => {
            let rad = eff_rad.max(3.8);
            world
                .particles
                .spawn_burst(cast_origin + Vec3::new(0.0, 0.7, 0.0), 28, col, 6.8);
            apply_aoe_damage_elem(
                world,
                pid,
                Faction::Player,
                cast_origin,
                rad,
                dmg,
                6.5,
                def.element,
                events,
            );
            if let Some((bk, dur, mag)) = debuff {
                for e in &mut world.entities {
                    if e.is_alive()
                        && e.faction == Faction::Hostile
                        && e.transform.position.distance(cast_origin) <= rad + e.radius
                    {
                        e.apply_buff(bk, dur, mag);
                    }
                }
            }
            if armor_shred_skill {
                for e in &mut world.entities {
                    if e.is_alive()
                        && e.faction == Faction::Hostile
                        && e.transform.position.distance(cast_origin) <= rad + e.radius
                    {
                        e.armor_shred_pct = (e.armor_shred_pct + 0.35).min(0.75);
                        e.armor_shred_timer = 6.0;
                    }
                }
            }
        }
        SkillKind::Hazard => {
            let center = if def.range > 0.5 {
                cast_origin + fwd * (def.range * 0.55).min(6.0)
            } else {
                cast_origin
            };
            let rad = eff_rad.max(3.4);
            world
                .particles
                .spawn_burst(center + Vec3::new(0.0, 0.7, 0.0), 22, col, 5.2);
            if world.hazards.len() >= 6 {
                world.hazards.remove(0);
            }
            world.hazards.push(GroundHazard {
                owner: pid,
                pos: center,
                radius: rad,
                remaining: 5.5 + tier as f32 * 1.2,
                tick_accum: 0.65,
                damage: dmg,
                element: def.element,
                color: col,
            });
        }
        SkillKind::Buff | SkillKind::Summon => {
            world
                .particles
                .spawn_burst(cast_origin + Vec3::new(0.0, 1.0, 0.0), 16, col, 3.8);
            if sid == "spell:healall" {
                if let Some(pet_id) = world.pet_id {
                    let mut pet_pos = None;
                    if let Some(pet) = world.entities.iter_mut().find(|e| e.id == pet_id) {
                        if pet.is_alive() {
                            pet.hp = (pet.hp + pet.max_hp * 0.35).min(pet.max_hp);
                            pet_pos = Some(pet.transform.position);
                        }
                    }
                    if let Some(pp) = pet_pos {
                        world.particles.spawn_burst(
                            pp + Vec3::new(0.0, 0.9, 0.0),
                            14,
                            [0.42, 0.96, 0.48, 1.0],
                            3.6,
                        );
                    }
                }
            }
        }
        SkillKind::Passive => {}
    }
    events.push(SimEvent::SkillCast {
        skill_id: sid,
        rank,
        pos: cast_origin,
        color: col,
    });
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

    #[test]
    fn skill_cast_dot_buff_and_boss_ai_work() {
        let mut world = GameWorld::new();
        world.skills.ensure_class(0); // Engineer: flamehammer rank 1 on slot 0
        let mut hero = Entity::new("Hero", EntityKind::Player, Faction::Player, Vec3::ZERO);
        hero.mp = 80.0;
        hero.max_mp = 80.0;
        hero.damage = 30.0;
        hero.facing_yaw = 0.0;
        world.spawn_entity(hero);

        let mut boss = Entity::new(
            "General Grell",
            EntityKind::Monster,
            Faction::Hostile,
            Vec3::new(0.0, 0.0, 2.5),
        );
        boss.hp = 100.0;
        boss.max_hp = 100.0;
        boss.promote_tier(MonsterTier::Boss);
        boss.ai_skill_cooldown = 0.0;
        let boss_id = world.spawn_entity(boss);

        let mut inp = SimInput {
            cast_skill: Some(0),
            ..Default::default()
        };
        let evs = step_gameplay(&mut world, 0.016, &inp);
        assert!(evs.iter().any(
            |e| matches!(e, SimEvent::SkillCast { skill_id, .. } if skill_id == "flamehammer")
        ));
        assert!(world.skills.cooldown_remaining("flamehammer") > 0.5);
        assert!(world.player().unwrap().mp < 80.0);
        // Apply burn debuff and confirm DoT tick damages boss.
        world
            .entities
            .iter_mut()
            .find(|e| e.id == boss_id)
            .unwrap()
            .apply_buff(BuffKind::Burn, 2.0, 15.0);
        let hp_before = world.entities.iter().find(|e| e.id == boss_id).unwrap().hp;
        inp.cast_skill = None;
        for _ in 0..20 {
            step_gameplay(&mut world, 0.05, &inp);
        }
        let hp_after = world.entities.iter().find(|e| e.id == boss_id).unwrap().hp;
        assert!(hp_after < hp_before, "burn DoT should reduce boss HP");
    }

    #[test]
    fn dash_skill_timed_vfx_and_healing_bot_summon() {
        let mut world = GameWorld::new();
        world.skills.ensure_class(0); // Engineer
        world.skills.learn("onslaught");
        world.skills.bind_hotbar(1, "onslaught");
        let mut hero = Entity::new("Hero", EntityKind::Player, Faction::Player, Vec3::ZERO);
        hero.hp = 50.0;
        hero.max_hp = 140.0;
        hero.mp = 100.0;
        hero.max_mp = 100.0;
        hero.facing_yaw = 0.0; // faces +Z
        world.spawn_entity(hero);

        let inp = SimInput {
            cast_skill: Some(1),
            ..Default::default()
        };
        step_gameplay(&mut world, 0.016, &inp);
        let after_dash = world.player().unwrap().transform.position;
        assert!(
            after_dash.z > 3.5,
            "onslaught should dash hero forward along +Z, got {after_dash:?}"
        );

        // Timed particle emitter should emit particles and clean itself up once expired.
        let def = openrunic_formats::particle::ParticleEmitterDef::default();
        world.spawn_timed_emitter(Vec3::ZERO, &[def], 0.25);
        assert_eq!(world.particles.emitters.len(), 1);
        for _ in 0..10 {
            world.step(0.04, &SimInput::default());
        }
        assert!(
            world.particles.emitters.is_empty(),
            "timed skill VFX emitter should expire cleanly"
        );

        // Summoned Healing Bot should pulse healing and despawn after summon_ttl.
        let mut bot = Entity::new("Healing Bot", EntityKind::Pet, Faction::Player, Vec3::ZERO);
        bot.summon_ttl = Some(0.35);
        bot.heal_pulse_timer = 0.05;
        let bot_id = world.spawn_entity(bot);
        assert!(
            world.pet_id.is_none(),
            "temporary summon must not overwrite primary pet_id"
        );
        let hp_before = world.player().unwrap().hp;
        for _ in 0..12 {
            world.step(0.04, &SimInput::default());
        }
        assert!(
            world.player().unwrap().hp > hp_before + 5.0,
            "healing bot pulse should restore player HP"
        );
        assert!(
            !world.entities.iter().any(|e| e.id == bot_id),
            "expired healing bot summon should despawn"
        );
    }

    #[test]
    fn combo_finisher_boss_enrage_telegraph_and_shock_vuln_work() {
        let mut world = GameWorld::new();
        let mut hero = Entity::new("Hero", EntityKind::Player, Faction::Player, Vec3::ZERO);
        hero.damage = 20.0;
        hero.facing_yaw = 0.0;
        hero.sync_rotation_from_yaw();
        hero.hp = 500.0;
        hero.max_hp = 500.0;
        world.spawn_entity(hero);

        let mut boss = Entity::new(
            "General Grell",
            EntityKind::Monster,
            Faction::Hostile,
            Vec3::new(0.0, 0.0, 1.5),
        );
        boss.promote_tier(MonsterTier::Boss);
        boss.hp = 120.0;
        boss.max_hp = 120.0;
        boss.damage = 12.0;
        boss.move_speed = 0.0;
        boss.ai_skill_cooldown = 0.1;
        let bid = world.spawn_entity(boss);

        // 3 consecutive melee attacks should cycle combo_step 0 -> 1 -> 2 (finisher: 1.45x + shake + hitstop).
        let mut damages = Vec::new();
        let mut saw_shake_and_hitstop = false;
        for _ in 0..3 {
            let evs = step_gameplay(
                &mut world,
                0.05,
                &SimInput {
                    attack_pressed: true,
                    ..Default::default()
                },
            );
            let _ = evs;
            for _ in 0..12 {
                let evs = step_gameplay(&mut world, 0.05, &SimInput::default());
                if world.camera.shake_trauma > 0.05 && world.hitstop_timer > 0.0 {
                    saw_shake_and_hitstop = true;
                }
                for ev in evs {
                    if let SimEvent::EntityHit { target, damage, .. } = ev {
                        if target == bid {
                            damages.push(damage);
                        }
                    }
                }
            }
        }
        assert!(damages.len() >= 3, "expected 3 combo hits, got {damages:?}");
        assert!(
            damages[2] > damages[0] * 1.3,
            "3rd-hit finisher should deal ~1.45x damage: {damages:?}"
        );
        assert!(
            saw_shake_and_hitstop,
            "3rd-hit finisher should trigger camera shake and tactile hitstop"
        );

        // Drop boss below 50% HP and step -> should enrage, emit BossEnraged + BossSummonAdds + AoETelegraph.
        if let Some(b) = world.entities.iter_mut().find(|e| e.id == bid) {
            b.hp = b.max_hp * 0.40;
            b.ai_skill_cooldown = 0.0;
            b.attack_cooldown = 5.0;
            b.state = EntityState::Idle;
        }
        let mut saw_enrage = false;
        let mut saw_summon = false;
        let mut saw_telegraph = false;
        let hero_hp_before = world.player().unwrap().hp;
        for _ in 0..40 {
            let evs = step_gameplay(&mut world, 0.05, &SimInput::default());
            if !world.telegraphs.is_empty() {
                saw_telegraph = true;
            }
            for ev in evs {
                if matches!(ev, SimEvent::BossEnraged { .. }) {
                    saw_enrage = true;
                }
                if matches!(ev, SimEvent::BossSummonAdds { count: 2, .. }) {
                    saw_summon = true;
                }
            }
        }
        assert!(saw_enrage, "boss below 50% HP should enrage");
        assert!(saw_summon, "enraged boss should emit BossSummonAdds");
        assert!(
            saw_telegraph,
            "enraged boss should spawn AoETelegraph danger rings"
        );
        assert!(
            world.player().unwrap().hp < hero_hp_before,
            "expired telegraph should detonate and damage player standing inside"
        );

        // Shock vulnerability (+25% damage taken).
        let mut dummy = Entity::new(
            "Dummy",
            EntityKind::Monster,
            Faction::Hostile,
            Vec3::new(4.0, 0.0, 0.0),
        );
        dummy.hp = 200.0;
        dummy.max_hp = 200.0;
        dummy.apply_buff(BuffKind::Shock, 5.0, 0.0);
        let did = world.spawn_entity(dummy);
        let mut evs = Vec::new();
        let pid = world.player_id.unwrap();
        apply_direct_damage(&mut world, pid, did, 20.0, Vec3::ZERO, false, &mut evs);
        let dealt = 200.0 - world.entities.iter().find(|e| e.id == did).unwrap().hp;
        assert!(
            dealt >= 24.5,
            "shocked target should take +25% bonus damage, got {dealt}"
        );
    }

    #[test]
    fn melee_arc_honors_shield_block_dodge_frenzy_and_life_on_crit() {
        let mut world = GameWorld::new();
        let mut hero = Entity::new("Hero", EntityKind::Player, Faction::Player, Vec3::ZERO);
        hero.hp = 200.0;
        hero.max_hp = 200.0;
        let pid = world.spawn_entity(hero);

        let mut mob = Entity::new(
            "Brute",
            EntityKind::Monster,
            Faction::Hostile,
            Vec3::new(0.0, 0.0, 1.2),
        );
        let mid = world.spawn_entity(mob.clone());
        let mut evs = Vec::new();

        // 100% block with shield reduces monster melee 100 dmg -> 30 dmg.
        world.derived.has_shield = true;
        world.derived.block_chance = 100.0;
        world.derived.dodge_chance = 0.0;
        world.derived.armor = 0.0;
        apply_melee_arc_ex(
            &mut world,
            mid,
            Faction::Hostile,
            mob.transform.position,
            Vec3::new(0.0, 0.0, -1.0),
            2.5,
            100.0,
            0.0,
            0.0,
            false,
            &mut evs,
        );
        let hp_after_block = world.player().unwrap().hp;
        assert!(
            (hp_after_block - 170.0).abs() < 1.0,
            "shield should block monster melee to 30 dmg, hp={hp_after_block}"
        );
        assert!(world.floating_texts.iter().any(|f| f.text == "BLOCKED"));

        // 100% dodge completely avoids monster melee arc.
        world.derived.dodge_chance = 100.0;
        apply_melee_arc_ex(
            &mut world,
            mid,
            Faction::Hostile,
            mob.transform.position,
            Vec3::new(0.0, 0.0, -1.0),
            2.5,
            100.0,
            0.0,
            0.0,
            false,
            &mut evs,
        );
        assert_eq!(world.player().unwrap().hp, hp_after_block);

        // Berserker Blood Frenzy melee arc guarantees 100% crit + heals via life-on-crit.
        world.skills.ensure_class(3);
        world.skills.add_charge(100.0);
        assert!(world.skills.berserker_frenzied());
        world.derived.crit_chance = 0.0;
        world.derived.crit_mult = 2.0;
        world.derived.fumble_chance = 0.0;
        if let Some(p) = world.player_mut() {
            p.hp = 100.0;
            p.max_hp = 200.0;
        }
        mob.hp = 500.0;
        mob.max_hp = 500.0;
        let target_id = world.spawn_entity(mob);
        apply_melee_arc_ex(
            &mut world,
            pid,
            Faction::Player,
            Vec3::ZERO,
            Vec3::Z,
            2.5,
            50.0,
            0.0,
            0.0,
            false,
            &mut evs,
        );
        let rem_hp = world
            .entities
            .iter()
            .find(|e| e.id == target_id)
            .unwrap()
            .hp;
        assert!(
            500.0 - rem_hp >= 125.0,
            "Berserker Frenzy melee should guarantee crit +30% dmg, dealt {}",
            500.0 - rem_hp
        );
        assert!(
            world.player().unwrap().hp > 100.0,
            "Berserker Frenzy melee crit should heal the hero"
        );
    }

    #[test]
    fn outlander_charge_bonuses_update_dynamically_and_drain() {
        let mut world = GameWorld::new();
        world.skills.ensure_class(1); // Outlander
        world.recompute_player_stats(100.0, 50.0, 20.0, 6.0);
        let base_crit = world.effective_crit_chance();
        let base_dodge = world.effective_dodge_chance();
        assert!(world.effective_charge_speed_bonus().abs() < 1e-4);

        world.skills.add_charge(100.0);
        assert!(world.effective_crit_chance() > base_crit + 9.0);
        assert!(world.effective_dodge_chance() > base_dodge + 9.0);
        assert!(world.effective_charge_speed_bonus() > 0.14);

        for _ in 0..100 {
            world.skills.tick(1.0);
        }
        assert!((world.effective_crit_chance() - base_crit).abs() < 1e-4);
        assert!((world.effective_dodge_chance() - base_dodge).abs() < 1e-4);
        assert!(world.effective_charge_speed_bonus().abs() < 1e-4);
    }

    #[test]
    fn timed_pet_transform_restores_original_appearance_on_expiry() {
        let mut world = GameWorld::new();
        let hero = Entity::new("Hero", EntityKind::Player, Faction::Player, Vec3::ZERO);
        world.spawn_entity(hero);

        let mut pet = Entity::new(
            "Fang",
            EntityKind::Pet,
            Faction::Player,
            Vec3::new(1.0, 0.0, 0.0),
        );
        pet.mesh_key = "media/models/monsters/spider/spider.mesh".into();
        pet.skeleton_key = Some("spider_skel".into());
        pet.pet_transform = Some(crate::PetTransform {
            form_id: 2,
            form_name_en: "Spider".into(),
            form_name_zh: "蜘蛛".into(),
            mesh_key: "media/models/monsters/spider/spider.mesh".into(),
            orig_mesh_key: "media/models/pets/wolf/wolf.mesh".into(),
            orig_skeleton_key: Some("wolf_skel".into()),
            dmg_mult: 1.3,
            speed_mult: 1.1,
            remaining: Some(0.1),
        });
        assert_eq!(
            crate::PetTransform::decode_compact(
                &pet.pet_transform.as_ref().unwrap().encode_compact()
            ),
            Some((2, Some(0.1)))
        );
        let pet_id = world.spawn_entity(pet);

        let evs = step_gameplay(&mut world, 0.2, &SimInput::default());
        assert!(evs
            .iter()
            .any(|e| matches!(e, SimEvent::PetTransformExpired { pet_id: id } if *id == pet_id)));
        let p = world.pet().unwrap();
        assert!(p.pet_transform.is_none());
        assert_eq!(p.mesh_key, "media/models/pets/wolf/wolf.mesh");
        assert_eq!(p.skeleton_key.as_deref(), Some("wolf_skel"));
    }

    #[test]
    fn hero_learned_spell_scrolls_cast_and_forcefield_charge_scales() {
        let mut world = GameWorld::new();
        let mut hero = Entity::new("Hero", EntityKind::Player, Faction::Player, Vec3::ZERO);
        hero.hp = 60.0;
        hero.max_hp = 100.0;
        hero.mp = 100.0;
        hero.max_mp = 100.0;
        hero.damage = 25.0;
        world.spawn_entity(hero);

        let mut pet = Entity::new(
            "Wolf",
            EntityKind::Pet,
            Faction::Player,
            Vec3::new(1.0, 0.0, 0.0),
        );
        pet.hp = 40.0;
        pet.max_hp = 100.0;
        world.spawn_entity(pet);

        world.skills.ensure_class(0); // Engineer
        assert!(world.skills.learn_spell_scroll("fireball", false));
        assert!(world.skills.learn_spell_scroll("healall", false));
        assert_eq!(world.skills.hotbar[1], "spell:fireball");
        assert_eq!(world.skills.hotbar[2], "spell:healall");

        let evs1 = step_gameplay(
            &mut world,
            0.016,
            &SimInput {
                cast_skill: Some(1),
                ..Default::default()
            },
        );
        assert!(evs1.iter().any(
            |e| matches!(e, SimEvent::SkillCast { skill_id, .. } if skill_id == "spell:fireball")
        ));
        assert!(
            !world.projectiles.is_empty(),
            "Fireball scroll should spawn projectile"
        );

        let evs2 = step_gameplay(
            &mut world,
            0.016,
            &SimInput {
                cast_skill: Some(2),
                ..Default::default()
            },
        );
        assert!(evs2.iter().any(
            |e| matches!(e, SimEvent::SkillCast { skill_id, .. } if skill_id == "spell:healall")
        ));
        assert!(world.player().unwrap().hp > 90.0);
        assert!(world.pet().unwrap().hp > 70.0);

        // Verify uncharged vs Charge-empowered Forcefield ArmorUp scaling stays distinct below 0.65 cap.
        world.skills.skill_points = 1;
        assert!(world.skills.learn("forcefield"));
        assert!(world.skills.bind_hotbar(0, "forcefield"));
        world.skills.charge = 0.0;
        step_gameplay(
            &mut world,
            0.016,
            &SimInput {
                cast_skill: Some(0),
                ..Default::default()
            },
        );
        let uncharged_arm = world.player().unwrap().buff_magnitude(BuffKind::ArmorUp);
        world.player_mut().unwrap().buffs.clear();
        world.skills.cooldowns.clear();
        world.skills.charge = 40.0; // 2 Engineer orbs
        step_gameplay(
            &mut world,
            0.016,
            &SimInput {
                cast_skill: Some(0),
                ..Default::default()
            },
        );
        let charged_arm = world.player().unwrap().buff_magnitude(BuffKind::ArmorUp);
        assert!(
            charged_arm > uncharged_arm + 0.10 && charged_arm < 0.65,
            "charged Forcefield ({charged_arm}) should exceed uncharged ({uncharged_arm}) below 0.65 cap"
        );
    }

    #[test]
    fn pet_auto_casts_haste_overload_and_skeleton_scrolls_in_combat() {
        let mut world = GameWorld::new();
        let hero = Entity::new("Hero", EntityKind::Player, Faction::Player, Vec3::ZERO);
        world.spawn_entity(hero);
        let pet = Entity::new(
            "Wolf",
            EntityKind::Pet,
            Faction::Player,
            Vec3::new(1.0, 0.0, 0.0),
        );
        let pet_id = world.spawn_entity(pet);
        let mut mob = Entity::new(
            "Goblin",
            EntityKind::Monster,
            Faction::Hostile,
            Vec3::new(3.0, 0.0, 0.0),
        );
        mob.damage = 10.0;
        world.spawn_entity(mob);

        // 1. Haste
        world.skills.pet_spells = vec!["haste".into()];
        step_gameplay(&mut world, 0.05, &SimInput::default());
        assert!(world.player().unwrap().buff_magnitude(BuffKind::Haste) > 0.2);

        // 2. Elemental Overload
        world.skills.pet_spells = vec!["elementaloverload".into()];
        world
            .entities
            .iter_mut()
            .find(|e| e.id == pet_id)
            .unwrap()
            .heal_pulse_timer = 0.0;
        step_gameplay(&mut world, 0.05, &SimInput::default());
        assert!(world.player().unwrap().buff_magnitude(BuffKind::DamageUp) > 0.15);

        // 3. Summon Skeleton
        world.skills.pet_spells = vec!["skeleton".into()];
        world
            .entities
            .iter_mut()
            .find(|e| e.id == pet_id)
            .unwrap()
            .heal_pulse_timer = 0.0;
        let evs = step_gameplay(&mut world, 0.05, &SimInput::default());
        assert!(evs.iter().any(
            |e| matches!(e, SimEvent::SkillCast { skill_id, .. } if skill_id == "spell:skeleton")
        ));
    }

    #[test]
    fn piercing_explosive_projectile_hits_same_target_only_once() {
        let mut world = GameWorld::new();
        let hero = Entity::new("Hero", EntityKind::Player, Faction::Player, Vec3::ZERO);
        let pid = world.spawn_entity(hero);
        let mut mob = Entity::new(
            "Target",
            EntityKind::Monster,
            Faction::Hostile,
            Vec3::new(0.0, 0.0, 1.0),
        );
        mob.hp = 500.0;
        mob.max_hp = 500.0;
        let mid = world.spawn_entity(mob);

        world.spawn_projectile(Projectile {
            id: 0,
            owner: pid,
            faction: Faction::Player,
            pos: Vec3::new(0.0, 0.9, 0.7),
            vel: Vec3::new(0.0, 0.0, 2.0),
            radius: 0.45,
            damage: 25.0,
            knockback: 0.0,
            lifetime: 1.5,
            piercing: true,
            aoe_radius: 1.5,
            debuff: None,
            color: [1.0, 0.5, 0.1, 1.0],
            hit_ids: Vec::new(),
            ..Default::default()
        });

        let mut hit_count = 0usize;
        for _ in 0..20 {
            let evs = step_gameplay(&mut world, 0.03, &SimInput::default());
            hit_count += evs
                .iter()
                .filter(|e| matches!(e, SimEvent::EntityHit { target, .. } if *target == mid))
                .count();
        }
        assert_eq!(
            hit_count, 1,
            "piercing explosive projectile must only hit a target once across overlapping frames"
        );
    }

    #[test]
    fn elem_armor_shred_shatter_bounces_homing_procs_and_boss_ai_work() {
        let mut world = GameWorld::new();
        let mut hero = Entity::new("Hero", EntityKind::Player, Faction::Player, Vec3::ZERO);
        hero.hp = 300.0;
        hero.max_hp = 300.0;
        hero.mp = 200.0;
        hero.max_mp = 200.0;
        hero.damage = 40.0;
        hero.facing_yaw = 0.0;
        let pid = world.spawn_entity(hero);

        // 1. Fire armor mitigates Fire damage; armor_shred_pct reduces that mitigation.
        let mut mob = Entity::new(
            "FireGolem",
            EntityKind::Monster,
            Faction::Hostile,
            Vec3::new(0.0, 0.0, 3.0),
        );
        mob.hp = 500.0;
        mob.max_hp = 500.0;
        mob.elem_armor = [120.0, 0.0, 0.0, 0.0]; // 50% fire reduction
        let mid = world.spawn_entity(mob);
        let mut evs = Vec::new();
        world.derived.crit_chance = 0.0;
        world.derived.fumble_chance = 0.0;
        apply_direct_damage_elem(
            &mut world,
            pid,
            mid,
            100.0,
            Vec3::ZERO,
            false,
            crate::Element::Fire,
            &mut evs,
        );
        let dmg_armored = 500.0 - world.entities.iter().find(|e| e.id == mid).unwrap().hp;
        assert!(
            (dmg_armored - 50.0).abs() < 2.0,
            "120 fire armor should mitigate 50% of 100 fire dmg, got {dmg_armored}"
        );
        world
            .entities
            .iter_mut()
            .find(|e| e.id == mid)
            .unwrap()
            .armor_shred_pct = 0.50;
        let hp_before_shred = world.entities.iter().find(|e| e.id == mid).unwrap().hp;
        apply_direct_damage_elem(
            &mut world,
            pid,
            mid,
            100.0,
            Vec3::ZERO,
            false,
            crate::Element::Fire,
            &mut evs,
        );
        let dmg_shredded =
            hp_before_shred - world.entities.iter().find(|e| e.id == mid).unwrap().hp;
        assert!(
            dmg_shredded > dmg_armored + 12.0,
            "50% shredded armor should take more damage ({dmg_shredded} vs {dmg_armored})"
        );

        // 2. Freeze SHATTER crit (+35% bonus).
        world
            .entities
            .iter_mut()
            .find(|e| e.id == mid)
            .unwrap()
            .apply_buff(BuffKind::Freeze, 4.0, 0.35);
        let hp_pre_shatter = world.entities.iter().find(|e| e.id == mid).unwrap().hp;
        apply_direct_damage_elem(
            &mut world,
            pid,
            mid,
            100.0,
            Vec3::ZERO,
            true,
            crate::Element::Ice,
            &mut evs,
        );
        let dmg_shatter = hp_pre_shatter - world.entities.iter().find(|e| e.id == mid).unwrap().hp;
        assert!(
            dmg_shatter >= 134.0,
            "crit on Frozen target should shatter for +35%, got {dmg_shatter}"
        );
        assert!(world
            .floating_texts
            .iter()
            .any(|f| f.text.contains("SHATTER")));

        // 3. Bouncing Glaive Throw hits 2 enemies in sequence.
        let mut mob2 = Entity::new(
            "GoblinB",
            EntityKind::Monster,
            Faction::Hostile,
            Vec3::new(2.0, 0.0, 3.0),
        );
        mob2.hp = 200.0;
        mob2.max_hp = 200.0;
        let mid2 = world.spawn_entity(mob2);
        world.spawn_projectile(Projectile {
            owner: pid,
            faction: Faction::Player,
            pos: Vec3::new(0.0, 0.9, 2.2),
            vel: Vec3::new(0.0, 0.0, 14.0),
            radius: 0.45,
            damage: 25.0,
            lifetime: 1.5,
            bounces: 2,
            element: crate::Element::Poison,
            ..Default::default()
        });
        for _ in 0..30 {
            step_gameplay(&mut world, 0.03, &SimInput::default());
        }
        assert!(
            world.entities.iter().find(|e| e.id == mid2).unwrap().hp < 200.0,
            "bouncing glaive should ricochet from mob1 to mob2"
        );

        // 4. ThornsReflect proc + Reflective champion do NOT infinitely recurse (`in_proc` guard).
        world.derived.active_procs = vec![
            crate::ProcKind::ThornsReflect,
            crate::ProcKind::MeteorStrike,
            crate::ProcKind::ChainLightning,
        ];
        world
            .entities
            .iter_mut()
            .find(|e| e.id == mid2)
            .unwrap()
            .elite_affix = Some(crate::EliteAffix::Reflective);
        apply_direct_damage_elem(
            &mut world,
            mid2,
            pid,
            20.0,
            Vec3::ZERO,
            false,
            crate::Element::Physical,
            &mut evs,
        );
        assert!(
            !world.in_proc,
            "in_proc guard must reset cleanly after procs"
        );

        // 5. Netherlord 3-phase boss executes specialized multi-phase attacks.
        let mut boss = Entity::new(
            "Netherlord",
            EntityKind::Monster,
            Faction::Hostile,
            Vec3::new(0.0, 0.0, 6.0),
        );
        boss.promote_tier(MonsterTier::Boss);
        boss.boss_profile = crate::BossProfile::from_name("Netherlord");
        boss.hp = 500.0;
        boss.max_hp = 500.0;
        boss.ai_skill_cooldown = 0.0;
        world.spawn_entity(boss);
        step_gameplay(&mut world, 0.05, &SimInput::default());
        assert!(
            world
                .floating_texts
                .iter()
                .any(|f| f.text.contains("NETHER")),
            "Netherlord boss should trigger its custom multi-phase attack script"
        );
    }

    #[test]
    fn codex_p2_regressions_chaos_rift_dot_elements_on_kill_and_pet_armor_up() {
        // 1. Chaos Rift triggered during `step_projectiles` preserves newly spawned projectiles!
        let mut world = GameWorld::new();
        let hero = Entity::new("Hero", EntityKind::Player, Faction::Player, Vec3::ZERO);
        let pid = world.spawn_entity(hero);
        let mut mob = Entity::new(
            "Target",
            EntityKind::Monster,
            Faction::Hostile,
            Vec3::new(0.0, 0.0, 1.0),
        );
        mob.hp = 500.0;
        mob.max_hp = 500.0;
        let mid = world.spawn_entity(mob);
        // Load multiple ChaosRift procs so deterministic roll succeeds reliably.
        world.derived.active_procs = vec![crate::ProcKind::ChaosRift; 16];
        world.spawn_projectile(Projectile {
            owner: pid,
            faction: Faction::Player,
            pos: Vec3::new(0.0, 0.9, 0.7),
            vel: Vec3::new(0.0, 0.0, 12.0),
            radius: 0.45,
            damage: 20.0,
            lifetime: 0.5,
            ..Default::default()
        });
        let mut evs = Vec::new();
        step_projectiles(&mut world, 0.03, &mut evs);
        assert!(
            world.projectiles.len() >= 4,
            "Chaos Rift projectiles spawned during projectile hit resolution must be preserved, got {}",
            world.projectiles.len()
        );

        // 2. Fire ground hazard & Burn DoT respect monster Fire armor, NOT physical armor.
        let mut w2 = GameWorld::new();
        let h2 = Entity::new("Hero", EntityKind::Player, Faction::Player, Vec3::ZERO);
        let p2 = w2.spawn_entity(h2);
        w2.derived.crit_chance = 0.0;
        w2.derived.fumble_chance = 0.0;
        let mut fire_immune = Entity::new(
            "FireMob",
            EntityKind::Monster,
            Faction::Hostile,
            Vec3::new(0.0, 0.0, 2.0),
        );
        fire_immune.hp = 400.0;
        fire_immune.max_hp = 400.0;
        fire_immune.phys_armor = 0.0;
        fire_immune.elem_armor = [120.0, 0.0, 0.0, 0.0]; // 50% fire reduction
        let m_fire = w2.spawn_entity(fire_immune);
        w2.hazards.push(GroundHazard {
            owner: p2,
            pos: Vec3::new(0.0, 0.0, 2.0),
            radius: 3.0,
            remaining: 2.0,
            tick_accum: 0.65,
            damage: 100.0,
            element: crate::Element::Fire,
            color: [1.0, 0.4, 0.1, 1.0],
        });
        let mut ev2 = Vec::new();
        step_hazards(&mut w2, 0.05, &mut ev2);
        let dmg_haz = 400.0 - w2.entities.iter().find(|e| e.id == m_fire).unwrap().hp;
        assert!(
            (dmg_haz - 50.0).abs() < 2.0,
            "Fire hazard must mitigate against Fire armor (50%), got {dmg_haz}"
        );
        // Burn DoT tick also respects Fire armor (50% of 40 = 20).
        w2.entities
            .iter_mut()
            .find(|e| e.id == m_fire)
            .unwrap()
            .buffs
            .clear();
        let hp_pre_dot = w2.entities.iter().find(|e| e.id == m_fire).unwrap().hp;
        w2.entities
            .iter_mut()
            .find(|e| e.id == m_fire)
            .unwrap()
            .apply_buff(BuffKind::Burn, 2.0, 40.0);
        step_buffs(&mut w2, 0.70, &mut ev2);
        let dmg_dot = hp_pre_dot - w2.entities.iter().find(|e| e.id == m_fire).unwrap().hp;
        assert!(
            (dmg_dot - 20.0).abs() < 2.0,
            "Burn DoT must mitigate against Fire armor (50%), got {dmg_dot}"
        );

        // 3. On-kill procs (VenomCloud, SummonSpirit) do NOT fire on non-lethal hits, DO fire on kills!
        w2.derived.active_procs = vec![crate::ProcKind::VenomCloud; 12];
        w2.hazards.clear();
        apply_direct_damage_elem(
            &mut w2,
            p2,
            m_fire,
            10.0,
            Vec3::ZERO,
            false,
            crate::Element::Physical,
            &mut ev2,
        );
        assert!(
            w2.hazards.is_empty(),
            "VenomCloud (on-kill) must NOT trigger on non-lethal hit"
        );
        apply_direct_damage_elem(
            &mut w2,
            p2,
            m_fire,
            5000.0,
            Vec3::ZERO,
            false,
            crate::Element::Physical,
            &mut ev2,
        );
        assert!(
            !w2.hazards.is_empty(),
            "VenomCloud (on-kill) should trigger on lethal kill"
        );

        // 4. Forcefield `ArmorUp` mitigates incoming damage on Pet targets!
        let mut pet = Entity::new("Wolf", EntityKind::Pet, Faction::Player, Vec3::ZERO);
        pet.hp = 200.0;
        pet.max_hp = 200.0;
        pet.apply_buff(BuffKind::ArmorUp, 10.0, 0.50);
        let pet_id = w2.spawn_entity(pet);
        apply_direct_damage_elem(
            &mut w2,
            mid,
            pet_id,
            100.0,
            Vec3::ZERO,
            false,
            crate::Element::Physical,
            &mut ev2,
        );
        let pet_hp = w2.entities.iter().find(|e| e.id == pet_id).unwrap().hp;
        assert!(
            (pet_hp - 150.0).abs() < 1.5,
            "Pet with 50% ArmorUp should only take 50 of 100 damage, hp={pet_hp}"
        );

        // 5. Casting Outlander Shadowshot configures boomerang return arc (`boomerang_return_at > 0`)!
        let mut w3 = GameWorld::new();
        w3.skills.ensure_class(1); // Outlander
        w3.skills.skill_points = 5;
        assert!(w3.skills.learn("shadowshot"));
        assert!(w3.skills.bind_hotbar(0, "shadowshot"));
        let mut h3 = Entity::new("Outlander", EntityKind::Player, Faction::Player, Vec3::ZERO);
        h3.mp = 100.0;
        h3.max_mp = 100.0;
        w3.spawn_entity(h3);
        step_gameplay(
            &mut w3,
            0.016,
            &SimInput {
                cast_skill: Some(0),
                ..Default::default()
            },
        );
        assert!(
            !w3.projectiles.is_empty()
                && w3.projectiles.iter().all(|p| p.boomerang_return_at > 0.0),
            "Shadowshot projectiles must configure boomerang_return_at > 0"
        );

        // 6. Monster blink is rejected when destination is blocked by a solid AABB!
        w3.collision.add_aabb(-10.0, 10.0, -10.0, 10.0);
        assert!(
            validated_blink_pos(
                &w3.collision,
                Vec3::new(0.0, 0.0, 5.0),
                Vec3::ZERO,
                Vec3::new(0.0, 0.0, -1.0),
                2.0,
                0.45
            )
            .is_none(),
            "monster blink must refuse destinations inside blocked geometry"
        );
    }
}
