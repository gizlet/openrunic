//! Pure-CPU isometric ARPG world simulation (zero GPU dependencies).
//!
//! Splits cleanly into:
//! - Core scene & simulation substrate (`scene`, `collision`, `entity`, `camera`, `particles`, `logic`)
//! - Minimal interactive ARPG loop (`gameplay`)
//! - Built-in zero-asset procedural showcase (`demo_scene`)

pub mod camera;
pub mod collision;
pub mod demo_scene;
pub mod entity;
pub mod fog;
pub mod gameplay;
pub mod items;
pub mod logic;
pub mod particles;
pub mod quest;
pub mod scene;
pub mod skills;

use std::collections::HashMap;

use openrunic_formats::math::Vec3;
use openrunic_formats::ogre_mesh::OgreMesh;
use openrunic_formats::ogre_skeleton::OgreSkeleton;
use openrunic_formats::particle::ParticleEmitterDef;

pub use camera::ArpgCamera;
pub use collision::CollisionWorld;
pub use entity::{
    wardrobe_slot, AnimController, BoneAttachment, BossProfile, EliteAffix, Entity, EntityKind,
    EntityState, Faction, ModularPart, MonsterAiRole, PetStance, PetState, PetTransform,
    WeaponAnimStyle,
};
pub use fog::FogOfWar;
pub use gameplay::{InteractTarget, SimEvent, SimInput};
pub use items::{
    fish_form_info, fish_is_stat_boost, pick_loot_slot_tag, roll_caught_fish, roll_gamble_item,
    roll_loot_item, roll_random_affix, roll_specialized_affix, roll_spell_scroll,
    set_display_and_bonuses, spell_scroll_info, upgrade_gem_tier, DerivedStats, EnchantFocus,
    EquipSlot, GroundLoot, ItemInstance, ItemKind, PlayerInventory, ProcKind, Rarity,
    RegisteredSet, RegisteredSetTier, RolledAffix, SetRegistry, StatKind, ALL_EQUIP_SLOTS,
    FISH_RETURN_FORM_ID, MAX_BAG_SLOTS,
};
pub use logic::{
    Affix, DestructibleProp, LockedDoor, LogicGroup, LogicOp, LogicRuntime, LogicWire, SkillEvent,
    SurvivalObjective, Timeline, TriggerBox, WaveRoom, WorldTrap,
};
pub use particles::{Particle, ParticleEmitter, ParticleSystem};
pub use quest::{QuestLog, QuestObjective, QuestState, TutorialTip};
pub use scene::{
    EnvironmentState, Interactable, PointLight, SceneMaterial, StaticBatch, StaticVertex,
    WorldScene,
};
pub use skills::{
    migrate_legacy_skill_id, shared_spell_id, tree_names as skill_tree_names, ActiveBuff, BuffKind,
    Element, MonsterTier, PassiveBonuses, SkillBook, SkillDef, SkillKind, SHARED_SPELL_PREFIX,
};

/// Persistent ground elemental hazard or allied pact zone (`SkillKind::Hazard`).
#[derive(Clone, Debug)]
pub struct GroundHazard {
    pub owner: u32,
    pub pos: Vec3,
    pub radius: f32,
    pub remaining: f32,
    pub tick_accum: f32,
    pub damage: f32,
    pub element: Element,
    pub color: [f32; 4],
}

/// Active physical/magical projectile simulated in [`GameWorld`].
#[derive(Clone, Debug)]
pub struct Projectile {
    pub id: u32,
    pub owner: u32,
    pub faction: Faction,
    pub pos: Vec3,
    pub vel: Vec3,
    pub radius: f32,
    pub damage: f32,
    pub knockback: f32,
    pub lifetime: f32,
    pub piercing: bool,
    pub aoe_radius: f32,
    pub debuff: Option<(BuffKind, f32, f32)>,
    pub color: [f32; 4],
    pub hit_ids: Vec<u32>,
    /// Damage element (tested against target's elemental armor table).
    pub element: Element,
    /// Remaining ricochet / chain bounces (for Glaive Throw, Ricochet, Chain Lightning).
    pub bounces: u8,
    /// When true, gently steers toward the nearest unhit hostile enemy (Prismatic Bolt, Wolfpack).
    pub homing: bool,
    /// When > 0.0, reverses direction back toward owner once `lifetime <= boomerang_return_at`.
    pub boomerang_return_at: f32,
}

