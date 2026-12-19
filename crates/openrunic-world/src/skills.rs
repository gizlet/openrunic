//! Torchlight II 4-class × 3-tree skill book, elemental buffs/debuffs, class Charge Bar /
//! Frenzy overcharge, passive stat bonuses, and monster rank tiers.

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

#[derive(Clone, Debug)]
pub struct SkillDef {
    pub id: String,
    pub dat_key: String,
    pub tree_idx: usize,
    pub name_en: String,
    pub name_zh: String,
    pub desc_en: String,
    pub desc_zh: String,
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

    pub fn scaled_mult(&self, rank: u8) -> f32 {
        self.dmg_mult * (1.0 + rank.saturating_sub(1) as f32 * 0.14)
    }

    pub fn scaled_mana(&self, rank: u8) -> f32 {
        if self.mana_cost <= 0.0 {
            0.0
        } else {
            self.mana_cost + rank.saturating_sub(1) as f32 * 1.5
        }
    }

    pub fn aoe_is_piercing(&self) -> bool {
        self.radius <= 0.05
            && matches!(
                self.id.as_str(),
                "magmaspear" | "arcbeam" | "snipershot" | "stormhatchet"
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

pub fn tree_names(class_id: u8) -> [(&'static str, &'static str); 3] {
    match class_id {
        0 => [
            ("Blitz", "突击"),
            ("Construction", "构造"),
            ("Aegis", "神盾"),
        ],
        1 => [("Warfare", "战技"), ("Lore", "秘术"), ("Sigil", "印记")],
        2 => [("Inferno", "烈焰"), ("Frost", "冰霜"), ("Storm", "风暴")],
        _ => [("Hunter", "猎手"), ("Tundra", "苔原"), ("Shadow", "暗影")],
    }
}

pub fn default_class_skills(class_id: u8) -> Vec<SkillDef> {
    use BuffKind::{ArmorUp, DamageUp, Haste};
    use Element::*;
    use SkillKind::*;
    match class_id {
        // Engineer (railman)
        0 => vec![
            mk(
                "flamehammer",
                "flamehammer",
                0,
                "Flame Hammer",
                "烈焰之锤",
                "Smash the ground in a fiery arc.",
                "重锤砸地释放扇形烈焰冲击。",
                "skillicon_flamehammer",
                MeleeArc,
                Fire,
                14.0,
                1.4,
                3.4,
                2.2,
                1.65,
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
                "Shatter the earth around you, burning foes.",
                "震裂四周地面并灼烧敌人。",
                "skillicon_seismicslam",
                Nova,
                Fire,
                20.0,
                3.5,
                0.0,
                4.4,
                1.85,
                1,
                None,
                0.0,
            ),
            mk(
                "onslaught",
                "onslaught",
                0,
                "Onslaught",
                "猛攻",
                "Strike ahead and trigger a shockwave.",
                "猛烈前击并引发范围震荡。",
                "skillicon_onslaught",
                AoE,
                Electric,
                18.0,
                2.8,
                3.8,
                2.8,
                1.75,
                1,
                None,
                0.0,
            ),
            mk(
                "quake",
                "quake",
                0,
                "Emberquake",
                "余烬地震",
                "Release 5 blazing fissures forward.",
                "向前释放五道灼热裂隙。",
                "skillicon_emberquake",
                MultiShot,
                Fire,
                26.0,
                4.5,
                10.0,
                1.6,
                1.35,
                5,
                None,
                0.0,
            ),
            mk(
                "repairbot",
                "repairbot",
                1,
                "Healing Bot",
                "治疗机器人",
                "Restore HP and boost armor briefly.",
                "回复生命并在短时间内提升护甲。",
                "skillicon_repairbot",
                Buff,
                Physical,
                22.0,
                8.0,
                0.0,
                0.0,
                0.0,
                1,
                Some((ArmorUp, 8.0, 0.30)),
                0.32,
            ),
            mk(
                "blastcannon",
                "blastcannon",
                1,
                "Blast Cannon",
                "爆裂火炮",
                "Fire a heavy explosive ember shell.",
                "发射高爆余烬炮弹造成范围伤害。",
                "skillicon_blastcannon",
                Projectile,
                Fire,
                18.0,
                2.2,
                13.0,
                2.4,
                1.95,
                1,
                None,
                0.0,
            ),
            mk(
                "fusillade",
                "fusillade",
                1,
                "Fusillade",
                "齐射火箭",
                "Launch a 3-rocket incendiary salvo.",
                "发射三枚燃烧火箭弹幕。",
                "skillicon_fusillade",
                MultiShot,
                Fire,
                22.0,
                3.2,
                12.0,
                1.4,
                1.25,
                3,
                None,
                0.0,
            ),
            mk(
                "bulwark",
                "bulwark",
                1,
                "Bulwark",
                "壁垒 (被动)",
                "Passive: +12% Armor per rank.",
                "被动：每级提升 12% 护甲。",
                "skillicon_bulwark",
                Passive,
                Physical,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0,
                None,
                0.0,
            ),
            mk(
                "forcefield",
                "forcefield",
                2,
                "Forcefield",
                "力场护盾",
                "Project a barrier reducing incoming damage.",
                "展开能量护盾大幅降低所受伤害。",
                "skillicon_forcefield",
                Buff,
                Electric,
                24.0,
                9.0,
                0.0,
                0.0,
                0.0,
                1,
                Some((ArmorUp, 10.0, 0.38)),
                0.0,
            ),
            mk(
                "shieldbash",
                "shieldbash",
                2,
                "Shield Bash",
                "盾牌猛击",
                "Bash enemies forward with heavy knockback.",
                "用盾牌猛击前方敌人并击退。",
                "skillicon_shieldbash",
                MeleeArc,
                Physical,
                12.0,
                2.0,
                2.8,
                1.8,
                1.45,
                1,
                None,
                0.0,
            ),
            mk(
                "overload",
                "overload",
                2,
                "Overload",
                "过载爆发",
                "Discharge an electric nova around you.",
                "向四周释放强力雷电冲击波。",
                "skillicon_overload",
                Nova,
                Electric,
                24.0,
                4.0,
                0.0,
                4.8,
                2.05,
                1,
                None,
                0.0,
            ),
            mk(
                "emberhammer",
                "emberhammer",
                2,
                "Ember Hammer",
                "余烬重锤",
                "Wide electrical arc sweep that shocks.",
                "大范围雷电横扫并附加感电。",
                "skillicon_emberhammer",
                MeleeArc,
                Electric,
                16.0,
                1.8,
                3.6,
                2.2,
                1.70,
                1,
                None,
                0.0,
            ),
        ],
        // Outlander (wanderer)
        1 => vec![
            mk(
                "rapidshot",
                "rapidshot",
                0,
                "Rapid Fire",
                "急速射击",
                "Fire a 3-round volley in a tight spread.",
                "快速射出三发扇形弹药。",
                "skillicon_rapidfire",
                MultiShot,
                Physical,
                12.0,
                1.3,
                13.0,
                0.0,
                0.95,
                3,
                None,
                0.0,
            ),
            mk(
                "chaosshot",
                "chaosshot",
                0,
                "Chaos Burst",
                "混沌连射",
                "Spray 5 erratic bolts across a wide cone.",
                "向宽广扇形区域倾泻五枚弹矢。",
                "skillicon_chaosburst",
                MultiShot,
                Electric,
                18.0,
                2.4,
                12.0,
                0.0,
                0.90,
                5,
                None,
                0.0,
            ),
            mk(
                "plaguedart",
                "plaguedart",
                0,
                "Venomous Hail",
                "剧毒箭雨",
                "Call down a caustic blast ahead.",
                "在前方降下剧毒爆炸伤害敌人。",
                "skillicon_venomoushail",
                AoE,
                Poison,
                22.0,
                3.8,
                8.0,
                3.2,
                1.90,
                1,
                None,
                0.0,
            ),
            mk(
                "snipershot",
                "snipershot",
                0,
                "Sniper Shot",
                "狙击射击",
                "High-velocity piercing shot.",
                "高威力穿透射击。",
                "skillicon_snipershot",
                Projectile,
                Physical,
                16.0,
                2.0,
                16.0,
                0.0,
                2.20,
                1,
                None,
                0.0,
            ),
            mk(
                "glaivethrow",
                "glaivethrow",
                1,
                "Glaive Throw",
                "回旋飞刃",
                "Hurl a toxic glaive that pierces foes.",
                "掷出一枚剧毒飞刃穿透敌人。",
                "skillicon_glaivethrow",
                Projectile,
                Poison,
                14.0,
                1.2,
                12.0,
                1.2,
                1.65,
                1,
                None,
                0.0,
            ),
            mk(
                "dartfan",
                "dartfan",
                1,
                "Cursed Daggers",
                "诅咒飞刀",
                "Throw a fan of 5 poisoned daggers.",
                "扇形掷出五把淬毒飞刀。",
                "skillicon_curseddaggers",
                MultiShot,
                Poison,
                18.0,
                2.8,
                10.0,
                0.0,
                0.92,
                5,
                None,
                0.0,
            ),
            mk(
                "tanglingshot",
                "tanglingshot",
                1,
                "Tangling Shot",
                "缠绕射击",
                "Frost-snaring bolt that slows a pack.",
                "发射冰寒缠绕箭矢减速敌群。",
                "skillicon_tanglingshot",
                Projectile,
                Ice,
                16.0,
                2.6,
                13.0,
                2.4,
                1.45,
                1,
                None,
                0.0,
            ),
            mk(
                "sandstorm",
                "sandstorm",
                1,
                "Sandstorm",
                "沙暴旋风",
                "Unleash a whirling tempest around you.",
                "在周围卷起撕裂敌人的风暴。",
                "skillicon_sandstorm",
                Nova,
                Physical,
                22.0,
                4.2,
                0.0,
                4.5,
                1.80,
                1,
                None,
                0.0,
            ),
            mk(
                "dash",
                "dash",
                2,
                "Rune Vault",
                "符文翻跃",
                "Gain a burst of speed and shock nearby foes.",
                "爆发移速并震慑周围敌人。",
                "skillicon_runevault",
                Buff,
                Electric,
                14.0,
                4.5,
                0.0,
                0.0,
                0.0,
                1,
                Some((Haste, 5.0, 0.30)),
                0.0,
            ),
            mk(
                "pacts",
                "pacts",
                2,
                "Blade Pact",
                "利刃契约",
                "Empower attack damage & speed.",
                "缔结契约大幅提升攻击力。",
                "skillicon_bladepact",
                Buff,
                Physical,
                20.0,
                8.0,
                0.0,
                0.0,
                0.0,
                1,
                Some((DamageUp, 8.0, 0.28)),
                0.0,
            ),
            mk(
                "repulsion",
                "repulsion",
                2,
                "Repulsion Hex",
                "排斥咒印",
                "Blast enemies back with arcane force.",
                "释放奥术脉冲震退周围敌人。",
                "skillicon_repulsionhex",
                Nova,
                Ice,
                18.0,
                3.6,
                0.0,
                4.0,
                1.50,
                1,
                None,
                0.0,
            ),
            mk(
                "sharethewealth",
                "sharethewealth",
                2,
                "Share the Wealth",
                "有福同享 (被动)",
                "Passive: +4% DMG & +2% Crit per rank.",
                "被动：每级 +4% 伤害与 +2% 暴击。",
                "skillicon_sharethewealth",
                Passive,
                Physical,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0,
                None,
                0.0,
            ),
        ],
        // Embermage (arbiter)
        2 => vec![
            mk(
                "magmaspear",
                "magmaspear",
                0,
                "Magma Spear",
                "岩浆长矛",
                "Launch a piercing spear of molten rock.",
                "发射穿透敌人的炽热岩浆长矛。",
                "skillicon_magmaspear",
                Projectile,
                Fire,
                14.0,
                1.1,
                14.0,
                0.0,
                1.80,
                1,
                None,
                0.0,
            ),
            mk(
                "blazingpillar",
                "blazingpillar",
                0,
                "Blazing Pillar",
                "烈焰之柱",
                "Erupt a fiery pillar at range.",
                "在前方召唤喷涌的烈焰火柱。",
                "skillicon_blazingpillar",
                AoE,
                Fire,
                20.0,
                3.0,
                8.5,
                3.0,
                2.05,
                1,
                None,
                0.0,
            ),
            mk(
                "firenova",
                "firenova",
                0,
                "Infernal Collapse",
                "炼狱崩塌",
                "Detonate a massive ring of flames.",
                "在周身引爆炽热火焰冲击环。",
                "skillicon_infernalcollapse",
                Nova,
                Fire,
                22.0,
                3.8,
                0.0,
                4.6,
                1.95,
                1,
                None,
                0.0,
            ),
            mk(
                "firestorm",
                "firestorm",
                0,
                "Firestorm",
                "火焰风暴",
                "Unleash 5 blazing bolts across the field.",
                "释放五道烈焰冲击席卷战场。",
                "skillicon_firestorm",
                MultiShot,
                Fire,
                26.0,
                4.5,
                12.0,
                1.6,
                1.25,
                5,
                None,
                0.0,
            ),
            mk(
                "hailstones",
                "hailstones",
                1,
                "Hailstorm",
                "冰雹风暴",
                "Drop freezing shards onto a target zone.",
                "在目标区域降下冰雹冻结敌人。",
                "skillicon_hailstorm",
                AoE,
                Ice,
                18.0,
                2.8,
                9.0,
                3.4,
                1.75,
                1,
                None,
                0.0,
            ),
            mk(
                "icewave",
                "icewave",
                1,
                "Frost Wave",
                "寒霜冲击波",
                "Send 3 piercing waves of ice forward.",
                "向前释放三道穿透寒霜波。",
                "skillicon_frostwave",
                MultiShot,
                Ice,
                20.0,
                2.6,
                12.0,
                0.0,
                1.20,
                3,
                None,
                0.0,
            ),
            mk(
                "iceblast",
                "iceblast",
                1,
                "Icy Blast",
                "冰霜爆裂",
                "Fire a dense bolt of chilling ember.",
                "发射一枚强力寒冰爆裂弹。",
                "skillicon_icyblast",
                Projectile,
                Ice,
                14.0,
                1.4,
                13.0,
                2.0,
                1.70,
                1,
                None,
                0.0,
            ),
            mk(
                "frostbite",
                "frostbite",
                1,
                "Frozen Fate",
                "冰封宿命",
                "Chill everything nearby & gain haste.",
                "冻结四周敌人并短暂加速。",
                "skillicon_frozenfate",
                Nova,
                Ice,
                20.0,
                4.5,
                0.0,
                4.2,
                1.50,
                1,
                Some((Haste, 4.0, 0.25)),
                0.0,
            ),
            mk(
                "prismaticbolt",
                "prismaticbolt",
                2,
                "Prismatic Bolt",
                "棱光弹",
                "Fire a dazzling burst of 5 arcane bolts.",
                "发射五枚耀眼的奥术棱光弹。",
                "skillicon_prismaticbolt",
                MultiShot,
                Electric,
                14.0,
                1.2,
                14.0,
                0.0,
                0.92,
                5,
                None,
                0.0,
            ),
            mk(
                "shockbolt",
                "shockbolt",
                2,
                "Shockbolts",
                "闪电矢",
                "Crackling triple lightning bolts.",
                "释放三道跳跃闪电矢。",
                "skillicon_shockbolts",
                MultiShot,
                Electric,
                16.0,
                1.8,
                12.0,
                0.0,
                1.15,
                3,
                None,
                0.0,
            ),
            mk(
                "arcbeam",
                "arcbeam",
                2,
                "Arc Beam",
                "电弧射线",
                "Piercing lance of high-voltage lightning.",
                "发射高压穿透雷电射线。",
                "skillicon_arcbeam",
                Projectile,
                Electric,
                20.0,
                2.2,
                15.0,
                0.0,
                2.25,
                1,
                None,
                0.0,
            ),
            mk(
                "elementalboon",
                "elementalboon",
                2,
                "Elemental Boon",
                "元素赐福",
                "Boost spell damage & armor.",
                "全面提升元素伤害与护甲。",
                "skillicon_elementalboon",
                Buff,
                Electric,
                24.0,
                9.0,
                0.0,
                0.0,
                0.0,
                1,
                Some((DamageUp, 9.0, 0.32)),
                0.0,
            ),
        ],
        // Berserker
        _ => vec![
            mk(
                "eviscerate",
                "eviscerate",
                0,
                "Eviscerate",
                "开膛破肚",
                "Tear into foes in a wide melee arc.",
                "在宽广扇形内撕裂前方敌人。",
                "skillicon_eviscerate",
                MeleeArc,
                Physical,
                12.0,
                1.2,
                3.3,
                2.0,
                1.75,
                1,
                None,
                0.0,
            ),
            mk(
                "howl",
                "howl",
                0,
                "Howl",
                "野性咆哮",
                "Unleash a terrifying roar & chill nearby foes.",
                "发出震耳咆哮震慑并减速敌人。",
                "skillicon_howl",
                Nova,
                Ice,
                16.0,
                4.0,
                0.0,
                4.6,
                1.20,
                1,
                Some((DamageUp, 6.0, 0.20)),
                0.0,
            ),
            mk(
                "bigstrike",
                "bigstrike",
                0,
                "Raze",
                "重劈",
                "A crushing single-arc finisher.",
                "蓄力发出毁灭性的致命重击。",
                "skillicon_raze",
                MeleeArc,
                Physical,
                18.0,
                2.0,
                3.0,
                1.8,
                2.30,
                1,
                None,
                0.0,
            ),
            mk(
                "battlerage",
                "battlerage",
                0,
                "Battle Rage",
                "战斗狂怒",
                "Surge with raw damage & speed.",
                "激发出狂暴的攻击力与移速。",
                "skillicon_battlerage",
                Buff,
                Physical,
                22.0,
                8.5,
                0.0,
                0.0,
                0.0,
                1,
                Some((DamageUp, 8.0, 0.35)),
                0.0,
            ),
            mk(
                "icebreath",
                "icebreath",
                1,
                "Frost Breath",
                "寒冰吐息",
                "Exhale a cone of 3 freezing shards.",
                "向前吐出三道刺骨寒冰锥。",
                "skillicon_frostbreath",
                MultiShot,
                Ice,
                14.0,
                1.8,
                8.5,
                0.0,
                1.15,
                3,
                None,
                0.0,
            ),
            mk(
                "stormhatchet",
                "stormhatchet",
                1,
                "Storm Hatchet",
                "风暴战斧",
                "Hurl a piercing spectral lightning axe.",
                "掷出一把穿透敌人的雷电灵斧。",
                "skillicon_stormhatchet",
                Projectile,
                Electric,
                14.0,
                1.5,
                12.0,
                0.0,
                1.70,
                1,
                None,
                0.0,
            ),
            mk(
                "shatter",
                "shatter",
                1,
                "Northern Rage",
                "北境之怒",
                "Erupt in a devastating icy nova.",
                "爆发毁灭性的寒冰新星。",
                "skillicon_northernrage",
                Nova,
                Ice,
                24.0,
                4.2,
                0.0,
                4.8,
                2.05,
                1,
                None,
                0.0,
            ),
            mk(
                "permafrost",
                "permafrost",
                1,
                "Permafrost",
                "永冻寒潮",
                "Blast a frozen zone ahead.",
                "在前方引爆永冻寒潮。",
                "skillicon_permafrost",
                AoE,
                Ice,
                20.0,
                3.5,
                7.0,
                3.6,
                1.80,
                1,
                None,
                0.0,
            ),
            mk(
                "shadowleap",
                "shadowleap",
                2,
                "Shadow Burst",
                "暗影突袭",
                "Heal slightly and surge with haste.",
                "回复少量生命并爆发移速。",
                "skillicon_shadowburst",
                Buff,
                Electric,
                16.0,
                4.5,
                0.0,
                0.0,
                0.0,
                1,
                Some((Haste, 4.5, 0.32)),
                0.18,
            ),
            mk(
                "battlestandard",
                "battlestandard",
                2,
                "Battle Standard",
                "战旗",
                "Plant a spirit banner boosting armor.",
                "插下战旗大幅提升自身护甲。",
                "skillicon_battlestandard",
                Buff,
                Electric,
                24.0,
                9.0,
                0.0,
                0.0,
                0.0,
                1,
                Some((ArmorUp, 10.0, 0.35)),
                0.0,
            ),
            mk(
                "shadowbind",
                "shadowbind",
                2,
                "Shadowbind",
                "暗影锁链",
                "Shock nearby foes in a wide pulse.",
                "释放暗影雷电脉冲震击四周。",
                "skillicon_shadowbind",
                Nova,
                Electric,
                20.0,
                3.8,
                0.0,
                4.4,
                1.75,
                1,
                None,
                0.0,
            ),
            mk(
                "redwolf",
                "redwolf",
                2,
                "Red Wolf",
                "赤狼之魂 (被动)",
                "Passive: +6% DMG per rank.",
                "被动：每级提升 6% 伤害。",
                "skillicon_redwolf",
                Passive,
                Physical,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0,
                None,
                0.0,
            ),
        ],
    }
}

#[derive(Clone, Debug)]
pub struct SkillBook {
    pub class_id: u8,
    pub defs: Vec<SkillDef>,
    pub skill_points: u32,
    pub ranks: HashMap<String, u8>,
    pub cooldowns: HashMap<String, f32>,
    /// Hotbar slots: `[0] = Y / 3`, `[1] = B / 4`, `[2] = 5`.
    pub hotbar: [String; 3],
    /// Class Charge Bar (`0.0..=100.0`).
    pub charge: f32,
    /// Active Frenzy / Overcharge duration (`> 0` grants +35% DMG, +25% Crit, +15% Speed).
    pub frenzy_timer: f32,
}

impl Default for SkillBook {
    fn default() -> Self {
        let mut sb = Self {
            class_id: 255,
            defs: Vec::new(),
            skill_points: 1,
            ranks: HashMap::new(),
            cooldowns: HashMap::new(),
            hotbar: Default::default(),
            charge: 0.0,
            frenzy_timer: 0.0,
        };
        sb.ensure_class(3);
        sb
    }
}

impl SkillBook {
    pub fn ensure_class(&mut self, class_id: u8) {
        if self.class_id == class_id && !self.defs.is_empty() {
            return;
        }
        self.class_id = class_id;
        self.defs = default_class_skills(class_id);
        self.ranks.clear();
        self.cooldowns.clear();
        self.hotbar = Default::default();
        self.charge = 0.0;
        self.frenzy_timer = 0.0;
        // Grant the iconic starter active skill at rank 1 on slot 0 (`Y`) and second tree starter on slot 1 (`B`) if learned later.
        if let Some(first) = self.defs.first() {
            let id = first.id.clone();
            self.ranks.insert(id.clone(), 1);
            self.hotbar[0] = id;
        }
    }

    pub fn hydrate_from_templates(&mut self, templates: &HashMap<String, SkillTemplate>) {
        for def in &mut self.defs {
            let tpl = templates
                .get(&def.dat_key)
                .or_else(|| templates.get(&def.id));
            if let Some(t) = tpl {
                if !t.display_name.is_empty() {
                    def.name_en = t.display_name.clone();
                }
                if !t.description.is_empty() {
                    def.desc_en = t
                        .description
                        .lines()
                        .next()
                        .unwrap_or(&t.description)
                        .to_string();
                }
                if !t.icon.is_empty() {
                    def.icon = t.icon.clone();
                }
                if t.range > 1.0 && def.kind == SkillKind::MeleeArc {
                    def.range = t.range.clamp(2.4, 4.8);
                }
                def.max_level = t.max_level.clamp(1, 15);
            }
        }
    }

    pub fn get_def(&self, id: &str) -> Option<&SkillDef> {
        self.defs.iter().find(|d| d.id == id)
    }

    pub fn rank(&self, id: &str) -> u8 {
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
        let Some(def) = self.defs.iter().find(|d| d.id == id).cloned() else {
            return false;
        };
        let cur = self.rank(id);
        if cur >= def.max_level {
            return false;
        }
        self.skill_points -= 1;
        self.ranks.insert(id.to_string(), cur + 1);
        // Auto-bind newly learned active skill into the first free hotbar slot.
        if cur == 0 && def.kind != SkillKind::Passive && !self.hotbar.iter().any(|s| s == id) {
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
        let Some(def) = self.get_def(id) else {
            return false;
        };
        if def.kind == SkillKind::Passive {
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

    /// Number of invested skill ranks that can be refunded (keeps 1 free starter rank).
    pub fn respec_refundable_points(&self) -> u32 {
        let total: u32 = self.ranks.values().map(|&r| r as u32).sum();
        total.saturating_sub(1)
    }

    /// Gold cost to respec spent skill points (free for Lv.1-3 novices, modest gold afterwards).
    pub fn respec_cost(&self, level: u32) -> u32 {
        let pts = self.respec_refundable_points();
        if pts == 0 || level <= 3 {
            0
        } else {
            pts * 45
        }
    }

    /// Refund all non-starter skill ranks back into `skill_points` and reset hotbar to starter.
    /// Returns the number of refunded skill points.
    pub fn respec(&mut self) -> u32 {
        let refundable = self.respec_refundable_points();
        if refundable == 0 {
            return 0;
        }
        self.ranks.clear();
        self.cooldowns.clear();
        self.hotbar = Default::default();
        if let Some(first) = self.defs.first() {
            self.ranks.insert(first.id.clone(), 1);
            if first.kind != SkillKind::Passive {
                self.hotbar[0] = first.id.clone();
            }
        }
        self.skill_points = self.skill_points.saturating_add(refundable);
        refundable
    }

    pub fn tick(&mut self, dt: f32) {
        self.cooldowns.retain(|_, v| {
            *v -= dt;
            *v > 0.0
        });
        if self.frenzy_timer > 0.0 {
            self.frenzy_timer = (self.frenzy_timer - dt).max(0.0);
            self.charge = (self.frenzy_timer / 6.0 * 100.0).clamp(0.0, 100.0);
        } else if self.charge > 0.0 {
            // Gentle out-of-combat decay.
            self.charge = (self.charge - dt * 1.4).max(0.0);
        }
    }

    /// Add charge points; returns `true` when Frenzy / Overcharge just triggered.
    pub fn add_charge(&mut self, amount: f32) -> bool {
        if self.frenzy_timer > 0.0 || amount <= 0.0 {
            return false;
        }
        self.charge = (self.charge + amount).min(100.0);
        if self.charge >= 100.0 {
            self.frenzy_timer = 6.0;
            return true;
        }
        false
    }

    pub fn is_frenzied(&self) -> bool {
        self.frenzy_timer > 0.0
    }

    /// Returns `(dmg_pct_bonus, armor_pct_bonus, crit_pct_bonus)` from learned passives.
    pub fn passive_bonuses(&self) -> (f32, f32, f32) {
        let mut dmg = 0.0;
        let mut arm = 0.0;
        let mut crit = 0.0;
        for (id, &r) in &self.ranks {
            let rf = r as f32;
            match id.as_str() {
                "bulwark" => arm += rf * 0.12,
                "sharethewealth" => {
                    dmg += rf * 0.04;
                    crit += rf * 2.0;
                }
                "redwolf" => dmg += rf * 0.06,
                _ => {}
            }
        }
        (dmg, arm, crit)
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
                if let Some((id, rs)) = entry.split_once(':') {
                    if let Ok(r) = rs.parse::<u8>() {
                        if let Some(def) = self.get_def(id) {
                            self.ranks.insert(id.to_string(), r.clamp(1, def.max_level));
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
            for (i, id) in hotbar.iter().take(3).enumerate() {
                if self.rank(id) > 0
                    && self
                        .get_def(id)
                        .is_some_and(|d| d.kind != SkillKind::Passive)
                {
                    self.hotbar[i] = id.clone();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

        assert!(!sb.add_charge(60.0));
        assert!(sb.add_charge(45.0));
        assert!(sb.is_frenzied());
        sb.tick(6.5);
        assert!(!sb.is_frenzied());

        let enc = sb.encode_ranks();
        let hb = sb.encode_hotbar();
        let mut sb2 = SkillBook::default();
        sb2.restore(0, sb.skill_points, &enc, &hb);
        assert_eq!(sb2.rank("seismicslam"), 1);
        assert_eq!(sb2.hotbar[1], "seismicslam");

        // Respec refunds all non-starter ranks and resets hotbar cleanly.
        assert_eq!(sb2.respec_refundable_points(), 2);
        assert_eq!(sb2.respec_cost(2), 0);
        assert_eq!(sb2.respec_cost(6), 90);
        let refunded = sb2.respec();
        assert_eq!(refunded, 2);
        assert_eq!(sb2.rank("flamehammer"), 1);
        assert_eq!(sb2.rank("seismicslam"), 0);
        assert_eq!(sb2.rank("bulwark"), 0);
        assert_eq!(sb2.hotbar[0], "flamehammer");
        assert!(sb2.hotbar[1].is_empty());
        assert_eq!(sb2.respec_refundable_points(), 0);
    }
}
