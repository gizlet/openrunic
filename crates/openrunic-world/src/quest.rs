//! Lightweight quest tracker and one-time contextual tutorial tip system for the Act 1 opening.

use std::collections::HashMap;

use openrunic_formats::math::Vec3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestObjective {
    pub id: String,
    pub label_en: String,
    pub label_zh: String,
    pub current: u32,
    pub target: u32,
}

impl QuestObjective {
    pub fn done(&self) -> bool {
        self.current >= self.target
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestState {
    pub id: String,
    pub act: u8, // 1..=4 for main campaign, 0 for side/bounty/endgame
    pub is_side: bool,
    pub title_en: String,
    pub title_zh: String,
    pub objectives: Vec<QuestObjective>,
    pub reward_xp: u32,
    pub reward_gold: u32,
}

impl QuestState {
    pub fn is_complete(&self) -> bool {
        !self.objectives.is_empty() && self.objectives.iter().all(QuestObjective::done)
    }

    pub fn serialize_compact(&self) -> String {
        let counts: Vec<String> = self
            .objectives
            .iter()
            .map(|o| format!("{}={}", o.id, o.current))
            .collect();
        format!("{}:{}", self.id, counts.join(","))
    }
}

#[derive(Clone, Debug)]
pub struct TutorialTip {
    pub id: &'static str,
    pub title_en: &'static str,
    pub title_zh: &'static str,
    pub body_en: &'static str,
    pub body_zh: &'static str,
}

pub const TUT_MOVE: TutorialTip = TutorialTip {
    id: "tut_move",
    title_en: "MOVEMENT & CAMERA",
    title_zh: "移动与视角",
    body_en: "Use Left Stick, D-Pad, or WASD to walk through Echo Pass. Use Right Stick to orbit and L1 / R1 to zoom.",
    body_zh: "使用左摇杆、十字键或 WASD 在回声隘口前行；右摇杆可旋转视角，L1 / R1 缩放镜头。",
};

pub const TUT_COMBAT: TutorialTip = TutorialTip {
    id: "tut_combat",
    title_en: "COMBAT & PET",
    title_zh: "战斗与宠物伙伴",
    body_en: "Press X or A (Space) to strike foes ahead. Your pet follows and fights beside you. Press L2 / R2 (1 / 2) to drink HP or MP potions.",
    body_zh: "按 X 或 A（空格）向面前挥击，宠物会自动跟随并协助作战；按 L2 / R2（1 / 2）饮用生命或法力药水。",
};

pub const TUT_INTERACT: TutorialTip = TutorialTip {
    id: "tut_interact",
    title_en: "INTERACT & PORTALS",
    title_zh: "交互与传送门",
    body_en: "When a golden prompt appears near an NPC, chest, or zone exit, press A (F / E) to talk, loot, or travel.",
    body_zh: "靠近 NPC、宝箱或区域出口出现金色提示时，按 A（F / E）对话、开启或传送。",
};

pub const TUT_MENU: TutorialTip = TutorialTip {
    id: "tut_menu",
    title_en: "PACK, STATS & SAVING",
    title_zh: "背包、属性与存档",
    body_en: "Press Select (I / Tab) to open your character sheet and pack. Press Start (Esc) to save, change options, or travel between zones.",
    body_zh: "按 Select（I / Tab）打开角色与背包；按 Start（Esc）暂停、手动存档、调整设置或快速传送。",
};

fn obj(id: &str, en: &str, zh: &str, target: u32) -> QuestObjective {
    QuestObjective {
        id: id.into(),
        label_en: en.into(),
        label_zh: zh.into(),
        current: 0,
        target,
    }
}

/// Ordered Act 1 → Act 4 campaign chain.
pub const CAMPAIGN_CHAIN: &[&str] = &[
    "q_echo_pass",
    "q_grand_regent",
    "q_temple_steppes",
    "q_defeat_boss",
    "q_wellspring_temple",
    "q_act2_arrival",
    "q_act2_manticore",
    "q_act2_djinni",
    "q_act2_artificer",
    "q_act3_arrival",
    "q_act3_blightbogs",
    "q_act3_warforge",
    "q_act3_alchemist",
    "q_act4_arrival",
    "q_act4_core",
    "q_act4_netherlord",
];

/// Repeatable / town bounty & authentic Torchlight II sidequests across Acts 1–4 & Endgame (30 quests).
pub const BOUNTY_QUESTS: &[&str] = &[
    // Act 1 (8)
    "q_bounty_sturmbeorn",
    "q_bounty_crypt",
    "q_side_robot_parts",
    "q_side_three_sisters",
    "q_side_bone_gallery",
    "q_side_slavers_camp",
    "q_side_widows_veil",
    "q_side_phase_act1",
    // Act 2 (8)
    "q_bounty_desert",
    "q_side_warbeast_armory",
    "q_side_brood_hive",
    "q_side_tower_moon",
    "q_side_shadowy_crevasse",
    "q_side_sunken_effigy",
    "q_side_djinn_lantern",
    "q_side_phase_act2",
    // Act 3 (8)
    "q_bounty_bogs",
    "q_side_boat_ghost",
    "q_side_rotting_crypt",
    "q_side_vampiric_hollow",
    "q_side_forgotten_halls",
    "q_side_abandoned_sawmill",
    "q_side_blight_cove",
    "q_side_phase_act3",
    // Act 4 & Endgame (6)
    "q_side_clockwork_gears",
    "q_side_nether_rifts",
    "q_side_ember_titans",
    "q_side_tarroch_tomb",
    "q_side_mapworks_delver",
    "q_side_champion_hunter",
];

pub fn make_quest(id: &str) -> Option<QuestState> {
    match id {
        // ── Act 1: Vilderan / Estherian Enclave ─────────────────────────────
        "q_echo_pass" => Some(QuestState {
            id: "q_echo_pass".into(),
            act: 1,
            is_side: false,
            title_en: "The Estherian Enclave".into(),
            title_zh: "埃斯特里亚飞地".into(),
            objectives: vec![
                obj(
                    "talk_guard",
                    "Speak with a Vanquisher guard",
                    "与征服者守卫交谈",
                    1,
                ),
                obj(
                    "slay_foes",
                    "Defeat Corrupted Sturmbeorn",
                    "击败腐化的风暴熊人",
                    3,
                ),
                obj(
                    "enter_town",
                    "Reach the Estherian Enclave",
                    "抵达埃斯特里亚飞地",
                    1,
                ),
            ],
            reward_xp: 90,
            reward_gold: 100,
        }),
        "q_grand_regent" => Some(QuestState {
            id: "q_grand_regent".into(),
            act: 1,
            is_side: false,
            title_en: "The Guardian of the Valley".into(),
            title_zh: "山谷守护者".into(),
            objectives: vec![
                obj(
                    "talk_regent",
                    "Speak with the Grand Regent",
                    "与大摄政官交谈",
                    1,
                ),
                obj(
                    "visit_pass2",
                    "Travel to the Temple Steppes",
                    "前往神殿阶地",
                    1,
                ),
            ],
            reward_xp: 140,
            reward_gold: 180,
        }),
        "q_temple_steppes" => Some(QuestState {
            id: "q_temple_steppes".into(),
            act: 1,
            is_side: false,
            title_en: "Into the Temple Steppes".into(),
            title_zh: "深入神殿阶地".into(),
            objectives: vec![
                obj(
                    "slay_foes",
                    "Clear raiders in the Steppes",
                    "清除阶地的劫掠者",
                    3,
                ),
                obj("visit_pass3", "Advance to Crows' Pass", "前往乌鸦隘口", 1),
            ],
            reward_xp: 220,
            reward_gold: 260,
        }),
        "q_defeat_boss" => Some(QuestState {
            id: "q_defeat_boss".into(),
            act: 1,
            is_side: false,
            title_en: "Protect the Guardian!".into(),
            title_zh: "守护水之守护者".into(),
            objectives: vec![obj(
                "defeat_boss",
                "Defeat General Grell",
                "击败格雷尔将军",
                1,
            )],
            reward_xp: 400,
            reward_gold: 450,
        }),
        "q_wellspring_temple" => Some(QuestState {
            id: "q_wellspring_temple".into(),
            act: 1,
            is_side: false,
            title_en: "The Wellspring Temple".into(),
            title_zh: "涌泉神殿决战".into(),
            objectives: vec![
                obj(
                    "visit_wellspring",
                    "Enter the Wellspring Temple",
                    "深入涌泉神殿地牢",
                    1,
                ),
                obj(
                    "defeat_guardian",
                    "Defeat the Corrupted Regent",
                    "击败腐化的神殿主宰",
                    1,
                ),
            ],
            reward_xp: 750,
            reward_gold: 900,
        }),
        // ── Act 2: Mana Wastes / Zeryphesh ──────────────────────────────────
        "q_act2_arrival" => Some(QuestState {
            id: "q_act2_arrival".into(),
            act: 2,
            is_side: false,
            title_en: "Road to Zeryphesh".into(),
            title_zh: "远征泽拉菲什".into(),
            objectives: vec![
                obj(
                    "visit_act2_town",
                    "Arrive in Zeryphesh",
                    "抵达第二幕主城泽拉菲什",
                    1,
                ),
                obj(
                    "visit_ossean",
                    "Explore the Ossean Wastes",
                    "踏入奥赛安荒原",
                    1,
                ),
            ],
            reward_xp: 900,
            reward_gold: 1100,
        }),
        "q_act2_manticore" => Some(QuestState {
            id: "q_act2_manticore".into(),
            act: 2,
            is_side: false,
            title_en: "Hunt for the Manticore".into(),
            title_zh: "猎杀曼提柯尔".into(),
            objectives: vec![
                obj(
                    "visit_manticore",
                    "Enter the Manticore's Lair",
                    "进入曼提柯尔巢穴",
                    1,
                ),
                obj(
                    "defeat_manticore",
                    "Slay the Manticore",
                    "击败沙漠巨兽曼提柯尔",
                    1,
                ),
            ],
            reward_xp: 1450,
            reward_gold: 1650,
        }),
        "q_act2_djinni" => Some(QuestState {
            id: "q_act2_djinni".into(),
            act: 2,
            is_side: false,
            title_en: "Trials of the Djinni".into(),
            title_zh: "灯神试炼".into(),
            objectives: vec![
                obj(
                    "visit_salt_barrens",
                    "Cross the Salt Barrens",
                    "穿越盐碱荒地",
                    1,
                ),
                obj(
                    "visit_luminous",
                    "Enter the Luminous Arena",
                    "进入光明竞技场",
                    1,
                ),
                obj(
                    "defeat_djinni",
                    "Overcome the Mana Guardian",
                    "击败魔力守护者",
                    1,
                ),
            ],
            reward_xp: 2100,
            reward_gold: 2300,
        }),
        "q_act2_artificer" => Some(QuestState {
            id: "q_act2_artificer".into(),
            act: 2,
            is_side: false,
            title_en: "The Artificer's Vault".into(),
            title_zh: "灵魂密室的工匠".into(),
            objectives: vec![
                obj(
                    "visit_vault_souls",
                    "Enter the Vault of Souls",
                    "深入灵魂密室",
                    1,
                ),
                obj(
                    "defeat_artificer",
                    "Defeat the Siege Artificer",
                    "击败攻城工匠",
                    1,
                ),
            ],
            reward_xp: 2800,
            reward_gold: 3100,
        }),
        // ── Act 3: Grunnheim / Imperial Camp ────────────────────────────────
        "q_act3_arrival" => Some(QuestState {
            id: "q_act3_arrival".into(),
            act: 3,
            is_side: false,
            title_en: "The Imperial Camp".into(),
            title_zh: "帝国营地集结".into(),
            objectives: vec![
                obj(
                    "visit_act3_town",
                    "Reach the Imperial Camp",
                    "抵达第三幕帝国营地",
                    1,
                ),
                obj(
                    "visit_blightbogs",
                    "Venture into the Blightbogs",
                    "探索疫病沼泽",
                    1,
                ),
            ],
            reward_xp: 3200,
            reward_gold: 3600,
        }),
        "q_act3_blightbogs" => Some(QuestState {
            id: "q_act3_blightbogs".into(),
            act: 3,
            is_side: false,
            title_en: "Power Source of the Scrapworks".into(),
            title_zh: "废料工坊的能源核心".into(),
            objectives: vec![
                obj(
                    "slay_foes",
                    "Purge Grunnheim hostiles",
                    "清除格伦海姆魔物",
                    5,
                ),
                obj(
                    "visit_scrapworks",
                    "Clear the Scrapworks",
                    "攻入废料工坊",
                    1,
                ),
            ],
            reward_xp: 4100,
            reward_gold: 4400,
        }),
        "q_act3_warforge" => Some(QuestState {
            id: "q_act3_warforge".into(),
            act: 3,
            is_side: false,
            title_en: "Sundered Battlefield & Warforge".into(),
            title_zh: "破碎战场与战争熔炉".into(),
            objectives: vec![
                obj(
                    "visit_battlefield",
                    "Cross the Sundered Battlefield",
                    "穿越破碎战场",
                    1,
                ),
                obj("visit_warforge", "Storm the Warforge", "突袭战争熔炉", 1),
                obj(
                    "defeat_warforge",
                    "Destroy the Ember Colossus",
                    "摧毁灰烬巨像",
                    1,
                ),
            ],
            reward_xp: 5200,
            reward_gold: 5600,
        }),
        "q_act3_alchemist" => Some(QuestState {
            id: "q_act3_alchemist".into(),
            act: 3,
            is_side: false,
            title_en: "Confront the Dark Alchemist".into(),
            title_zh: "追击黑暗炼金术士".into(),
            objectives: vec![
                obj(
                    "visit_alchemist",
                    "Enter the Alchemist's Sanctum",
                    "进入炼金术士密室",
                    1,
                ),
                obj(
                    "defeat_alchemist",
                    "Defeat the Dark Alchemist",
                    "击败黑暗炼金术士",
                    1,
                ),
            ],
            reward_xp: 6600,
            reward_gold: 7200,
        }),
        // ── Act 4: The Clockwork Core / Netherlord Finale ───────────────────
        "q_act4_arrival" => Some(QuestState {
            id: "q_act4_arrival".into(),
            act: 4,
            is_side: false,
            title_en: "Descent from the Minehead".into(),
            title_zh: "矿井营地出征".into(),
            objectives: vec![
                obj(
                    "visit_act4_town",
                    "Rally at the Minehead",
                    "抵达第四幕矿井营地",
                    1,
                ),
                obj(
                    "visit_clockwork",
                    "Enter the Clockwork Core",
                    "深入发条核心",
                    1,
                ),
            ],
            reward_xp: 7400,
            reward_gold: 8000,
        }),
        "q_act4_core" => Some(QuestState {
            id: "q_act4_core".into(),
            act: 4,
            is_side: false,
            title_en: "Heart of the Clockwork".into(),
            title_zh: "肃清发条核心".into(),
            objectives: vec![
                obj("slay_foes", "Shatter Core guardians", "击败发条核心守卫", 6),
                obj(
                    "visit_final_boss",
                    "Enter the Heart of the Core",
                    "迈入核心之心终局殿堂",
                    1,
                ),
            ],
            reward_xp: 8800,
            reward_gold: 9500,
        }),
        "q_act4_netherlord" => Some(QuestState {
            id: "q_act4_netherlord".into(),
            act: 4,
            is_side: false,
            title_en: "The Netherlord".into(),
            title_zh: "终结冥王".into(),
            objectives: vec![obj(
                "defeat_netherlord",
                "Defeat the Netherlord to unlock Mapworks & NG+",
                "击败冥王奥达克，解锁地图工坊与二周目",
                1,
            )],
            reward_xp: 12000,
            reward_gold: 15000,
        }),
        // ── Town Bounty & Sidequests ────────────────────────────────────────
        "q_bounty_sturmbeorn" => Some(QuestState {
            id: "q_bounty_sturmbeorn".into(),
            act: 1,
            is_side: true,
            title_en: "Bounty: Sturmbeorn Raiders".into(),
            title_zh: "悬赏：风暴熊人劫掠者".into(),
            objectives: vec![obj(
                "slay_foes",
                "Slay 8 hostile raiders",
                "讨伐 8 名荒野魔物",
                8,
            )],
            reward_xp: 380,
            reward_gold: 500,
        }),
        "q_bounty_crypt" => Some(QuestState {
            id: "q_bounty_crypt".into(),
            act: 1,
            is_side: true,
            title_en: "Sidequest: Defiled Crypt".into(),
            title_zh: "支线：清剿亵渎墓穴".into(),
            objectives: vec![
                obj(
                    "visit_crypt",
                    "Descend into the Defiled Crypt",
                    "深入亵渎墓穴",
                    1,
                ),
                obj("slay_foes", "Purge 6 undead", "净化 6 名亡灵", 6),
            ],
            reward_xp: 520,
            reward_gold: 680,
        }),
        "q_bounty_desert" => Some(QuestState {
            id: "q_bounty_desert".into(),
            act: 2,
            is_side: true,
            title_en: "Bounty: Sands of Zeryphesh".into(),
            title_zh: "悬赏：肃清沙漠魔物".into(),
            objectives: vec![obj(
                "slay_foes",
                "Slay 10 desert beasts",
                "清除 10 名沙漠魔物",
                10,
            )],
            reward_xp: 1600,
            reward_gold: 2100,
        }),
        "q_bounty_bogs" => Some(QuestState {
            id: "q_bounty_bogs".into(),
            act: 3,
            is_side: true,
            title_en: "Bounty: Grunnheim Purge".into(),
            title_zh: "悬赏：格伦海姆清剿".into(),
            objectives: vec![obj(
                "slay_foes",
                "Slay 12 corrupted foes",
                "消灭 12 名腐化魔物",
                12,
            )],
            reward_xp: 3600,
            reward_gold: 4800,
        }),
        // ── Act 1 Curated Classic Sidequests ────────────────────────────────
        "q_side_robot_parts" => Some(QuestState {
            id: "q_side_robot_parts".into(),
            act: 1,
            is_side: true,
            title_en: "Robot Parts".into(),
            title_zh: "支线：失落的机械部件".into(),
            objectives: vec![
                obj(
                    "open_chest",
                    "Recover ancient Trill-Bot parts from chests",
                    "从宝箱搜寻古老机械部件",
                    3,
                ),
                obj(
                    "slay_foes",
                    "Clear guarding automatons & raiders",
                    "清除守卫遗迹的魔物",
                    8,
                ),
            ],
            reward_xp: 1200,
            reward_gold: 1600,
        }),
        "q_side_three_sisters" => Some(QuestState {
            id: "q_side_three_sisters".into(),
            act: 1,
            is_side: true,
            title_en: "The Three Sisters".into(),
            title_zh: "支线：三姐妹的试炼".into(),
            objectives: vec![
                obj(
                    "visit_frosted",
                    "Venture into the Frosted Hills",
                    "踏入霜冻山丘",
                    1,
                ),
                obj(
                    "slay_foes",
                    "Defeat the sisters' coven",
                    "击败三姐妹爪牙",
                    6,
                ),
            ],
            reward_xp: 680,
            reward_gold: 850,
        }),
        "q_side_bone_gallery" => Some(QuestState {
            id: "q_side_bone_gallery".into(),
            act: 1,
            is_side: true,
            title_en: "The Bone Gallery".into(),
            title_zh: "支线：白骨长廊讨伐".into(),
            objectives: vec![obj(
                "slay_foes",
                "Shatter 10 skeletal foes",
                "击碎 10 名骷髅魔物",
                10,
            )],
            reward_xp: 560,
            reward_gold: 720,
        }),
        "q_side_slavers_camp" => Some(QuestState {
            id: "q_side_slavers_camp".into(),
            act: 1,
            is_side: true,
            title_en: "Slaver's Stockade".into(),
            title_zh: "支线：解放奴隶营地".into(),
            objectives: vec![
                obj(
                    "slay_foes",
                    "Defeat the Sturmbeorn slavers",
                    "击溃风暴熊人奴隶贩",
                    7,
                ),
                obj(
                    "open_chest",
                    "Plunder stockade supply chests",
                    "开启营地补给宝箱",
                    1,
                ),
            ],
            reward_xp: 620,
            reward_gold: 780,
        }),
        "q_side_widows_veil" => Some(QuestState {
            id: "q_side_widows_veil".into(),
            act: 1,
            is_side: true,
            title_en: "The Widow's Veil".into(),
            title_zh: "支线：寡妇面纱洞窟".into(),
            objectives: vec![obj(
                "slay_foes",
                "Exterminate cavern arachnids",
                "清剿洞窟蛛群",
                8,
            )],
            reward_xp: 740,
            reward_gold: 900,
        }),
        "q_side_phase_act1" => Some(QuestState {
            id: "q_side_phase_act1".into(),
            act: 1,
            is_side: true,
            title_en: "Phase Beast Challenge: Vilderan".into(),
            title_zh: "支线：相位兽试炼·维尔德兰".into(),
            objectives: vec![
                obj(
                    "visit_phase_beast",
                    "Enter a Phase Beast Portal",
                    "进入相位兽裂隙秘境",
                    1,
                ),
                obj(
                    "slay_foes",
                    "Conquer Phase Fiends",
                    "击败秘境中的相位魔物",
                    5,
                ),
            ],
            reward_xp: 850,
            reward_gold: 1100,
        }),
        // ── Act 2 Curated Classic Sidequests ────────────────────────────────
        "q_side_warbeast_armory" => Some(QuestState {
            id: "q_side_warbeast_armory".into(),
            act: 2,
            is_side: true,
            title_en: "Warbeast Armory".into(),
            title_zh: "支线：战兽军械库".into(),
            objectives: vec![
                obj("slay_foes", "Crush Zeraphi raiders", "击溃沙漠战兽守卫", 10),
                obj("open_chest", "Claim armory caches", "开启军械库秘宝", 2),
            ],
            reward_xp: 1850,
            reward_gold: 2400,
        }),
        "q_side_brood_hive" => Some(QuestState {
            id: "q_side_brood_hive".into(),
            act: 2,
            is_side: true,
            title_en: "The Brood Hive".into(),
            title_zh: "支线：虫巢清剿".into(),
            objectives: vec![obj(
                "slay_foes",
                "Purge 12 hive swarmers",
                "消灭 12 只沙漠虫群",
                12,
            )],
            reward_xp: 1750,
            reward_gold: 2200,
        }),
        "q_side_tower_moon" => Some(QuestState {
            id: "q_side_tower_moon".into(),
            act: 2,
            is_side: true,
            title_en: "Tower of the Moon".into(),
            title_zh: "支线：月之高塔".into(),
            objectives: vec![
                obj(
                    "visit_ossean",
                    "Explore Ossean ruins",
                    "探索奥赛安荒原遗迹",
                    1,
                ),
                obj("slay_foes", "Slay lunar cultists", "清除月塔邪教徒", 8),
            ],
            reward_xp: 1900,
            reward_gold: 2500,
        }),
        "q_side_shadowy_crevasse" => Some(QuestState {
            id: "q_side_shadowy_crevasse".into(),
            act: 2,
            is_side: true,
            title_en: "Shadowy Crevasse".into(),
            title_zh: "支线：暗影裂谷".into(),
            objectives: vec![obj(
                "slay_foes",
                "Banish 9 shadow stalkers",
                "驱逐 9 名裂谷暗影魔物",
                9,
            )],
            reward_xp: 2050,
            reward_gold: 2600,
        }),
        "q_side_sunken_effigy" => Some(QuestState {
            id: "q_side_sunken_effigy".into(),
            act: 2,
            is_side: true,
            title_en: "The Sunken Effigy".into(),
            title_zh: "支线：沉没神像".into(),
            objectives: vec![
                obj(
                    "visit_salt_barrens",
                    "Search the Salt Barrens",
                    "搜寻盐碱荒地",
                    1,
                ),
                obj("slay_foes", "Defeat effigy guardians", "击败神像守卫", 10),
            ],
            reward_xp: 2250,
            reward_gold: 2800,
        }),
        "q_side_djinn_lantern" => Some(QuestState {
            id: "q_side_djinn_lantern".into(),
            act: 2,
            is_side: true,
            title_en: "The Djinn's Tasks".into(),
            title_zh: "支线：灯神奇遇".into(),
            objectives: vec![
                obj(
                    "visit_luminous",
                    "Enter the Luminous Arena",
                    "进入光明竞技场",
                    1,
                ),
                obj(
                    "slay_foes",
                    "Vanquish arcane constructs",
                    "击败奥术构装体",
                    8,
                ),
            ],
            reward_xp: 2500,
            reward_gold: 3200,
        }),
        "q_side_phase_act2" => Some(QuestState {
            id: "q_side_phase_act2".into(),
            act: 2,
            is_side: true,
            title_en: "Phase Beast Challenge: Mana Wastes".into(),
            title_zh: "支线：相位兽试炼·法力荒原".into(),
            objectives: vec![
                obj(
                    "visit_phase_beast",
                    "Enter a Phase Beast Portal",
                    "踏入沙漠相位裂隙",
                    1,
                ),
                obj(
                    "slay_foes",
                    "Defeat 6 desert Phase Fiends",
                    "击败 6 名相位魔物",
                    6,
                ),
            ],
            reward_xp: 2400,
            reward_gold: 3100,
        }),
        // ── Act 3 Curated Classic Sidequests ────────────────────────────────
        "q_side_boat_ghost" => Some(QuestState {
            id: "q_side_boat_ghost".into(),
            act: 3,
            is_side: true,
            title_en: "The Ghost Captain".into(),
            title_zh: "支线：幽灵船长的遗愿".into(),
            objectives: vec![
                obj(
                    "visit_blightbogs",
                    "Search the haunted Blightbogs",
                    "探索迷雾疫病沼泽",
                    1,
                ),
                obj(
                    "slay_foes",
                    "Put 10 spectral raiders to rest",
                    "超度 10 名幽灵劫掠者",
                    10,
                ),
            ],
            reward_xp: 3800,
            reward_gold: 5000,
        }),
        "q_side_rotting_crypt" => Some(QuestState {
            id: "q_side_rotting_crypt".into(),
            act: 3,
            is_side: true,
            title_en: "Rotting Crypt Purge".into(),
            title_zh: "支线：腐朽地穴净化".into(),
            objectives: vec![obj(
                "slay_foes",
                "Cleanse 12 crypt horrors",
                "净化 12 名腐朽地穴魔物",
                12,
            )],
            reward_xp: 4100,
            reward_gold: 5400,
        }),
        "q_side_vampiric_hollow" => Some(QuestState {
            id: "q_side_vampiric_hollow".into(),
            act: 3,
            is_side: true,
            title_en: "Vampiric Hollow".into(),
            title_zh: "支线：血族巢穴".into(),
            objectives: vec![obj(
                "slay_foes",
                "Slay 10 blood cultists",
                "猎杀 10 名血族邪徒",
                10,
            )],
            reward_xp: 4300,
            reward_gold: 5600,
        }),
        "q_side_forgotten_halls" => Some(QuestState {
            id: "q_side_forgotten_halls".into(),
            act: 3,
            is_side: true,
            title_en: "The Forgotten Halls".into(),
            title_zh: "支线：遗忘大厅".into(),
            objectives: vec![
                obj(
                    "open_chest",
                    "Recover imperial relics from chests",
                    "搜寻帝国遗物宝箱",
                    2,
                ),
                obj("slay_foes", "Defeat hall sentinels", "击败大厅守卫", 9),
            ],
            reward_xp: 4600,
            reward_gold: 6000,
        }),
        "q_side_abandoned_sawmill" => Some(QuestState {
            id: "q_side_abandoned_sawmill".into(),
            act: 3,
            is_side: true,
            title_en: "The Abandoned Sawmill".into(),
            title_zh: "支线：废弃锯木厂".into(),
            objectives: vec![obj(
                "slay_foes",
                "Clear 10 sawmill marauders",
                "清理 10 名锯木厂恶匪",
                10,
            )],
            reward_xp: 4400,
            reward_gold: 5700,
        }),
        "q_side_blight_cove" => Some(QuestState {
            id: "q_side_blight_cove".into(),
            act: 3,
            is_side: true,
            title_en: "Blighted Cove".into(),
            title_zh: "支线：疫病海湾".into(),
            objectives: vec![obj(
                "slay_foes",
                "Destroy 12 blight creatures",
                "消灭 12 只疫病怪兽",
                12,
            )],
            reward_xp: 4800,
            reward_gold: 6200,
        }),
        "q_side_phase_act3" => Some(QuestState {
            id: "q_side_phase_act3".into(),
            act: 3,
            is_side: true,
            title_en: "Phase Beast Challenge: Grunnheim".into(),
            title_zh: "支线：相位兽试炼·格伦海姆".into(),
            objectives: vec![
                obj(
                    "visit_phase_beast",
                    "Enter a Grunnheim Phase Portal",
                    "进入格伦海姆相位裂隙",
                    1,
                ),
                obj(
                    "slay_foes",
                    "Conquer 8 Phase Fiends",
                    "击败 8 名相位魔物",
                    8,
                ),
            ],
            reward_xp: 5200,
            reward_gold: 6800,
        }),
        // ── Act 4 & Endgame Curated Sidequests ──────────────────────────────
        "q_side_clockwork_gears" => Some(QuestState {
            id: "q_side_clockwork_gears".into(),
            act: 4,
            is_side: true,
            title_en: "Broken Gears of the Core".into(),
            title_zh: "支线：核心失落的齿轮".into(),
            objectives: vec![
                obj(
                    "visit_clockwork",
                    "Delve into the Clockwork Core",
                    "深入发条核心",
                    1,
                ),
                obj(
                    "slay_foes",
                    "Dismantle 12 Core automatons",
                    "拆解 12 台发条守卫",
                    12,
                ),
            ],
            reward_xp: 7500,
            reward_gold: 9200,
        }),
        "q_side_nether_rifts" => Some(QuestState {
            id: "q_side_nether_rifts".into(),
            act: 4,
            is_side: true,
            title_en: "Seal the Nether Rifts".into(),
            title_zh: "支线：封印虚空裂隙".into(),
            objectives: vec![obj(
                "slay_foes",
                "Banish 15 Netherim forces",
                "放逐 15 名虚空军团",
                15,
            )],
            reward_xp: 8200,
            reward_gold: 10500,
        }),
        "q_side_ember_titans" => Some(QuestState {
            id: "q_side_ember_titans".into(),
            act: 4,
            is_side: true,
            title_en: "Ember Titan Hunt".into(),
            title_zh: "支线：灰烬泰坦猎手".into(),
            objectives: vec![obj(
                "slay_foes",
                "Topple 10 heavy guardians",
                "击倒 10 名重装守卫",
                10,
            )],
            reward_xp: 8600,
            reward_gold: 11200,
        }),
        "q_side_tarroch_tomb" => Some(QuestState {
            id: "q_side_tarroch_tomb".into(),
            act: 4,
            is_side: true,
            title_en: "Tarroch's Tomb Challenge".into(),
            title_zh: "终局支线：塔罗克之墓试炼".into(),
            objectives: vec![
                obj("visit_tarroch", "Enter Tarroch's Tomb", "踏入塔罗克之墓", 1),
                obj(
                    "slay_foes",
                    "Vanquish 10 tomb horrors",
                    "消灭 10 名古墓强敌",
                    10,
                ),
            ],
            reward_xp: 12000,
            reward_gold: 16000,
        }),
        "q_side_mapworks_delver" => Some(QuestState {
            id: "q_side_mapworks_delver".into(),
            act: 4,
            is_side: true,
            title_en: "Mapworks Delver".into(),
            title_zh: "终局支线：地图工坊探索者".into(),
            objectives: vec![obj(
                "slay_foes",
                "Slay 20 monsters in any zone",
                "击杀 20 名怪物磨砺技艺",
                20,
            )],
            reward_xp: 10500,
            reward_gold: 14000,
        }),
        "q_side_champion_hunter" => Some(QuestState {
            id: "q_side_champion_hunter".into(),
            act: 4,
            is_side: true,
            title_en: "Champion Hunter Contract".into(),
            title_zh: "终局支线：精英猎手契约".into(),
            objectives: vec![obj(
                "slay_champion",
                "Defeat 3 Champion elites",
                "击败 3 名精英头目",
                3,
            )],
            reward_xp: 9800,
            reward_gold: 13500,
        }),
        _ => None,
    }
}

#[derive(Clone, Debug, Default)]
pub struct QuestLog {
    pub active: Vec<QuestState>,
    pub completed: Vec<String>,
    pub seen_tutorials: Vec<String>,
    pub pending_tutorial: Option<TutorialTip>,
    pub objective_marker: Option<Vec3>,
    /// Optional real TL2 `.DAT` story dialog lines hydrated by quest id (`q_echo_pass`, etc.).
    pub dat_dialogs: HashMap<String, String>,
    /// Optional real TL2 `.DAT` title/reward overrides keyed by quest id.
    pub dat_titles: HashMap<String, (String, u32, u32)>,
    /// Dynamic sidequests hydrated from the 184 `MEDIA/QUESTS/*.DAT` files (playable alongside the 30 curated quests).
    pub dat_sidequests: Vec<QuestState>,
}

impl QuestLog {
    pub fn hydrate_from_dat(&mut self, qid: &str, title: &str, dialog: &str, xp: u32, gold: u32) {
        if !title.is_empty() {
            self.dat_titles
                .insert(qid.to_string(), (title.to_string(), xp, gold));
            for q in &mut self.active {
                if q.id == qid {
                    q.title_en = title.to_string();
                    q.reward_xp = xp.max(q.reward_xp);
                    q.reward_gold = gold.max(q.reward_gold);
                }
            }
        }
        if !dialog.is_empty() {
            self.dat_dialogs.insert(qid.to_string(), dialog.to_string());
        }
    }

    fn apply_dat_override(&self, q: &mut QuestState) {
        if let Some((t, xp, gold)) = self.dat_titles.get(&q.id) {
            q.title_en = t.clone();
            q.reward_xp = (*xp).max(q.reward_xp);
            q.reward_gold = (*gold).max(q.reward_gold);
        }
    }

    pub fn ensure_starter_quest(&mut self) {
        if self.active.is_empty() && self.completed.is_empty() {
            if let Some(mut q) = make_quest("q_echo_pass") {
                self.apply_dat_override(&mut q);
                self.active.push(q);
            }
        }
    }

    /// Register additional playable sidequests parsed from `MEDIA/QUESTS/*.DAT` (184 quests).
    pub fn register_dat_sidequest(
        &mut self,
        dat_id: &str,
        title: &str,
        act: u8,
        xp: u32,
        gold: u32,
        objective_hint: &str,
    ) {
        let qid = format!("dat_{dat_id}");
        if title.trim().is_empty()
            || self.dat_sidequests.iter().any(|q| q.id == qid)
            || make_quest(dat_id).is_some()
        {
            return;
        }
        let hint = if objective_hint.trim().is_empty() {
            format!("Complete objective: {title}")
        } else {
            objective_hint.trim().to_string()
        };
        let target = 5 + (act.clamp(1, 4) as u32) * 2;
        self.dat_sidequests.push(QuestState {
            id: qid,
            act: act.clamp(1, 4),
            is_side: true,
            title_en: title.trim().to_string(),
            title_zh: format!("任务：{}", title.trim()),
            objectives: vec![obj("slay_foes", &hint, &hint, target)],
            reward_xp: xp.max(180 * act.clamp(1, 4) as u32),
            reward_gold: gold.max(220 * act.clamp(1, 4) as u32),
        });
    }

    /// Build a [`QuestState`] from either the built-in catalog or hydrated `DATA.PAK` sidequests.
    pub fn lookup_quest(&self, qid: &str) -> Option<QuestState> {
        if let Some(mut q) = make_quest(qid) {
            self.apply_dat_override(&mut q);
            return Some(q);
        }
        self.dat_sidequests.iter().find(|q| q.id == qid).cloned()
    }

    /// List all sidequests (curated 30 + DAT-hydrated) available to accept for `act` (or all if `act == 0`).
    pub fn available_sidequests(&self, act: u8) -> Vec<QuestState> {
        let mut out = Vec::new();
        for &qid in BOUNTY_QUESTS {
            if self.active.iter().any(|q| q.id == qid) || self.completed.iter().any(|c| c == qid) {
                continue;
            }
            if let Some(q) = self.lookup_quest(qid) {
                if act == 0 || q.act == act {
                    out.push(q);
                }
            }
        }
        for q in &self.dat_sidequests {
            if self.active.iter().any(|a| a.id == q.id) || self.completed.iter().any(|c| c == &q.id)
            {
                continue;
            }
            if act == 0 || q.act == act {
                out.push(q.clone());
            }
        }
        out
    }

    /// Accept a town bounty / sidequest if not already active or completed.
    pub fn accept_sidequest(&mut self, qid: &str) -> bool {
        if self.active.iter().any(|q| q.id == qid) || self.completed.iter().any(|c| c == qid) {
            return false;
        }
        if let Some(q) = self.lookup_quest(qid) {
            self.active.push(q);
            true
        } else {
            false
        }
    }

    pub fn campaign_complete(&self) -> bool {
        self.completed.iter().any(|c| c == "q_act4_netherlord")
    }

    pub fn current_act(&self) -> u8 {
        if let Some(main_q) = self.active.iter().find(|q| !q.is_side) {
            return main_q.act.clamp(1, 4);
        }
        if self.campaign_complete() {
            4
        } else {
            1
        }
    }

    /// Reset campaign quests when entering a New Game+ cycle (preserving seen tutorials).
    pub fn reset_for_ng_plus(&mut self) {
        self.active.clear();
        self.completed.clear();
        self.ensure_starter_quest();
    }

    pub fn trigger_tutorial(&mut self, tip: TutorialTip) {
        if self.pending_tutorial.is_some() || self.seen_tutorials.iter().any(|s| s == tip.id) {
            return;
        }
        self.seen_tutorials.push(tip.id.to_string());
        self.pending_tutorial = Some(tip);
    }

    pub fn dismiss_tutorial(&mut self) -> bool {
        self.pending_tutorial.take().is_some()
    }

    /// Advance matching objectives and return newly completed `(quest_id, title_en, title_zh, xp, gold)`.
    pub fn record_progress(
        &mut self,
        objective_id: &str,
        delta: u32,
    ) -> Vec<(String, String, String, u32, u32)> {
        let mut finished = Vec::new();
        for q in &mut self.active {
            for obj in &mut q.objectives {
                if obj.id == objective_id && obj.current < obj.target {
                    obj.current = (obj.current + delta).min(obj.target);
                }
            }
        }
        let mut i = 0;
        while i < self.active.len() {
            if self.active[i].is_complete() {
                let q = self.active.remove(i);
                let next_id = CAMPAIGN_CHAIN
                    .iter()
                    .position(|&cid| cid == q.id.as_str())
                    .and_then(|pos| CAMPAIGN_CHAIN.get(pos + 1).copied());
                self.completed.push(q.id.clone());
                finished.push((q.id, q.title_en, q.title_zh, q.reward_xp, q.reward_gold));
                if let Some(nid) = next_id {
                    if !self.completed.iter().any(|c| c == nid)
                        && !self.active.iter().any(|a| a.id == nid)
                    {
                        if let Some(mut nq) = make_quest(nid) {
                            self.apply_dat_override(&mut nq);
                            self.active.push(nq);
                        }
                    }
                }
            } else {
                i += 1;
            }
        }
        finished
    }

    pub fn serialize_active(&self) -> Vec<String> {
        self.active
            .iter()
            .map(QuestState::serialize_compact)
            .collect()
    }

    pub fn restore_active(&mut self, entries: &[String]) {
        self.active.clear();
        for raw in entries {
            let Some((qid, rest)) = raw.rsplit_once(':') else {
                continue;
            };
            let Some(mut q) = self.lookup_quest(qid) else {
                continue;
            };
            for pair in rest.split(',') {
                if let Some((oid, val)) = pair.split_once('=') {
                    if let Ok(n) = val.parse::<u32>() {
                        if let Some(obj) = q.objectives.iter_mut().find(|o| o.id == oid) {
                            obj.current = n.min(obj.target);
                        }
                    }
                }
            }
            if !q.is_complete() {
                self.active.push(q);
            }
        }
    }

    /// Reconcile restored progress with the full Act 1 -> Act 4 campaign chain.
    /// Legacy saves that completed `q_wellspring_temple` (with empty `active`) automatically
    /// advance to `q_act2_arrival` instead of stalling without a campaign quest.
    pub fn reconcile_campaign(&mut self) {
        let has_active_campaign = self
            .active
            .iter()
            .any(|q| CAMPAIGN_CHAIN.contains(&q.id.as_str()));
        if has_active_campaign || self.campaign_complete() {
            return;
        }
        if let Some(next_id) = CAMPAIGN_CHAIN
            .iter()
            .copied()
            .find(|qid| !self.completed.iter().any(|c| c == qid))
        {
            if let Some(q) = make_quest(next_id) {
                self.active.push(q);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_quest_progresses_and_chains() {
        let mut log = QuestLog::default();
        log.ensure_starter_quest();
        assert_eq!(log.active.len(), 1);
        assert!(log.record_progress("talk_guard", 1).is_empty());
        assert!(log.record_progress("slay_foes", 3).is_empty());
        let done = log.record_progress("enter_town", 1);
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].0, "q_echo_pass");
        assert!(log.completed.contains(&"q_echo_pass".to_string()));
        assert_eq!(log.active.len(), 1);
        assert_eq!(log.active[0].id, "q_grand_regent");

        let ser = log.serialize_active();
        let mut log2 = QuestLog::default();
        log2.restore_active(&ser);
        assert_eq!(log2.active.len(), 1);
        assert_eq!(log2.active[0].id, "q_grand_regent");
        assert!(log2.record_progress("talk_regent", 1).is_empty());
        assert_eq!(
            log2.record_progress("visit_pass2", 1)[0].0,
            "q_grand_regent"
        );
        assert_eq!(log2.active[0].id, "q_temple_steppes");
        assert!(log2.record_progress("slay_foes", 3).is_empty());
        assert_eq!(
            log2.record_progress("visit_pass3", 1)[0].0,
            "q_temple_steppes"
        );
        assert_eq!(log2.active[0].id, "q_defeat_boss");
        assert_eq!(log2.record_progress("defeat_boss", 1)[0].0, "q_defeat_boss");
        assert_eq!(log2.active.len(), 1);
        assert_eq!(log2.active[0].id, "q_wellspring_temple");
        assert!(log2.record_progress("visit_wellspring", 1).is_empty());
        assert_eq!(
            log2.record_progress("defeat_guardian", 1)[0].0,
            "q_wellspring_temple"
        );
        // Completing Act 1 seamlessly advances into Act 2 → Act 4 campaign chain.
        assert_eq!(log2.active.len(), 1);
        assert_eq!(log2.active[0].id, "q_act2_arrival");
        assert_eq!(log2.current_act(), 2);

        // Drive the remaining Act 2 → Act 4 chain to completion.
        let rest_objs = [
            ("visit_act2_town", 1),
            ("visit_ossean", 1),
            ("visit_manticore", 1),
            ("defeat_manticore", 1),
            ("visit_salt_barrens", 1),
            ("visit_luminous", 1),
            ("defeat_djinni", 1),
            ("visit_vault_souls", 1),
            ("defeat_artificer", 1),
            ("visit_act3_town", 1),
            ("visit_blightbogs", 1),
            ("slay_foes", 5),
            ("visit_scrapworks", 1),
            ("visit_battlefield", 1),
            ("visit_warforge", 1),
            ("defeat_warforge", 1),
            ("visit_alchemist", 1),
            ("defeat_alchemist", 1),
            ("visit_act4_town", 1),
            ("visit_clockwork", 1),
            ("slay_foes", 6),
            ("visit_final_boss", 1),
            ("defeat_netherlord", 1),
        ];
        for (oid, cnt) in rest_objs {
            log2.record_progress(oid, cnt);
        }
        assert!(log2.campaign_complete());
        assert!(log2.active.is_empty());
        assert!(log2.accept_sidequest("q_bounty_sturmbeorn"));
        assert!(!log2.accept_sidequest("q_bounty_sturmbeorn"));
        log2.reset_for_ng_plus();
        assert!(!log2.campaign_complete());
        assert_eq!(log2.active[0].id, "q_echo_pass");
    }

    #[test]
    fn legacy_completed_act1_save_reconciles_into_act2() {
        let mut log = QuestLog {
            completed: vec![
                "q_echo_pass".into(),
                "q_grand_regent".into(),
                "q_temple_steppes".into(),
                "q_defeat_boss".into(),
                "q_wellspring_temple".into(),
            ],
            ..Default::default()
        };
        log.restore_active(&[]);
        log.reconcile_campaign();
        assert_eq!(log.active.len(), 1);
        assert_eq!(log.active[0].id, "q_act2_arrival");
        assert_eq!(log.current_act(), 2);

        // Fully completed campaign does not spuriously re-add quests.
        log.completed = CAMPAIGN_CHAIN.iter().map(|s| (*s).to_string()).collect();
        log.active.clear();
        log.reconcile_campaign();
        assert!(log.active.is_empty());
    }

    #[test]
    fn sidequest_catalog_has_30_plus_quests_and_dat_hydration_roundtrips() {
        assert!(BOUNTY_QUESTS.len() >= 30);
        let mut log = QuestLog::default();
        for &qid in BOUNTY_QUESTS {
            assert!(
                make_quest(qid).is_some(),
                "curated sidequest '{qid}' must exist in make_quest"
            );
        }
        assert!(log.available_sidequests(1).len() >= 8);
        assert!(log.available_sidequests(2).len() >= 8);
        assert!(log.available_sidequests(3).len() >= 8);
        assert!(log.available_sidequests(4).len() >= 6);

        log.register_dat_sidequest(
            "a1_ghost_mine",
            "The Haunted Shaft",
            1,
            420,
            510,
            "Clear mine",
        );
        assert!(log.accept_sidequest("dat_a1_ghost_mine"));
        let ser = log.serialize_active();
        assert!(ser.iter().any(|s| s.starts_with("dat_a1_ghost_mine:")));
        log.active.clear();
        log.restore_active(&ser);
        assert_eq!(log.active.len(), 1);
        assert_eq!(log.active[0].id, "dat_a1_ghost_mine");
    }
}