impl Default for Projectile {
    fn default() -> Self {
        Self {
            id: 0,
            owner: 0,
            faction: Faction::Player,
            pos: Vec3::ZERO,
            vel: Vec3::Z * 14.0,
            radius: 0.35,
            damage: 10.0,
            knockback: 2.0,
            lifetime: 1.0,
            piercing: false,
            aoe_radius: 0.0,
            debuff: None,
            color: [1.0, 0.85, 0.4, 1.0],
            hit_ids: Vec::new(),
            element: Element::Physical,
            bounces: 0,
            homing: false,
            boomerang_return_at: 0.0,
        }
    }
}

/// World-space floating combat/reward text projected onto the HUD each frame.
/// Active Mapworks endgame scroll modifier governing encounter level, monster stats & rewards.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveMapModifier {
    pub scroll_idx: u8,
    pub ng_plus: u8,
    pub title_en: String,
    pub title_zh: String,
    pub level: u32,
    pub enemy_hp_mult: f32,
    pub enemy_dmg_mult: f32,
    pub enemy_spd_mult: f32,
    pub xp_mult: f32,
    pub gold_mult: f32,
    pub mf_bonus: u32,
    pub extra_champions: bool,
    pub summary_en: String,
    pub summary_zh: String,
}

impl ActiveMapModifier {
    pub fn encode_compact(&self) -> String {
        format!("{}:{}", self.scroll_idx, self.ng_plus)
    }

    pub fn decode_compact(raw: &str) -> Option<(usize, u8)> {
        let (idx_s, ng_s) = raw.trim().split_once(':')?;
        let idx = idx_s.parse::<usize>().ok()?;
        let ng = ng_s.parse::<u8>().ok()?;
        Some((idx, ng))
    }
}

#[derive(Clone, Debug)]
pub struct FloatingText {
    pub pos: Vec3,
    pub text: String,
    pub color: [f32; 4],
    pub age: f32,
    pub lifetime: f32,
}

/// Persistent player progression, appearance, companion & class state carried across zone warps and saves.
#[derive(Clone, Debug)]
pub struct PlayerProfile {
    pub slot: usize,
    pub name: String,
    pub class_id: u8,
    pub class_name: String,
    pub gender: u8, // 0 = Male, 1 = Female
    pub style_id: u8,
    pub pet_id: u8,
    pub pet_name: String,
    pub difficulty: u8, // 0 = Casual, 1 = Normal, 2 = Veteran, 3 = Elite
    /// New Game+ cycle (`0` = NG, `1` = NG+, ..., `5` = NG+++++).
    pub ng_plus: u8,
    pub hardcore: bool,
    pub dead: bool,
    pub weapon_name: String,
    pub level: u32,
    pub xp: u32,
    pub gold: u32,
    pub stat_points: u32,
    pub strength: u32,
    pub dexterity: u32,
    pub focus: u32,
    pub vitality: u32,
    pub potions_hp: u32,
    pub potions_mp: u32,
    pub world_seed: u64,
    pub playtime_secs: f32,
    pub visited_zones: Vec<String>,
    pub opened_props: Vec<u64>,
}

impl Default for PlayerProfile {
    fn default() -> Self {
        Self {
            slot: 0,
            name: "Hero".into(),
            class_id: 3,
            class_name: "Berserker".into(),
            gender: 0,
            style_id: 0,
            pet_id: 0,
            pet_name: "Fang".into(),
            difficulty: 1,
            ng_plus: 0,
            hardcore: false,
            dead: false,
            weapon_name: "Iron Axe".into(),
            level: 1,
            xp: 0,
            gold: 50,
            stat_points: 0,
            strength: 12,
            dexterity: 10,
            focus: 6,
            vitality: 10,
            potions_hp: 3,
            potions_mp: 2,
            world_seed: 2012,
            playtime_secs: 0.0,
            visited_zones: Vec::new(),
            opened_props: Vec::new(),
        }
    }
}

impl PlayerProfile {
    pub fn xp_to_next(&self) -> u32 {
        100 * self.level.max(1)
    }

