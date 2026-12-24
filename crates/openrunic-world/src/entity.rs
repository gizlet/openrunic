//! Entity representation and smooth cross-fading skeletal animation controller.

use openrunic_formats::math::{Quat, Transform, Vec3};
use openrunic_formats::ogre_skeleton::{blend_poses, OgreSkeleton, SkeletonPose};
use openrunic_formats::units::UnitTemplate;

use crate::skills::{ActiveBuff, BuffKind, MonsterTier};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityKind {
    Player,
    Pet,
    Npc,
    Monster,
    Prop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Faction {
    Player,
    Neutral,
    Hostile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityState {
    Idle,
    Move,
    Attack,
    Hit,
    Dead,
}

/// Weapon family controlling attack animation clip selection and melee vs ranged basic attacks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WeaponAnimStyle {
    #[default]
    OneHand,
    Unarmed,
    TwoHandAxe,
    TwoHandSword,
    DualWield,
    Staff,
    Pistol,
    Bow,
    Crossbow,
    Cannon,
    Claw,
}

impl WeaponAnimStyle {
    pub fn from_weapon_path(path: &str) -> Self {
        let lc = path.to_ascii_lowercase();
        if lc.contains("cannon") {
            Self::Cannon
        } else if lc.contains("crossbow") || lc.contains("xbow") {
            Self::Crossbow
        } else if lc.contains("bow") {
            Self::Bow
        } else if lc.contains("pistol") || lc.contains("wand") {
            Self::Pistol
        } else if lc.contains("staff") || lc.contains("staves") {
            Self::Staff
        } else if lc.contains("greathammer")
            || lc.contains("greataxe")
            || lc.contains("2haxe")
            || lc.contains("2hmace")
            || lc.contains("polearm")
        {
            Self::TwoHandAxe
        } else if lc.contains("greatsword") || lc.contains("2hsword") {
            Self::TwoHandSword
        } else if lc.contains("claw") || lc.contains("fist") {
            Self::Claw
        } else if lc.contains("dagger") || lc.contains("dw") {
            Self::DualWield
        } else if lc.is_empty() {
            Self::Unarmed
        } else {
            Self::OneHand
        }
    }

    pub fn is_ranged(self) -> bool {
        matches!(
            self,
            Self::Pistol | Self::Bow | Self::Crossbow | Self::Cannon | Self::Staff
        )
    }

    pub fn attack_clip(self) -> &'static str {
        match self {
            Self::TwoHandAxe => "2HAxe1",
            Self::TwoHandSword => "2HSword1",
            Self::DualWield => "Dag_DW1",
            Self::Staff => "Staff1",
            Self::Pistol => "Pistol1",
            Self::Bow => "Bow1",
            Self::Crossbow => "Crossbow1",
            Self::Cannon => "Cannon1",
            Self::Claw | Self::OneHand | Self::Unarmed => "Attack",
        }
    }

    pub fn projectile_color(self) -> [f32; 4] {
        match self {
            Self::Staff => [0.38, 0.78, 1.0, 1.0],
            Self::Cannon => [1.0, 0.56, 0.16, 1.0],
            Self::Pistol => [1.0, 0.90, 0.45, 1.0],
            Self::Bow | Self::Crossbow => [0.92, 0.95, 0.78, 1.0],
            _ => [1.0, 0.85, 0.40, 1.0],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PetStance {
    #[default]
    Aggressive,
    Defensive,
    Passive,
}

impl PetStance {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Defensive,
            2 => Self::Passive,
            _ => Self::Aggressive,
        }
    }

    pub fn as_u8(self) -> u8 {
        match self {
            Self::Aggressive => 0,
            Self::Defensive => 1,
            Self::Passive => 2,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Aggressive => Self::Defensive,
            Self::Defensive => Self::Passive,
            Self::Passive => Self::Aggressive,
        }
    }

    pub fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Aggressive, false) => "Aggressive",
            (Self::Defensive, false) => "Defensive",
            (Self::Passive, false) => "Passive",
            (Self::Aggressive, true) => "主动攻击",
            (Self::Defensive, true) => "防御护主",
            (Self::Passive, true) => "被动跟随",
        }
    }
}

