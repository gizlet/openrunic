//! Torchlight II full 4-class × 3-tree × 10-skill (120 skills) skill book, Tier 5/10/15
//! milestones, elemental buffs/debuffs, authentic 4-class Charge Bar mechanics, passive stat
//! bonuses, and monster rank tiers.

use std::collections::HashMap;

use openrunic_formats::skills::SkillTemplate;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MonsterTier {
    #[default]
    Normal,
    Champion,
    Boss,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Element {
    #[default]
    Physical,
    Fire,
    Ice,
    Electric,
    Poison,
}

impl Element {
    pub fn color(self) -> [f32; 4] {
        match self {
            Self::Physical => [0.96, 0.84, 0.48, 1.0],
            Self::Fire => [1.0, 0.42, 0.14, 1.0],
            Self::Ice => [0.42, 0.86, 1.0, 1.0],
            Self::Electric => [0.68, 0.56, 1.0, 1.0],
            Self::Poison => [0.38, 0.94, 0.36, 1.0],
        }
    }

    pub fn debuff(self) -> Option<BuffKind> {
        match self {
            Self::Physical => None,
            Self::Fire => Some(BuffKind::Burn),
            Self::Ice => Some(BuffKind::Freeze),
            Self::Electric => Some(BuffKind::Shock),
            Self::Poison => Some(BuffKind::Poison),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillKind {
    MeleeArc,
    Projectile,
    MultiShot,
    AoE,
    Nova,
    Buff,
    Passive,
    /// Dash / teleport / leap skill that moves the hero before triggering its burst.
    Blink,
    /// Summons a combat or support companion (Healing Bot, Gun Bot, Spider Mines, Wolf Shade, Astral Ally, Shadowling).
    Summon,
    /// Drops a persistent pulsing elemental zone or allied pact aura on the ground.
    Hazard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuffKind {
    Burn,
    Freeze,
    Poison,
    Shock,
    Haste,
    ArmorUp,
    DamageUp,
    Frenzy,
}

impl BuffKind {
    pub fn is_debuff(self) -> bool {
        matches!(self, Self::Burn | Self::Freeze | Self::Poison | Self::Shock)
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Burn => "BRN",
            Self::Freeze => "FRZ",
            Self::Poison => "PSN",
            Self::Shock => "SHK",
            Self::Haste => "HST",
            Self::ArmorUp => "ARM",
            Self::DamageUp => "DMG",
            Self::Frenzy => "FZY",
        }
    }

    pub fn color(self) -> [f32; 4] {
        match self {
            Self::Burn => [1.0, 0.44, 0.14, 1.0],
            Self::Freeze => [0.42, 0.84, 1.0, 1.0],
            Self::Poison => [0.36, 0.92, 0.34, 1.0],
            Self::Shock => [0.72, 0.58, 1.0, 1.0],
            Self::Haste => [0.46, 0.96, 0.84, 1.0],
            Self::ArmorUp => [0.54, 0.78, 1.0, 1.0],
            Self::DamageUp => [1.0, 0.72, 0.24, 1.0],
            Self::Frenzy => [1.0, 0.28, 0.26, 1.0],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ActiveBuff {
    pub kind: BuffKind,
    pub remaining: f32,
    pub magnitude: f32,
    pub tick_accum: f32,
}

/// Aggregated bonuses from all 36 class passive skills across the 4 Torchlight II classes.
#[derive(Clone, Copy, Debug, Default)]
pub struct PassiveBonuses {
    pub dmg_pct: f32,
    pub armor_pct: f32,
    pub crit_pct: f32,
    pub crit_dmg_pct: f32,
    pub dodge_pct: f32,
    pub block_pct: f32,
    pub execute_pct: f32,
    pub elem_dmg_pct: f32,
    pub move_speed_pct: f32,
    pub life_on_crit_pct: f32,
    pub charge_rate_mult: f32,
    pub pet_dmg_pct: f32,
    pub poison_burst_chance: f32,
}

#[derive(Clone, Debug)]
pub struct SkillDef {
    pub id: String,
    pub dat_key: String,
    pub tree_idx: usize,
    pub name_en: String,
    pub name_zh: String,
    pub desc_en: String,
    pub desc_zh: String,
    pub tier1_desc: String,
    pub tier2_desc: String,
    pub tier3_desc: String,
    pub icon: String,
    pub kind: SkillKind,
    pub element: Element,
    pub mana_cost: f32,
    pub cooldown: f32,
    pub range: f32,
    pub radius: f32,
    pub dmg_mult: f32,
    pub count: u8,
    pub max_level: u8,
    pub buff: Option<(BuffKind, f32, f32)>,
    pub heal_frac: f32,
}

impl SkillDef {
    pub fn display_name(&self, zh: bool) -> &str {
        if zh && !self.name_zh.is_empty() {
            &self.name_zh
        } else {
            &self.name_en
        }
    }

    pub fn description(&self, zh: bool) -> &str {
        if zh && !self.desc_zh.is_empty() {
            &self.desc_zh
        } else {
            &self.desc_en
        }
    }

    /// Torchlight II Tier milestone reached at ranks 5 (Tier 1), 10 (Tier 2), and 15 (Tier 3).
    pub fn tier_level(rank: u8) -> u8 {
        if rank >= 15 {
            3
        } else if rank >= 10 {
            2
        } else if rank >= 5 {
            1
        } else {
            0
        }
    }

    pub fn tier_badge(rank: u8) -> &'static str {
        match Self::tier_level(rank) {
            3 => " [T3]",
            2 => " [T2]",
            1 => " [T1]",
            _ => "",
        }
    }

    pub fn scaled_mult(&self, rank: u8) -> f32 {
        let tier_bonus = match Self::tier_level(rank) {
            3 => 1.55,
            2 => 1.32,
            1 => 1.16,
            _ => 1.0,
        };
        self.dmg_mult * (1.0 + rank.saturating_sub(1) as f32 * 0.12) * tier_bonus
    }

    pub fn scaled_radius(&self, rank: u8) -> f32 {
        let mult = match Self::tier_level(rank) {
            3 => 1.48,
            2 => 1.30,
            1 => 1.15,
            _ => 1.0,
        };
        self.radius * mult
    }

    pub fn scaled_count(&self, rank: u8) -> u8 {
        self.count.saturating_add(Self::tier_level(rank)).min(9)
    }

    pub fn scaled_cooldown(&self, rank: u8) -> f32 {
        let cdr = match Self::tier_level(rank) {
            3 => 0.76,
            2 => 0.84,
            1 => 0.92,
            _ => 1.0,
        };
        (self.cooldown * cdr).max(0.25)
    }

    pub fn scaled_mana(&self, rank: u8) -> f32 {
        if self.mana_cost <= 0.0 {
            0.0
        } else {
            self.mana_cost + rank.saturating_sub(1) as f32 * 1.4
        }
    }

    pub fn aoe_is_piercing(&self, rank: u8) -> bool {
        Self::tier_level(rank) >= 3
            || (self.radius <= 0.05
                && matches!(
                    self.id.as_str(),
                    "magmaspear"
                        | "arcbeam"
                        | "snipershot"
                        | "stormhatchet"
                        | "blastcannon"
                        | "glaivethrow"
                        | "shadowshot"
                ))
    }

    /// True if Engineer consumes 1 Charge Orb on cast for +45% empowered blast/shield.
    pub fn consumes_engineer_charge(&self) -> bool {
        matches!(
            self.id.as_str(),
            "flamehammer" | "emberhammer" | "forcefield" | "overload" | "tremor" | "emberquake"
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn mk(
    id: &str,
    dat_key: &str,
    tree_idx: usize,
    name_en: &str,
    name_zh: &str,
    desc_en: &str,
    desc_zh: &str,
    icon: &str,
    kind: SkillKind,
    element: Element,
    mana_cost: f32,
    cooldown: f32,
    range: f32,
    radius: f32,
    dmg_mult: f32,
    count: u8,
    buff: Option<(BuffKind, f32, f32)>,
    heal_frac: f32,
) -> SkillDef {
    SkillDef {
        id: id.into(),
        dat_key: dat_key.into(),
        tree_idx,
        name_en: name_en.into(),
        name_zh: name_zh.into(),
        desc_en: desc_en.into(),
        desc_zh: desc_zh.into(),
        tier1_desc: String::new(),
        tier2_desc: String::new(),
        tier3_desc: String::new(),
        icon: icon.into(),
        kind,
        element,
        mana_cost,
        cooldown,
        range,
        radius,
        dmg_mult,
        count,
        max_level: 15,
        buff,
        heal_frac,
    }
}

#[allow(clippy::too_many_arguments)]
fn psv(
    id: &str,
    dat_key: &str,
    tree_idx: usize,
    name_en: &str,
    name_zh: &str,
    desc_en: &str,
    desc_zh: &str,
    icon: &str,
    element: Element,
) -> SkillDef {
    mk(
        id,
        dat_key,
        tree_idx,
        name_en,
        name_zh,
        desc_en,
        desc_zh,
        icon,
        SkillKind::Passive,
        element,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0,
        None,
        0.0,
    )
}

pub fn tree_names(class_id: u8) -> [(&'static str, &'static str); 3] {
    match class_id {
        0 => [
            ("Blitz", "闪电强攻"),
            ("Construction", "机械构造"),
            ("Aegis", "神盾防御"),
        ],
        1 => [
            ("Warfare", "枪械战技"),
            ("Lore", "秘术回旋"),
            ("Sigil", "暗影符印"),
        ],
        2 => [
            ("Inferno", "烈焰炼狱"),
            ("Frost", "极寒霜冻"),
            ("Storm", "雷霆风暴"),
        ],
        _ => [
            ("Hunter", "狂猎撕裂"),
            ("Tundra", "冻原寒霜"),
            ("Shadow", "暗影狼魂"),
        ],
    }
}

/// Complete 120 Torchlight II class skills (4 classes × 3 trees × 10 skills = 30 per class:
/// 7 active + 3 passive per tree).
pub fn default_class_skills(class_id: u8) -> Vec<SkillDef> {
    use BuffKind::{ArmorUp, DamageUp, Haste};
    use Element::*;
    use SkillKind::*;
    match class_id {
        // ═══════════════════════════════════════════════════════════════════
        // 0: ENGINEER (railman) — 30 skills
        // ═══════════════════════════════════════════════════════════════════
        0 => vec![
            // Tree 0: Blitz (7 active + 3 passive)
            mk(
                "flamehammer",
                "flamehammer",
                0,
                "Flame Hammer",
                "烈焰之锤",
                "Fiery overhead smash; consumes 1 Charge for extra splinters.",
                "重锤砸地释放扇形烈焰；消耗1格能量爆发额外火浪。",
                "skillicon_flamehammer",
                MeleeArc,
                Fire,
                14.0,
                1.3,
                3.6,
                2.4,
                1.70,
                1,
                None,
                0.0,
            ),
            mk(
                "seismicslam",
                "seismicslam",
                0,
                "Seismic Slam",
                "震地猛击",
                "Stomp the earth to ignite and stun surrounding enemies.",
                "震裂四周地面，灼烧并震慑周围敌人。",
                "skillicon_seismicslam",
                Nova,
                Fire,
                18.0,
                2.6,
                0.0,
                4.4,
                1.45,
                1,
                None,
                0.0,
            ),
            mk(
                "onslaught",
                "onslaught",
                0,
                "Onslaught",
                "雷霆突袭",
                "Leap into enemies with a heavy shockwave slam.",
                "腾空突进砸击目标并释放范围冲击波。",
                "skillicon_onslaught",
                Blink,
                Physical,
                16.0,
                3.0,
                5.5,
                3.2,
                1.65,
                1,
                None,
                0.0,
            ),
            mk(
                "emberhammer",
                "emberhammer",
                0,
                "Ember Hammer",
                "灰烬重锤",
                "Wide shield-breaking arc; Charge boosts damage by 45%.",
                "破盾大弧挥击，消耗能量大幅提升伤害。",
                "skillicon_emberhammer",
                MeleeArc,
                Physical,
                15.0,
                1.1,
                3.8,
                2.8,
                1.60,
                1,
                None,
                0.0,
            ),
            mk(
                "stormburst",
                "shockdash",
                0,
                "Storm Burst",
                "风暴突刺",
                "Jetpack dash firing lightning bolts and restoring HP.",
                "推进冲刺并释放闪电箭矢，命中恢复少量生命。",
                "skillicon_stormburst",
                Blink,
                Electric,
                18.0,
                2.8,
                6.0,
                2.6,
                1.40,
                3,
                None,
                0.06,
            ),
            mk(
                "emberreach",
                "pull",
                0,
                "Ember Reach",
                "灰烬之握",
                "Yank distant enemies into melee range with shock damage.",
                "将远处的敌人拉拽至身前并造成电击伤害。",
                "skillicon_emberreach",
                AoE,
                Electric,
                14.0,
                2.4,
                8.5,
                2.6,
                1.15,
                1,
                None,
                0.0,
            ),
            mk(
                "emberquake",
                "quake",
                0,
                "Emberquake",
                "灰烬地裂",
                "Unleash 8 flaming magma fissures radiating outward.",
                "砸击大地释放8道向外扩散的炽热熔岩裂隙。",
                "skillicon_emberquake",
                MultiShot,
                Fire,
                28.0,
                3.4,
                9.5,
                1.4,
                1.35,
                6,
                None,
                0.0,
            ),
            psv(
                "heavylifting",
                "passives",
                0,
                "Heavy Lifting",
                "重武器专精",
                "Boosts melee attack speed and stun chance.",
                "被动：提升近战重武器攻速与物理伤害。",
                "skillicon_heavylifting",
                Physical,
            ),
            psv(
                "supercharge",
                "weaponcharge",
                0,
                "Supercharge",
                "超级充能",
                "Weapon hits generate faster Charge and bonus damage.",
                "被动：普攻充能速率提升并附带过载伤害。",
                "skillicon_supercharge",
                Electric,
            ),
            psv(
                "coupdegrace",
                "passives",
                0,
                "Coup de Grace",
                "致命一击",
                "Stunned/shocked foes take heavy bonus electric damage.",
                "被动：提升暴击伤害与感电追加伤害。",
                "skillicon_coupdegrace",
                Electric,
            ),
            // Tree 1: Construction (7 active + 3 passive)
            mk(
                "healbot",
                "repairbot",
                1,
                "Healing Bot",
                "治疗机器人",
                "Deploy an autonomous Healing Bot pulsing HP & MP waves.",
                "部署治疗机器人伴随左右，周期恢复生命与法力。",
                "skillicon_healbot",
                Summon,
                Physical,
                18.0,
                8.0,
                0.0,
                0.0,
                0.0,
                1,
                Some((ArmorUp, 8.0, 0.14)),
                0.16,
            ),
            mk(
                "blastcannon",
                "blastcannon",
                1,
                "Blast Cannon",
                "爆裂加农炮",
                "Fire a piercing incendiary shell that shreds armor.",
                "发射穿透火焰炮弹并削弱敌人护甲。",
                "skillicon_blastcannon",
                Projectile,
                Fire,
                16.0,
                1.2,
                12.5,
                1.6,
                1.75,
                1,
                None,
                0.0,
            ),
            mk(
                "spidermines",
                "spidermines",
                1,
                "Spider Mines",
                "机械蜘蛛雷",
                "Release seeking explosive spider mines that hunt foes.",
                "释放机械蜘蛛雷自动寻敌并引爆火焰冲击。",
                "skillicon_spidermines",
                Summon,
                Fire,
                20.0,
                4.5,
                0.0,
                2.6,
                1.40,
                2,
                None,
                0.0,
            ),
            mk(
                "gunbot",
                "machinegunbot",
                1,
                "Gun Bot",
                "机枪机器人",
                "Deploy a combat Gun Bot firing rapid salvos at hostiles.",
                "部署自动机枪机器人，持续扫射周围敌人。",
                "skillicon_gunbot",
                Summon,
                Physical,
                24.0,
                10.0,
                0.0,
                0.0,
                0.95,
                1,
                None,
                0.0,
            ),
            mk(
                "shockgrenade",
                "grenades",
                1,
                "Shock Grenade",
                "震荡手雷",
                "Lob electric grenades that burst in an area shockwave.",
                "投掷感电手雷群，范围电击并减速敌人。",
                "skillicon_shockgrenade",
                MultiShot,
                Electric,
                17.0,
                2.0,
                9.5,
                2.0,
                1.20,
                3,
                None,
                0.0,
            ),
            mk(
                "fusillade",
                "fusillade",
                1,
                "Fusillade",
                "火箭齐射",
                "Launch a homing barrage of explosive fire rockets.",
                "发射多枚追踪火焰火箭覆盖前方区域。",
                "skillicon_fusillade",
                MultiShot,
                Fire,
                22.0,
                2.2,
                12.0,
                1.5,
                1.15,
                5,
                None,
                0.0,
            ),
            mk(
                "sledgebot",
                "hammerbot",
                1,
                "Sledgebot",
                "重锤机甲",
                "Summon a giant clockwork Sledgebot to crush foes.",
                "召唤重型发条战锤机甲协助碾压敌人。",
                "skillicon_sledgebot",
                Summon,
                Physical,
                32.0,
                14.0,
                0.0,
                0.0,
                1.55,
                1,
                None,
                0.0,
            ),
            psv(
                "bulwark",
                "passives",
                1,
                "Bulwark",
                "钢铁壁垒",
                "Permanently increases physical armor & damage reduction.",
                "被动：永久大幅提升物理护甲与减伤。",
                "skillicon_bulwark",
                Physical,
            ),
            psv(
                "fireandspark",
                "passives",
                1,
                "Fire and Spark",
                "烈焰与火花",
                "Increases all Fire and Electric damage dealt.",
                "被动：永久提升全部火焰与闪电伤害。",
                "skillicon_fireandspark",
                Fire,
            ),
            psv(
                "chargedomin",
                "charges",
                1,
                "Charge Domination",
                "能量主宰",
                "Slaying foes has a chance to instantly fill Charge.",
                "被动：击杀敌人加速充能并提升伤害。",
                "skillicon_chargedomination",
                Electric,
            ),
            // Tree 2: Aegis (7 active + 3 passive)
            mk(
                "shieldbash",
                "shieldbash",
                2,
                "Shield Bash",
                "盾牌猛击",
                "Slam forward with your shield, building Charge rapidly.",
                "持盾猛撞击退前方敌人并快速获取充能。",
                "skillicon_shieldbash",
                MeleeArc,
                Physical,
                12.0,
                1.5,
                3.4,
                2.6,
                1.35,
                1,
                Some((ArmorUp, 5.0, 0.18)),
                0.0,
            ),
            mk(
                "forcefield",
                "forcefield",
                2,
                "Forcefield",
                "力场护盾",
                "Project a protective energy barrier absorbing heavy hits.",
                "展开力场护盾，大幅提升护甲与生存能力。",
                "skillicon_forcefield",
                Buff,
                Electric,
                20.0,
                6.0,
                0.0,
                0.0,
                0.0,
                1,
                Some((ArmorUp, 12.0, 0.36)),
                0.14,
            ),
            mk(
                "overload",
                "overload",
                2,
                "Overload",
                "过载电涌",
                "Discharge a massive ring of crackling electric bolts.",
                "释放大范围过载电流新星，消耗能量伤害翻倍。",
                "skillicon_overload",
                Nova,
                Electric,
                24.0,
                3.6,
                0.0,
                5.6,
                1.85,
                1,
                None,
                0.0,
            ),
            mk(
                "dynamofield",
                "vortex field",
                2,
                "Dynamo Field",
                "磁力充能场",
                "Drop a crackling field that shocks foes and builds Charge.",
                "在脚下展开脉冲电场，持续电击敌人并充能。",
                "skillicon_dynamofield",
                Hazard,
                Electric,
                16.0,
                4.0,
                0.0,
                4.4,
                0.72,
                1,
                None,
                0.0,
            ),
            mk(
                "tremor",
                "tremor",
                2,
                "Tremor",
                "地震波",
                "Shockwave that weakens enemy damage and knocks foes back.",
                "释放广域地震波，击退并削弱周围敌人。",
                "skillicon_tremor",
                Nova,
                Physical,
                22.0,
                5.0,
                0.0,
                6.2,
                1.50,
                1,
                None,
                0.0,
            ),
            mk(
                "immobcopter",
                "slowcopter",
                2,
                "Immobilization Copter",
                "减速旋翼机",
                "Hovering drone slows and zaps enemies in range.",
                "部署减速旋翼机，持续电击并迟缓范围内敌人。",
                "skillicon_immobcopter",
                Hazard,
                Electric,
                18.0,
                7.0,
                0.0,
                5.0,
                0.65,
                1,
                None,
                0.0,
            ),
            mk(
                "aegisoffate",
                "electrifiedshield",
                2,
                "Aegis of Fate",
                "命运神盾",
                "Invoke divine armor surge and lightning retaliation.",
                "触发命运神盾护体，恢复生命并强化护甲与战意。",
                "skillicon_aegisoffate",
                Buff,
                Electric,
                24.0,
                9.0,
                0.0,
                0.0,
                0.0,
                1,
                Some((DamageUp, 10.0, 0.25)),
                0.22,
            ),
            psv(
                "chargerecon",
                "armorcharge",
                2,
                "Charge Reconstitution",
                "能量重构",
                "Spending Charge restores health over time.",
                "被动：提升暴击回血与防御护甲。",
                "skillicon_chargerecon",
                Electric,
            ),
            psv(
                "aegispassive",
                "tremorarmor",
                2,
                "Aegis Mastery",
                "神盾专精",
                "Boosts shield block chance and damage mitigation.",
                "被动：永久提升盾牌格挡率与护甲。",
                "skillicon_aegis",
                Physical,
            ),
            psv(
                "swordandboard",
                "passives",
                2,
                "Sword and Board",
                "剑盾合一",
                "Adds a percentage of shield armor to melee strikes.",
                "被动：提升近战伤害与格挡收益。",
                "skillicon_swordandboard",
                Physical,
            ),
        ],

        // ═══════════════════════════════════════════════════════════════════
        // 1: OUTLANDER (wanderer) — 30 skills
        // ═══════════════════════════════════════════════════════════════════
        1 => vec![
            // Tree 0: Warfare (7 active + 3 passive)
            mk(
                "rapidshot",
                "rapidshot",
                0,
                "Rapid Fire",
                "疾风连射",
                "Spray a fan of armor-shredding high-velocity shots.",
                "扇形高速连射，击退并撕裂前方敌阵。",
                "skillicon_rapidfire",
                MultiShot,
                Physical,
                13.0,
                1.1,
                12.0,
                0.0,
                0.88,
                3,
                None,
                0.0,
            ),
            mk(
                "dash",
                "dash",
                0,
                "Rune Vault",
                "符文后跃",
                "Backflip away while leaving a blinding arcane blast.",
                "向后腾跃拉开身位并在原地引爆符文冲击。",
                "skillicon_runevault",
                Blink,
                Physical,
                12.0,
                2.2,
                4.5,
                3.0,
                1.15,
                1,
                Some((Haste, 3.5, 0.30)),
                0.0,
            ),
            mk(
                "chaosshot",
                "chaosshot",
                0,
                "Chaos Burst",
                "混沌散射",
                "Fire ricocheting elemental bolts in a wide spread.",
                "发射四散弹射的混沌能量箭矢。",
                "skillicon_chaosburst",
                MultiShot,
                Electric,
                16.0,
                1.4,
                11.5,
                0.0,
                0.92,
                5,
                None,
                0.0,
            ),
            mk(
                "curseddaggers",
                "dartfan",
                0,
                "Cursed Daggers",
                "诅咒飞刃",
                "Hurl a fan of poisoned daggers that weaken enemies.",
                "掷出扇形毒刃，造成剧毒伤害并削弱目标。",
                "skillicon_curseddaggers",
                MultiShot,
                Poison,
                15.0,
                1.6,
                10.0,
                0.0,
                0.95,
                5,
                None,
                0.0,
            ),
            mk(
                "shatteringglaive",
                "explodingglaive",
                0,
                "Shattering Glaive",
                "碎裂战轮",
                "Throw a heavy glaive that detonates into shrapnel.",
                "投出重型战轮，命中后剧烈爆裂溅射周围。",
                "skillicon_shatteringglaive",
                Projectile,
                Physical,
                18.0,
                1.8,
                12.0,
                2.4,
                1.75,
                1,
                None,
                0.0,
            ),
            mk(
                "venomoushail",
                "plaguedart",
                0,
                "Venomous Hail",
                "剧毒箭雨",
                "Call down waves of poisonous arrows over target area.",
                "召唤铺天盖地的剧毒箭雨覆盖前方区域。",
                "skillicon_venomoushail",
                Hazard,
                Poison,
                24.0,
                4.5,
                9.0,
                4.5,
                0.85,
                1,
                None,
                0.0,
            ),
            mk(
                "snipershot",
                "snipershot",
                0,
                "Vortex Shot",
                "狙击穿心",
                "Deadly piercing rifle shot with massive crit power.",
                "蓄力穿透射击，对直线目标造成毁灭伤害。",
                "skillicon_snipershot",
                Projectile,
                Physical,
                16.0,
                1.5,
                14.0,
                0.0,
                2.15,
                1,
                None,
                0.0,
            ),
            psv(
                "longrange",
                "passives",
                0,
                "Long Range Mastery",
                "远程专精",
                "Boosts ranged weapon damage and range.",
                "被动：永久提升远程武器伤害与暴击率。",
                "skillicon_longrangemastery",
                Physical,
            ),
            psv(
                "akimbo",
                "passives",
                0,
                "Akimbo",
                "双枪大师",
                "Increases dual-wield execute chance and pistol damage.",
                "被动：大幅提升双持处决率与攻击伤害。",
                "skillicon_akimbo",
                Physical,
            ),
            psv(
                "dodgemastery",
                "passives",
                0,
                "Dodge Mastery",
                "闪避大师",
                "Permanently increases dodge chance against all attacks.",
                "被动：永久大幅提升闪避几率。",
                "skillicon_dodgemastery",
                Physical,
            ),
            // Tree 1: Lore (7 active + 3 passive)
            mk(
                "glaivethrow",
                "glaivethrow",
                1,
                "Glaive Throw",
                "回旋战轮",
                "Hurl a toxic bouncing glaive that pierces foes.",
                "掷出剧毒回旋战轮，穿透并腐蚀沿途敌人。",
                "skillicon_glaivethrow",
                Projectile,
                Poison,
                12.0,
                0.85,
                12.5,
                0.8,
                1.55,
                1,
                None,
                0.0,
            ),
            mk(
                "glaivesweep",
                "glaivesweep",
                1,
                "Glaive Sweep",
                "战轮横扫",
                "360-degree spinning glaive slash knocking back all foes.",
                "360度高速战轮横扫，击退并重创四周敌人。",
                "skillicon_glaivesweep",
                Nova,
                Physical,
                15.0,
                1.9,
                0.0,
                4.2,
                1.50,
                1,
                None,
                0.0,
            ),
            mk(
                "tanglingshot",
                "tanglingshot",
                1,
                "Tangling Shot",
                "缠绕射击",
                "Ensnare enemies in venomous roots that slow and poison.",
                "射出剧毒藤蔓矢，束缚并持续毒伤范围敌人。",
                "skillicon_tanglingshot",
                AoE,
                Poison,
                15.0,
                2.4,
                10.5,
                3.4,
                1.25,
                1,
                None,
                0.0,
            ),
            mk(
                "sandstorm",
                "sandstorm",
                1,
                "Sandstorm",
                "狂暴沙尘",
                "Launch a whirling desert vortex knocking enemies skyward.",
                "召唤呼啸沙暴向前推进并撕裂敌人。",
                "skillicon_sandstorm",
                Projectile,
                Physical,
                20.0,
                2.8,
                11.5,
                2.5,
                1.60,
                1,
                None,
                0.0,
            ),
            mk(
                "burningleap",
                "phantomflip",
                1,
                "Burning Leap",
                "烈焰腾跃",
                "Vault forward in a fiery arc scorching everything below.",
                "化作烈焰弧光向前突进并灼烧落点敌人。",
                "skillicon_burningleap",
                Blink,
                Fire,
                16.0,
                2.6,
                5.5,
                3.0,
                1.55,
                1,
                None,
                0.0,
            ),
            mk(
                "flamingglaives",
                "orbitglaive",
                1,
                "Flaming Glaives",
                "烈焰环轮",
                "Orbiting flaming glaives incinerate nearby enemies.",
                "召唤环绕周身的炽热战轮，猛烈灼烧近身敌人。",
                "skillicon_flamingglaives",
                Nova,
                Fire,
                20.0,
                2.4,
                0.0,
                4.8,
                1.75,
                1,
                None,
                0.0,
            ),
            mk(
                "bramblewall",
                "rootwall",
                1,
                "Bramble Wall",
                "荆棘之墙",
                "Erupt toxic brambles that damage and slow foes.",
                "召唤剧毒荆棘屏障，持续割裂与毒害区域内敌人。",
                "skillicon_bramblewall",
                Hazard,
                Poison,
                18.0,
                4.5,
                7.0,
                3.8,
                0.80,
                1,
                None,
                0.0,
            ),
            psv(
                "masterelements",
                "passives",
                1,
                "Master of the Elements",
                "元素主宰",
                "Boosts Poison, Fire, Ice and Electric damage.",
                "被动：大幅提升全元素（毒/火/冰/电）伤害。",
                "skillicon_masteroftheelements",
                Poison,
            ),
            psv(
                "sharethewealth",
                "sharethewealth",
                1,
                "Share the Wealth",
                "共享荣光",
                "Charge benefits extend to pet and boost crit & damage.",
                "被动：放大充能与宠物伤害，提升暴击率。",
                "skillicon_sharethewealth",
                Physical,
            ),
            psv(
                "poisonburst",
                "plague",
                1,
                "Poison Burst",
                "剧毒爆裂",
                "Slain enemies have a chance to explode in a toxic cloud.",
                "被动：击杀敌人时有几率引发剧毒爆炸波及周围。",
                "skillicon_poisonburst",
                Poison,
            ),
            // Tree 2: Sigil (7 active + 3 passive)
            mk(
                "shadowshot",
                "shadowshot",
                2,
                "Shadowshot",
                "暗影魔弹",
                "Splits into seeking shadow bolts upon impact.",
                "射出暗影魔弹，命中后分裂追踪周边目标。",
                "skillicon_shadowshot",
                MultiShot,
                Poison,
                16.0,
                1.3,
                12.5,
                0.9,
                1.05,
                4,
                None,
                0.0,
            ),
            mk(
                "banebreath",
                "zombiedust",
                2,
                "Bane Breath",
                "灾厄吐息",
                "Cone of cursed mist that poisons and raises shadowlings.",
                "喷吐诅咒毒雾，造成剧毒伤害并唤醒暗影仆从。",
                "skillicon_banebreath",
                MeleeArc,
                Poison,
                15.0,
                1.8,
                5.5,
                3.2,
                1.45,
                1,
                None,
                0.0,
            ),
            mk(
                "repulsionhex",
                "repulsion",
                2,
                "Repulsion Hex",
                "斥力巫术",
                "Arcane ward knocking back any enemy who approaches.",
                "施加斥力护印，震退并电击试图靠近的敌人。",
                "skillicon_repulsionhex",
                Nova,
                Electric,
                16.0,
                3.4,
                0.0,
                4.6,
                1.15,
                1,
                Some((ArmorUp, 6.0, 0.16)),
                0.0,
            ),
            mk(
                "stonepact",
                "pacts",
                2,
                "Stone Pact",
                "磐石契约",
                "Inscribe a protective sigil granting armor & HP regen.",
                "在地面刻画磐石契约法阵，强化防御并持续回复。",
                "skillicon_stonepact",
                Buff,
                Physical,
                18.0,
                6.5,
                0.0,
                0.0,
                0.0,
                1,
                Some((ArmorUp, 11.0, 0.32)),
                0.16,
            ),
            mk(
                "shadowmantle",
                "shadowmantle",
                2,
                "Shadowmantle",
                "暗影披风",
                "Cloak in darkness for blazing haste and reflected shots.",
                "披覆暗影斗篷，提升移速攻速并增幅攻击力。",
                "skillicon_shadowmantle",
                Buff,
                Poison,
                18.0,
                7.0,
                0.0,
                0.0,
                0.0,
                1,
                Some((Haste, 9.0, 0.35)),
                0.0,
            ),
            mk(
                "bladepact",
                "hexdeck",
                2,
                "Blade Pact",
                "利刃契约",
                "Inscribe a lethal sigil empowering speed and armor shred.",
                "刻画利刃符印，爆发攻速与暴击输出。",
                "skillicon_bladepact",
                Buff,
                Physical,
                18.0,
                7.0,
                0.0,
                0.0,
                0.0,
                1,
                Some((DamageUp, 10.0, 0.30)),
                0.0,
            ),
            mk(
                "shadowbrute",
                "summonbrute",
                2,
                "Shadowling Brute",
                "暗影巨兽",
                "Summon a hulking Shadowling Brute to smash enemies.",
                "召唤狂暴的暗影巨兽为你冲锋陷阵。",
                "skillicon_shadowlingbrute",
                Summon,
                Poison,
                28.0,
                12.0,
                0.0,
                0.0,
                1.45,
                1,
                None,
                0.0,
            ),
            psv(
                "shadowammo",
                "zombiepassive",
                2,
                "Shadowling Ammo",
                "暗影弹药",
                "Adds poison damage and boosts summoned ally damage.",
                "被动：提升宠物与召唤物伤害及元素伤害。",
                "skillicon_shadowlingammo",
                Poison,
            ),
            psv(
                "deathritual",
                "deathspiral",
                2,
                "Death Ritual",
                "死亡仪式",
                "Extends summon power and boosts critical strike damage.",
                "被动：强化暴击伤害与召唤物战力。",
                "skillicon_deathritual",
                Poison,
            ),
            psv(
                "shotgonne",
                "passives",
                2,
                "Shotgonne Mastery",
                "霰弹枪专精",
                "Amplifies physical damage and crit chance.",
                "被动：提升武器伤害与暴击几率。",
                "skillicon_shotgonne",
                Physical,
            ),
        ],

        // ═══════════════════════════════════════════════════════════════════
        // 2: EMBERMAGE (arbiter) — 30 skills
        // ═══════════════════════════════════════════════════════════════════
        2 => vec![
            // Tree 0: Inferno (7 active + 3 passive)
            mk(
                "magmaspear",
                "magmaspear",
                0,
                "Magma Spear",
                "熔岩长矛",
                "Piercing lance of molten rock that burns enemies.",
                "发射穿透敌阵的炽热熔岩长矛并附带灼烧。",
                "skillicon_magmaspear",
                Projectile,
                Fire,
                13.0,
                0.9,
                13.0,
                0.0,
                1.65,
                1,
                None,
                0.0,
            ),
            mk(
                "magmamace",
                "magmamace",
                0,
                "Magma Mace",
                "熔岩重锤",
                "Conjure a giant fiery mace to smash foes in front.",
                "具现巨型熔岩战锤重击前方扇形敌人。",
                "skillicon_magmamace",
                MeleeArc,
                Fire,
                16.0,
                1.4,
                3.8,
                2.8,
                1.80,
                1,
                None,
                0.0,
            ),
            mk(
                "firebombs",
                "firebomb",
                0,
                "Firebombs",
                "烈焰炸弹",
                "Hurl exploding firebombs that leave burning embers.",
                "投掷爆裂火弹，范围引爆并灼烧目标。",
                "skillicon_firebombs",
                AoE,
                Fire,
                17.0,
                1.7,
                10.0,
                3.2,
                1.60,
                1,
                None,
                0.0,
            ),
            mk(
                "blazingpillar",
                "blazingpillar",
                0,
                "Blazing Pillar",
                "烈焰火柱",
                "Raise seeking pillars of flame that incinerate foes.",
                "召唤灼热火柱群持续焚烧区域内的敌人。",
                "skillicon_blazingpillar",
                Hazard,
                Fire,
                22.0,
                4.2,
                8.5,
                3.8,
                0.90,
                1,
                None,
                0.0,
            ),
            mk(
                "infernalcollapse",
                "firenova",
                0,
                "Infernal Collapse",
                "炼狱崩塌",
                "Detonate a massive fiery implosion at target point.",
                "在目标区域引爆炼狱火球，造成毁灭性火焰伤害。",
                "skillicon_infernalcollapse",
                AoE,
                Fire,
                24.0,
                3.2,
                10.5,
                4.2,
                2.15,
                1,
                None,
                0.0,
            ),
            mk(
                "immolationaura",
                "flameaura",
                0,
                "Immolation Aura",
                "献祭光环",
                "Cloak yourself in protective flames reducing damage taken.",
                "烈焰护体，大幅提升护甲与火焰反伤。",
                "skillicon_immolationaura",
                Buff,
                Fire,
                18.0,
                7.0,
                0.0,
                0.0,
                0.0,
                1,
                Some((ArmorUp, 12.0, 0.30)),
                0.08,
            ),
            mk(
                "firestorm",
                "firestorm",
                0,
                "Firestorm",
                "火焰风暴",
                "Rain down meteors that make enemies vulnerable to fire.",
                "召唤漫天火雨持续轰击并易伤大片敌人。",
                "skillicon_firestorm",
                Hazard,
                Fire,
                28.0,
                5.5,
                9.5,
                5.2,
                1.05,
                1,
                None,
                0.0,
            ),
            psv(
                "chargemastery",
                "passives",
                0,
                "Charge Mastery",
                "充能专精",
                "Skills fill the Embermage Charge bar much faster.",
                "被动：施法充能速度大幅提升，更快进入零蓝过载。",
                "skillicon_chargemastery",
                Fire,
            ),
            psv(
                "elemattune",
                "passives",
                0,
                "Elemental Attunement",
                "元素调和",
                "Extends elemental burn/freeze/shock duration and damage.",
                "被动：永久提升全元素伤害与异常状态威力。",
                "skillicon_elemattune",
                Fire,
            ),
            psv(
                "firebrand",
                "passives",
                0,
                "Fire Brand",
                "火焰烙印",
                "Deal heavy bonus fire damage against burning foes.",
                "被动：对燃烧敌人造成额外火焰伤害并提升暴击。",
                "skillicon_firebrand",
                Fire,
            ),
            // Tree 1: Frost (7 active + 3 passive)
            mk(
                "hailstorm",
                "hailstones",
                1,
                "Hailstorm",
                "冰雹风暴",
                "Call down freezing ice shards to chill and shatter foes.",
                "召唤冰雹倾泻目标区域，冻结并重创敌人。",
                "skillicon_hailstorm",
                AoE,
                Ice,
                20.0,
                2.5,
                10.5,
                3.8,
                1.70,
                1,
                None,
                0.0,
            ),
            mk(
                "frostphase",
                "teleport",
                1,
                "Frost Phase",
                "冰霜闪现",
                "Instantly teleport forward in a chilling burst of ice.",
                "瞬间向目标方向闪现并在落点引发寒冰爆裂。",
                "skillicon_frostphase",
                Blink,
                Ice,
                12.0,
                1.8,
                6.8,
                2.8,
                1.15,
                1,
                Some((Haste, 2.5, 0.25)),
                0.0,
            ),
            mk(
                "elementalboon",
                "elementalboon",
                1,
                "Elemental Boon",
                "元素恩赐",
                "Surge elemental power, armor and haste.",
                "全面激发元素魔力、防御与移速。",
                "skillicon_elementalboon",
                Buff,
                Ice,
                20.0,
                8.0,
                0.0,
                0.0,
                0.0,
                1,
                Some((DamageUp, 12.0, 0.30)),
                0.12,
            ),
            mk(
                "frostwave",
                "icewave",
                1,
                "Frost Wave",
                "寒冰冲击波",
                "Unleash a freezing glacier wave tearing through lines.",
                "释放多道寒冰裂浪，冻结并贯穿前方敌阵。",
                "skillicon_frostwave",
                MultiShot,
                Ice,
                20.0,
                1.8,
                11.5,
                1.2,
                1.25,
                3,
                None,
                0.0,
            ),
            mk(
                "iceprison",
                "iceprison",
                1,
                "Ice Prison",
                "寒冰牢笼",
                "Encase enemies in a ring of razor-sharp frost pillars.",
                "升起寒冰牢笼环绕敌人并造成持续冰霜伤害。",
                "skillicon_iceprison",
                Hazard,
                Ice,
                22.0,
                4.5,
                9.0,
                3.6,
                0.85,
                1,
                None,
                0.0,
            ),
            mk(
                "astralally",
                "iceelemental",
                1,
                "Astral Ally",
                "星界盟友",
                "Summon an arcane duplicate that casts elemental spells.",
                "召唤星界元素分身，自动施法轰击敌人。",
                "skillicon_astralally",
                Summon,
                Ice,
                28.0,
                12.0,
                0.0,
                0.0,
                1.40,
                1,
                None,
                0.0,
            ),
            mk(
                "icyblast",
                "iceblast",
                1,
                "Icy Blast",
                "寒冰齐射",
                "Fire a dense volley of 5 piercing ice spikes.",
                "扇形喷射5枚穿透冰锥，造成高额冰冻伤害。",
                "skillicon_icyblast",
                MultiShot,
                Ice,
                15.0,
                1.2,
                11.0,
                0.0,
                0.90,
                5,
                None,
                0.0,
            ),
            psv(
                "staffmastery",
                "passives",
                1,
                "Staff Mastery",
                "法杖专精",
                "Boosts elemental penetration and weapon damage.",
                "被动：提升法术与法杖基础伤害。",
                "skillicon_staffmastery",
                Ice,
            ),
            psv(
                "frozenfate",
                "frozen soul",
                1,
                "Frozen Fate",
                "冰封宿命",
                "Slaying enemies freezes nearby foes and boosts armor.",
                "被动：提升护甲与冰霜控制伤害。",
                "skillicon_frozenfate",
                Ice,
            ),
            psv(
                "icebrand",
                "passives",
                1,
                "Ice Brand",
                "寒冰烙印",
                "Deal heavy bonus frost damage against frozen foes.",
                "被动：对冻结敌人造成额外寒冰与暴击伤害。",
                "skillicon_icebrand",
                Ice,
            ),
            // Tree 2: Storm (7 active + 3 passive)
            mk(
                "prismaticbolt",
                "prismaticbolt",
                2,
                "Prismatic Bolt",
                "棱镜魔箭",
                "Fire 5 homing elemental bolts of Fire, Ice, Shock & Poison.",
                "发射5枚四系追踪棱镜魔箭，触发全元素异常。",
                "skillicon_prismaticbolt",
                MultiShot,
                Electric,
                15.0,
                1.1,
                13.0,
                0.0,
                0.85,
                5,
                None,
                0.0,
            ),
            mk(
                "shockingburst",
                "shock",
                2,
                "Shocking Burst",
                "电击爆发",
                "Channel crackling arcs of lightning in a forward cone.",
                "向正前方释放狂暴雷电弧光并触发感电。",
                "skillicon_shockingburst",
                MeleeArc,
                Electric,
                14.0,
                1.0,
                5.2,
                3.0,
                1.55,
                1,
                None,
                0.0,
            ),
            mk(
                "thunderlocus",
                "storm",
                2,
                "Thunder Locus",
                "雷霆之眼",
                "Summon a stationary storm orb striking nearby foes.",
                "召唤雷霆法球悬空持续降下连锁闪电。",
                "skillicon_thunderlocus",
                Hazard,
                Electric,
                22.0,
                5.0,
                9.0,
                4.8,
                0.95,
                1,
                None,
                0.0,
            ),
            mk(
                "arcbeam",
                "arcbeam",
                2,
                "Arc Beam",
                "电弧射线",
                "Piercing beam of pure lightning that chains on kill.",
                "发射高压贯穿电弧光束，造成极高闪电伤害。",
                "skillicon_arcbeam",
                Projectile,
                Electric,
                18.0,
                1.4,
                13.5,
                0.0,
                1.95,
                1,
                None,
                0.0,
            ),
            mk(
                "shockbolts",
                "shockbolt",
                2,
                "Shockbolts",
                "电弧弹幕",
                "Release erratic bouncing electric orbs along the ground.",
                "释放多枚贴地弹跳的高压电球轰击前方。",
                "skillicon_shockbolts",
                MultiShot,
                Electric,
                17.0,
                1.5,
                11.5,
                0.8,
                0.95,
                4,
                None,
                0.0,
            ),
            mk(
                "deathsbounty",
                "rejuvenatingkill",
                2,
                "Death's Bounty",
                "死神赏赐",
                "Curse enemies so hits drain life and mana back to you.",
                "诅咒前方敌人，造成伤害并恢复自身生命。",
                "skillicon_deathsbounty",
                AoE,
                Electric,
                16.0,
                3.2,
                9.5,
                3.6,
                1.30,
                1,
                None,
                0.14,
            ),
            mk(
                "shockingorb",
                "shockorb",
                2,
                "Shocking Orb",
                "雷霆法球",
                "Slow-moving orb that radiates lightning bolts as it travels.",
                "发射缓慢推进的巨型雷球，沿途轰击周围敌人。",
                "skillicon_shockingorb",
                Projectile,
                Electric,
                22.0,
                2.2,
                13.0,
                2.8,
                1.90,
                1,
                None,
                0.0,
            ),
            psv(
                "prismaticrift",
                "portal",
                2,
                "Prismatic Rift",
                "棱镜裂隙",
                "Boosts dodge chance and arcane teleport resilience.",
                "被动：提升闪避率与移动速度。",
                "skillicon_prismaticrift",
                Electric,
            ),
            psv(
                "wandchaos",
                "wandchaos",
                2,
                "Wand Chaos",
                "魔杖混沌",
                "Basic attacks & skills gain bonus elemental crit power.",
                "被动：提升元素伤害与暴击几率。",
                "skillicon_wandchaos",
                Electric,
            ),
            psv(
                "lightningbrand",
                "passives",
                2,
                "Lightning Brand",
                "雷霆烙印",
                "Deal heavy bonus lightning damage against shocked foes.",
                "被动：对感电敌人追加雷霆伤害并强化暴击伤害。",
                "skillicon_lightningbrand",
                Electric,
            ),
        ],

        // ═══════════════════════════════════════════════════════════════════
        // 3: BERSERKER (berserker) — 30 skills
        // ═══════════════════════════════════════════════════════════════════
        _ => vec![
            // Tree 0: Hunter (7 active + 3 passive)
            mk(
                "eviscerate",
                "eviscerate",
                0,
                "Eviscerate",
                "开膛破肚",
                "Vicious claw cleave tearing through all enemies ahead.",
                "狂野利爪扇形撕裂，造成极高近战爆发。",
                "skillicon_eviscerate",
                MeleeArc,
                Physical,
                12.0,
                1.1,
                3.5,
                2.5,
                1.72,
                1,
                None,
                0.0,
            ),
            mk(
                "howl",
                "howl",
                0,
                "Howl",
                "野性战嚎",
                "Terrifying roar that slows foes and boosts attack power.",
                "震慑四周敌人并激发自身狂暴攻击力。",
                "skillicon_howl",
                Nova,
                Physical,
                14.0,
                4.0,
                0.0,
                5.2,
                0.85,
                1,
                Some((DamageUp, 8.0, 0.28)),
                0.0,
            ),
            mk(
                "raze",
                "bigstrike",
                0,
                "Raze",
                "重拳破击",
                "Focused uppercut delivering massive single-target burst.",
                "蓄力猛击造成超高单体爆发与击飞。",
                "skillicon_raze",
                MeleeArc,
                Physical,
                14.0,
                1.0,
                3.2,
                1.8,
                2.15,
                1,
                None,
                0.0,
            ),
            mk(
                "wolfstrike",
                "wolfstrike",
                0,
                "Wolfstrike",
                "孤狼突袭",
                "Lunge forward with spectral jaws shredding enemies.",
                "化身幽灵巨狼向前猛扑撕碎沿途敌人。",
                "skillicon_wolfstrike",
                Blink,
                Physical,
                16.0,
                2.4,
                5.8,
                2.6,
                1.75,
                1,
                None,
                0.0,
            ),
            mk(
                "battlerage",
                "battlerage",
                0,
                "Battle Rage",
                "战斗怒火",
                "Enter a furious stance scaling damage & armor with foes.",
                "激发战斗怒意，大幅提升伤害与护甲。",
                "skillicon_battlerage",
                Buff,
                Physical,
                18.0,
                7.5,
                0.0,
                0.0,
                0.0,
                1,
                Some((DamageUp, 12.0, 0.34)),
                0.0,
            ),
            mk(
                "rupture",
                "implodingstrike",
                0,
                "Rupture",
                "血肉爆裂",
                "Impale a target so they violently explode in flames.",
                "重击目标并引爆烈焰冲击波及周边。",
                "skillicon_rupture",
                AoE,
                Fire,
                18.0,
                2.2,
                4.0,
                3.4,
                1.95,
                1,
                None,
                0.0,
            ),
            mk(
                "executioner",
                "slaughter",
                0,
                "Ravage",
                "狂乱屠戮",
                "Unleash a furious storm of twin-claw strikes all around.",
                "向四周发动狂风暴雨般的双爪连斩。",
                "skillicon_ravage",
                Nova,
                Physical,
                22.0,
                2.6,
                0.0,
                4.4,
                1.90,
                1,
                None,
                0.0,
            ),
            psv(
                "bloodhunger",
                "lifeleech",
                0,
                "Blood Hunger",
                "嗜血渴望",
                "Critical hits restore a percentage of your maximum HP.",
                "被动：每次暴击立即回复生命值，续航神技。",
                "skillicon_bloodhunger",
                Physical,
            ),
            psv(
                "execprecision",
                "passives",
                0,
                "Executioner",
                "处决者",
                "Greatly boosts dual-wield Execute chance & Charge gain.",
                "被动：大幅提升双持处决几率与充能速率。",
                "skillicon_executioner",
                Physical,
            ),
            psv(
                "rampage",
                "berserkerrage",
                0,
                "Rampage",
                "狂暴连杀",
                "Boosts movement speed, attack speed, and melee damage.",
                "被动：提升移速、攻速与物理伤害。",
                "skillicon_rampage",
                Physical,
            ),
            // Tree 1: Tundra (7 active + 3 passive)
            mk(
                "frostbreath",
                "icebreath",
                1,
                "Frost Breath",
                "寒霜吐息",
                "Exhale a cone of biting frost chilling and weakening foes.",
                "喷吐极寒冰雾，冻结并使敌人易伤。",
                "skillicon_frostbreath",
                MeleeArc,
                Ice,
                15.0,
                1.8,
                5.2,
                3.2,
                1.50,
                1,
                None,
                0.0,
            ),
            mk(
                "stormclaw",
                "stormclaw",
                1,
                "Stormclaw",
                "风暴利爪",
                "Charge your weapons with chaining lightning arcs.",
                "以风暴雷电附魔武器，提升战意并触发连锁电击。",
                "skillicon_stormclaw",
                Buff,
                Electric,
                18.0,
                8.0,
                0.0,
                0.0,
                0.0,
                1,
                Some((Haste, 10.0, 0.32)),
                0.0,
            ),
            mk(
                "stormhatchet",
                "stormhatchet",
                1,
                "Storm Hatchet",
                "风暴飞斧",
                "Hurl a piercing electric hatchet that rapidly builds Charge.",
                "掷出贯穿雷电飞斧，远程打击并快速充能。",
                "skillicon_stormhatchet",
                Projectile,
                Electric,
                14.0,
                1.0,
                12.5,
                0.0,
                1.65,
                1,
                None,
                0.0,
            ),
            mk(
                "northernrage",
                "geysers",
                1,
                "Northern Rage",
                "北境之怒",
                "Erupt icy geysers in a ring shattering nearby foes.",
                "引爆环状极寒喷泉，冻结并重创周围所有敌人。",
                "skillicon_northernrage",
                Nova,
                Ice,
                22.0,
                3.0,
                0.0,
                5.2,
                1.80,
                1,
                None,
                0.0,
            ),
            mk(
                "iceshield",
                "iceshield",
                1,
                "Ice Shield",
                "寒冰护盾",
                "Surround yourself in frost armor reflecting projectiles.",
                "凝聚坚固冰盾，大幅提升护甲与抗性。",
                "skillicon_iceshield",
                Buff,
                Ice,
                18.0,
                7.0,
                0.0,
                0.0,
                0.0,
                1,
                Some((ArmorUp, 11.0, 0.36)),
                0.08,
            ),
            mk(
                "permafrost",
                "permafrost",
                1,
                "Permafrost",
                "永恒冻土",
                "Blanket the battlefield in freezing mist dealing DoT.",
                "在战场上铺开永恒冰雾，持续冻结并杀伤敌人。",
                "skillicon_permafrost",
                Hazard,
                Ice,
                24.0,
                5.0,
                0.0,
                5.5,
                0.90,
                1,
                None,
                0.0,
            ),
            mk(
                "glacialshatter",
                "glacialspike",
                1,
                "Glacial Shatter",
                "冰川崩裂",
                "Erupt explosive glacial spikes beneath target enemies.",
                "在目标脚下召唤爆裂冰川尖刺造成巨额冰伤。",
                "skillicon_glacialshatter",
                AoE,
                Ice,
                22.0,
                2.6,
                9.0,
                3.8,
                2.05,
                1,
                None,
                0.0,
            ),
            psv(
                "coldsteel",
                "passives",
                1,
                "Cold Steel Mastery",
                "寒钢专精",
                "Boosts both Physical and Ice damage permanently.",
                "被动：永久提升物理与寒冰双系伤害。",
                "skillicon_coldsteel",
                Ice,
            ),
            psv(
                "shatterstorm",
                "shatter",
                1,
                "Shatter Storm",
                "碎冰风暴",
                "Frozen kills trigger chilling bursts & boost elem dmg.",
                "被动：大幅提升冰霜/雷霆元素伤害与暴击。",
                "skillicon_shatterstorm",
                Ice,
            ),
            psv(
                "rageretaliate",
                "retaliate",
                1,
                "Rage Retaliation",
                "怒火反击",
                "Counterattack nearby foes and boost armor & crit dmg.",
                "被动：提升护甲与暴击伤害。",
                "skillicon_rageretaliate",
                Physical,
            ),
            // Tree 2: Shadow (7 active + 3 passive)
            mk(
                "shadowburst",
                "shadowleap",
                2,
                "Shadowburst",
                "暗影突袭",
                "Transform into a spectral wolf, dashing through foes and healing.",
                "化作暗影狼疾驰穿敌，造成伤害并回复生命。",
                "skillicon_shadowburst",
                Blink,
                Physical,
                15.0,
                2.2,
                5.6,
                2.6,
                1.45,
                1,
                None,
                0.14,
            ),
            mk(
                "wolfshade",
                "wolfshade",
                2,
                "Wolf Shade",
                "幽冥狼影",
                "Summon a spectral Wolf Shade that hunts foes & heals you.",
                "召唤幽冥狼影自动追猎敌人并为你汲取生命。",
                "skillicon_wolfshade",
                Summon,
                Ice,
                24.0,
                10.0,
                0.0,
                0.0,
                1.30,
                1,
                None,
                0.10,
            ),
            mk(
                "shadowbind",
                "shadowbind",
                2,
                "Shadowbind",
                "暗影链接",
                "Link enemies in shadow chains sharing damage between them.",
                "以暗影锁链链接范围敌人并造成暗影震爆。",
                "skillicon_shadowbind",
                AoE,
                Electric,
                16.0,
                3.2,
                8.5,
                4.2,
                1.35,
                1,
                None,
                0.0,
            ),
            mk(
                "savagerush",
                "dash",
                2,
                "Savage Rush",
                "野蛮冲撞",
                "Sprint furiously forward trampling everything in your path.",
                "狂暴冲锋践踏沿途所有敌人并赋予加速。",
                "skillicon_savagerush",
                Blink,
                Physical,
                16.0,
                2.5,
                6.2,
                2.8,
                1.60,
                1,
                Some((Haste, 3.0, 0.30)),
                0.0,
            ),
            mk(
                "chainsnare",
                "pull",
                2,
                "Chain Snare",
                "锁链拉拽",
                "Drag surrounding enemies inward into claw range.",
                "甩出寒铁锁链将四周敌人拉至身前重击。",
                "skillicon_chainsnare",
                Nova,
                Physical,
                16.0,
                3.2,
                0.0,
                5.8,
                1.25,
                1,
                None,
                0.0,
            ),
            mk(
                "battlestandard",
                "battlestandard",
                2,
                "Battle Standard",
                "战魂军旗",
                "Plant a totem boosting dodge, charge gain, and armor.",
                "插下战魂军旗，持续强化闪避、充能与伤害。",
                "skillicon_battlestandard",
                Hazard,
                Physical,
                22.0,
                9.0,
                0.0,
                5.2,
                0.65,
                1,
                Some((ArmorUp, 12.0, 0.28)),
                0.0,
            ),
            mk(
                "wolfpack",
                "wolfpack",
                2,
                "Wolfpack",
                "群狼奔袭",
                "Unleash 5 spectral wolves homing in on all nearby foes.",
                "召唤5头追踪幽灵狼扑杀前方所有敌人。",
                "skillicon_wolfpack",
                MultiShot,
                Physical,
                24.0,
                2.0,
                12.0,
                0.8,
                1.15,
                5,
                None,
                0.0,
            ),
            psv(
                "redwolf",
                "redwolf",
                2,
                "Red Wolf",
                "赤狼之魂",
                "Critical hits unleash a spectral wolf for heavy bonus dmg.",
                "被动：大幅提升攻击伤害与暴击伤害。",
                "skillicon_redwolf",
                Physical,
            ),
            psv(
                "frenzymastery",
                "passives",
                2,
                "Frenzy Mastery",
                "狂暴专精",
                "Extends Blood Frenzy duration and accelerates Charge.",
                "被动：加速狂暴充能并提升暴击率。",
                "skillicon_frenzymastery",
                Physical,
            ),
            psv(
                "shredarmor",
                "passives",
                2,
                "Shred Armor",
                "撕裂护甲",
                "Melee strikes shred enemy armor and bolster your own.",
                "被动：提升破甲伤害与自身护甲。",
                "skillicon_shredarmor",
                Physical,
            ),
        ],
    }
}

/// Prefix for universal learned Spell Scroll IDs bindable to hotbar slots.
pub const SHARED_SPELL_PREFIX: &str = "spell:";

/// Convert a universal spell key (e.g. `"fireball"`) into its castable SkillBook ID (`"spell:fireball"`).
pub fn shared_spell_id(key: &str) -> String {
    let norm = key.to_ascii_lowercase();
    if norm.starts_with(SHARED_SPELL_PREFIX) {
        norm
    } else {
        format!("{SHARED_SPELL_PREFIX}{norm}")
    }
}

/// Map legacy v0.7 skill IDs onto their current v0.8 identifiers so existing saves never lose ranks or bindings.
pub fn migrate_legacy_skill_id(id: &str) -> &str {
    match id {
        "quake" => "emberquake",
        "repairbot" => "healbot",
        "plaguedart" => "venomoushail",
        "dartfan" => "curseddaggers",
        "pacts" => "stonepact",
        "repulsion" => "repulsionhex",
        "firenova" => "infernalcollapse",
        "hailstones" => "hailstorm",
        "icewave" => "frostwave",
        "iceblast" => "icyblast",
        "frostbite" => "frozenfate",
        "shockbolt" => "shockbolts",
        "bigstrike" => "raze",
        "icebreath" => "frostbreath",
        "shatter" => "shatterstorm",
        "shadowleap" => "shadowburst",
        other => other,
    }
}

/// The 6 universal Torchlight II Spell Scrolls that any class can learn & bind to hotbar slots.
pub fn default_shared_spells() -> Vec<SkillDef> {
    use BuffKind::{DamageUp, Haste};
    use Element::*;
    use SkillKind::*;
    vec![
        mk(
            "spell:fireball",
            "fireball",
            3,
            "Spell: Fireball",
            "火球术",
            "Hurl an explosive fireball scorching foes in a blast radius.",
            "发射炽热爆裂火球，点燃并重创范围内敌人。",
            "skillicon_magmamace",
            Projectile,
            Fire,
            18.0,
            2.2,
            14.0,
            2.1,
            1.55,
            1,
            None,
            0.0,
        ),
        mk(
            "spell:frostball",
            "frost",
            3,
            "Spell: Frost",
            "寒冰箭",
            "Launch 3 piercing shards of frost that chill enemies.",
            "释放3道穿透寒冰箭，冻结并减速前方敌人。",
            "skillicon_icyblast",
            MultiShot,
            Ice,
            18.0,
            2.4,
            13.0,
            0.0,
            1.20,
            3,
            None,
            0.0,
        ),
        mk(
            "spell:healall",
            "healall",
            3,
            "Spell: Heal All",
            "群体治疗",
            "Channel restorative light healing both Hero and Pet.",
            "释放治愈光环，同时恢复主角与宠物 35% 最大生命。",
            "skillicon_healbot",
            Buff,
            Physical,
            24.0,
            10.0,
            0.0,
            0.0,
            0.0,
            1,
            None,
            0.35,
        ),
        mk(
            "spell:haste",
            "haste",
            3,
            "Spell: Haste",
            "迅捷加速",
            "Surge with arcane velocity (+30% move speed for 12s).",
            "释放迅捷法术，12秒内大幅提升移动与战斗节奏。",
            "skillicon_haste",
            Buff,
            Electric,
            20.0,
            14.0,
            0.0,
            0.0,
            0.0,
            1,
            Some((Haste, 12.0, 0.30)),
            0.0,
        ),
        mk(
            "spell:skeleton",
            "summonskeleton",
            3,
            "Spell: Summon Skeleton",
            "召唤骷髅",
            "Raise a loyal Skeleton Warrior to fight at your side.",
            "召唤一名骷髅战士协同作战。",
            "skillicon_shadowlingbrute",
            Summon,
            Poison,
            26.0,
            12.0,
            0.0,
            0.0,
            0.0,
            1,
            None,
            0.0,
        ),
        mk(
            "spell:elementaloverload",
            "elementaloverload",
            3,
            "Spell: Elemental Overload",
            "元素过载",
            "Supercharge elemental & weapon attacks (+25% DMG for 12s).",
            "激发元素过载，12秒内造成 +25% 额外伤害。",
            "skillicon_elementalboon",
            Buff,
            Fire,
            22.0,
            15.0,
            0.0,
            0.0,
            0.0,
            1,
            Some((DamageUp, 12.0, 0.25)),
            0.0,
        ),
    ]
}

#[derive(Clone, Debug)]
pub struct SkillBook {
    pub class_id: u8,
    pub defs: Vec<SkillDef>,
    /// Universal Torchlight II Spell Scroll definitions (castable & bindable once learned in `hero_spells`).
    pub spell_defs: Vec<SkillDef>,
    pub ranks: HashMap<String, u8>,
    pub cooldowns: HashMap<String, f32>,
    /// 3 quick-cast skill slots mapped to `Y`, `B`, `R1+Y` / keyboard `3`, `4`, `5`.
    pub hotbar: [String; 3],
    pub skill_points: u32,
    /// Class Charge Bar `0.0..=100.0`.
    /// - Engineer (0): 5 discrete Charge orbs (20 charge each); consumed on Blitz/Aegis skills.
    /// - Outlander (1): continuous meter granting passive +atk/cast speed, crit, and dodge.
    /// - Embermage (2): at 100 triggers 6s Elemental Overcharge (0 mana cost +25% dmg).
    /// - Berserker (3): at 100 triggers 6s Blood Frenzy (100% crit +25% speed + life leech).
    pub charge: f32,
    /// Remaining seconds of Overcharge (Embermage) / Blood Frenzy (Berserker).
    pub frenzy_timer: f32,
    /// Learned universal Spell Scrolls (up to 4 hero slots, e.g. `fireball`, `frostball`, `healall`, `haste`).
    pub hero_spells: Vec<String>,
    /// Learned universal Spell Scrolls on the Pet (up to 4 pet slots; auto-cast by pet!).
    pub pet_spells: Vec<String>,
}

impl Default for SkillBook {
    fn default() -> Self {
        let mut sb = Self {
            class_id: 3,
            defs: Vec::new(),
            spell_defs: default_shared_spells(),
            ranks: HashMap::new(),
            cooldowns: HashMap::new(),
            hotbar: Default::default(),
            skill_points: 1,
            charge: 0.0,
            frenzy_timer: 0.0,
            hero_spells: Vec::new(),
            pet_spells: Vec::new(),
        };
        sb.ensure_class(3);
        sb
    }
}

impl SkillBook {
    pub fn ensure_class(&mut self, class_id: u8) {
        if self.spell_defs.is_empty() {
            self.spell_defs = default_shared_spells();
        }
        if self.class_id == class_id && !self.defs.is_empty() {
            return;
        }
        self.class_id = class_id;
        self.defs = default_class_skills(class_id);
        self.ranks.clear();
        self.cooldowns.clear();
        self.hotbar = Default::default();
        if let Some(first) = self.defs.first() {
            self.ranks.insert(first.id.clone(), 1);
            self.hotbar[0] = first.id.clone();
        }
    }

    /// Overlay real Torchlight II `.DAT` display names, descriptions, Tier 1/2/3 texts, and icons
    /// from `media/skills/<cls>/`.
    pub fn hydrate_from_templates(&mut self, tpls: &HashMap<String, SkillTemplate>) {
        for def in &mut self.defs {
            let hit = tpls.get(&def.dat_key).or_else(|| tpls.get(&def.id));
            if let Some(t) = hit {
                if !t.display_name.is_empty() {
                    def.name_en = t.display_name.clone();
                }
                if !t.description.is_empty() {
                    def.desc_en = t.description.clone();
                }
                if !t.tier1_desc.is_empty() {
                    def.tier1_desc = t.tier1_desc.clone();
                }
                if !t.tier2_desc.is_empty() {
                    def.tier2_desc = t.tier2_desc.clone();
                }
                if !t.tier3_desc.is_empty() {
                    def.tier3_desc = t.tier3_desc.clone();
                }
                if !t.icon.is_empty() {
                    def.icon = t.icon.clone();
                }
                def.max_level = t.max_level.max(1);
            }
        }
    }

    pub fn get_def(&self, id: &str) -> Option<&SkillDef> {
        self.defs
            .iter()
            .find(|d| d.id == id)
            .or_else(|| self.spell_defs.iter().find(|d| d.id == id))
    }

    pub fn rank(&self, id: &str) -> u8 {
        if let Some(key) = id.strip_prefix(SHARED_SPELL_PREFIX) {
            return u8::from(self.hero_spells.iter().any(|s| s == key));
        }
        self.ranks.get(id).copied().unwrap_or(0)
    }

    pub fn total_ranks(&self) -> u32 {
        self.ranks.values().map(|&r| r as u32).sum()
    }

    pub fn cooldown_remaining(&self, id: &str) -> f32 {
        self.cooldowns.get(id).copied().unwrap_or(0.0).max(0.0)
    }

    pub fn start_cooldown(&mut self, id: &str, secs: f32) {
        if secs > 0.0 {
            self.cooldowns.insert(id.to_string(), secs);
        }
    }

    pub fn learn(&mut self, id: &str) -> bool {
        if self.skill_points == 0 {
            return false;
        }
        let Some(def) = self.get_def(id).cloned() else {
            return false;
        };
        let cur = self.rank(id);
        if cur >= def.max_level {
            return false;
        }
        self.skill_points -= 1;
        self.ranks.insert(id.to_string(), cur + 1);
        if def.kind != SkillKind::Passive && !self.hotbar.iter().any(|s| s == id) {
            if let Some(slot) = self.hotbar.iter_mut().find(|s| s.is_empty()) {
                *slot = id.to_string();
            }
        }
        true
    }

    pub fn bind_hotbar(&mut self, slot: usize, id: &str) -> bool {
        if slot >= self.hotbar.len() || self.rank(id) == 0 {
            return false;
        }
        if self
            .get_def(id)
            .is_none_or(|d| d.kind == SkillKind::Passive)
        {
            return false;
        }
        for s in &mut self.hotbar {
            if s == id {
                s.clear();
            }
        }
        self.hotbar[slot] = id.to_string();
        true
    }

    pub fn hotbar_slot_of(&self, id: &str) -> Option<usize> {
        self.hotbar.iter().position(|s| s == id)
    }

    pub fn respec_refundable_points(&self) -> u32 {
        let starter_id = self.defs.first().map(|d| d.id.as_str());
        self.ranks
            .iter()
            .map(|(id, &r)| {
                let keep = if Some(id.as_str()) == starter_id {
                    1
                } else {
                    0
                };
                (r as u32).saturating_sub(keep)
            })
            .sum()
    }

    pub fn respec_cost(&self, hero_level: u32) -> u32 {
        let refundable = self.respec_refundable_points();
        if refundable == 0 || hero_level <= 3 {
            0
        } else {
            (refundable * (25 + hero_level * 8)).min(2500)
        }
    }

    pub fn respec(&mut self) -> u32 {
        let refunded = self.respec_refundable_points();
        if refunded == 0 {
            return 0;
        }
        self.skill_points += refunded;
        self.ranks.clear();
        self.cooldowns.clear();
        self.hotbar = Default::default();
        if let Some(first) = self.defs.first() {
            self.ranks.insert(first.id.clone(), 1);
            self.hotbar[0] = first.id.clone();
        }
        refunded
    }

    /// Engineer discrete Charge Orbs (`0..=5`, each worth 20 charge; small `0.05` hysteresis
    /// prevents losing a freshly banked orb on the very next frame of passive decay).
    pub fn engineer_charge_orbs(&self) -> u8 {
        if self.class_id == 0 {
            ((self.charge + 0.05) / 20.0).floor().clamp(0.0, 5.0) as u8
        } else {
            0
        }
    }

    /// Consume 1 Engineer Charge Orb (20 charge). Returns `true` if empowered.
    pub fn consume_engineer_orb(&mut self) -> bool {
        if self.class_id == 0 && self.charge >= 19.95 {
            self.charge = (self.charge - 20.0).max(0.0);
            true
        } else {
            false
        }
    }

    /// Consume all banked Engineer Charge Orbs (`0..=5`) for multi-orb Forcefield scaling.
    pub fn consume_all_engineer_orbs(&mut self) -> u8 {
        let orbs = self.engineer_charge_orbs();
        if orbs > 0 {
            self.charge = (self.charge - orbs as f32 * 20.0).max(0.0);
        }
        orbs
    }

    /// Outlander continuous Charge scaling: `(speed_pct, crit_pct, dodge_pct)`.
    pub fn outlander_charge_bonuses(&self) -> (f32, f32, f32) {
        if self.class_id != 1 {
            return (0.0, 0.0, 0.0);
        }
        let frac = (self.charge / 100.0).clamp(0.0, 1.0);
        (frac * 0.15, frac * 10.0, frac * 10.0)
    }

    /// True when Embermage Elemental Overcharge makes skills cost 0 MP (+25% dmg).
    pub fn embermage_overcharged(&self) -> bool {
        self.class_id == 2 && self.frenzy_timer > 0.0
    }

    /// True when Berserker Blood Frenzy guarantees 100% critical strikes.
    pub fn berserker_frenzied(&self) -> bool {
        self.class_id == 3 && self.frenzy_timer > 0.0
    }

    pub fn tick(&mut self, dt: f32) {
        self.cooldowns.retain(|_, v| {
            *v -= dt;
            *v > 0.0
        });
        if self.frenzy_timer > 0.0 {
            self.frenzy_timer = (self.frenzy_timer - dt).max(0.0);
            let max_dur = 6.0 + self.rank("frenzymastery") as f32 * 0.35;
            self.charge = (self.frenzy_timer / max_dur * 100.0).clamp(0.0, 100.0);
        } else if self.charge > 0.0 {
            // Engineer Charge orbs decay much more slowly so players can bank them between packs.
            let decay = if self.class_id == 0 { 0.45 } else { 1.4 };
            self.charge = (self.charge - dt * decay).max(0.0);
        }
    }

    /// Add charge points; returns `true` when Frenzy / Overcharge just triggered (or Engineer hits full 5 orbs).
    pub fn add_charge(&mut self, amount: f32) -> bool {
        if amount <= 0.0 {
            return false;
        }
        let pb = self.all_passive_bonuses();
        let scaled = amount * (1.0 + pb.charge_rate_mult);
        if self.class_id == 0 || self.class_id == 1 {
            // Engineer banks up to 5 orbs (100); Outlander maintains continuous 0..100 bar.
            let was_full = self.charge >= 100.0;
            self.charge = (self.charge + scaled).min(100.0);
            return !was_full && self.charge >= 100.0;
        }
        if self.frenzy_timer > 0.0 {
            return false;
        }
        self.charge = (self.charge + scaled).min(100.0);
        if self.charge >= 100.0 {
            self.frenzy_timer = 6.0 + self.rank("frenzymastery") as f32 * 0.35;
            return true;
        }
        false
    }

    pub fn is_frenzied(&self) -> bool {
        self.frenzy_timer > 0.0 || (self.class_id == 0 && self.charge >= 100.0)
    }

    /// Learn a universal Spell Scroll into the hero's or pet's 4-slot spellbook.
    /// For the Hero, automatically binds the spell to the first free hotbar slot (`0..=2`) if one is open.
    pub fn learn_spell_scroll(&mut self, spell_id: &str, for_pet: bool) -> bool {
        let norm = spell_id
            .strip_prefix(SHARED_SPELL_PREFIX)
            .unwrap_or(spell_id)
            .to_ascii_lowercase();
        let slots = if for_pet {
            &mut self.pet_spells
        } else {
            &mut self.hero_spells
        };
        if slots.iter().any(|s| s == &norm) {
            return false;
        }
        let evicted = if slots.len() >= 4 {
            Some(slots.remove(0))
        } else {
            None
        };
        slots.push(norm.clone());
        if !for_pet {
            if let Some(old_key) = evicted {
                let old_id = shared_spell_id(&old_key);
                for hb in &mut self.hotbar {
                    if *hb == old_id {
                        hb.clear();
                    }
                }
            }
            let sid = shared_spell_id(&norm);
            if self.get_def(&sid).is_some() && !self.hotbar.iter().any(|s| s == &sid) {
                if let Some(slot) = self.hotbar.iter_mut().find(|s| s.is_empty()) {
                    *slot = sid;
                }
            }
        }
        true
    }

    /// Compute full aggregated passive bonuses across all 36 Torchlight II class passives.
    pub fn all_passive_bonuses(&self) -> PassiveBonuses {
        let mut p = PassiveBonuses::default();
        for (id, &r) in &self.ranks {
            let rf = r as f32;
            match id.as_str() {
                // Engineer passives
                "heavylifting" => {
                    p.dmg_pct += rf * 0.04;
                    p.move_speed_pct += rf * 0.01;
                }
                "supercharge" => {
                    p.charge_rate_mult += rf * 0.06;
                    p.dmg_pct += rf * 0.03;
                }
                "coupdegrace" => {
                    p.crit_dmg_pct += rf * 0.05;
                    p.elem_dmg_pct += rf * 0.03;
                }
                "bulwark" => p.armor_pct += rf * 0.12,
                "fireandspark" => p.elem_dmg_pct += rf * 0.06,
                "chargedomin" => {
                    p.charge_rate_mult += rf * 0.08;
                    p.dmg_pct += rf * 0.025;
                }
                "chargerecon" => {
                    p.armor_pct += rf * 0.04;
                    p.life_on_crit_pct += rf * 0.008;
                }
                "aegispassive" => {
                    p.block_pct += rf * 2.5;
                    p.armor_pct += rf * 0.06;
                }
                "swordandboard" => {
                    p.dmg_pct += rf * 0.045;
                    p.block_pct += rf * 1.5;
                }
                // Outlander passives
                "longrange" => {
                    p.dmg_pct += rf * 0.05;
                    p.crit_pct += rf * 1.0;
                }
                "akimbo" => {
                    p.execute_pct += rf * 3.0;
                    p.dmg_pct += rf * 0.03;
                }
                "dodgemastery" => p.dodge_pct += rf * 3.0,
                "masterelements" => p.elem_dmg_pct += rf * 0.07,
                "sharethewealth" => {
                    p.dmg_pct += rf * 0.04;
                    p.crit_pct += rf * 2.0;
                    p.pet_dmg_pct += rf * 0.06;
                }
                "poisonburst" => p.poison_burst_chance += (rf * 0.06).min(0.85),
                "shadowammo" => {
                    p.elem_dmg_pct += rf * 0.04;
                    p.pet_dmg_pct += rf * 0.08;
                }
                "deathritual" => {
                    p.crit_dmg_pct += rf * 0.06;
                    p.pet_dmg_pct += rf * 0.06;
                }
                "shotgonne" => {
                    p.dmg_pct += rf * 0.05;
                    p.crit_pct += rf * 1.5;
                }
                // Embermage passives
                "chargemastery" => p.charge_rate_mult += rf * 0.10,
                "elemattune" => p.elem_dmg_pct += rf * 0.06,
                "firebrand" => {
                    p.elem_dmg_pct += rf * 0.05;
                    p.crit_pct += rf * 1.2;
                }
                "staffmastery" => p.dmg_pct += rf * 0.05,
                "frozenfate" => {
                    p.armor_pct += rf * 0.06;
                    p.elem_dmg_pct += rf * 0.04;
                }
                "icebrand" => {
                    p.elem_dmg_pct += rf * 0.05;
                    p.crit_dmg_pct += rf * 0.05;
                }
                "prismaticrift" => {
                    p.dodge_pct += rf * 2.5;
                    p.move_speed_pct += rf * 0.015;
                }
                "wandchaos" => {
                    p.elem_dmg_pct += rf * 0.05;
                    p.crit_pct += rf * 1.5;
                }
                "lightningbrand" => {
                    p.elem_dmg_pct += rf * 0.05;
                    p.crit_dmg_pct += rf * 0.05;
                }
                // Berserker passives
                "bloodhunger" => p.life_on_crit_pct += rf * 0.012,
                "execprecision" => {
                    p.execute_pct += rf * 3.5;
                    p.charge_rate_mult += rf * 0.05;
                }
                "rampage" => {
                    p.move_speed_pct += rf * 0.02;
                    p.dmg_pct += rf * 0.04;
                }
                "coldsteel" => {
                    p.dmg_pct += rf * 0.045;
                    p.elem_dmg_pct += rf * 0.045;
                }
                "shatterstorm" => {
                    p.elem_dmg_pct += rf * 0.06;
                    p.crit_pct += rf * 1.2;
                }
                "rageretaliate" => {
                    p.armor_pct += rf * 0.06;
                    p.crit_dmg_pct += rf * 0.05;
                }
                "redwolf" => {
                    p.dmg_pct += rf * 0.06;
                    p.crit_dmg_pct += rf * 0.05;
                }
                "frenzymastery" => {
                    p.charge_rate_mult += rf * 0.08;
                    p.crit_pct += rf * 1.5;
                }
                "shredarmor" => {
                    p.dmg_pct += rf * 0.04;
                    p.armor_pct += rf * 0.07;
                }
                _ => {}
            }
        }
        p
    }

    /// Backwards-compatible summary `(dmg_pct_bonus, armor_pct_bonus, crit_pct_bonus)`.
    pub fn passive_bonuses(&self) -> (f32, f32, f32) {
        let p = self.all_passive_bonuses();
        (p.dmg_pct, p.armor_pct, p.crit_pct)
    }

    pub fn encode_ranks(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .ranks
            .iter()
            .filter(|(_, &r)| r > 0)
            .map(|(k, r)| format!("{k}:{r}"))
            .collect();
        out.sort();
        out
    }

    pub fn encode_hotbar(&self) -> Vec<String> {
        self.hotbar.to_vec()
    }

    pub fn restore(
        &mut self,
        class_id: u8,
        skill_points: u32,
        learned: &[String],
        hotbar: &[String],
    ) {
        self.class_id = 255;
        self.ensure_class(class_id);
        self.skill_points = skill_points;
        if !learned.is_empty() {
            self.ranks.clear();
            for entry in learned {
                if let Some((raw_id, rs)) = entry.split_once(':') {
                    if let Ok(r) = rs.parse::<u8>() {
                        let id = migrate_legacy_skill_id(raw_id);
                        if let Some(def) = self.defs.iter().find(|d| d.id == id) {
                            let max_lv = def.max_level;
                            let prev = self.ranks.get(id).copied().unwrap_or(0);
                            let total = prev.saturating_add(r);
                            let clamped = total.clamp(1, max_lv);
                            if total > clamped {
                                self.skill_points += (total - clamped) as u32;
                            }
                            self.ranks.insert(id.to_string(), clamped);
                        } else {
                            // Never silently lose invested points from removed/unrecognized IDs.
                            self.skill_points += r as u32;
                        }
                    }
                }
            }
            if self.ranks.is_empty() {
                if let Some(first) = self.defs.first() {
                    self.ranks.insert(first.id.clone(), 1);
                }
            }
        }
        if !hotbar.is_empty() {
            self.hotbar = Default::default();
            for (i, raw_id) in hotbar.iter().take(3).enumerate() {
                let id = migrate_legacy_skill_id(raw_id);
                if self.rank(id) > 0
                    && self
                        .get_def(id)
                        .is_some_and(|d| d.kind != SkillKind::Passive)
                {
                    self.hotbar[i] = id.to_string();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_four_classes_have_30_authentic_skills_and_tier_scaling() {
        for cls in 0..4u8 {
            let defs = default_class_skills(cls);
            assert_eq!(defs.len(), 30, "class {cls} should have 30 skills");
            for tree in 0..3 {
                let in_tree: Vec<_> = defs.iter().filter(|d| d.tree_idx == tree).collect();
                assert_eq!(
                    in_tree.len(),
                    10,
                    "class {cls} tree {tree} should have 10 skills"
                );
                let passives = in_tree
                    .iter()
                    .filter(|d| d.kind == SkillKind::Passive)
                    .count();
                assert_eq!(
                    passives, 3,
                    "class {cls} tree {tree} should have 3 passives"
                );
            }
        }
        assert_eq!(SkillDef::tier_level(1), 0);
        assert_eq!(SkillDef::tier_level(5), 1);
        assert_eq!(SkillDef::tier_level(10), 2);
        assert_eq!(SkillDef::tier_level(15), 3);
    }

    #[test]
    fn skill_book_learn_bind_charge_and_roundtrip() {
        let mut sb = SkillBook::default();
        sb.ensure_class(0); // Engineer
        assert_eq!(sb.rank("flamehammer"), 1);
        assert_eq!(sb.hotbar[0], "flamehammer");
        assert!(sb.learn("seismicslam"));
        assert_eq!(sb.rank("seismicslam"), 1);
        assert_eq!(sb.hotbar[1], "seismicslam");
        assert!(!sb.learn("overload")); // 0 points left

        sb.skill_points = 2;
        assert!(sb.learn("bulwark"));
        assert!(!sb.bind_hotbar(2, "bulwark")); // passive cannot bind
        let (_, arm, _) = sb.passive_bonuses();
        assert!((arm - 0.12).abs() < 1e-4);

        // Engineer Charge orbs (5 × 20 charge)
        assert!(!sb.add_charge(60.0));
        assert_eq!(sb.engineer_charge_orbs(), 3);
        assert!(sb.consume_engineer_orb());
        assert_eq!(sb.engineer_charge_orbs(), 2);
        assert!(sb.add_charge(60.0));
        assert!(sb.is_frenzied());

        // Berserker Blood Frenzy triggers at 100 charge
        let mut sb_b = SkillBook::default();
        sb_b.ensure_class(3);
        assert!(!sb_b.add_charge(60.0));
        assert!(sb_b.add_charge(45.0));
        assert!(sb_b.berserker_frenzied());
        sb_b.tick(6.5);
        assert!(!sb_b.berserker_frenzied());

        // Spell scrolls (4 slots)
        assert!(sb.learn_spell_scroll("fireball", false));
        assert!(sb.learn_spell_scroll("healall", true));

        let enc = sb.encode_ranks();
        let hb = sb.encode_hotbar();
        let mut sb2 = SkillBook::default();
        sb2.restore(0, sb.skill_points, &enc, &hb);
        assert_eq!(sb2.rank("seismicslam"), 1);
        assert_eq!(sb2.hotbar[1], "seismicslam");

        assert_eq!(sb2.respec_refundable_points(), 2);
        assert_eq!(sb2.respec_cost(2), 0);
        assert_eq!(sb2.respec_cost(6), 146);
        let refunded = sb2.respec();
        assert_eq!(refunded, 2);
        assert_eq!(sb2.rank("flamehammer"), 1);
        assert_eq!(sb2.rank("seismicslam"), 0);
        assert_eq!(sb2.rank("bulwark"), 0);
        assert_eq!(sb2.hotbar[0], "flamehammer");
        assert!(sb2.hotbar[1].is_empty());
        assert_eq!(sb2.respec_refundable_points(), 0);
    }

    #[test]
    fn armor_up_magnitudes_are_fractional_below_cap() {
        let mut count = 0usize;
        for cls in 0..4u8 {
            for def in default_class_skills(cls) {
                if let Some((BuffKind::ArmorUp, _, mag)) = def.buff {
                    count += 1;
                    assert!(
                        mag > 0.0 && mag <= 0.45,
                        "skill {} ArmorUp magnitude {mag} must be fractional (0, 0.45]",
                        def.id
                    );
                    assert!(
                        mag * 1.45 < 0.65,
                        "skill {} charged ArmorUp {} must stay distinct below 0.65 cap",
                        def.id,
                        mag * 1.45
                    );
                }
            }
        }
        assert!(count >= 6);
    }

    #[test]
    fn restore_migrates_legacy_skill_ids_and_refunds_unknowns() {
        let mut sb = SkillBook::default();
        sb.restore(
            0, // Engineer
            1,
            &[
                "flamehammer:1".into(),
                "quake:3".into(),
                "repairbot:2".into(),
                "obsolete_skill:4".into(),
            ],
            &["quake".into(), "repairbot".into()],
        );
        assert_eq!(sb.rank("emberquake"), 3);
        assert_eq!(sb.rank("healbot"), 2);
        assert_eq!(sb.hotbar[0], "emberquake");
        assert_eq!(sb.hotbar[1], "healbot");
        // 1 existing point + 4 refunded from obsolete_skill = 5
        assert_eq!(sb.skill_points, 5);

        // Embermage legacy frostbite migrates to frozenfate passive (kept rank, dropped from hotbar)
        let mut mage = SkillBook::default();
        mage.restore(
            2,
            0,
            &[
                "magmaspear:1".into(),
                "firenova:2".into(),
                "frostbite:3".into(),
            ],
            &["firenova".into(), "frostbite".into()],
        );
        assert_eq!(mage.rank("infernalcollapse"), 2);
        assert_eq!(mage.rank("frozenfate"), 3);
        assert_eq!(mage.hotbar[0], "infernalcollapse");
        assert!(mage.hotbar[1].is_empty());
    }

    #[test]
    fn hero_spell_scrolls_bind_to_hotbar_and_restore() {
        let mut sb = SkillBook::default();
        sb.ensure_class(1);
        assert!(sb.learn_spell_scroll("fireball", false));
        assert!(!sb.learn_spell_scroll("fireball", false)); // duplicate rejected
        assert_eq!(sb.rank("spell:fireball"), 1);
        assert_eq!(sb.hotbar[1], "spell:fireball"); // auto-bound to first empty slot
        assert!(sb.bind_hotbar(2, "spell:fireball"));
        assert_eq!(sb.hotbar[2], "spell:fireball");
        assert!(sb.get_def("spell:fireball").is_some());

        let hb = sb.encode_hotbar();
        let mut sb2 = SkillBook {
            hero_spells: sb.hero_spells.clone(),
            ..Default::default()
        };
        sb2.restore(1, 0, &sb.encode_ranks(), &hb);
        assert_eq!(sb2.hotbar[2], "spell:fireball");
    }
}