    pub fn difficulty_label_en(&self) -> &'static str {
        match self.difficulty {
            0 => "Casual",
            1 => "Normal",
            2 => "Veteran",
            _ => "Elite",
        }
    }

    pub fn difficulty_label_zh(&self) -> &'static str {
        match self.difficulty {
            0 => "休闲",
            1 => "普通",
            2 => "老兵",
            _ => "精英",
        }
    }

    pub fn ng_plus_label(&self) -> &'static str {
        match self.ng_plus {
            0 => "",
            1 => "NG+",
            2 => "NG++",
            3 => "NG+++",
            4 => "NG++++",
            _ => "NG+++++",
        }
    }

    pub fn difficulty_multipliers(&self) -> (f32, f32) {
        let (hp, dmg) = match self.difficulty {
            0 => (0.75, 0.70),
            1 => (1.00, 1.00),
            2 => (1.35, 1.35),
            _ => (1.85, 1.80),
        };
        let ng_hp = 1.0 + self.ng_plus as f32 * 0.65;
        let ng_dmg = 1.0 + self.ng_plus as f32 * 0.45;
        (hp * ng_hp, dmg * ng_dmg)
    }

    pub fn add_xp(&mut self, amount: u32) -> bool {
        self.xp += amount;
        let mut leveled = false;
        while self.xp >= self.xp_to_next() {
            self.xp -= self.xp_to_next();
            self.level += 1;
            self.stat_points += 5;
            leveled = true;
        }
        leveled
    }

    pub fn mark_visited(&mut self, zone: &str) {
        if !zone.is_empty()
            && !self
                .visited_zones
                .iter()
                .any(|z| z.eq_ignore_ascii_case(zone))
        {
            self.visited_zones.push(zone.to_string());
        }
    }
}

/// Delayed ground AoE danger zone (telegraphed crimson ring rendered in 3D before detonation).
#[derive(Clone, Debug)]
pub struct AoETelegraph {
    pub owner: u32,
    pub faction: Faction,
    pub center: Vec3,
    pub radius: f32,
    pub damage: f32,
    pub elapsed: f32,
    pub duration: f32,
    pub color: [f32; 4],
    pub debuff: Option<(BuffKind, f32, f32)>,
}

/// Active bidirectional Town Portal standing in the current zone.
#[derive(Clone, Debug)]
pub struct TownPortal {
    pub pos: Vec3,
    pub dest_layout: String,
    pub dest_pos: Option<Vec3>,
    pub label_en: String,
    pub label_zh: String,
}

/// Top-level runtime simulation container.
pub struct GameWorld {
    pub scene: WorldScene,
    pub collision: CollisionWorld,
    pub entities: Vec<Entity>,
    pub projectiles: Vec<Projectile>,
    pub telegraphs: Vec<AoETelegraph>,
    pub hazards: Vec<GroundHazard>,
    pub ground_loot: Vec<GroundLoot>,
    pub town_portal: Option<TownPortal>,
    /// Remembered `(field_layout, field_pos)` when player warped into town via Town Portal.
    pub town_portal_return: Option<(String, Vec3)>,
    /// Active Mapworks modifier preserved across a Town Portal trip so returning restores the map.
    pub town_portal_map: Option<ActiveMapModifier>,
    pub player_id: Option<u32>,
    pub pet_id: Option<u32>,
    pub camera: ArpgCamera,
    pub particles: ParticleSystem,
    pub weather_emitter: Option<usize>,
    pub fog: FogOfWar,
    pub logic: LogicRuntime,
    pub meshes: HashMap<String, OgreMesh>,
    pub skeletons: HashMap<String, OgreSkeleton>,
    pub floating_texts: Vec<FloatingText>,
    pub profile: PlayerProfile,
    pub inventory: PlayerInventory,
    pub derived: DerivedStats,
    /// Hydrated catalog of all 88 Torchlight II Item Sets (`MEDIA/SETS/*.DAT`) + built-ins.
    pub sets: SetRegistry,
    pub skills: SkillBook,
    pub quests: QuestLog,
    pub pet_sell_gold: u32,
    pub pet_sell_count: u32,
    /// Specialty stat-boost fish active buff `(form_id 12..=15, remaining_secs)`.
    pub fish_buff: Option<(u8, f32)>,
    /// Re-entrancy guard preventing trigger proc effects from recursively triggering themselves.
    pub in_proc: bool,
    /// Active Mapworks dungeon scroll modifiers when running a purchased endgame map.
    pub active_map: Option<ActiveMapModifier>,
    pub showcase_mode: bool,
    pub time: f32,
    pub warp_cooldown: f32,
    /// 3-hit melee combo index (`0`, `1`, `2` = cleave finisher) + idle reset timer.
    pub combo_step: u8,
    pub combo_reset_timer: f32,
    /// Brief tactile impact hitstop (`~0.04s`) on crits, finishers, and boss kills.
    pub hitstop_timer: f32,
    pub move_target: Option<Vec3>,
    pub move_path: Vec<Vec3>,
    pub next_entity_id: u32,
}