/// Monster AI behavior role parsed from `MEDIA/UNITS/MONSTERS/**/*.DAT` (`0x06BB6E44` / description hints).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MonsterAiRole {
    #[default]
    Melee,
    RangedCaster,
    Charger,
    Bomber,
    Shielded,
    Summoner,
    Assassin,
    Healer,
}

impl MonsterAiRole {
    pub fn infer(ai_tag: &str, name_or_mesh: &str, desc: &str) -> Self {
        let combined = format!(
            "{} {} {}",
            ai_tag.to_ascii_lowercase(),
            name_or_mesh.to_ascii_lowercase(),
            desc.to_ascii_lowercase()
        );
        if combined.contains("rangedcaster")
            || combined.contains("caster")
            || combined.contains("mage")
            || combined.contains("archer")
            || combined.contains("spitter")
        {
            Self::RangedCaster
        } else if combined.contains("summon")
            || combined.contains("necromancer")
            || combined.contains("raises undead")
        {
            Self::Summoner
        } else if combined.contains("assassin")
            || combined.contains("shadow")
            || combined.contains("stalker")
            || combined.contains("blink")
        {
            Self::Assassin
        } else if combined.contains("bomber")
            || combined.contains("explod")
            || combined.contains("volatile")
            || combined.contains("blightslug")
        {
            Self::Bomber
        } else if combined.contains("shield")
            || combined.contains("armored")
            || combined.contains("crab")
            || combined.contains("guardian")
        {
            Self::Shielded
        } else if combined.contains("healer") || combined.contains("shaman") {
            Self::Healer
        } else if combined.contains("charger")
            || combined.contains("brute")
            || combined.contains("ram")
            || combined.contains("basilisk")
            || combined.contains("dash")
        {
            Self::Charger
        } else {
            Self::Melee
        }
    }
}

/// Random Champion / Elite monster combat affix (authentic Torchlight II champion abilities).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EliteAffix {
    Frostbound,
    Molten,
    Vampiric,
    Reflective,
    Teleporter,
    Hasted,
}

impl EliteAffix {
    pub fn from_seed(seed: u64) -> Self {
        match seed % 6 {
            0 => Self::Frostbound,
            1 => Self::Molten,
            2 => Self::Vampiric,
            3 => Self::Reflective,
            4 => Self::Teleporter,
            _ => Self::Hasted,
        }
    }

    pub fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Frostbound, false) => "Frostbound",
            (Self::Molten, false) => "Molten",
            (Self::Vampiric, false) => "Vampiric",
            (Self::Reflective, false) => "Reflective",
            (Self::Teleporter, false) => "Teleporter",
            (Self::Hasted, false) => "Hasted",
            (Self::Frostbound, true) => "冰封",
            (Self::Molten, true) => "熔火",
            (Self::Vampiric, true) => "吸血",
            (Self::Reflective, true) => "反伤",
            (Self::Teleporter, true) => "瞬移",
            (Self::Hasted, true) => "狂速",
        }
    }
}

/// Authentic Torchlight II multi-phase Boss archetypes across Acts 1–4 & Endgame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BossProfile {
    #[default]
    Generic,
    GeneralGrell,
    CorruptedRegent,
    WellspringGuardian,
    Manticore,
    ManaGuardian,
    SiegeArtificer,
    EmberColossus,
    DarkAlchemist,
    Netherlord,
    Tarroch,
    WraithKing,
    ClockworkGolem,
}

