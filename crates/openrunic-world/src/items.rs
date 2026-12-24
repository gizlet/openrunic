//! Data-driven ARPG item instances, rarity tiers, affixes, gem socketing, 11-slot equipment,
//! 24-slot player inventory, ground loot drops, and TL2-style derived combat stats.

use openrunic_formats::math::Vec3;
use openrunic_formats::rpg_data::{ItemSlotTag, ItemTemplate};

pub const MAX_BAG_SLOTS: usize = 24;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rarity {
    #[default]
    Normal = 0,
    Magic = 1,
    Rare = 2,
    Unique = 3,
    Set = 4,
}

impl Rarity {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Magic,
            2 => Self::Rare,
            3 => Self::Unique,
            4 => Self::Set,
            _ => Self::Normal,
        }
    }

    /// Torchlight II rarity color palette (White / Green / Blue / Gold / Teal).
    pub fn color(self) -> [f32; 4] {
        match self {
            Self::Normal => [0.92, 0.93, 0.96, 1.0],
            Self::Magic => [0.36, 0.96, 0.44, 1.0],
            Self::Rare => [0.40, 0.74, 1.0, 1.0],
            Self::Unique => [1.0, 0.68, 0.22, 1.0],
            Self::Set => [0.32, 0.92, 0.88, 1.0],
        }
    }

    pub fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Normal, false) => "Normal",
            (Self::Magic, false) => "Enchanted",
            (Self::Rare, false) => "Rare",
            (Self::Unique, false) => "Unique",
            (Self::Set, false) => "Set",
            (Self::Normal, true) => "普通",
            (Self::Magic, true) => "附魔",
            (Self::Rare, true) => "稀有",
            (Self::Unique, true) => "暗金",
            (Self::Set, true) => "套装",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EquipSlot {
    MainHand = 0,
    OffHand = 1,
    Helm = 2,
    Chest = 3,
    Shoulders = 4,
    Gloves = 5,
    Belt = 6,
    Boots = 7,
    Amulet = 8,
    Ring1 = 9,
    Ring2 = 10,
}

pub const ALL_EQUIP_SLOTS: [EquipSlot; 11] = [
    EquipSlot::MainHand,
    EquipSlot::OffHand,
    EquipSlot::Helm,
    EquipSlot::Chest,
    EquipSlot::Shoulders,
    EquipSlot::Gloves,
    EquipSlot::Belt,
    EquipSlot::Boots,
    EquipSlot::Amulet,
    EquipSlot::Ring1,
    EquipSlot::Ring2,
];

impl EquipSlot {
    pub fn from_u8(v: u8) -> Option<Self> {
        ALL_EQUIP_SLOTS.get(v as usize).copied()
    }

    pub fn short_tag(self) -> &'static str {
        match self {
            Self::MainHand => "WP",
            Self::OffHand => "SH",
            Self::Helm => "HM",
            Self::Chest => "CH",
            Self::Shoulders => "SP",
            Self::Gloves => "GL",
            Self::Belt => "BL",
            Self::Boots => "BT",
            Self::Amulet => "AM",
            Self::Ring1 | Self::Ring2 => "RG",
        }
    }

    pub fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::MainHand, false) => "Weapon",
            (Self::OffHand, false) => "Offhand",
            (Self::Helm, false) => "Helm",
            (Self::Chest, false) => "Chest",
            (Self::Shoulders, false) => "Shoulders",
            (Self::Gloves, false) => "Gloves",
            (Self::Belt, false) => "Belt",
            (Self::Boots, false) => "Boots",
            (Self::Amulet, false) => "Amulet",
            (Self::Ring1, false) => "Ring 1",
            (Self::Ring2, false) => "Ring 2",
            (Self::MainHand, true) => "主手",
            (Self::OffHand, true) => "副手",
            (Self::Helm, true) => "头盔",
            (Self::Chest, true) => "胸甲",
            (Self::Shoulders, true) => "护肩",
            (Self::Gloves, true) => "手套",
            (Self::Belt, true) => "腰带",
            (Self::Boots, true) => "靴子",
            (Self::Amulet, true) => "护符",
            (Self::Ring1, true) => "戒指1",
            (Self::Ring2, true) => "戒指2",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatKind {
    Strength = 0,
    Dexterity = 1,
    Focus = 2,
    Vitality = 3,
    MaxHp = 4,
    MaxMp = 5,
    Damage = 6,
    Armor = 7,
    CritChance = 8,
    MoveSpeed = 9,
    ElemDmg = 10,
    Resist = 11,
    HpRegen = 12,
    MpRegen = 13,
    GoldFind = 14,
}