impl Default for GameWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl GameWorld {
    pub fn new() -> Self {
        Self {
            scene: WorldScene::default(),
            collision: CollisionWorld::new(4.0),
            entities: Vec::new(),
            projectiles: Vec::new(),
            telegraphs: Vec::new(),
            hazards: Vec::new(),
            ground_loot: Vec::new(),
            town_portal: None,
            town_portal_return: None,
            town_portal_map: None,
            player_id: None,
            pet_id: None,
            camera: ArpgCamera::default(),
            particles: ParticleSystem::new(1024),
            weather_emitter: None,
            fog: FogOfWar::default(),
            logic: LogicRuntime::default(),
            meshes: HashMap::new(),
            skeletons: HashMap::new(),
            floating_texts: Vec::new(),
            profile: PlayerProfile::default(),
            inventory: PlayerInventory::default(),
            derived: DerivedStats::default(),
            sets: SetRegistry::default(),
            skills: SkillBook::default(),
            quests: QuestLog::default(),
            pet_sell_gold: 0,
            pet_sell_count: 0,
            fish_buff: None,
            in_proc: false,
            active_map: None,
            showcase_mode: false,
            time: 0.0,
            warp_cooldown: 2.0,
            combo_step: 0,
            combo_reset_timer: 0.0,
            hitstop_timer: 0.0,
            move_target: None,
            move_path: Vec::new(),
            next_entity_id: 1,
        }
    }

    pub fn push_floating_text(&mut self, pos: Vec3, text: impl Into<String>, color: [f32; 4]) {
        if self.floating_texts.len() >= 32 {
            self.floating_texts.remove(0);
        }
        self.floating_texts.push(FloatingText {
            pos,
            text: text.into(),
            color,
            age: 0.0,
            lifetime: 1.05,
        });
    }

    pub fn spawn_projectile(&mut self, mut pr: Projectile) -> u32 {
        let id = self.next_entity_id;
        self.next_entity_id += 1;
        pr.id = id;
        if self.projectiles.len() < 128 {
            self.projectiles.push(pr);
        }
        id
    }

    pub fn spawn_telegraph(&mut self, tg: AoETelegraph) {
        if self.telegraphs.len() < 24 {
            self.telegraphs.push(tg);
        }
    }

    pub fn spawn_ground_loot(&mut self, pos: Vec3, item: Option<ItemInstance>, gold: u32) -> u64 {
        let id = self.next_entity_id as u64 | ((self.ground_loot.len() as u64) << 32);
        self.next_entity_id += 1;
        let (label, color) = if let Some(ref it) = item {
            (it.display_name(false), it.rarity.color())
        } else {
            (format!("{gold} Gold"), [1.0, 0.86, 0.34, 1.0])
        };
        if self.ground_loot.len() >= 64 {
            self.ground_loot.remove(0);
        }
        self.ground_loot.push(GroundLoot {
            id,
            pos,
            item,
            gold,
            label,
            color,
            age: 0.0,
        });
        id
    }