impl BossProfile {
    pub fn from_name(name: &str) -> Self {
        let lc = name.to_ascii_lowercase();
        if lc.contains("netherlord") || lc.contains("netherim") {
            Self::Netherlord
        } else if lc.contains("alchemist") {
            Self::DarkAlchemist
        } else if lc.contains("colossus") || lc.contains("warforge") {
            Self::EmberColossus
        } else if lc.contains("artificer") || lc.contains("siege") {
            Self::SiegeArtificer
        } else if lc.contains("mana") || lc.contains("genie") || lc.contains("djinni") {
            Self::ManaGuardian
        } else if lc.contains("manticore") {
            Self::Manticore
        } else if lc.contains("wellspring") || lc.contains("water") || lc.contains("guardian") {
            Self::WellspringGuardian
        } else if lc.contains("regent") || lc.contains("crow") {
            Self::CorruptedRegent
        } else if lc.contains("grell") {
            Self::GeneralGrell
        } else if lc.contains("tarroch") {
            Self::Tarroch
        } else if lc.contains("wraith") || lc.contains("lich") || lc.contains("crypt") {
            Self::WraithKing
        } else if lc.contains("clockwork") || lc.contains("automaton") || lc.contains("golem") {
            Self::ClockworkGolem
        } else {
            Self::Generic
        }
    }
}

/// Active fish transformation on the player's pet companion (Torchlight II classic feature!).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PetTransform {
    /// Fish catalog index (`0..=5`, matching [`crate::fish_form_info`]).
    pub form_id: u8,
    pub form_name_en: String,
    pub form_name_zh: String,
    pub mesh_key: String,
    /// Original pet mesh/skeleton captured before the first fish transformation so timed transforms restore cleanly.
    pub orig_mesh_key: String,
    pub orig_skeleton_key: Option<String>,
    pub dmg_mult: f32,
    pub speed_mult: f32,
    /// `None` = permanent transformation (Giant/Permanent fish), `Some(secs)` = timed.
    pub remaining: Option<f32>,
}

impl PetTransform {
    pub fn encode_compact(&self) -> String {
        match self.remaining {
            None => format!("{}:perm", self.form_id),
            Some(rem) => format!("{}:{:.1}", self.form_id, rem.max(0.1)),
        }
    }