impl StatKind {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Strength,
            1 => Self::Dexterity,
            2 => Self::Focus,
            3 => Self::Vitality,
            4 => Self::MaxHp,
            5 => Self::MaxMp,
            6 => Self::Damage,
            7 => Self::Armor,
            8 => Self::CritChance,
            9 => Self::MoveSpeed,
            10 => Self::ElemDmg,
            11 => Self::Resist,
            12 => Self::HpRegen,
            13 => Self::MpRegen,
            _ => Self::GoldFind,
        }
    }

    pub fn format_bonus(self, val: f32, zh: bool) -> String {
        let iv = val.round() as i32;
        match (self, zh) {
            (Self::Strength, false) => format!("+{iv} STR"),
            (Self::Dexterity, false) => format!("+{iv} DEX"),
            (Self::Focus, false) => format!("+{iv} FOC"),
            (Self::Vitality, false) => format!("+{iv} VIT"),
            (Self::MaxHp, false) => format!("+{iv} HP"),
            (Self::MaxMp, false) => format!("+{iv} MP"),
            (Self::Damage, false) => format!("+{iv} DMG"),
            (Self::Armor, false) => format!("+{iv} ARM"),
            (Self::CritChance, false) => format!("+{val:.0}% Crit"),
            (Self::MoveSpeed, false) => format!("+{val:.0}% Spd"),
            (Self::ElemDmg, false) => format!("+{iv} Elem"),
            (Self::Resist, false) => format!("+{iv} Res"),
            (Self::HpRegen, false) => format!("+{val:.1} HP/s"),
            (Self::MpRegen, false) => format!("+{val:.1} MP/s"),
            (Self::GoldFind, false) => format!("+{iv}% Gold"),
            (Self::Strength, true) => format!("+{iv} 力量"),
            (Self::Dexterity, true) => format!("+{iv} 敏捷"),
            (Self::Focus, true) => format!("+{iv} 专注"),
            (Self::Vitality, true) => format!("+{iv} 体力"),
            (Self::MaxHp, true) => format!("+{iv} 生命"),
            (Self::MaxMp, true) => format!("+{iv} 法力"),
            (Self::Damage, true) => format!("+{iv} 伤害"),
            (Self::Armor, true) => format!("+{iv} 护甲"),
            (Self::CritChance, true) => format!("+{val:.0}% 暴击"),
            (Self::MoveSpeed, true) => format!("+{val:.0}% 移速"),
            (Self::ElemDmg, true) => format!("+{iv} 元素"),
            (Self::Resist, true) => format!("+{iv} 抗性"),
            (Self::HpRegen, true) => format!("+{val:.1} 回血"),
            (Self::MpRegen, true) => format!("+{val:.1} 回蓝"),
            (Self::GoldFind, true) => format!("+{iv}% 掉金"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RolledAffix {
    pub stat: StatKind,
    pub value: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Equipment(EquipSlot),
    Gem {
        stat: StatKind,
        value_x10: i32,
    },
    /// Caught fish: feed to pet for timed or permanent monster transformation (`form_id`: 0..=5).
    Fish {
        form_id: u8,
        permanent: bool,
    },
    /// Universal Spell Scroll: learn on Hero or Pet (`spell_id`: 0..=5).
    SpellScroll {
        spell_id: u8,
    },
}

/// Metadata for the 6 authentic Torchlight II transformation fish types.
pub fn fish_form_info(form_id: u8) -> (&'static str, &'static str, &'static str, f32, f32) {
    // (en, zh, mesh_path, dmg_mult, speed_mult)
    match form_id % 6 {
        0 => (
            "Warsnout (Sturmbeorn)",
            "战鼻鱼（风暴熊人形态）",
            "media/models/monsters/corrupted_sturmbeorn/c_sturm_melee/sturm_melee.mesh",
            1.45,
            1.10,
        ),
        1 => (
            "Tunnel Shark (Basilisk)",
            "钻地鲨（巨蜥形态）",
            "media/models/monsters/basilisk/basilisk.mesh",
            1.38,
            1.20,
        ),
        2 => (
            "Crabfish (Armored Crab)",
            "巨蟹鱼（铁甲蟹形态）",
            "media/models/monsters/crab/crab01.mesh",
            1.30,
            1.05,
        ),
        3 => (
            "Emberfish (Fire Bat)",
            "灰烬鱼（烈焰蝠形态）",
            "media/models/monsters/bat/bat_fire.mesh",
            1.50,
            1.25,
        ),
        4 => (
            "Vampiric Spider (Bone Golem)",
            "骨魔鱼（骸骨巨像形态）",
            "media/models/monsters/bone_golem/bone_golem.mesh",
            1.60,
            1.00,
        ),
        _ => (
            "Jackalbass (Automaton)",
            "胡狼鲈（发条傀儡形态）",
            "media/models/monsters/automatons/gen1/automaton_gen1.mesh",
            1.55,
            1.12,
        ),
    }
}

/// Metadata for the 6 universal Torchlight II Spell Scrolls (`media/skills/shared/`).
pub fn spell_scroll_info(spell_id: u8) -> (&'static str, &'static str, &'static str) {
    // (key, en, zh)
    match spell_id % 6 {
        0 => ("fireball", "Spell: Fireball", "卷轴：火球术"),
        1 => ("frostball", "Spell: Frost", "卷轴：寒冰箭"),
        2 => ("healall", "Spell: Heal All", "卷轴：群体治疗"),
        3 => ("haste", "Spell: Haste", "卷轴：迅捷加速"),
        4 => ("skeleton", "Spell: Summon Skeleton", "卷轴：召唤骷髅"),
        _ => (
            "elementaloverload",
            "Spell: Elemental Overload",
            "卷轴：元素过载",
        ),
    }
}

/// Named item set catalog (hydrated against `MEDIA/SETS/*.DAT` bonus tiers).
pub fn set_display_and_bonuses(
    set_id: &str,
) -> (&'static str, &'static str, &'static str, &'static str) {
    // (en_name, zh_name, 2pc_bonus, 3pc_bonus)
    match set_id {
        "estherian_valor" => (
            "Estherian Valor",
            "埃斯特里亚英勇套",
            "+25 Armor, +8% Block",
            "+18% DMG, +6% Crit",
        ),
        "desert_nomad" => (
            "Sands of Zeryphesh",
            "泽拉菲什流沙套",
            "+12% Dodge, +15% Elem",
            "+10% Crit, +15% Speed",
        ),
        "grunnheim_forge" => (
            "Grunnheim Warforge",
            "格伦海姆战熔套",
            "+40 Armor, +120 HP",
            "+22% DMG, +25% CritDMG",
        ),
        "clockwork_sovereign" => (
            "Clockwork Sovereign",
            "发条君王套",
            "+20% Elem, +12% Execute",
            "+28% DMG, +12% Crit",
        ),
        _ => (
            "Regent's Legacy",
            "摄政官遗泽套",
            "+20 Armor, +10% Crit",
            "+20% DMG, +80 HP",
        ),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ItemInstance {
    pub uid: u64,
    pub template_id: String,
    pub name: String,
    pub kind: ItemKind,
    pub rarity: Rarity,
    pub level: u32,
    pub icon: String,
    pub mesh: String,
    pub wardrobe_mesh: String,
    pub min_dmg: f32,
    pub max_dmg: f32,
    pub armor: f32,
    pub sockets: u8,
    pub socketed_gems: Vec<(StatKind, f32)>,
    pub affixes: Vec<RolledAffix>,
    pub enchants: u8,
    pub identified: bool,
    pub value: u32,
    /// Optional set identifier (`estherian_valor`, `desert_nomad`, `grunnheim_forge`, `clockwork_sovereign`).
    pub set_id: Option<String>,
}

impl ItemInstance {
    pub fn avg_dmg(&self) -> f32 {
        (self.min_dmg + self.max_dmg) * 0.5
    }

    /// Total effective damage score (base average damage + flat Damage/ElemDmg/Strength affixes & gems).
    pub fn effective_dmg(&self) -> f32 {
        let mut d = self.avg_dmg();
        for a in &self.affixes {
            match a.stat {
                StatKind::Damage | StatKind::ElemDmg => d += a.value,
                StatKind::Strength => d += a.value * 0.6,
                _ => {}
            }
        }
        for &(st, v) in &self.socketed_gems {
            match st {
                StatKind::Damage | StatKind::ElemDmg => d += v,
                StatKind::Strength => d += v * 0.6,
                _ => {}
            }
        }
        d
    }

    /// Total effective armor score (base armor + Armor/Vitality affixes & gems).
    pub fn effective_armor(&self) -> f32 {
        let mut arm = self.armor;
        for a in &self.affixes {
            if a.stat == StatKind::Armor {
                arm += a.value;
            }
        }
        for &(st, v) in &self.socketed_gems {
            if st == StatKind::Armor {
                arm += v;
            }
        }
        arm
    }

    /// Total effective HP bonus from affixes & socketed gems.
    pub fn effective_hp(&self) -> f32 {
        let mut hp = 0.0;
        for a in &self.affixes {
            match a.stat {
                StatKind::MaxHp => hp += a.value,
                StatKind::Vitality => hp += a.value * 6.0,
                _ => {}
            }
        }
        for &(st, v) in &self.socketed_gems {
            match st {
                StatKind::MaxHp => hp += v,
                StatKind::Vitality => hp += v * 6.0,
                _ => {}
            }
        }
        hp
    }

    /// Side-by-side stat delta summary against the currently equipped item in the matching slot.
    /// Returns `Some((delta_text, is_net_upgrade))` for identified equipment items.
    pub fn compare_against_equipped(
        &self,
        inv: &PlayerInventory,
        zh: bool,
    ) -> Option<(String, bool)> {
        if !self.identified && self.rarity != Rarity::Normal {
            return None;
        }
        let ItemKind::Equipment(slot) = self.kind else {
            return None;
        };
        let cmp = if slot == EquipSlot::Ring1 {
            if inv.get_equipped(EquipSlot::Ring1).is_none()
                || inv.get_equipped(EquipSlot::Ring2).is_none()
            {
                None
            } else {
                inv.get_equipped(EquipSlot::Ring1)
            }
        } else {
            inv.get_equipped(slot)
        };
        let Some(cur) = cmp else {
            return Some((if zh { "[空槽]" } else { "[NEW]" }.into(), true));
        };
        let d_dmg = self.effective_dmg() - cur.effective_dmg();
        let d_arm = self.effective_armor() - cur.effective_armor();
        let d_hp = self.effective_hp() - cur.effective_hp();
        let mut parts: Vec<String> = Vec::new();
        if d_dmg.abs() >= 0.5 {
            parts.push(if zh {
                format!("{d_dmg:+.0}攻")
            } else {
                format!("{d_dmg:+.0} DMG")
            });
        }
        if d_arm.abs() >= 0.5 {
            parts.push(if zh {
                format!("{d_arm:+.0}甲")
            } else {
                format!("{d_arm:+.0} ARM")
            });
        }
        if d_hp.abs() >= 1.0 && parts.len() < 2 {
            parts.push(if zh {
                format!("{d_hp:+.0}血")
            } else {
                format!("{d_hp:+.0} HP")
            });
        }
        if parts.is_empty() {
            return Some((if zh { "持平" } else { "EVEN" }.into(), true));
        }
        let score = d_dmg * 1.4 + d_arm + d_hp * 0.25;
        Some((parts.join(" "), score >= 0.0))
    }

    pub fn is_two_handed(&self) -> bool {
        let m = self.mesh.to_ascii_lowercase();
        let n = self.name.to_ascii_lowercase();
        const TWO_HANDED_HINTS: &[&str] = &[
            "greathammer",
            "greatsword",
            "greataxe",
            "staff",
            "staves",
            "cannon",
            "bow",
            "crossbow",
            "shotgonne",
            "polearm",
            "poleaxe",
            "2h",
        ];
        TWO_HANDED_HINTS
            .iter()
            .any(|h| m.contains(h) || n.contains(h))
    }

    pub fn display_name(&self, zh: bool) -> String {
        if self.identified || self.rarity == Rarity::Normal {
            self.name.clone()
        } else if zh {
            format!("未鉴定的{}", self.rarity.label(true))
        } else {
            format!("Unidentified {}", self.rarity.label(false))
        }
    }

    pub fn short_tag(&self) -> &'static str {
        match self.kind {
            ItemKind::Equipment(s) => s.short_tag(),
            ItemKind::Gem { .. } => "GM",
            ItemKind::Fish { .. } => "FH",
            ItemKind::SpellScroll { .. } => "SP",
        }
    }

    pub fn summary_line(&self, zh: bool) -> String {
        if !self.identified && self.rarity != Rarity::Normal {
            return if zh {
                "使用鉴定卷轴查看词缀 [A]".into()
            } else {
                "Press [A] with ID Scroll to identify".into()
            };
        }
        let mut parts = Vec::new();
        match self.kind {
            ItemKind::Equipment(EquipSlot::MainHand) => {
                parts.push(format!("{:.0}-{:.0} DMG", self.min_dmg, self.max_dmg));
            }
            ItemKind::Equipment(EquipSlot::OffHand) if self.max_dmg > 0.5 => {
                parts.push(format!("{:.0}-{:.0} OH", self.min_dmg, self.max_dmg));
            }
            ItemKind::Equipment(_) if self.armor > 0.1 => {
                parts.push(format!("{:.0} ARM", self.armor));
            }
            ItemKind::Gem { stat, value_x10 } => {
                parts.push(stat.format_bonus(value_x10 as f32 / 10.0, zh));
            }
            ItemKind::Fish { form_id, permanent } => {
                let (en, cn, _, dmg_m, _) = fish_form_info(form_id);
                let dur = if permanent {
                    if zh {
                        "永久"
                    } else {
                        "Perm"
                    }
                } else if zh {
                    "120秒"
                } else {
                    "120s"
                };
                parts.push(format!(
                    "{} ({dur}, +{:.0}% Pet DMG)",
                    if zh { cn } else { en },
                    (dmg_m - 1.0) * 100.0
                ));
            }
            ItemKind::SpellScroll { spell_id } => {
                let (_, en, cn) = spell_scroll_info(spell_id);
                parts.push(if zh {
                    format!("{cn} [A学习]")
                } else {
                    format!("{en} [A learn]")
                });
            }
            _ => {}
        }
        if let Some(ref sid) = self.set_id {
            let (sen, szh, _, _) = set_display_and_bonuses(sid);
            parts.push(format!("[SET: {}]", if zh { szh } else { sen }));
        }
        for a in &self.affixes {
            parts.push(a.stat.format_bonus(a.value, zh));
        }
        for (st, v) in &self.socketed_gems {
            parts.push(format!("[{}]", st.format_bonus(*v, zh)));
        }
        if self.sockets > self.socketed_gems.len() as u8 {
            let empty = self.sockets - self.socketed_gems.len() as u8;
            parts.push(if zh {
                format!("{empty}孔")
            } else {
                format!("{empty} sock")
            });
        }
        if parts.is_empty() {
            self.rarity.label(zh).into()
        } else {
            parts.join("  ")
        }
    }

    /// Compact pipe-separated string for zero-dependency flat JSON saves & shared stash.
    pub fn encode_compact(&self) -> String {
        let esc = |s: &str| s.replace('|', "/").replace(';', ",");
        let kind_s = match self.kind {
            ItemKind::Equipment(s) => format!("E{}", s as u8),
            ItemKind::Gem { stat, value_x10 } => format!("G{}:{}", stat as u8, value_x10),
            ItemKind::Fish { form_id, permanent } => {
                format!("F{}:{}", form_id, u8::from(permanent))
            }
            ItemKind::SpellScroll { spell_id } => format!("S{spell_id}"),
        };
        let aff: Vec<String> = self
            .affixes
            .iter()
            .map(|a| format!("{}:{:.1}", a.stat as u8, a.value))
            .collect();
        let gems: Vec<String> = self
            .socketed_gems
            .iter()
            .map(|(st, v)| format!("{}:{:.1}", *st as u8, v))
            .collect();
        let extras = format!("{};{}", aff.join(","), gems.join(","));
        let set_s = self.set_id.as_deref().unwrap_or("");
        format!(
            "v1|{}|{}|{}|{}|{}|{}|{}|{}|{:.1}|{:.1}|{:.1}|{}|{}|{}|{}|{}|{}",
            esc(&self.template_id),
            esc(&self.name),
            kind_s,
            self.rarity as u8,
            self.level,
            esc(&self.icon),
            esc(&self.mesh),
            esc(&self.wardrobe_mesh),
            self.min_dmg,
            self.max_dmg,
            self.armor,
            self.sockets,
            u8::from(self.identified),
            self.enchants,
            self.value,
            extras,
            esc(set_s)
        )
    }

    pub fn decode_compact(raw: &str, uid: u64) -> Option<Self> {
        let p: Vec<&str> = raw.split('|').collect();
        if p.len() < 17 || p[0] != "v1" {
            return None;
        }
        let kind = if let Some(rest) = p[3].strip_prefix('E') {
            ItemKind::Equipment(EquipSlot::from_u8(rest.parse().ok()?)?)
        } else if let Some(rest) = p[3].strip_prefix('F') {
            let (fid, perm) = rest.split_once(':')?;
            ItemKind::Fish {
                form_id: fid.parse().ok()?,
                permanent: perm != "0",
            }
        } else if let Some(rest) = p[3].strip_prefix('S') {
            ItemKind::SpellScroll {
                spell_id: rest.parse().ok()?,
            }
        } else {
            let rest = p[3].strip_prefix('G')?;
            let (sk, vx) = rest.split_once(':')?;
            ItemKind::Gem {
                stat: StatKind::from_u8(sk.parse().ok()?),
                value_x10: vx.parse().ok()?,
            }
        };
        let mut affixes = Vec::new();
        let mut socketed_gems = Vec::new();
        let (aff_s, gem_s) = p[16].split_once(';').unwrap_or((p[16], ""));
        for tok in aff_s.split(',').filter(|s| !s.is_empty()) {
            if let Some((sk, v)) = tok.split_once(':') {
                if let (Ok(su), Ok(fv)) = (sk.parse::<u8>(), v.parse::<f32>()) {
                    affixes.push(RolledAffix {
                        stat: StatKind::from_u8(su),
                        value: fv,
                    });
                }
            }
        }
        for tok in gem_s.split(',').filter(|s| !s.is_empty()) {
            if let Some((sk, v)) = tok.split_once(':') {
                if let (Ok(su), Ok(fv)) = (sk.parse::<u8>(), v.parse::<f32>()) {
                    socketed_gems.push((StatKind::from_u8(su), fv));
                }
            }
        }
        let set_id = p
            .get(17)
            .copied()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        Some(Self {
            uid,
            template_id: p[1].to_string(),
            name: p[2].to_string(),
            kind,
            rarity: Rarity::from_u8(p[4].parse().unwrap_or(0)),
            level: p[5].parse().unwrap_or(1),
            icon: p[6].to_string(),
            mesh: p[7].to_string(),
            wardrobe_mesh: p[8].to_string(),
            min_dmg: p[9].parse().unwrap_or(0.0),
            max_dmg: p[10].parse().unwrap_or(0.0),
            armor: p[11].parse().unwrap_or(0.0),
            sockets: p[12].parse().unwrap_or(0),
            identified: p[13] != "0",
            enchants: p[14].parse().unwrap_or(0),
            value: p[15].parse().unwrap_or(10),
            affixes,
            socketed_gems,
            set_id,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct DerivedStats {
    pub strength: u32,
    pub dexterity: u32,
    pub focus: u32,
    pub vitality: u32,
    pub max_hp: f32,
    pub max_mp: f32,
    pub min_dmg: f32,
    pub max_dmg: f32,
    pub armor: f32,
    pub crit_chance: f32,
    pub crit_mult: f32,
    pub move_speed: f32,
    pub elem_bonus: f32,
    pub resist: f32,
    pub hp_regen: f32,
    pub mp_regen: f32,
    pub gold_find: f32,
    // Authentic Torchlight II combat statistics
    pub dodge_chance: f32,
    pub block_chance: f32,
    pub execute_chance: f32,
    pub fumble_chance: f32,
    pub fumble_penalty: f32,
    pub life_steal: f32,
    pub magic_find: f32,
    pub dual_wielding: bool,
    pub has_shield: bool,
    /// Active equipped item sets `(set_id, piece_count)`.
    pub active_sets: Vec<(String, u8)>,
}

#[derive(Clone, Debug)]
pub struct PlayerInventory {
    pub equipped: [Option<ItemInstance>; 11],
    /// Secondary weapon loadout swapped with `[W]` / gamepad weapon swap (`[MainHand, OffHand]`).
    pub weapon_set_b: [Option<ItemInstance>; 2],
    pub using_weapon_set_b: bool,
    pub bag: Vec<ItemInstance>,
    pub id_scrolls: u32,
    pub tp_scrolls: u32,
    next_uid: u64,
}

impl Default for PlayerInventory {
    fn default() -> Self {
        Self {
            equipped: std::array::from_fn(|_| None),
            weapon_set_b: [None, None],
            using_weapon_set_b: false,
            bag: Vec::new(),
            id_scrolls: 3,
            tp_scrolls: 3,
            next_uid: 1,
        }
    }
}

impl PlayerInventory {
    pub fn alloc_uid(&mut self) -> u64 {
        let id = self.next_uid;
        self.next_uid = self.next_uid.wrapping_add(1).max(1);
        id
    }

    pub fn get_equipped(&self, slot: EquipSlot) -> Option<&ItemInstance> {
        self.equipped[slot as usize].as_ref()
    }

    pub fn set_equipped(&mut self, slot: EquipSlot, item: Option<ItemInstance>) {
        self.equipped[slot as usize] = item;
    }

    pub fn add_to_bag(&mut self, mut item: ItemInstance) -> bool {
        if self.bag.len() >= MAX_BAG_SLOTS {
            return false;
        }
        if item.uid == 0 {
            item.uid = self.alloc_uid();
        }
        self.bag.push(item);
        true
    }

    pub fn ensure_starter_gear(&mut self, class_id: u8) {
        let (name, mesh, icon, min_d, max_d) = match class_id {
            0 => (
                "Iron Greathammer",
                "media/models/weapons/_greathammers/greathammer01.mesh",
                "icon_weapon_greathammer01",
                14.0,
                20.0,
            ),
            1 => (
                "Flintlock Pistol",
                "media/models/weapons/_pistols/pistol01.mesh",
                "icon_weapon_pistol01",
                12.0,
                18.0,
            ),
            2 => (
                "Ember Staff",
                "media/models/weapons/_staves/staff01.mesh",
                "icon_weapon_staff01",
                14.0,
                21.0,
            ),
            _ => (
                "Iron Axe",
                "media/models/weapons/_axes/axe01.mesh",
                "icon_weapon_axe01",
                16.0,
                23.0,
            ),
        };
        let created_primary = self.equipped[EquipSlot::MainHand as usize].is_none();
        if created_primary {
            let uid = self.alloc_uid();
            self.equipped[EquipSlot::MainHand as usize] = Some(ItemInstance {
                uid,
                template_id: format!("starter_class_{class_id}"),
                name: name.into(),
                kind: ItemKind::Equipment(EquipSlot::MainHand),
                rarity: Rarity::Normal,
                level: 1,
                icon: icon.into(),
                mesh: mesh.into(),
                wardrobe_mesh: String::new(),
                min_dmg: min_d,
                max_dmg: max_d,
                armor: 0.0,
                sockets: 1,
                socketed_gems: Vec::new(),
                affixes: Vec::new(),
                enchants: 0,
                identified: true,
                value: 25,
                set_id: None,
            });
        }
        // Starter secondary weapon set B so weapon swap works immediately for both new & legacy saves.
        if self.weapon_set_b[0].is_none() && self.weapon_set_b[1].is_none() {
            let uid_b = self.alloc_uid();
            let (n2, m2, ic2) = match class_id {
                0 => (
                    "Iron Shield & Wrench",
                    "media/models/weapons/_maces/mace01.mesh",
                    "icon_weapon_mace01",
                ),
                1 => (
                    "Hunting Bow",
                    "media/models/weapons/_bows/bow01.mesh",
                    "icon_weapon_bow01",
                ),
                2 => (
                    "Ember Wand",
                    "media/models/weapons/_wands/wand01.mesh",
                    "icon_weapon_wand01",
                ),
                _ => (
                    "Twin Iron Claws",
                    "media/models/weapons/_fists/fist01.mesh",
                    "icon_weapon_claw01",
                ),
            };
            self.weapon_set_b[0] = Some(ItemInstance {
                uid: uid_b,
                template_id: format!("starter_alt_{class_id}"),
                name: n2.into(),
                kind: ItemKind::Equipment(EquipSlot::MainHand),
                rarity: Rarity::Normal,
                level: 1,
                icon: ic2.into(),
                mesh: m2.into(),
                wardrobe_mesh: String::new(),
                min_dmg: (min_d * 0.92).max(5.0),
                max_dmg: (max_d * 0.95).max(9.0),
                armor: 0.0,
                sockets: 1,
                socketed_gems: Vec::new(),
                affixes: Vec::new(),
                enchants: 0,
                identified: true,
                value: 22,
                set_id: None,
            });
        }
        if created_primary && self.bag.is_empty() {
            let gid = self.alloc_uid();
            self.bag.push(ItemInstance {
                uid: gid,
                template_id: "rough_ember_shard".into(),
                name: "Rough Ember Shard".into(),
                kind: ItemKind::Gem {
                    stat: StatKind::Damage,
                    value_x10: 40,
                },
                rarity: Rarity::Magic,
                level: 1,
                icon: "icons_void_ember3".into(),
                mesh: String::new(),
                wardrobe_mesh: String::new(),
                min_dmg: 0.0,
                max_dmg: 0.0,
                armor: 0.0,
                sockets: 0,
                socketed_gems: Vec::new(),
                affixes: Vec::new(),
                enchants: 0,
                identified: true,
                value: 30,
                set_id: None,
            });
        }
    }

    pub fn identify_bag(&mut self, idx: usize) -> bool {
        if self.id_scrolls == 0 {
            return false;
        }
        let Some(item) = self.bag.get_mut(idx) else {
            return false;
        };
        if item.identified || item.rarity == Rarity::Normal {
            return false;
        }
        item.identified = true;
        self.id_scrolls -= 1;
        true
    }

    /// Equip an identified equipment item from `bag[idx]`, returning the equipped slot on success.
    pub fn equip_from_bag(&mut self, idx: usize) -> Option<EquipSlot> {
        let item = self.bag.get(idx)?;
        if !item.identified && item.rarity != Rarity::Normal {
            return None;
        }
        let mut slot = match item.kind {
            ItemKind::Equipment(s) => s,
            ItemKind::Gem { .. } | ItemKind::Fish { .. } | ItemKind::SpellScroll { .. } => {
                return None
            }
        };
        if slot == EquipSlot::Ring1
            && self.equipped[EquipSlot::Ring1 as usize].is_some()
            && self.equipped[EquipSlot::Ring2 as usize].is_none()
        {
            slot = EquipSlot::Ring2;
        }
        // Only dual-wield a 1H MainHand weapon into OffHand when BOTH the equipped MainHand
        // AND the incoming weapon are one-handed and OffHand is empty.
        if slot == EquipSlot::MainHand
            && self.equipped[EquipSlot::OffHand as usize].is_none()
            && self.equipped[EquipSlot::MainHand as usize]
                .as_ref()
                .is_some_and(|mh| !mh.is_two_handed())
            && !item.is_two_handed()
        {
            slot = EquipSlot::OffHand;
        }
        let incoming_two_handed = slot == EquipSlot::MainHand && item.is_two_handed();
        // If equipping a 2H weapon while both MainHand and OffHand are occupied and bag is full,
        // refuse rather than losing the OffHand item.
        if incoming_two_handed
            && self.equipped[EquipSlot::MainHand as usize].is_some()
            && self.equipped[EquipSlot::OffHand as usize].is_some()
            && self.bag.len() >= MAX_BAG_SLOTS
        {
            return None;
        }
        // Keep the item's intrinsic `kind` intact (never rewrite a 1H MainHand weapon to OffHand)
        // so displacing it back to the bag with a shield preserves its MainHand eligibility!
        let new_item = self.bag.remove(idx);
        if let Some(old) = self.equipped[slot as usize].replace(new_item) {
            self.bag.insert(idx.min(self.bag.len()), old);
        }
        if incoming_two_handed {
            if let Some(old_off) = self.equipped[EquipSlot::OffHand as usize].take() {
                self.bag.push(old_off);
            }
        }
        Some(slot)
    }

    /// Swap primary `(MainHand, OffHand)` loadout with secondary `weapon_set_b` (`W` key / gamepad).
    pub fn swap_weapon_set(&mut self) -> bool {
        if self.weapon_set_b[0].is_none() && self.weapon_set_b[1].is_none() {
            return false;
        }
        std::mem::swap(
            &mut self.equipped[EquipSlot::MainHand as usize],
            &mut self.weapon_set_b[0],
        );
        std::mem::swap(
            &mut self.equipped[EquipSlot::OffHand as usize],
            &mut self.weapon_set_b[1],
        );
        self.using_weapon_set_b = !self.using_weapon_set_b;
        true
    }

    pub fn unequip_to_bag(&mut self, slot: EquipSlot) -> bool {
        if self.bag.len() >= MAX_BAG_SLOTS {
            return false;
        }
        if let Some(old) = self.equipped[slot as usize].take() {
            self.bag.push(old);
            true
        } else {
            false
        }
    }

    /// Socket a gem at `gem_bag_idx` into the first equipped item (preferring MainHand) with a
    /// free socket. Returns the target item's name on success.
    pub fn socket_gem_into_equipped(&mut self, gem_bag_idx: usize) -> Option<String> {
        let (stat, val) = match self.bag.get(gem_bag_idx)?.kind {
            ItemKind::Gem { stat, value_x10 } => (stat, value_x10 as f32 / 10.0),
            _ => return None,
        };
        let target = self
            .equipped
            .iter_mut()
            .flatten()
            .find(|it| (it.socketed_gems.len() as u8) < it.sockets)?;
        target.socketed_gems.push((stat, val));
        let tname = target.name.clone();
        self.bag.remove(gem_bag_idx);
        Some(tname)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn compute_stats(
        &self,
        base_str: u32,
        base_dex: u32,
        base_foc: u32,
        base_vit: u32,
        base_hp: f32,
        base_mp: f32,
        base_dmg: f32,
        base_speed: f32,
    ) -> DerivedStats {
        let mut s = DerivedStats {
            strength: base_str,
            dexterity: base_dex,
            focus: base_foc,
            vitality: base_vit,
            max_hp: base_hp,
            max_mp: base_mp,
            min_dmg: base_dmg * 0.45,
            max_dmg: base_dmg * 0.65,
            armor: 5.0,
            crit_chance: 5.0,
            crit_mult: 1.5,
            move_speed: base_speed,
            elem_bonus: 0.0,
            resist: 0.0,
            hp_regen: 0.8,
            mp_regen: 4.0,
            gold_find: 0.0,
            dodge_chance: 4.0,
            block_chance: 0.0,
            execute_chance: 0.0,
            fumble_chance: 21.0,
            fumble_penalty: 0.75,
            life_steal: 0.0,
            magic_find: 0.0,
            dual_wielding: false,
            has_shield: false,
            active_sets: Vec::new(),
        };
        let mut spd_pct = 0.0f32;
        let mut flat_dmg = 0.0f32;
        let mut set_counts: std::collections::HashMap<String, u8> =
            std::collections::HashMap::new();
        for it in self.equipped.iter().flatten() {
            s.min_dmg += it.min_dmg;
            s.max_dmg += it.max_dmg;
            s.armor += it.armor;
            if let Some(ref sid) = it.set_id {
                *set_counts.entry(sid.clone()).or_insert(0) += 1;
            }
            for a in &it.affixes {
                apply_stat_mod(&mut s, &mut spd_pct, &mut flat_dmg, a.stat, a.value);
            }
            for &(st, v) in &it.socketed_gems {
                apply_stat_mod(&mut s, &mut spd_pct, &mut flat_dmg, st, v);
            }
        }
        // Detect dual-wielding vs shield equipped.
        let mh_two_handed = self.equipped[EquipSlot::MainHand as usize]
            .as_ref()
            .is_some_and(ItemInstance::is_two_handed);
        if let Some(oh) = self.equipped[EquipSlot::OffHand as usize].as_ref() {
            if !mh_two_handed && oh.max_dmg > 0.5 && oh.armor < 1.0 {
                s.dual_wielding = true;
            } else if oh.armor >= 1.0 {
                s.has_shield = true;
            }
        }
        // Apply active Set Bonuses (2-piece and 3-piece tiers).
        let mut set_dmg_mult = 1.0f32;
        for (sid, cnt) in set_counts {
            if cnt >= 2 {
                s.active_sets.push((sid.clone(), cnt));
                match sid.as_str() {
                    "estherian_valor" => {
                        s.armor += 25.0;
                        s.block_chance += 8.0;
                        if cnt >= 3 {
                            set_dmg_mult += 0.18;
                            s.crit_chance += 6.0;
                        }
                    }
                    "desert_nomad" => {
                        s.dodge_chance += 12.0;
                        s.elem_bonus += 15.0;
                        if cnt >= 3 {
                            s.crit_chance += 10.0;
                            spd_pct += 15.0;
                        }
                    }
                    "grunnheim_forge" => {
                        s.armor += 40.0;
                        s.max_hp += 120.0;
                        if cnt >= 3 {
                            set_dmg_mult += 0.22;
                            s.crit_mult += 0.25;
                        }
                    }
                    "clockwork_sovereign" => {
                        s.elem_bonus += 20.0;
                        s.execute_chance += 12.0;
                        if cnt >= 3 {
                            set_dmg_mult += 0.28;
                            s.crit_chance += 12.0;
                        }
                    }
                    _ => {
                        s.armor += 20.0;
                        s.crit_chance += 10.0;
                        if cnt >= 3 {
                            set_dmg_mult += 0.20;
                            s.max_hp += 80.0;
                        }
                    }
                }
            }
        }
        s.active_sets.sort_by(|a, b| a.0.cmp(&b.0));

        // Authentic Torchlight II primary attribute scaling curves.
        let str_mult = (1.0 + s.strength as f32 * 0.005) * set_dmg_mult;
        s.min_dmg = (s.min_dmg + flat_dmg) * str_mult;
        s.max_dmg = (s.max_dmg + flat_dmg) * str_mult;
        let dex_f = s.dexterity as f32;
        let foc_f = s.focus as f32;
        let vit_f = s.vitality as f32;
        s.crit_chance = (s.crit_chance + (dex_f * 0.20).min(50.0)).clamp(5.0, 75.0);
        s.crit_mult = (s.crit_mult + s.strength as f32 * 0.004).clamp(1.5, 4.0);
        s.dodge_chance = (s.dodge_chance + (dex_f * 0.20).min(48.0)).clamp(0.0, 75.0);
        s.fumble_chance = (21.0 - dex_f * 0.12).clamp(2.0, 21.0);
        s.fumble_penalty = (0.75 + dex_f * 0.003).clamp(0.75, 0.98);
        s.elem_bonus += foc_f * 0.5;
        s.max_mp += foc_f * 1.2;
        s.execute_chance = if s.dual_wielding {
            (s.execute_chance + 10.0 + (foc_f * 0.22).min(55.0)).clamp(10.0, 85.0)
        } else {
            0.0
        };
        s.max_hp += vit_f * 3.6;
        s.armor *= 1.0 + vit_f * 0.003;
        s.block_chance = if s.has_shield {
            (s.block_chance + 12.0 + (vit_f * 0.18).min(45.0)).clamp(10.0, 75.0)
        } else {
            0.0
        };
        s.magic_find = (s.gold_find * 0.5).clamp(0.0, 120.0);
        s.move_speed *= 1.0 + (spd_pct * 0.01).clamp(-0.3, 0.60);
        s
    }

    pub fn encode_equipped(&self) -> Vec<String> {
        self.equipped
            .iter()
            .enumerate()
            .filter_map(|(idx, opt)| {
                let it = opt.as_ref()?;
                let raw = it.encode_compact();
                let intrinsic_slot = match it.kind {
                    ItemKind::Equipment(s) => Some(s as usize),
                    _ => None,
                };
                if intrinsic_slot != Some(idx) {
                    Some(format!("S{idx}|{raw}"))
                } else {
                    Some(raw)
                }
            })
            .collect()
    }

    pub fn encode_bag(&self) -> Vec<String> {
        self.bag.iter().map(ItemInstance::encode_compact).collect()
    }

    pub fn encode_weapon_set_b(&self) -> Vec<String> {
        self.weapon_set_b
            .iter()
            .flatten()
            .map(ItemInstance::encode_compact)
            .collect()
    }

    pub fn restore(
        &mut self,
        equipped: &[String],
        bag: &[String],
        id_scrolls: u32,
        tp_scrolls: u32,
    ) {
        self.equipped = std::array::from_fn(|_| None);
        self.weapon_set_b = [None, None];
        self.using_weapon_set_b = false;
        self.bag.clear();
        self.id_scrolls = id_scrolls;
        self.tp_scrolls = tp_scrolls;
        for raw in equipped {
            let (explicit_slot, compact) = raw
                .strip_prefix('S')
                .and_then(|rest| rest.split_once('|'))
                .and_then(|(n, c)| {
                    n.parse::<usize>()
                        .ok()
                        .filter(|&i| i < 11)
                        .map(|i| (Some(i), c))
                })
                .unwrap_or((None, raw.as_str()));
            let uid = self.alloc_uid();
            if let Some(it) = ItemInstance::decode_compact(compact, uid) {
                if let Some(slot_idx) = explicit_slot {
                    self.equipped[slot_idx] = Some(it);
                } else if let ItemKind::Equipment(slot) = it.kind {
                    if slot == EquipSlot::Ring1
                        && self.equipped[EquipSlot::Ring1 as usize].is_some()
                    {
                        self.equipped[EquipSlot::Ring2 as usize] = Some(it);
                    } else if slot == EquipSlot::MainHand
                        && self.equipped[EquipSlot::MainHand as usize].is_some()
                        && self.equipped[EquipSlot::OffHand as usize].is_none()
                    {
                        self.equipped[EquipSlot::OffHand as usize] = Some(it);
                    } else {
                        self.equipped[slot as usize] = Some(it);
                    }
                }
            }
        }
        for raw in bag {
            let uid = self.alloc_uid();
            if let Some(it) = ItemInstance::decode_compact(raw, uid) {
                if self.bag.len() < MAX_BAG_SLOTS {
                    self.bag.push(it);
                }
            }
        }
    }

    /// Restore the inactive secondary weapon loadout (`weapon_set_b`) and active-set flag from save data.
    pub fn restore_weapon_set_b(&mut self, weapon_set_b: &[String], using_weapon_set_b: bool) {
        self.weapon_set_b = [None, None];
        self.using_weapon_set_b = using_weapon_set_b;
        for raw in weapon_set_b {
            let uid = self.alloc_uid();
            if let Some(it) = ItemInstance::decode_compact(raw, uid) {
                match it.kind {
                    ItemKind::Equipment(EquipSlot::OffHand) => {
                        self.weapon_set_b[1] = Some(it);
                    }
                    ItemKind::Equipment(EquipSlot::MainHand) => {
                        if self.weapon_set_b[0].is_none() {
                            self.weapon_set_b[0] = Some(it);
                        } else if self.weapon_set_b[1].is_none() {
                            self.weapon_set_b[1] = Some(it);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

fn apply_stat_mod(
    s: &mut DerivedStats,
    spd_pct: &mut f32,
    flat_dmg: &mut f32,
    st: StatKind,
    v: f32,
) {
    match st {
        StatKind::Strength => s.strength = s.strength.saturating_add(v.max(0.0).round() as u32),
        StatKind::Dexterity => s.dexterity = s.dexterity.saturating_add(v.max(0.0).round() as u32),
        StatKind::Focus => s.focus = s.focus.saturating_add(v.max(0.0).round() as u32),
        StatKind::Vitality => s.vitality = s.vitality.saturating_add(v.max(0.0).round() as u32),
        StatKind::MaxHp => s.max_hp += v,
        StatKind::MaxMp => s.max_mp += v,
        StatKind::Damage => *flat_dmg += v,
        StatKind::Armor => s.armor += v,
        StatKind::CritChance => s.crit_chance += v,
        StatKind::MoveSpeed => *spd_pct += v,
        StatKind::ElemDmg => s.elem_bonus += v,
        StatKind::Resist => s.resist += v,
        StatKind::HpRegen => s.hp_regen += v,
        StatKind::MpRegen => s.mp_regen += v,
        StatKind::GoldFind => s.gold_find += v,
    }
}

#[derive(Clone, Debug)]
pub struct GroundLoot {
    pub id: u64,
    pub pos: Vec3,
    pub item: Option<ItemInstance>,
    pub gold: u32,
    pub label: String,
    pub color: [f32; 4],
    pub age: f32,
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

const AFFIX_PREFIXES: &[(&str, StatKind, f32)] = &[
    ("Fierce", StatKind::Strength, 2.5),
    ("Keen", StatKind::Dexterity, 2.5),
    ("Arcane", StatKind::Focus, 2.5),
    ("Stalwart", StatKind::Vitality, 2.5),
    ("Brutal", StatKind::Damage, 3.0),
    ("Reinforced", StatKind::Armor, 5.0),
    ("Deadly", StatKind::CritChance, 2.0),
    ("Swift", StatKind::MoveSpeed, 3.5),
    ("Ember-Forged", StatKind::ElemDmg, 3.5),
    ("Warded", StatKind::Resist, 3.0),
];

const AFFIX_SUFFIXES: &[(&str, StatKind, f32)] = &[
    ("of Vitality", StatKind::MaxHp, 16.0),
    ("of Focus", StatKind::MaxMp, 10.0),
    ("of Mending", StatKind::HpRegen, 0.8),
    ("of the Well", StatKind::MpRegen, 0.9),
    ("of Greed", StatKind::GoldFind, 8.0),
    ("of Slaying", StatKind::Damage, 2.5),
    ("of the Bear", StatKind::Vitality, 2.0),
    ("of the Hawk", StatKind::CritChance, 2.5),
];

pub fn roll_random_affix(level: u32, seed: u64) -> (&'static str, RolledAffix, bool) {
    let r = splitmix64(seed);
    let scale = 1.0 + (level.saturating_sub(1) as f32) * 0.22;
    let is_prefix = (r & 1) == 0;
    let (word, stat, base) = if is_prefix {
        AFFIX_PREFIXES[((r >> 8) as usize) % AFFIX_PREFIXES.len()]
    } else {
        AFFIX_SUFFIXES[((r >> 8) as usize) % AFFIX_SUFFIXES.len()]
    };
    let jitter = 0.85 + (((r >> 24) & 0xFF) as f32 / 255.0) * 0.35;
    let val = (base * scale * jitter).max(1.0);
    (word, RolledAffix { stat, value: val }, is_prefix)
}

/// Choose a deterministic slot tag for a loot drop.
pub fn pick_loot_slot_tag(seed: u64) -> ItemSlotTag {
    match (splitmix64(seed) >> 4) % 14 {
        0..=3 => ItemSlotTag::MainHand,
        4 => ItemSlotTag::OffHand,
        5 => ItemSlotTag::Helm,
        6..=7 => ItemSlotTag::Chest,
        8 => ItemSlotTag::Shoulders,
        9 => ItemSlotTag::Gloves,
        10 => ItemSlotTag::Belt,
        11 => ItemSlotTag::Boots,
        12 => {
            if (seed & 1) == 0 {
                ItemSlotTag::Ring
            } else {
                ItemSlotTag::Amulet
            }
        }
        _ => ItemSlotTag::Gem,
    }
}

/// Generate a deterministic loot item from an optional real TL2 [`ItemTemplate`] (or fallback base).
pub fn roll_loot_item(
    level: u32,
    seed: u64,
    rarity_boost: u32,
    slot_tag: ItemSlotTag,
    template: Option<&ItemTemplate>,
) -> ItemInstance {
    let lv = level.max(1);
    let r0 = splitmix64(seed);
    if slot_tag == ItemSlotTag::Gem {
        let gems = [
            ("Amber Ember", StatKind::ElemDmg, 45),
            ("Blood Ember", StatKind::MaxHp, 180),
            ("Void Ember", StatKind::Damage, 50),
            ("Iron Skull", StatKind::Armor, 120),
            ("Chaos Ember", StatKind::CritChance, 30),
        ];
        let (gn, st, base) = gems[((r0 >> 8) as usize) % gems.len()];
        let val_x10 = ((base as f32) * (1.0 + (lv - 1) as f32 * 0.25)).round() as i32;
        return ItemInstance {
            uid: 0,
            template_id: gn.to_ascii_lowercase().replace(' ', "_"),
            name: gn.into(),
            kind: ItemKind::Gem {
                stat: st,
                value_x10: val_x10,
            },
            rarity: if lv >= 5 { Rarity::Rare } else { Rarity::Magic },
            level: lv,
            icon: "icons_void_ember3".into(),
            mesh: String::new(),
            wardrobe_mesh: String::new(),
            min_dmg: 0.0,
            max_dmg: 0.0,
            armor: 0.0,
            sockets: 0,
            socketed_gems: Vec::new(),
            affixes: Vec::new(),
            enchants: 0,
            identified: true,
            value: 30 + lv * 16,
            set_id: None,
        };
    }

    let roll = ((r0 & 0xFF) as u32).saturating_add(rarity_boost.min(200));
    let mut rarity = if roll >= 245 {
        Rarity::Unique
    } else if roll >= 205 {
        Rarity::Rare
    } else if roll >= 135 {
        Rarity::Magic
    } else {
        Rarity::Normal
    };
    if let Some(t) = template {
        let hint = Rarity::from_u8(t.rarity_hint);
        if hint > rarity {
            rarity = hint;
        }
    }

    let slot = match slot_tag {
        ItemSlotTag::OffHand => EquipSlot::OffHand,
        ItemSlotTag::Helm => EquipSlot::Helm,
        ItemSlotTag::Chest => EquipSlot::Chest,
        ItemSlotTag::Shoulders => EquipSlot::Shoulders,
        ItemSlotTag::Gloves => EquipSlot::Gloves,
        ItemSlotTag::Belt => EquipSlot::Belt,
        ItemSlotTag::Boots => EquipSlot::Boots,
        ItemSlotTag::Amulet => EquipSlot::Amulet,
        ItemSlotTag::Ring => EquipSlot::Ring1,
        _ => EquipSlot::MainHand,
    };

    let (base_name, icon, mesh, wardrobe, mut min_d, mut max_d, mut armor, tpl_id) =
        if let Some(t) = template {
            // Scale stats smoothly down/up to the drop's level band so a Lv.1 shop or goblin
            // never drops Lv.40 endgame armor (while keeping authentic TL2 names, icons & meshes).
            let tl = t.level.max(1) as f32;
            let scale = ((lv as f32 + 2.0) / (tl + 2.0)).clamp(0.12, 1.5);
            let mut md = t.min_dmg * scale;
            let mut xd = t.max_dmg * scale;
            let mut ar = t.armor * scale;
            if slot == EquipSlot::MainHand {
                let cap = (16.0 + lv as f32 * 5.5) * 1.4;
                md = md.clamp(8.0 + lv as f32 * 2.5, cap);
                xd = xd.clamp(md * 1.18, cap * 1.35);
            } else if !matches!(
                slot,
                EquipSlot::Ring1 | EquipSlot::Ring2 | EquipSlot::Amulet
            ) {
                let cap = 12.0 + lv as f32 * 5.0;
                ar = ar.clamp(4.0 + lv as f32 * 1.5, cap);
            }
            (
                t.display_name.clone(),
                t.icon.clone().unwrap_or_default(),
                t.mesh.clone().unwrap_or_default(),
                t.wardrobe_mesh.clone().unwrap_or_default(),
                md,
                xd,
                ar,
                t.id.clone(),
            )
        } else {
            let bn = match slot {
                EquipSlot::MainHand => "Tempered Blade",
                EquipSlot::OffHand => "Oak Buckler",
                EquipSlot::Helm => "Iron Helm",
                EquipSlot::Chest => "Brigandine Coat",
                EquipSlot::Shoulders => "Steel Pauldrons",
                EquipSlot::Gloves => "Leather Gauntlets",
                EquipSlot::Belt => "Studded Belt",
                EquipSlot::Boots => "Traveler Boots",
                EquipSlot::Amulet => "Silver Amulet",
                EquipSlot::Ring1 | EquipSlot::Ring2 => "Ember Ring",
            };
            let (md, xd, ar) = if slot == EquipSlot::MainHand {
                let b = 12.0 + lv as f32 * 4.0;
                (b, b * 1.4, 0.0)
            } else {
                (0.0, 0.0, 8.0 + lv as f32 * 3.5)
            };
            (
                bn.into(),
                String::new(),
                String::new(),
                String::new(),
                md,
                xd,
                ar,
                bn.to_ascii_lowercase(),
            )
        };

    let r_mult = match rarity {
        Rarity::Normal => 1.0,
        Rarity::Magic => 1.18,
        Rarity::Rare => 1.35,
        Rarity::Unique | Rarity::Set => 1.55,
    };
    min_d *= r_mult;
    max_d *= r_mult;
    armor *= r_mult;

    let affix_cnt = match rarity {
        Rarity::Normal => 0,
        Rarity::Magic => 1,
        Rarity::Rare => 2,
        Rarity::Unique | Rarity::Set => 3,
    };
    let mut affixes = Vec::new();
    let mut prefix = None;
    let mut suffix = None;
    for i in 0..affix_cnt {
        let (word, aff, is_pre) = roll_random_affix(lv, seed.wrapping_add(101 * (i as u64 + 1)));
        if is_pre && prefix.is_none() {
            prefix = Some(word);
        } else if !is_pre && suffix.is_none() {
            suffix = Some(word);
        }
        affixes.push(aff);
    }
    let name = if rarity == Rarity::Unique || rarity == Rarity::Set {
        base_name
    } else {
        match (prefix, suffix) {
            (Some(p), Some(s)) => format!("{p} {base_name} {s}"),
            (Some(p), None) => format!("{p} {base_name}"),
            (None, Some(s)) => format!("{base_name} {s}"),
            (None, None) => base_name,
        }
    };
    let sockets = if matches!(
        slot,
        EquipSlot::MainHand | EquipSlot::Chest | EquipSlot::Helm | EquipSlot::OffHand
    ) && (r0 >> 16).is_multiple_of(3)
    {
        if rarity >= Rarity::Rare {
            2
        } else {
            1
        }
    } else {
        0
    };
    let value = ((22 + lv * 20) as f32 * r_mult * (1.0 + sockets as f32 * 0.25)) as u32;
    let identified = rarity <= Rarity::Magic;

    // Rare/Unique equipment can roll authentic Torchlight II Set affiliation!
    let set_id = if rarity >= Rarity::Rare && (r0 >> 20).is_multiple_of(3) {
        let pool = [
            "estherian_valor",
            "desert_nomad",
            "grunnheim_forge",
            "clockwork_sovereign",
        ];
        Some(pool[((lv as usize) / 10 + (r0 as usize >> 24)) % pool.len()].to_string())
    } else {
        None
    };

    ItemInstance {
        uid: 0,
        template_id: tpl_id,
        name,
        kind: ItemKind::Equipment(slot),
        rarity,
        level: lv,
        icon,
        mesh,
        wardrobe_mesh: wardrobe,
        min_dmg: min_d,
        max_dmg: max_d,
        armor,
        sockets,
        socketed_gems: Vec::new(),
        affixes,
        enchants: 0,
        identified,
        value,
        set_id,
    }
}

/// Roll a fish caught at a Fishing Hole (normal, giant, or permanent transformation fish).
pub fn roll_caught_fish(seed: u64, uid: u64) -> ItemInstance {
    let form_id = (seed % 6) as u8;
    let permanent = (seed >> 8).is_multiple_of(6);
    let (en, _, _, _, _) = fish_form_info(form_id);
    let prefix = if permanent { "Giant " } else { "" };
    ItemInstance {
        uid,
        template_id: format!("fish_{form_id}_{}", u8::from(permanent)),
        name: format!("{prefix}{en}"),
        kind: ItemKind::Fish { form_id, permanent },
        rarity: if permanent {
            Rarity::Unique
        } else {
            Rarity::Rare
        },
        level: 1,
        icon: "icons_fish".into(),
        mesh: String::new(),
        wardrobe_mesh: String::new(),
        min_dmg: 0.0,
        max_dmg: 0.0,
        armor: 0.0,
        sockets: 0,
        socketed_gems: Vec::new(),
        affixes: Vec::new(),
        enchants: 0,
        identified: true,
        value: if permanent { 220 } else { 55 },
        set_id: None,
    }
}

/// Roll a universal Torchlight II Spell Scroll item (`Fireball`, `Frost`, `Heal All`, `Haste`, etc.).
pub fn roll_spell_scroll(seed: u64, uid: u64) -> ItemInstance {
    let spell_id = (seed % 6) as u8;
    let (key, en, _) = spell_scroll_info(spell_id);
    ItemInstance {
        uid,
        template_id: format!("scroll_{key}"),
        name: en.into(),
        kind: ItemKind::SpellScroll { spell_id },
        rarity: Rarity::Magic,
        level: 1,
        icon: "icons_scroll".into(),
        mesh: String::new(),
        wardrobe_mesh: String::new(),
        min_dmg: 0.0,
        max_dmg: 0.0,
        armor: 0.0,
        sockets: 0,
        socketed_gems: Vec::new(),
        affixes: Vec::new(),
        enchants: 0,
        identified: true,
        value: 80,
        set_id: None,
    }
}

/// Roll a mystery equipment piece from Basko the Gambler with elevated Rare & Unique odds.
pub fn roll_gamble_item(
    level: u32,
    seed: u64,
    slot_tag: ItemSlotTag,
    tpl: Option<&ItemTemplate>,
    uid: u64,
) -> ItemInstance {
    let r = splitmix64(seed ^ 0x6a09_e667_f3bc_c908) % 100;
    let rarity_boost: u32 = if r < 14 {
        260 // Unique
    } else if r < 50 {
        115 // Rare
    } else if r < 86 {
        40 // Magic
    } else {
        0 // Normal
    };
    let mut it = roll_loot_item(
        level.max(1),
        seed ^ 0xbb67_ae85_84ca_a73b,
        rarity_boost,
        slot_tag,
        tpl,
    );
    if r < 14 && it.rarity < Rarity::Unique {
        it.rarity = Rarity::Unique;
        it.min_dmg *= 1.18;
        it.max_dmg *= 1.18;
        it.armor *= 1.18;
        it.value = (it.value as f32 * 1.35) as u32;
        if it.affixes.len() < 3 {
            let (_, aff, _) = roll_random_affix(level.max(1), seed ^ 0x3c6e_f372);
            it.affixes.push(aff);
        }
    }
    it.identified = true;
    it.uid = uid;
    it
}

/// Transmute 3 socketable Ember Gems into a stronger higher-tier Ember Gem.
pub fn upgrade_gem_tier(gems: &[ItemInstance], seed: u64, uid: u64) -> Option<ItemInstance> {
    if gems.len() < 3 {
        return None;
    }
    let mut best_stat = StatKind::Damage;
    let mut max_val = 20i32;
    let mut max_lvl = 1u32;
    let mut max_rarity = Rarity::Normal;
    for g in gems.iter().take(3) {
        if let ItemKind::Gem { stat, value_x10 } = g.kind {
            if value_x10 >= max_val {
                max_val = value_x10;
                best_stat = stat;
            }
            max_lvl = max_lvl.max(g.level);
            if g.rarity > max_rarity {
                max_rarity = g.rarity;
            }
        } else {
            return None;
        }
    }
    let next_rarity = match max_rarity {
        Rarity::Normal => Rarity::Magic,
        Rarity::Magic => Rarity::Rare,
        Rarity::Rare | Rarity::Unique | Rarity::Set => Rarity::Unique,
    };
    let boosted = max_val + 25 + ((splitmix64(seed) % 10) as i32);
    let tier_prefix = match next_rarity {
        Rarity::Magic => "Refined",
        Rarity::Rare => "Radiant",
        _ => "Prismatic",
    };
    let stat_word = match best_stat {
        StatKind::Damage | StatKind::ElemDmg | StatKind::Strength => "Blood Ember",
        StatKind::Armor | StatKind::MaxHp | StatKind::Vitality => "Iron Ember",
        StatKind::CritChance | StatKind::Dexterity => "Chaos Ember",
        _ => "Void Ember",
    };
    Some(ItemInstance {
        uid,
        template_id: format!("transmuted_gem_{}", next_rarity as u8),
        name: format!("{tier_prefix} {stat_word}"),
        kind: ItemKind::Gem {
            stat: best_stat,
            value_x10: boosted,
        },
        rarity: next_rarity,
        level: max_lvl + 1,
        icon: String::new(),
        mesh: String::new(),
        wardrobe_mesh: String::new(),
        min_dmg: 0.0,
        max_dmg: 0.0,
        armor: 0.0,
        sockets: 0,
        socketed_gems: Vec::new(),
        affixes: Vec::new(),
        enchants: 0,
        identified: true,
        value: (35 + max_lvl * 25) * (next_rarity as u32 + 1),
        set_id: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loot_equip_identify_socket_and_roundtrip() {
        let mut inv = PlayerInventory::default();
        inv.ensure_starter_gear(3);
        let base_st = inv.compute_stats(12, 10, 6, 10, 115.0, 65.0, 34.0, 7.6);
        // Socket the starter rough ember shard into the starter weapon.
        assert!(inv.socket_gem_into_equipped(0).is_some());
        let sock_st = inv.compute_stats(12, 10, 6, 10, 115.0, 65.0, 34.0, 7.6);
        assert!(sock_st.min_dmg > base_st.min_dmg);

        let mut rare = roll_loot_item(4, 99, 200, ItemSlotTag::Chest, None);
        rare.identified = false;
        assert!(inv.add_to_bag(rare));
        assert!(inv.equip_from_bag(0).is_none()); // unidentified cannot equip
        assert!(inv.identify_bag(0));
        assert_eq!(inv.equip_from_bag(0), Some(EquipSlot::Chest));
        let armored = inv.compute_stats(12, 10, 6, 10, 115.0, 65.0, 34.0, 7.6);
        assert!(armored.armor > sock_st.armor);

        let enc_eq = inv.encode_equipped();
        let enc_bg = inv.encode_bag();
        let mut inv2 = PlayerInventory::default();
        inv2.restore(&enc_eq, &enc_bg, inv.id_scrolls, inv.tp_scrolls);
        assert!(inv2.get_equipped(EquipSlot::MainHand).is_some());
        assert!(inv2.get_equipped(EquipSlot::Chest).is_some());
        assert_eq!(
            inv2.get_equipped(EquipSlot::MainHand)
                .unwrap()
                .socketed_gems
                .len(),
            1
        );

        // Live gear comparison vs equipped weapon & empty chest/helm slot.
        let strong_wp = roll_gamble_item(8, 42, ItemSlotTag::MainHand, None, 9001);
        assert!(strong_wp.identified);
        let (delta_txt, is_up) = strong_wp.compare_against_equipped(&inv2, false).unwrap();
        assert!(
            is_up,
            "Lv.8 gamble sword should beat starter weapon: {delta_txt}"
        );
        assert!(delta_txt.contains("DMG"));

        let helm = roll_gamble_item(4, 77, ItemSlotTag::Helm, None, 9002);
        let (helm_delta, helm_up) = helm.compare_against_equipped(&inv2, false).unwrap();
        assert!(helm_up);
        assert_eq!(helm_delta, "[NEW]");

        // Transmuting 3 gems produces an upgraded higher-tier gem.
        let mk_gem = |uid: u64| ItemInstance {
            uid,
            template_id: "rough_ember".into(),
            name: "Rough Ember".into(),
            kind: ItemKind::Gem {
                stat: StatKind::Damage,
                value_x10: 30,
            },
            rarity: Rarity::Normal,
            level: 2,
            icon: String::new(),
            mesh: String::new(),
            wardrobe_mesh: String::new(),
            min_dmg: 0.0,
            max_dmg: 0.0,
            armor: 0.0,
            sockets: 0,
            socketed_gems: Vec::new(),
            affixes: Vec::new(),
            enchants: 0,
            identified: true,
            value: 20,
            set_id: None,
        };
        let upgraded = upgrade_gem_tier(&[mk_gem(1), mk_gem(2), mk_gem(3)], 123, 99).unwrap();
        assert_eq!(upgraded.rarity, Rarity::Magic);
        if let ItemKind::Gem { value_x10, .. } = upgraded.kind {
            assert!(value_x10 >= 55);
        } else {
            panic!("expected upgraded gem");
        }

        // Set bonuses, weapon swap, Fish & SpellScroll compact roundtrip.
        let mut set_inv = PlayerInventory::default();
        set_inv.ensure_starter_gear(3);
        assert!(set_inv.swap_weapon_set());
        assert!(set_inv.using_weapon_set_b);
        let mut helm = roll_loot_item(10, 777, 150, ItemSlotTag::Helm, None);
        helm.identified = true;
        helm.set_id = Some("estherian_valor".into());
        let mut chest = roll_loot_item(10, 888, 150, ItemSlotTag::Chest, None);
        chest.identified = true;
        chest.set_id = Some("estherian_valor".into());
        set_inv.set_equipped(EquipSlot::Helm, Some(helm));
        set_inv.set_equipped(EquipSlot::Chest, Some(chest));
        let ds = set_inv.compute_stats(20, 20, 20, 20, 100.0, 50.0, 20.0, 6.0);
        assert_eq!(ds.active_sets, vec![("estherian_valor".to_string(), 2)]);
        assert!(ds.armor > 25.0);

        let fish = roll_caught_fish(42, 500);
        let enc_fish = fish.encode_compact();
        let dec_fish = ItemInstance::decode_compact(&enc_fish, 500).unwrap();
        assert_eq!(fish.kind, dec_fish.kind);

        let scroll = roll_spell_scroll(19, 501);
        let enc_scroll = scroll.encode_compact();
        let dec_scroll = ItemInstance::decode_compact(&enc_scroll, 501).unwrap();
        assert_eq!(scroll.kind, dec_scroll.kind);

        // Inactive weapon_set_b (including upgraded/enchanted gear) + active flag must survive save roundtrip.
        let mut ws_inv = PlayerInventory::default();
        ws_inv.ensure_starter_gear(0);
        if let Some(ref mut mh) = ws_inv.equipped[EquipSlot::MainHand as usize] {
            mh.name = "Upgraded Ember Hammer".into();
            mh.enchants = 2;
        }
        assert!(ws_inv.swap_weapon_set());
        assert!(ws_inv.using_weapon_set_b);
        let enc_eq = ws_inv.encode_equipped();
        let enc_bg = ws_inv.encode_bag();
        let enc_set_b = ws_inv.encode_weapon_set_b();
        let using_b = ws_inv.using_weapon_set_b;

        let mut ws_inv2 = PlayerInventory::default();
        ws_inv2.restore(&enc_eq, &enc_bg, ws_inv.id_scrolls, ws_inv.tp_scrolls);
        ws_inv2.restore_weapon_set_b(&enc_set_b, using_b);
        assert!(ws_inv2.using_weapon_set_b);
        let stowed = ws_inv2.weapon_set_b[0]
            .as_ref()
            .expect("stowed upgraded weapon must be restored");
        assert_eq!(stowed.name, "Upgraded Ember Hammer");
        assert_eq!(stowed.enchants, 2);
        assert!(ws_inv2.swap_weapon_set());
        assert!(!ws_inv2.using_weapon_set_b);
        assert_eq!(
            ws_inv2.get_equipped(EquipSlot::MainHand).unwrap().name,
            "Upgraded Ember Hammer"
        );

        // Legacy save with MainHand equipped but empty weapon_set_b receives starter set B!
        let mut legacy = PlayerInventory::default();
        let legacy_mh = roll_loot_item(10, 42, 0, ItemSlotTag::MainHand, None);
        legacy.set_equipped(EquipSlot::MainHand, Some(legacy_mh));
        assert!(legacy.weapon_set_b[0].is_none());
        legacy.ensure_starter_gear(3);
        assert!(legacy.weapon_set_b[0].is_some());
        assert!(legacy.swap_weapon_set());

        // Dual-wielding a 1H weapon into OffHand preserves its MainHand eligibility after displacement & reload!
        let mut dw = PlayerInventory::default();
        dw.ensure_starter_gear(3); // MainHand = Iron Axe
        let mut off_claw = ItemInstance {
            uid: 901,
            template_id: "claw_1h".into(),
            name: "Razor Claw".into(),
            kind: ItemKind::Equipment(EquipSlot::MainHand),
            rarity: Rarity::Rare,
            level: 5,
            icon: "icon_weapon_claw01".into(),
            mesh: "media/models/weapons/_fists/fist01.mesh".into(),
            wardrobe_mesh: String::new(),
            min_dmg: 18.0,
            max_dmg: 24.0,
            armor: 0.0,
            sockets: 0,
            socketed_gems: Vec::new(),
            affixes: Vec::new(),
            enchants: 0,
            identified: true,
            value: 50,
            set_id: None,
        };
        let mut shield = off_claw.clone();
        shield.uid = 902;
        shield.name = "Tower Shield".into();
        shield.kind = ItemKind::Equipment(EquipSlot::OffHand);
        shield.min_dmg = 0.0;
        shield.max_dmg = 0.0;
        shield.armor = 35.0;
        dw.bag.clear();
        off_claw.identified = true;
        dw.add_to_bag(off_claw);
        assert_eq!(dw.equip_from_bag(0), Some(EquipSlot::OffHand));
        assert_eq!(
            dw.get_equipped(EquipSlot::OffHand).unwrap().kind,
            ItemKind::Equipment(EquipSlot::MainHand)
        );
        // Save & restore while dual-wielding preserves slot placement & MainHand kind!
        let dw_eq = dw.encode_equipped();
        let mut dw2 = PlayerInventory::default();
        dw2.restore(&dw_eq, &[], 0, 0);
        assert_eq!(
            dw2.get_equipped(EquipSlot::OffHand).unwrap().name,
            "Razor Claw"
        );
        assert_eq!(
            dw2.get_equipped(EquipSlot::OffHand).unwrap().kind,
            ItemKind::Equipment(EquipSlot::MainHand)
        );
        // Equipping a shield displaces Razor Claw into bag; re-equipping Razor Claw replaces MainHand!
        dw2.add_to_bag(shield);
        assert_eq!(dw2.equip_from_bag(0), Some(EquipSlot::OffHand));
        assert_eq!(dw2.bag[0].name, "Razor Claw");
        assert_eq!(dw2.equip_from_bag(0), Some(EquipSlot::MainHand));
        assert_eq!(
            dw2.get_equipped(EquipSlot::MainHand).unwrap().name,
            "Razor Claw"
        );

        // Two-handed MainHand (Engineer Greathammer) must NOT dual-wield an incoming 1H pistol into OffHand;
        // and a Bow must NOT dual-wield into OffHand when holding a 1H weapon.
        let mut eng = PlayerInventory::default();
        eng.ensure_starter_gear(0); // MainHand = Iron Greathammer (2H)
        eng.bag.clear();
        let pistol = ItemInstance {
            uid: 910,
            template_id: "pistol_1h".into(),
            name: "Flintlock Pistol".into(),
            kind: ItemKind::Equipment(EquipSlot::MainHand),
            rarity: Rarity::Normal,
            level: 2,
            icon: "icon_weapon_pistol01".into(),
            mesh: "media/models/weapons/_pistols/pistol01.mesh".into(),
            wardrobe_mesh: String::new(),
            min_dmg: 12.0,
            max_dmg: 18.0,
            armor: 0.0,
            sockets: 0,
            socketed_gems: Vec::new(),
            affixes: Vec::new(),
            enchants: 0,
            identified: true,
            value: 20,
            set_id: None,
        };
        let mut bow = pistol.clone();
        bow.uid = 911;
        bow.name = "Hunting Bow".into();
        bow.mesh = "media/models/weapons/_bows/bow01.mesh".into();
        eng.add_to_bag(pistol);
        assert_eq!(eng.equip_from_bag(0), Some(EquipSlot::MainHand));
        assert!(eng.get_equipped(EquipSlot::OffHand).is_none());
        assert_eq!(
            eng.get_equipped(EquipSlot::MainHand).unwrap().name,
            "Flintlock Pistol"
        );
        // Now holding 1H pistol, equipping 2H Hunting Bow replaces MainHand instead of OffHand!
        eng.bag.clear();
        eng.add_to_bag(bow);
        assert_eq!(eng.equip_from_bag(0), Some(EquipSlot::MainHand));
        assert!(eng.get_equipped(EquipSlot::OffHand).is_none());
        assert_eq!(
            eng.get_equipped(EquipSlot::MainHand).unwrap().name,
            "Hunting Bow"
        );
    }
}