    pub fn recompute_player_stats(
        &mut self,
        base_hp: f32,
        base_mp: f32,
        base_dmg: f32,
        base_spd: f32,
    ) {
        let lv_bonus = self.profile.level.saturating_sub(1) as f32;
        let mut d = self.inventory.compute_stats_with_sets(
            self.profile.strength,
            self.profile.dexterity,
            self.profile.focus,
            self.profile.vitality,
            base_hp + lv_bonus * 16.0,
            base_mp + lv_bonus * 6.0,
            base_dmg + lv_bonus * 2.5,
            base_spd,
            &self.sets,
        );
        let pb = self.skills.all_passive_bonuses();
        d.min_dmg *= 1.0 + pb.dmg_pct;
        d.max_dmg *= 1.0 + pb.dmg_pct;
        d.armor *= 1.0 + pb.armor_pct;
        d.crit_chance = (d.crit_chance + pb.crit_pct).clamp(5.0, 80.0);
        d.crit_mult = (d.crit_mult + pb.crit_dmg_pct).clamp(1.5, 4.5);
        d.dodge_chance = (d.dodge_chance + pb.dodge_pct).clamp(0.0, 75.0);
        if d.has_shield {
            d.block_chance = (d.block_chance + pb.block_pct).clamp(0.0, 75.0);
        }
        if d.dual_wielding {
            d.execute_chance = (d.execute_chance + pb.execute_pct).clamp(0.0, 90.0);
        }
        d.elem_bonus += pb.elem_dmg_pct * 100.0;
        d.life_steal = (d.life_steal + pb.life_on_crit_pct).clamp(0.0, 0.25);
        d.move_speed *= 1.0 + pb.move_speed_pct;
        if let Some(mh) = self.inventory.get_equipped(EquipSlot::MainHand) {
            self.profile.weapon_name = mh.name.clone();
        }
        let max_hp = d.max_hp;
        let max_mp = d.max_mp;
        let avg_dmg = (d.min_dmg + d.max_dmg) * 0.5;
        let spd = d.move_speed;
        self.derived = d;
        if let Some(p) = self.player_mut() {
            let hp_ratio = if p.max_hp > 0.01 {
                (p.hp / p.max_hp).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let mp_ratio = if p.max_mp > 0.01 {
                (p.mp / p.max_mp).clamp(0.0, 1.0)
            } else {
                1.0
            };
            p.max_hp = max_hp.max(1.0);
            if p.hp > 0.0 {
                p.hp = (p.max_hp * hp_ratio).clamp(1.0, p.max_hp);
            }
            p.max_mp = max_mp.max(1.0);
            p.mp = (p.max_mp * mp_ratio).clamp(0.0, p.max_mp);
            p.damage = avg_dmg.max(1.0);
            p.move_speed = spd.max(2.0);
        }
    }

    /// Spawn temporary particle emitter(s) parsed from an official TL2 skill `.LAYOUT` that expire
    /// automatically after `ttl` seconds (capped so rapid casts stay within handheld budgets).
    pub fn spawn_timed_emitter(&mut self, pos: Vec3, defs: &[ParticleEmitterDef], ttl: f32) {
        let ttl = ttl.clamp(0.15, 6.0);
        // Keep active timed emitters bounded.
        let timed_count = self
            .particles
            .emitters
            .iter()
            .filter(|e| e.ttl.is_some())
            .count();
        if timed_count >= 24 {
            if let Some(i) = self.particles.emitters.iter().position(|e| e.ttl.is_some()) {
                self.particles.emitters.swap_remove(i);
            }
        }
        for def in defs.iter().take(4) {
            let mut em = ParticleEmitter::from_def(pos, def, 1.0);
            em.rate = em.rate.max(18.0);
            em.accum = 3.0; // burst immediately on cast frame
            em.ttl = Some(ttl);
            self.particles.emitters.push(em);
        }
    }

    pub fn spawn_entity(&mut self, mut entity: Entity) -> u32 {
        let id = self.next_entity_id;
        self.next_entity_id += 1;
        entity.id = id;
        entity.ai_home = entity.transform.position;
        if entity.kind == EntityKind::Player {
            self.player_id = Some(id);
        } else if entity.kind == EntityKind::Pet && entity.summon_ttl.is_none() {
            self.pet_id = Some(id);
        }
        self.entities.push(entity);
        id
    }

    pub fn pet(&self) -> Option<&Entity> {
        let pid = self.pet_id?;
        self.entities.iter().find(|e| e.id == pid)
    }

    pub fn player(&self) -> Option<&Entity> {
        let pid = self.player_id?;
        self.entities.iter().find(|e| e.id == pid)
    }

    pub fn player_mut(&mut self) -> Option<&mut Entity> {
        let pid = self.player_id?;
        self.entities.iter_mut().find(|e| e.id == pid)
    }

    /// Live hero critical chance including dynamic Outlander Charge & specialty fish buffs.
    pub fn effective_crit_chance(&self) -> f32 {
        let (_, out_crit, _) = self.skills.outlander_charge_bonuses();
        let fish_crit = if matches!(self.fish_buff, Some((12, rem)) if rem > 0.0) {
            25.0
        } else {
            0.0
        };
        (self.derived.crit_chance + out_crit + fish_crit).clamp(5.0, 90.0)
    }

    /// Live hero dodge chance including dynamic Outlander Charge scaling.
    pub fn effective_dodge_chance(&self) -> f32 {
        let (_, _, out_dodge) = self.skills.outlander_charge_bonuses();
        (self.derived.dodge_chance + out_dodge).clamp(0.0, 75.0)
    }

    /// Live hero movement & attack speed bonus fraction from dynamic Outlander Charge & Frenzy Bass.
    pub fn effective_charge_speed_bonus(&self) -> f32 {
        let fish_spd = if matches!(self.fish_buff, Some((15, rem)) if rem > 0.0) {
            0.25
        } else {
            0.0
        };
        self.skills.outlander_charge_bonuses().0 + fish_spd
    }

    /// Live hero armor including Ironscale Carp specialty fish blessing (`+35%`).
    pub fn effective_player_armor(&self) -> f32 {
        let fish_mult = if matches!(self.fish_buff, Some((13, rem)) if rem > 0.0) {
            1.35
        } else {
            1.0
        };
        self.derived.armor * fish_mult
    }

    /// Live hero gold find percentage including Golden Koi specialty fish blessing (`+45%`).
    pub fn effective_gold_find(&self) -> f32 {
        let fish_gf = if matches!(self.fish_buff, Some((14, rem)) if rem > 0.0) {
            45.0
        } else {
            0.0
        };
        self.derived.gold_find + fish_gf
    }

    /// Advance world simulation by `dt` seconds and return discrete simulation events.
    pub fn step(&mut self, dt: f32, input: &SimInput) -> Vec<SimEvent> {
        let dt = dt.clamp(0.0, 0.05);
        self.time += dt;

        // Flicker point lights smoothly.
        for light in &mut self.scene.point_lights {
            if light.flicker_amp > 0.0 {
                let s1 = (self.time * light.flicker_speed + light.phase).sin();
                let s2 = (self.time * light.flicker_speed * 2.31 + light.phase * 1.7).sin();
                light.intensity =
                    light.base_intensity * (1.0 + light.flicker_amp * (0.65 * s1 + 0.35 * s2));
            } else {
                light.intensity = light.base_intensity;
            }
        }

        let events = gameplay::step_gameplay(self, dt, input);

        // Update skeletal animation controllers.
        for e in &mut self.entities {
            if e.hit_flash > 0.0 {
                e.hit_flash = (e.hit_flash - dt * 4.5).max(0.0);
            }
            if let Some(skel) = e.skeleton_key.as_ref().and_then(|k| self.skeletons.get(k)) {
                e.anim.advance(skel, dt);
            }
        }

        // Update logic runtime, minimap fog of war, and weather follow emitter around player.
        let focus = self.player().map(|p| p.transform.position);
        if let Some(ppos) = focus {
            self.logic.step(dt, ppos);
            if !self.showcase_mode {
                self.fog.reveal(ppos, 14.0);
            }
            if let Some(wi) = self.weather_emitter {
                if let Some(em) = self.particles.emitters.get_mut(wi) {
                    em.position = ppos + Vec3::new(0.0, 7.5, 0.0);
                }
            }
        }

        // Update particles (culled to nearby emitters so offscreen torches don't starve pool)
        // & floating combat numbers.
        self.particles
            .step_around(dt, focus.or(Some(self.camera.target)), 34.0);
        for gl in &mut self.ground_loot {
            gl.age += dt;
        }
        self.floating_texts.retain_mut(|ft| {
            ft.age += dt;
            ft.pos.y += dt * 1.15;
            ft.age < ft.lifetime
        });

        events
    }
}