    pub fn decode_compact(raw: &str) -> Option<(u8, Option<f32>)> {
        let (fid_s, rem_s) = raw.trim().split_once(':')?;
        let form_id = fid_s.parse::<u8>().ok()?;
        let remaining = if rem_s == "perm" {
            None
        } else {
            let secs = rem_s.parse::<f32>().ok()?;
            if secs <= 0.0 {
                return None;
            }
            Some(secs)
        };
        Some((form_id, remaining))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PetState {
    #[default]
    Follow,
    ReturningToTown {
        remaining: f32,
    },
}

#[derive(Clone, Debug)]
pub struct AnimController {
    pub current: String,
    pub time: f32,
    pub looping: bool,
    pub speed: f32,
    pub prev: Option<(String, f32, bool)>,
    pub blend_elapsed: f32,
    pub blend_duration: f32,
}

impl Default for AnimController {
    fn default() -> Self {
        Self {
            current: "Idle".into(),
            time: 0.0,
            looping: true,
            speed: 1.0,
            prev: None,
            blend_elapsed: 0.0,
            blend_duration: 0.15,
        }
    }
}

impl AnimController {
    pub fn play(&mut self, clip: &str, looping: bool, blend_secs: f32) {
        if self.current.eq_ignore_ascii_case(clip) && self.looping == looping {
            return;
        }
        self.prev = Some((self.current.clone(), self.time, self.looping));
        self.current = clip.to_string();
        self.time = 0.0;
        self.looping = looping;
        self.blend_elapsed = 0.0;
        self.blend_duration = blend_secs.max(0.0);
    }

    pub fn advance(&mut self, skel: &OgreSkeleton, dt: f32) {
        self.time += dt * self.speed;
        if let Some(idx) = skel.find_animation(&self.current) {
            let len = skel.animations[idx].length;
            if len > 1e-4 {
                if self.looping {
                    self.time = self.time.rem_euclid(len);
                } else {
                    self.time = self.time.min(len);
                }
            }
        }
        if let Some((_, ref mut pt, ploop)) = self.prev {
            *pt += dt;
            if !ploop {
                *pt = pt.min(10.0);
            }
            self.blend_elapsed += dt;
            if self.blend_elapsed >= self.blend_duration {
                self.prev = None;
            }
        }
    }

    pub fn evaluate(&self, skel: &OgreSkeleton) -> SkeletonPose {
        let cur_pose = skel
            .find_animation(&self.current)
            .or_else(|| skel.find_animation("Idle"))
            .map(|i| skel.sample_animation(i, self.time, self.looping))
            .unwrap_or_else(|| skel.bind_pose());
        if let Some((ref pname, ptime, ploop)) = self.prev {
            if self.blend_duration > 1e-4 {
                let raw = (self.blend_elapsed / self.blend_duration).clamp(0.0, 1.0);
                // Cubic Hermite smoothstep for fluid easing between Idle/Run/Attack/Hit poses.
                let alpha = raw * raw * (3.0 - 2.0 * raw);
                if let Some(pi) = skel.find_animation(pname) {
                    let prev_pose = skel.sample_animation(pi, ptime, ploop);
                    return blend_poses(&prev_pose, &cur_pose, alpha);
                }
            }
        }
        cur_pose
    }
}

/// Bitmask identifying Torchlight II's OGRE wardrobe submesh material slots (`Material/Pauldrons`,
/// `Hum_M/Chest`, `HuM_head_eng01/Hair`, etc.).
pub mod wardrobe_slot {
    use crate::items::EquipSlot;

    pub const CHEST: u16 = 1 << 0;
    pub const PANTS: u16 = 1 << 1;
    pub const BOOTS: u16 = 1 << 2;
    pub const GLOVES: u16 = 1 << 3;
    pub const SHOULDERS: u16 = 1 << 4;
    pub const BELT: u16 = 1 << 5;
    pub const HELM: u16 = 1 << 6;
    pub const HEAD: u16 = 1 << 7;
    pub const HAIR: u16 = 1 << 8;
    pub const BODY_ARMOR: u16 = CHEST | PANTS | BOOTS | GLOVES | SHOULDERS | BELT;
    pub const FULL_HEAD: u16 = HEAD | HAIR;
    pub const ALL: u16 = 0xFFFF;

    /// Map an OGRE submesh material name (e.g. `Material_#267/Pauldrons`) to its wardrobe slot bit.
    pub fn from_material_name(mat: &str) -> u16 {
        let suffix = mat.rsplit('/').next().unwrap_or(mat).to_ascii_lowercase();
        match suffix.as_str() {
            "chest" | "exchest" | "midarm" | "exmidarm" => CHEST,
            "thighs" | "midleg" | "exmidleg" => PANTS,
            "calf" | "excalf" | "foot" | "exfoot" => BOOTS,
            "forearm" | "exforearm" | "hand" | "exhand" => GLOVES,
            "pauldrons" | "shoulder" | "shoulders" => SHOULDERS,
            "belt" | "guild" => BELT,
            "helmet" | "helm" => HELM,
            "eyes" | "jaw" | "jawside" | "scalp" | "ears" | "head" | "face" => HEAD,
            "hair" | "beard" => HAIR,
            _ => CHEST,
        }
    }

    pub fn from_equip_slot(slot: EquipSlot) -> u16 {
        match slot {
            EquipSlot::Helm => HELM,
            EquipSlot::Chest => CHEST,
            EquipSlot::Shoulders => SHOULDERS,
            EquipSlot::Gloves => GLOVES,
            EquipSlot::Belt => BELT | PANTS,
            EquipSlot::Boots => BOOTS,
            _ => 0,
        }
    }
}

/// Skinned modular wardrobe overlay mesh sharing the parent entity's skeleton pose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModularPart {
    pub mesh_key: String,
    /// Bitmask of [`wardrobe_slot`] bits to render from this mesh.
    pub slot_mask: u16,
    /// Per-slot `SceneMaterial` keys (`wardrobe_mat://...`) used whenever a submesh resolves to
    /// `null_01.*` / `Face1.dds` (or unconditionally when `force_override` is true, e.g. hero heads).
    pub slot_materials: Vec<(u16, String)>,
    /// When true, always prefer `slot_materials` over the mesh's `.material` (for style heads/hair).
    pub force_override: bool,
}

impl ModularPart {
    pub fn material_for_slot(&self, slot_bit: u16) -> Option<&str> {
        self.slot_materials
            .iter()
            .find(|(mask, _)| (mask & slot_bit) != 0)
            .map(|(_, key)| key.as_str())
    }
}

/// Rigid mesh (weapon, shield, armor prop) mounted to a named skeleton bone.
#[derive(Clone, Debug)]
pub struct BoneAttachment {
    pub bone_name: String,
    pub mesh_key: String,
    pub local_offset: Transform,
}

#[derive(Clone, Debug)]
pub struct Entity {
    pub id: u32,
    pub name: String,
    pub kind: EntityKind,
    pub faction: Faction,
    pub state: EntityState,
    pub transform: Transform,
    pub velocity: Vec3,
    pub facing_yaw: f32,
    pub radius: f32,
    pub shadow_radius: f32,
    pub hp: f32,
    pub max_hp: f32,
    pub mp: f32,
    pub max_mp: f32,
    pub move_speed: f32,
    pub attack_range: f32,
    pub damage: f32,
    pub attack_cooldown: f32,
    pub attack_timer: f32,
    pub attack_hit_time: f32,
    pub attack_hit_applied: bool,
    pub weapon_style: WeaponAnimStyle,
    pub knockback_vel: Vec3,
    pub state_timer: f32,
    pub hit_flash: f32,
    pub layout_guid: u64,
    pub invulnerable: bool,
    pub hidden: bool,
    pub pet_state: PetState,
    pub ai_stuck_timer: f32,
    pub ai_strafe_sign: f32,
    pub tier: MonsterTier,
    /// Specialized monster AI role (`RangedCaster`, `Charger`, `Bomber`, `Shielded`, `Summoner`, `Assassin`, `Healer`).
    pub ai_role: MonsterAiRole,
    /// Optional Champion/Elite random combat affix.
    pub elite_affix: Option<EliteAffix>,
    /// Multi-phase Boss combat profile (for `MonsterTier::Boss`).
    pub boss_profile: BossProfile,
    /// Rotation step counter for multi-skill Boss combat scripts.
    pub boss_skill_step: u8,
    /// Physical armor & 4-element armor `[fire, ice, electric, poison]` (parsed from `monsters/*.dat`).
    pub phys_armor: f32,
    pub elem_armor: [f32; 4],
    /// Temporary armor shred applied by Berserker Shred Armor / Howl / Sundering (`0.0..=0.65`).
    pub armor_shred_pct: f32,
    pub armor_shred_timer: f32,
    /// Boss phase (`0` = normal, `1` = enraged < 65% HP, `2` = final phase < 30% HP).
    pub boss_phase: u8,
    /// Tracks whether a boss has already triggered its Phase-2 add summon.
    pub boss_summoned: bool,
    pub ai_skill_cooldown: f32,
    /// True when a player combat summon fires ranged projectiles (Gun Bot, Astral Ally).
    pub summon_is_ranged: bool,
    pub buffs: Vec<ActiveBuff>,
    pub mesh_key: String,
    pub skeleton_key: Option<String>,
    /// When true and `modular_parts` is non-empty, skip rendering the base `mesh_key` submeshes
    /// (used for `hum_m`/`hum_f` rigs whose visible body/head/armor comes from `modular_parts`).
    pub hide_base_mesh: bool,
    /// Skinned overlay meshes (TL2 wardrobe heads & per-slot armor sets) sharing this entity's pose.
    pub modular_parts: Vec<ModularPart>,
    pub attachments: Vec<BoneAttachment>,
    /// Remaining lifetime for temporary player summons (e.g. Healing Bot, Gun Bot, Wolf Shade); `None` = permanent.
    pub summon_ttl: Option<f32>,
    /// True when this summon attacks hostile enemies (Gun Bot, Spider Mines, Sledgebot, Wolf Shade, Astral Ally, Shadowling).
    pub summon_is_combat: bool,
    /// True when this summon detonates on contact (Spider Mines).
    pub summon_explodes: bool,
    /// Periodic pulse timer for support summons (Healing Bot aura) or attack cooldown for combat summons.
    pub heal_pulse_timer: f32,
    /// Pet combat stance (`Aggressive` / `Defensive` / `Passive`).
    pub pet_stance: PetStance,
    /// Active fish transformation on the player's pet (if fed a transformation fish).
    pub pet_transform: Option<PetTransform>,
    /// Subtle RGB appearance tint (used for hero style/gear variants and elite/champion shading).
    pub tint: [f32; 3],
    pub template: Option<UnitTemplate>,
    pub anim: AnimController,
    pub ai_home: Vec3,
    pub ai_phase: f32,
    pub ai_path: Vec<Vec3>,
    pub ai_repath_timer: f32,
    pub can_talk: bool,
}

impl Entity {
    pub fn new(name: impl Into<String>, kind: EntityKind, faction: Faction, pos: Vec3) -> Self {
        Self {
            id: 0,
            name: name.into(),
            kind,
            faction,
            state: EntityState::Idle,
            transform: Transform::from_position(pos),
            velocity: Vec3::ZERO,
            facing_yaw: 0.0,
            radius: 0.45,
            shadow_radius: 0.72,
            hp: 100.0,
            max_hp: 100.0,
            mp: 50.0,
            max_mp: 50.0,
            move_speed: 5.5,
            attack_range: 1.9,
            damage: 25.0,
            attack_cooldown: 0.0,
            attack_timer: 0.0,
            attack_hit_time: 0.18,
            attack_hit_applied: false,
            weapon_style: WeaponAnimStyle::OneHand,
            knockback_vel: Vec3::ZERO,
            state_timer: 0.0,
            hit_flash: 0.0,
            layout_guid: 0,
            invulnerable: false,
            hidden: false,
            pet_state: PetState::Follow,
            ai_stuck_timer: 0.0,
            ai_strafe_sign: 1.0,
            tier: MonsterTier::Normal,
            ai_role: MonsterAiRole::Melee,
            elite_affix: None,
            boss_profile: BossProfile::Generic,
            boss_skill_step: 0,
            phys_armor: 0.0,
            elem_armor: [0.0; 4],
            armor_shred_pct: 0.0,
            armor_shred_timer: 0.0,
            boss_phase: 0,
            boss_summoned: false,
            ai_skill_cooldown: 2.5,
            summon_is_ranged: false,
            buffs: Vec::new(),
            mesh_key: String::new(),
            skeleton_key: None,
            hide_base_mesh: false,
            modular_parts: Vec::new(),
            attachments: Vec::new(),
            summon_ttl: None,
            summon_is_combat: false,
            summon_explodes: false,
            heal_pulse_timer: 0.0,
            pet_stance: PetStance::Aggressive,
            pet_transform: None,
            tint: [1.0; 3],
            template: None,
            anim: AnimController::default(),
            ai_home: pos,
            ai_phase: 0.0,
            ai_path: Vec::new(),
            ai_repath_timer: 0.0,
            can_talk: kind == EntityKind::Npc,
        }
    }

    pub fn from_template(tpl: UnitTemplate, kind: EntityKind, faction: Faction, pos: Vec3) -> Self {
        let mut e = Self::new(tpl.display_name.clone(), kind, faction, pos);
        e.hp = tpl.max_hp;
        e.max_hp = tpl.max_hp;
        e.mp = tpl.max_mp;
        e.max_mp = tpl.max_mp;
        e.move_speed = tpl.move_speed;
        e.attack_range = tpl.attack_range;
        e.damage = tpl.damage;
        e.radius = tpl.collision_radius;
        e.shadow_radius = (tpl.collision_radius * 1.45).max(0.5);
        e.transform.scale = Vec3::splat(tpl.scale);
        e.mesh_key = tpl.mesh.clone().unwrap_or_default();
        e.skeleton_key = tpl.skeleton.clone();
        e.template = Some(tpl);
        e
    }

    pub fn sync_rotation_from_yaw(&mut self) {
        self.transform.rotation = Quat::from_rotation_y(self.facing_yaw);
    }

    pub fn forward_xz(&self) -> Vec3 {
        Vec3::new(self.facing_yaw.sin(), 0.0, self.facing_yaw.cos())
    }

    pub fn is_alive(&self) -> bool {
        self.state != EntityState::Dead && self.hp > 0.0
    }

    pub fn apply_buff(&mut self, kind: BuffKind, duration: f32, magnitude: f32) {
        if let Some(b) = self.buffs.iter_mut().find(|b| b.kind == kind) {
            b.remaining = b.remaining.max(duration);
            b.magnitude = b.magnitude.max(magnitude);
        } else {
            self.buffs.push(ActiveBuff {
                kind,
                remaining: duration,
                magnitude,
                tick_accum: 0.0,
            });
        }
    }

    pub fn buff_magnitude(&self, kind: BuffKind) -> f32 {
        self.buffs
            .iter()
            .filter(|b| b.kind == kind && b.remaining > 0.0)
            .map(|b| b.magnitude)
            .fold(0.0f32, f32::max)
    }

    pub fn promote_tier(&mut self, tier: MonsterTier) {
        self.tier = tier;
        match tier {
            MonsterTier::Normal => {}
            MonsterTier::Champion => {
                self.max_hp *= 2.4;
                self.hp = self.max_hp;
                self.damage *= 1.35;
                self.transform.scale *= 1.22;
                self.radius *= 1.18;
                self.shadow_radius *= 1.22;
                self.tint = [1.18, 0.92, 0.62];
                self.ai_skill_cooldown = 2.0;
            }
            MonsterTier::Boss => {
                self.max_hp *= 5.5;
                self.hp = self.max_hp;
                self.damage *= 1.65;
                self.transform.scale *= 1.42;
                self.radius *= 1.35;
                self.shadow_radius *= 1.45;
                self.tint = [1.22, 0.72, 0.72];
                self.ai_skill_cooldown = 1.8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openrunic_formats::ogre_skeleton::{AnimationTrack, Bone, Keyframe, SkeletonAnimation};

    #[test]
    fn anim_controller_cross_fades_smoothly() {
        let mut skel = OgreSkeleton::default();
        skel.bones.push(Bone {
            name: "root".into(),
            handle: 0,
            parent: None,
            bind_local: Transform::IDENTITY,
        });
        skel.animations.push(SkeletonAnimation {
            name: "Idle".into(),
            length: 1.0,
            tracks: vec![AnimationTrack {
                bone_handle: 0,
                keyframes: vec![Keyframe {
                    time: 0.0,
                    rotate: Quat::IDENTITY,
                    translate: Vec3::ZERO,
                    scale: Vec3::ONE,
                }],
            }],
        });
        skel.animations.push(SkeletonAnimation {
            name: "Jump".into(),
            length: 1.0,
            tracks: vec![AnimationTrack {
                bone_handle: 0,
                keyframes: vec![Keyframe {
                    time: 0.0,
                    rotate: Quat::IDENTITY,
                    translate: Vec3::new(0.0, 2.0, 0.0),
                    scale: Vec3::ONE,
                }],
            }],
        });
        skel.finalize();

        let mut ctrl = AnimController::default();
        ctrl.play("Jump", true, 0.2);
        ctrl.advance(&skel, 0.1);
        let pose = ctrl.evaluate(&skel);
        assert!((pose.locals[0].position.y - 1.0).abs() < 1e-4);
        ctrl.advance(&skel, 0.15);
        assert!(ctrl.prev.is_none());
    }
}
