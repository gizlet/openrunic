//! Asset & scene loader bridging `openrunic-formats` / `openrunic-pack` into `openrunic-world`.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use openrunic_formats::animation::AnimationEventTable;
use openrunic_formats::dat::{self, HashDict};
use openrunic_formats::layout::{LayoutObjectKind, LayoutScene};
use openrunic_formats::levelset::{LevelSet, RoomPieceCatalog};
use openrunic_formats::math::{Aabb, Mat4, Transform, Vec3};
use openrunic_formats::normalize_path;
use openrunic_formats::ogre_material::MaterialLibrary;
use openrunic_formats::ogre_mesh::{self, OgreMesh, OgreVertex};
use openrunic_formats::ogre_skeleton::{self, OgreSkeleton};
use openrunic_formats::particle::{self, ParticleEmitterDef};
use openrunic_formats::rpg_data::QuestDef;
use openrunic_formats::skills as skill_fmt;
use openrunic_formats::units::UnitTemplate;
use openrunic_formats::vfs::Vfs;
use openrunic_pack::PackedDataset;
use openrunic_world::entity::{
    wardrobe_slot, BoneAttachment, Entity, EntityKind, Faction, ModularPart, WeaponAnimStyle,
};
use openrunic_world::logic::{LogicGroup, LogicOp, LogicWire, TriggerBox};
use openrunic_world::particles::{ParticleEmitter, ParticleSystem};
use openrunic_world::scene::{EnvironmentState, Interactable, PointLight, SceneMaterial};
use openrunic_world::{
    EquipSlot, FogOfWar, GameWorld, MonsterTier, PlayerInventory, PlayerProfile,
};

use crate::cli::RunArgs;
use crate::scene_cache;

pub const MAINMENU_LAYOUT: &str =
    "media/layouts/mainmenus/1x1single_room_town/mainmenu_town.layout";
pub const OPENING_LAYOUT: &str = "media/layouts/act1_pass1/1x1single_room_a/pass1_lm_a.layout";
pub const TOWN_ACT1_LAYOUT: &str = "media/layouts/act1_town/1x1single_room_a/act1_town.layout";
pub const TOWN_ACT2_LAYOUT: &str = "media/layouts/act2_town/1x1single_room_a/act2_town_pb_a.layout";
pub const TOWN_ACT3_LAYOUT: &str = "media/layouts/act3_town/1x1single_room/act3_town_bb_a.layout";
pub const TOWN_ACT4_LAYOUT: &str = "media/layouts/act4_town/1x1single_room_a/act4_town_lm_a.layout";
pub const MAPWORKS_LAYOUT: &str = "media/layouts/clockwork/1x1single_room_boss/maproom.layout";

/// Phase Beast challenge rooms across Acts 1–3.
pub const PHASE_BEAST_LAYOUTS: &[&str] = &[
    "media/layouts/phase_beast_rooms/act1z1/phasebeast_a1z1_lm_a.layout",
    "media/layouts/phase_beast_rooms/a1z1_all_rules.template",
    "media/layouts/phase_beast_rooms/a2z1_all_rules.template",
    "media/layouts/phase_beast_rooms/a3z1_all_rules.template",
];

/// Mapworks endgame dungeon scroll templates `(en, zh, template, base_level)`.
pub const MAPWORKS_SCROLLS: &[(&str, &str, &str, u32)] = &[
    (
        "Map: Catacombs of Valor",
        "地图卷轴：英灵墓穴",
        "media/layouts/catacomb/maproom_catacombs_1_rules.template",
        52,
    ),
    (
        "Map: Desert Caves of Fate",
        "地图卷轴：命运沙漠洞窟",
        "media/layouts/act2_caves/desert_caves_rules.template",
        56,
    ),
    (
        "Map: Estherian Sanctum",
        "地图卷轴：埃斯特里亚圣殿",
        "media/layouts/esthshrine/rules.template",
        60,
    ),
    (
        "Map: Rotting Crypts",
        "地图卷轴：腐朽地穴",
        "media/layouts/catacomb/a3z2_rottingcrypt_rules.template",
        65,
    ),
    (
        "Map: Clockwork Abyss",
        "地图卷轴：发条深渊",
        "media/layouts/clockwork/clockwork_rules.template",
        72,
    ),
    (
        "Map: Tarroch's Tomb",
        "地图卷轴：塔罗克之墓",
        "media/layouts/act2_caves/1x1single_room_boss/tarrochs_tomb_jt.layout",
        80,
    ),
];

/// Build the authentic level & combat/reward modifiers for a purchased Mapworks scroll.
pub fn mapworks_modifier(scroll_idx: usize, ng_plus: u8) -> openrunic_world::ActiveMapModifier {
    let idx = scroll_idx.min(MAPWORKS_SCROLLS.len().saturating_sub(1));
    let (en, cn, _, base_lv) = MAPWORKS_SCROLLS[idx];
    let level = (base_lv + ng_plus as u32 * 25).min(150);
    let (hp, dmg, spd, xp, gold, mf, champs, sum_en, sum_zh) = match idx {
        0 => (
            1.0,
            1.25,
            1.0,
            1.0,
            1.0,
            40,
            false,
            "+40% Magic Find, +25% Monster DMG",
            "+40% 寻宝率，怪物伤害 +25%",
        ),
        1 => (
            1.30,
            1.0,
            1.0,
            1.0,
            1.50,
            0,
            false,
            "+50% Gold Find, +30% Monster HP",
            "+50% 掉金率，怪物生命 +30%",
        ),
        2 => (
            1.15,
            1.20,
            1.0,
            1.35,
            1.0,
            20,
            false,
            "+35% XP Gain, Elemental Fury (+20% DMG)",
            "+35% 经验值，元素狂暴（伤害 +20%）",
        ),
        3 => (
            1.25,
            1.15,
            1.0,
            1.15,
            1.0,
            60,
            true,
            "+60% Magic Find, Champion Packs",
            "+60% 寻宝率，精英怪群强化",
        ),
        4 => (
            1.20,
            1.15,
            1.25,
            1.45,
            1.45,
            30,
            false,
            "+45% XP & Gold, Faster Foes (+25% SPD)",
            "+45% 经验与金币，敌人移速 +25%",
        ),
        _ => (
            1.40,
            1.30,
            1.10,
            1.50,
            1.50,
            100,
            true,
            "Boss Gauntlet · +100% Unique Odds",
            "终极 Boss 试炼 · 暗金爆率翻倍",
        ),
    };
    openrunic_world::ActiveMapModifier {
        scroll_idx: idx as u8,
        ng_plus,
        title_en: en.into(),
        title_zh: cn.into(),
        level,
        enemy_hp_mult: hp,
        enemy_dmg_mult: dmg,
        enemy_spd_mult: spd,
        xp_mult: xp,
        gold_mult: gold,
        mf_bonus: mf,
        extra_champions: champs,
        summary_en: sum_en.into(),
        summary_zh: sum_zh.into(),
    }
}

/// Apply a purchased Mapworks scroll's level, combat modifiers & extra champions to a loaded world.
pub fn apply_mapworks_modifier(
    world: &mut GameWorld,
    profile: &PlayerProfile,
    map: openrunic_world::ActiveMapModifier,
) {
    let base_lv = zone_recommended_level(&world.scene.source_path, profile.ng_plus)
        .max(profile.level)
        .max(1);
    let base_hp_scale = 1.0 + (base_lv.saturating_sub(1) as f32) * 0.14;
    let base_dmg_scale = 1.0 + (base_lv.saturating_sub(1) as f32) * 0.10;
    let map_hp_scale = 1.0 + (map.level.saturating_sub(1) as f32) * 0.14;
    let map_dmg_scale = 1.0 + (map.level.saturating_sub(1) as f32) * 0.10;
    let lv_hp_ratio = (map_hp_scale / base_hp_scale).max(1.0);
    let lv_dmg_ratio = (map_dmg_scale / base_dmg_scale).max(1.0);

    let mut promoted = 0usize;
    for e in &mut world.entities {
        if e.kind != EntityKind::Monster || e.faction != Faction::Hostile {
            continue;
        }
        let mut hp_f = lv_hp_ratio * map.enemy_hp_mult;
        let mut dmg_f = lv_dmg_ratio * map.enemy_dmg_mult;
        if map.extra_champions && e.tier == MonsterTier::Normal && promoted < 2 {
            e.tier = MonsterTier::Champion;
            if !e.name.starts_with("Champion ") {
                e.name = format!("Champion {}", e.name);
            }
            if e.elite_affix.is_none() {
                e.elite_affix = Some(openrunic_world::EliteAffix::from_seed(
                    (e.id as u64).wrapping_mul(2654435761) ^ map.level as u64,
                ));
            }
            e.transform.scale *= 1.15;
            hp_f *= 1.55;
            dmg_f *= 1.25;
            promoted += 1;
        }
        e.max_hp = (e.max_hp * hp_f).max(10.0);
        e.hp = e.max_hp;
        e.damage = (e.damage * dmg_f).max(2.0);
        e.move_speed *= map.enemy_spd_mult;
    }
    world.scene.name = format!("{} (Lv.{})", map.title_en, map.level);
    world.active_map = Some(map);
}

pub fn mainmenu_layout_for_zone(zone: &str) -> &'static str {
    let lower = zone.to_ascii_lowercase();
    if lower.contains("act2") {
        "media/layouts/mainmenus/1x1single_room_town2/mainmenu_town2_pb.layout"
    } else if lower.contains("act3") {
        "media/layouts/mainmenus/1x1single_room_town3/mainmenu_town3.layout"
    } else if lower.contains("act4") {
        "media/layouts/mainmenus/1x1single_room_town4/mainmenu_town4_lm.layout"
    } else {
        MAINMENU_LAYOUT
    }
}

const PREFERRED_STARTER_LAYOUTS: &[&str] = &[
    "media/layouts/act1_town/1x1single_room_a/act1_town.layout",
    "media/layouts/act2_town/1x1single_room_a/act2_town_pb_a.layout",
    "media/layouts/act3_town/1x1single_room/act3_town_bb_a.layout",
    "media/layouts/act4_town/1x1single_room_a/act4_town_lm_a.layout",
];

const HERO_MESH_CANDIDATES: &[&str] = &[
    "media/models/bosses/alric/alric.mesh",
    "media/models/npcs/vanquishers/vanquisher/vanquisher_tl1.mesh",
    "media/models/npcs/vanquishers/hum_vanquisher_01.mesh",
    "media/models/pcs/hum_m/hum_m.mesh",
    "media/models/npcs/est_m/grand_regent/grand_regent.mesh",
];

const SIBLING_ANIM_FILES: &[(&str, &str)] = &[
    ("idle.skeleton", "Idle"),
    ("idle_unarmed.skeleton", "Idle"),
    ("idle1.skeleton", "Idle"),
    ("idle_town.skeleton", "Idle"),
    ("run.skeleton", "Run"),
    ("run_unarmed.skeleton", "Run"),
    ("run_town.skeleton", "Run"),
    ("walk.skeleton", "Walk"),
    ("walk_unarmed.skeleton", "Walk"),
    ("attack1.skeleton", "Attack"),
    ("attack1_unarmed.skeleton", "Attack"),
    ("attack.skeleton", "Attack"),
    ("special_bolt1.skeleton", "Attack"),
    ("die1.skeleton", "Die"),
    ("die.skeleton", "Die"),
];

pub struct LoaderState {
    pub mat_lib: MaterialLibrary,
    pub loaded_mat_dirs: HashSet<String>,
    pub registered_meshes: HashSet<String>,
    pub mesh_cache: HashMap<String, Option<Arc<OgreMesh>>>,
    pub particle_cache: HashMap<String, Vec<ParticleEmitterDef>>,
}

impl LoaderState {
    pub fn new(vfs: &Vfs) -> Self {
        let mut st = Self {
            mat_lib: MaterialLibrary::new(),
            loaded_mat_dirs: HashSet::new(),
            registered_meshes: HashSet::new(),
            mesh_cache: HashMap::new(),
            particle_cache: HashMap::new(),
        };
        // Preload only tiny shared base material directories if present.
        st.ensure_dir_materials(vfs, "media/materials");
        st
    }

    pub fn ensure_dir_materials(&mut self, vfs: &Vfs, dir: &str) {
        let norm = normalize_path(dir);
        if norm.is_empty() || !self.loaded_mat_dirs.insert(norm.clone()) {
            return;
        }
        for path in vfs.files_in_dir(&norm, ".material") {
            if let Ok(bytes) = vfs.read(&path) {
                let text = dat::decode_text(&bytes);
                self.mat_lib.parse_script_with_dir(&text, Some(&norm));
            }
        }
    }

    pub fn register_mesh_materials(
        &mut self,
        vfs: &Vfs,
        world: &mut GameWorld,
        mesh_dir: &str,
        mesh: &OgreMesh,
    ) {
        if !mesh_dir.is_empty() {
            if let Some((parent, _)) = mesh_dir.rsplit_once('/') {
                self.ensure_dir_materials(vfs, parent);
            }
            self.ensure_dir_materials(vfs, mesh_dir);
        }
        for sm in &mesh.submeshes {
            if sm.material.is_empty() || world.scene.material(&sm.material).is_some() {
                continue;
            }
            if let Some(resolved) = self
                .mat_lib
                .resolve(&sm.material, Some(&sm.texture_aliases))
            {
                let mut smat = SceneMaterial::from(&resolved);
                if smat.texture_dir.is_none() && !mesh_dir.is_empty() {
                    smat.texture_dir = Some(normalize_path(mesh_dir));
                }
                world.scene.add_material(smat);
            }
        }
    }

    pub fn get_particle_defs(&mut self, vfs: &Vfs, path: &str) -> &[ParticleEmitterDef] {
        let norm = normalize_path(path);
        self.particle_cache.entry(norm.clone()).or_insert_with(|| {
            let resolved = vfs
                .resolve(&norm)
                .or_else(|| vfs.resolve_by_basename(&norm));
            resolved
                .and_then(|r| vfs.read(&r).ok())
                .map(|b| particle::parse_particle_auto(&b))
                .unwrap_or_default()
        })
    }

    pub fn get_mesh(
        &mut self,
        vfs: &Vfs,
        pack: Option<&PackedDataset>,
        path: &str,
    ) -> Option<Arc<OgreMesh>> {
        let norm = normalize_path(path);
        self.mesh_cache
            .entry(norm.clone())
            .or_insert_with(|| load_mesh(vfs, pack, &norm).ok().map(Arc::new))
            .clone()
    }
}

/// Starter class archetype for character creation and M2/M3 UI.
#[derive(Clone, Copy, Debug)]
pub struct HeroClass {
    pub id: u8,
    pub name: &'static str,
    pub name_zh: &'static str,
    pub role: &'static str,
    pub role_zh: &'static str,
    pub accent: [f32; 4],
    pub max_hp: f32,
    pub max_mp: f32,
    pub damage: f32,
    pub move_speed: f32,
    pub strength: u32,
    pub dexterity: u32,
    pub focus: u32,
    pub vitality: u32,
    pub meshes: &'static [&'static str],
    pub meshes_female: &'static [&'static str],
    pub weapon_mesh: &'static str,
    pub weapon_name: &'static str,
    pub weapon_name_zh: &'static str,
}

pub const HERO_CLASSES: [HeroClass; 4] = [
    HeroClass {
        id: 0,
        name: "Engineer",
        name_zh: "工程师",
        role: "Heavy melee / high HP",
        role_zh: "重甲近战 / 高生命",
        accent: [0.92, 0.62, 0.24, 1.0],
        max_hp: 140.0,
        max_mp: 60.0,
        damage: 28.0,
        move_speed: 6.9,
        strength: 12,
        dexterity: 6,
        focus: 6,
        vitality: 14,
        meshes: &[
            "media/models/pcs/hum_m/hum_m.mesh",
            "media/models/npcs/destroyer/destroyer.mesh",
            "media/models/bosses/alric/alric.mesh",
        ],
        meshes_female: &[
            "media/models/pcs/hum_f/hum_f.mesh",
            "media/models/npcs/vanquishers/hum_vanquisher_01.mesh",
        ],
        weapon_mesh: "media/models/weapons/_greathammers/greathammer01.mesh",
        weapon_name: "Iron Greathammer",
        weapon_name_zh: "铁制巨锤",
    },
    HeroClass {
        id: 1,
        name: "Outlander",
        name_zh: "漂泊者",
        role: "Agile skirmisher / fast",
        role_zh: "灵动游侠 / 高移速",
        accent: [0.36, 0.86, 0.48, 1.0],
        max_hp: 105.0,
        max_mp: 75.0,
        damage: 26.0,
        move_speed: 7.8,
        strength: 8,
        dexterity: 14,
        focus: 8,
        vitality: 8,
        meshes: &[
            "media/models/pcs/hum_m/hum_m.mesh",
            "media/models/npcs/vanquishers/hum_vanquisher_01.mesh",
            "media/models/bosses/alric/alric.mesh",
        ],
        meshes_female: &[
            "media/models/pcs/hum_f/hum_f.mesh",
            "media/models/npcs/vanquishers/vanquisher/vanquisher_tl1.mesh",
        ],
        weapon_mesh: "media/models/weapons/_pistols/pistol01.mesh",
        weapon_name: "Flintlock Pistol",
        weapon_name_zh: "燧发手枪",
    },
    HeroClass {
        id: 2,
        name: "Embermage",
        name_zh: "灰烬法师",
        role: "Arcane caster / high MP",
        role_zh: "元素施法 / 高法力",
        accent: [0.36, 0.74, 1.0, 1.0],
        max_hp: 95.0,
        max_mp: 120.0,
        damage: 30.0,
        move_speed: 7.2,
        strength: 5,
        dexterity: 8,
        focus: 16,
        vitality: 9,
        meshes: &[
            "media/models/pcs/hum_m/hum_m.mesh",
            "media/models/npcs/est_m/grand_regent/grand_regent.mesh",
            "media/models/bosses/alric/alric.mesh",
        ],
        meshes_female: &[
            "media/models/pcs/hum_f/hum_f.mesh",
            "media/models/npcs/vanquishers/vanquisher/vanquisher_tl1.mesh",
        ],
        weapon_mesh: "media/models/weapons/_staves/staff01.mesh",
        weapon_name: "Ember Staff",
        weapon_name_zh: "灰烬法杖",
    },
    HeroClass {
        id: 3,
        name: "Berserker",
        name_zh: "狂战士",
        role: "Fierce striker / high DMG",
        role_zh: "狂暴突袭 / 高伤害",
        accent: [0.96, 0.34, 0.30, 1.0],
        max_hp: 115.0,
        max_mp: 65.0,
        damage: 34.0,
        move_speed: 7.6,
        strength: 14,
        dexterity: 11,
        focus: 5,
        vitality: 8,
        meshes: &[
            "media/models/pcs/hum_m/hum_m.mesh",
            "media/models/bosses/alric/alric.mesh",
            "media/models/npcs/destroyer/destroyer.mesh",
        ],
        meshes_female: &[
            "media/models/pcs/hum_f/hum_f.mesh",
            "media/models/npcs/vanquishers/vanquisher/vanquisher_tl1.mesh",
        ],
        weapon_mesh: "media/models/weapons/_axes/axe01.mesh",
        weapon_name: "Iron Axe",
        weapon_name_zh: "铁制战斧",
    },
];

pub fn hero_class(id: u8) -> &'static HeroClass {
    HERO_CLASSES
        .iter()
        .find(|c| c.id == id)
        .unwrap_or(&HERO_CLASSES[3])
}

#[derive(Clone, Copy, Debug)]
pub struct PetDef {
    pub name_en: &'static str,
    pub name_zh: &'static str,
    pub default_pet_name_en: &'static str,
    pub default_pet_name_zh: &'static str,
    pub mesh: &'static str,
    pub scale: f32,
}

/// Ordered to match `Renderer::load_ui_art` `pet_keys`.
pub const PET_DEFS: [PetDef; 8] = [
    PetDef {
        name_en: "Wolf",
        name_zh: "灰狼",
        default_pet_name_en: "Fang",
        default_pet_name_zh: "灰牙",
        mesh: "media/models/pets/wolf/pet_wolf.mesh",
        scale: 1.0,
    },
    PetDef {
        name_en: "Lynx",
        name_zh: "山猫",
        default_pet_name_en: "Shadow",
        default_pet_name_zh: "影爪",
        mesh: "media/models/pets/cat/pet_cat.mesh",
        scale: 1.0,
    },
    PetDef {
        name_en: "Bulldog",
        name_zh: "斗牛犬",
        default_pet_name_en: "Brutus",
        default_pet_name_zh: "铁头",
        mesh: "media/models/pets/bulldog/pet_bulldog.mesh",
        scale: 1.0,
    },
    PetDef {
        name_en: "Ferret",
        name_zh: "雪貂",
        default_pet_name_en: "Pip",
        default_pet_name_zh: "皮普",
        mesh: "media/models/pets/ferret/ferret.mesh",
        scale: 1.0,
    },
    PetDef {
        name_en: "Hawk",
        name_zh: "猎鹰",
        default_pet_name_en: "Talon",
        default_pet_name_zh: "利爪",
        mesh: "media/models/pets/hawk/pet_hawk.mesh",
        scale: 1.0,
    },
    PetDef {
        name_en: "Owl",
        name_zh: "猫头鹰",
        default_pet_name_en: "Hoot",
        default_pet_name_zh: "夜枭",
        mesh: "media/models/pets/hawk/pet_owl.mesh",
        scale: 1.0,
    },
    PetDef {
        name_en: "Panda",
        name_zh: "熊猫",
        default_pet_name_en: "Bao",
        default_pet_name_zh: "团子",
        mesh: "media/models/pets/panda/pet_panda.mesh",
        scale: 1.0,
    },
    PetDef {
        name_en: "Alpaca",
        name_zh: "羊驼",
        default_pet_name_en: "Woolly",
        default_pet_name_zh: "绒绒",
        mesh: "media/models/pets/alpaca/alpaca.mesh",
        scale: 1.0,
    },
];

pub fn pet_def(id: u8) -> &'static PetDef {
    PET_DEFS.get(id as usize).unwrap_or(&PET_DEFS[0])
}

pub const HERO_NAMES_M: &[&str] = &[
    "Torin", "Kaelen", "Bram", "Garrick", "Alden", "Orin", "Doran", "Vance",
];
pub const HERO_NAMES_F: &[&str] = &[
    "Lyra", "Sera", "Freya", "Mira", "Astrid", "Nadia", "Talia", "Kira",
];
pub const PET_NAMES: &[&str] = &[
    "Fang", "Shadow", "Brutus", "Pip", "Talon", "Hoot", "Bao", "Woolly",
];

pub const INTRO_PAGES: &[(&str, &str, &str, &str)] = &[
    (
        "I. ASHES OF TORCHLIGHT",
        "一、火炬之光的余烬",
        "Driven mad by the Ember blight, the Dark Alchemist tore the heart from the town of Torchlight and fled east across the continent.",
        "受灰烬瘟疫侵蚀而陷入疯狂的黑暗炼金术士摧毁了火炬之光镇，掠走灰烬之心并一路向东逃亡。",
    ),
    (
        "II. THE ESTHERIAN GUARDIANS",
        "二、埃斯特里亚守护者",
        "In his wake the elemental balance faltered. From the shattered peaks of Echo Pass, corrupted Sturmbeorn now march toward the Estherian Enclave.",
        "他所过之处元素失衡、灾厄四起。如今在回声隘口的峭壁间，腐化的风暴熊人正集结逼近埃斯特里亚飞地。",
    ),
    (
        "III. ECHO PASS",
        "三、启程：回声隘口",
        "Answering the call alongside your loyal companion, you arrive at the cliffside watchpost. Find the Vanquisher guards and clear the road to the Enclave.",
        "你与忠实的宠物伙伴响应召唤，抵达回声隘口的崖边哨所。寻访征服者守卫，并打通前往飞地的道路。",
    ),
];

pub const LOADING_TIPS: &[(&str, &str)] = &[
    (
        "Tip: Press A / F near NPCs, chests, and glowing portals to interact.",
        "提示：靠近 NPC、宝箱或发光传送门时，按 A / F 进行交互。",
    ),
    (
        "Tip: Your pet fights automatically beside you and returns if you move far away.",
        "提示：宠物会自动跟随并协助作战，离得太远时会迅速回到你身边。",
    ),
    (
        "Tip: Drink HP and MP potions quickly with L2 / R2 (or keys 1 / 2).",
        "提示：按 L2 / R2（或键盘 1 / 2）可快速饮用生命与法力药水。",
    ),
    (
        "Tip: Open Character & Pack with Select (I / Tab) to spend stat points on level up.",
        "提示：升级后按 Select（I / Tab）打开角色面板即可分配属性点。",
    ),
    (
        "Tip: Switch between English and Simplified Chinese anytime in Options.",
        "提示：随时可在“游戏设置”中无缝切换英文与简体中文。",
    ),
    (
        "Tip: Progress is auto-saved when travelling between zones or completing quests.",
        "提示：切换区域或完成任务时会自动保存进度至当前存档槽。",
    ),
];

/// One playable overworld, town, boss arena, or multi-floor dungeon hydrated from `QUICK_ZONES`
/// and all 187 `MEDIA/DUNGEONS/*.DAT` definitions.
#[derive(Clone, Debug)]
pub struct DungeonAtlasEntry {
    pub name_en: String,
    pub name_zh: String,
    pub act: u8, // 1..=4 for Acts 1-4, 5 for Endgame / Mapworks / Phase Beast
    pub min_level: u32,
    pub max_level: u32,
    pub layout_path: String,
    pub floors: Vec<String>,
    pub is_town: bool,
    pub is_boss: bool,
}

fn resolve_dungeon_floor_path(vfs: &Vfs, raw: &str) -> Option<String> {
    let norm = normalize_path(raw);
    if norm.is_empty() {
        return None;
    }
    if norm.ends_with(".layout") && vfs.exists(&norm) {
        return Some(norm);
    }
    if (norm.ends_with(".template") || norm.ends_with(".levelset") || norm.ends_with(".ruleset"))
        && vfs.exists(&norm)
    {
        let is_handcrafted = [
            "town",
            "city",
            "enclave",
            "zeryphesh",
            "pass1",
            "pass2",
            "pass3",
        ]
        .iter()
        .any(|k| norm.contains(k));
        if !is_handcrafted {
            return Some(norm);
        }
        if let Some((parent, _)) = norm.rsplit_once('/') {
            let prefix = format!("{parent}/");
            let mut cands: Vec<String> = vfs
                .filter_suffixes(&[".layout"])
                .into_iter()
                .filter(|p| {
                    p.starts_with(&prefix)
                        && !p.contains("environment")
                        && !p.contains("env.layout")
                })
                .collect();
            cands.sort();
            if let Some(hit) = cands
                .iter()
                .find(|p| p.contains("_lm_a") || p.contains("single_room"))
                .or_else(|| cands.first())
            {
                return Some(hit.clone());
            }
        }
        return Some(norm);
    }
    None
}

/// Build the complete Act 1–4 + Endgame World & Dungeon Atlas by combining curated `QUICK_ZONES`
/// with all 187 `MEDIA/DUNGEONS/*.DAT` files verified against `Vfs`.
pub fn build_dungeon_atlas(
    vfs: &Vfs,
    item_db: &mut openrunic_formats::rpg_data::ItemDatabase,
) -> Vec<DungeonAtlasEntry> {
    let mut out: Vec<DungeonAtlasEntry> = Vec::new();
    let mut seen_paths: HashSet<String> = HashSet::new();

    // 1. Seed curated Act 1–4 & Endgame zones with authentic zh-CN localization.
    for &(en, zh_n, path) in QUICK_ZONES {
        if !vfs.exists(path) {
            continue;
        }
        let norm = normalize_path(path);
        seen_paths.insert(norm.clone());
        let is_endgame = en.starts_with("Endgame");
        let act = if is_endgame { 5 } else { act_for_zone(&norm) };
        let rec_lv = zone_recommended_level(&norm, 0);
        let is_boss = en.contains("Boss")
            || en.contains("Grell")
            || en.contains("Artificer")
            || en.contains("Netherlord")
            || en.contains("Djinni")
            || en.contains("Tarroch");
        out.push(DungeonAtlasEntry {
            name_en: en.to_string(),
            name_zh: zh_n.to_string(),
            act,
            min_level: rec_lv,
            max_level: rec_lv + 3,
            layout_path: norm.clone(),
            floors: vec![norm],
            is_town: zone_is_town(path),
            is_boss,
        });
    }

    // 2. Hydrate all 187 `MEDIA/DUNGEONS/*.DAT` entries (resolving multi-floor chains!).
    let all_dungeons = item_db.load_all_dungeons(vfs);
    for dd in all_dungeons {
        let id_lc = dd.id.to_ascii_lowercase();
        if id_lc.contains("mainmenu")
            || id_lc.contains("test")
            || id_lc.contains("cinematic")
            || id_lc.contains("cutscene")
            || id_lc.contains("debug")
        {
            continue;
        }
        let mut resolved_floors: Vec<String> = Vec::new();
        for f in &dd.floors {
            if let Some(rp) = resolve_dungeon_floor_path(vfs, f) {
                if !resolved_floors.contains(&rp) {
                    resolved_floors.push(rp);
                }
            }
        }
        if resolved_floors.is_empty() {
            if let Some(ref rs) = dd.ruleset {
                if let Some(rp) = resolve_dungeon_floor_path(vfs, rs) {
                    resolved_floors.push(rp);
                }
            }
        }
        let Some(primary) = resolved_floors.first().cloned() else {
            continue;
        };

        // If this DAT matches an existing curated entry, enrich it with multi-floor links!
        if let Some(existing) = out.iter_mut().find(|e| e.layout_path == primary) {
            if resolved_floors.len() > existing.floors.len() {
                existing.floors = resolved_floors;
            }
            if dd.min_level > 1 && existing.min_level <= 1 {
                existing.min_level = dd.min_level;
                existing.max_level = dd.max_level.max(dd.min_level + 2);
            }
            continue;
        }
        if !seen_paths.insert(primary.clone()) {
            continue;
        }
        let act = if primary.contains("maproom")
            || primary.contains("phase_beast")
            || primary.contains("phasebeast")
            || primary.contains("tarroch")
            || id_lc.contains("maproom")
            || id_lc.contains("phase")
        {
            5
        } else if dd.town_dungeon.contains("ACT4") || id_lc.starts_with("a4") {
            4
        } else if dd.town_dungeon.contains("ACT3") || id_lc.starts_with("a3") {
            3
        } else if dd.town_dungeon.contains("ACT2") || id_lc.starts_with("a2") {
            2
        } else if dd.town_dungeon.contains("ACT1") || id_lc.starts_with("a1") {
            1
        } else {
            act_for_zone(&primary)
        };
        let is_boss = dd.dungeon_type.contains("BOSS")
            || primary.contains("boss")
            || id_lc.contains("boss")
            || id_lc.contains("lair");
        let display_en = if dd.display_name.is_empty() {
            zone_display_name(&primary, false)
        } else {
            dd.display_name.clone()
        };
        let act_prefix_en = match act {
            1 => "Act 1",
            2 => "Act 2",
            3 => "Act 3",
            4 => "Act 4",
            _ => "Endgame",
        };
        let act_prefix_zh = match act {
            1 => "第一章",
            2 => "第二章",
            3 => "第三章",
            4 => "第四章",
            _ => "终局",
        };
        let name_en = format!("{act_prefix_en} · {display_en}");
        let name_zh = format!("{act_prefix_zh} · {display_en}");
        out.push(DungeonAtlasEntry {
            name_en,
            name_zh,
            act,
            min_level: dd.min_level.max(zone_recommended_level(&primary, 0)),
            max_level: dd
                .max_level
                .max(dd.min_level + 2)
                .max(zone_recommended_level(&primary, 0) + 2),
            layout_path: primary,
            floors: resolved_floors,
            is_town: zone_is_town(&dd.dungeon_type),
            is_boss,
        });
    }

    out
}

/// Complete Act 1–4 + Endgame waypoint destinations for fast travel.
pub const QUICK_ZONES: &[(&str, &str, &str)] = &[
    // ── Act 1: Vilderan ────────────────────────────────────────────────────
    (
        "Act 1 · Echo Pass",
        "第一章 · 回声隘口（开场）",
        OPENING_LAYOUT,
    ),
    (
        "Act 1 · Estherian Enclave (Town)",
        "第一章 · 埃斯特里亚飞地（主城）",
        TOWN_ACT1_LAYOUT,
    ),
    (
        "Act 1 · Temple Steppes",
        "第一章 · 神殿阶地（野外）",
        "media/layouts/act1_pass2/1x1single_room_b/pass2_lm_a.layout",
    ),
    (
        "Act 1 · Defiled Crypt (Dungeon)",
        "第一章 · 亵渎墓穴（随机地牢）",
        "media/layouts/catacomb/defiledcrypt_small_rules.template",
    ),
    (
        "Act 1 · Crows' Pass (General Grell)",
        "第一章 · 乌鸦隘口（格雷尔将军）",
        "media/layouts/act1_pass3/1x1single_room_b/pass3_lm_a.layout",
    ),
    (
        "Act 1 · Frosted Hills",
        "第一章 · 霜冻山丘（雪原）",
        "media/layouts/act1/frostedhills_rules.template",
    ),
    (
        "Act 1 · Wellspring Temple (Boss)",
        "第一章 · 涌泉神殿（终局 Boss）",
        "media/layouts/esthshrine/rules.template",
    ),
    // ── Act 2: Mana Wastes ─────────────────────────────────────────────────
    (
        "Act 2 · Zeryphesh (Town)",
        "第二章 · 泽拉菲什（主城）",
        TOWN_ACT2_LAYOUT,
    ),
    (
        "Act 2 · Ossean Wastes",
        "第二章 · 奥赛安荒原（沙漠）",
        "media/layouts/act2_z1/ossean_wastes_rules.template",
    ),
    (
        "Act 2 · Manticore's Lair (Boss)",
        "第二章 · 曼提柯尔巢穴（Boss）",
        "media/layouts/act2_caves/1x1single_room_boss/manticorelair_pb_a.layout",
    ),
    (
        "Act 2 · Salt Barrens",
        "第二章 · 盐碱荒地（野外）",
        "media/layouts/act2_z2/salt_barrens_rules.template",
    ),
    (
        "Act 2 · Luminous Arena (Djinni)",
        "第二章 · 光明竞技场（灯神试炼）",
        "media/layouts/vault/1x1single_room_boss/genie_arena_new_jt.layout",
    ),
    (
        "Act 2 · Vault of Souls (Artificer)",
        "第二章 · 灵魂密室（工匠 Boss）",
        "media/layouts/act2_caves/1x1single_room_boss/vaultofsouls_pb_a.layout",
    ),
    // ── Act 3: Grunnheim ───────────────────────────────────────────────────
    (
        "Act 3 · Imperial Camp (Town)",
        "第三章 · 帝国营地（主城）",
        TOWN_ACT3_LAYOUT,
    ),
    (
        "Act 3 · Blightbogs",
        "第三章 · 疫病沼泽（野外）",
        "media/layouts/act3_z1/blightbogs_rules.template",
    ),
    (
        "Act 3 · Scrapworks (Dungeon)",
        "第三章 · 废料工坊（地牢）",
        "media/layouts/act3_z1/1x1single_room/scrapworks_pb_a.layout",
    ),
    (
        "Act 3 · Sundered Battlefield",
        "第三章 · 破碎战场（野外）",
        "media/layouts/act3_z2/sunderedthrones_rules.template",
    ),
    (
        "Act 3 · Warforge (Colossus Boss)",
        "第三章 · 战争熔炉（巨像 Boss）",
        "media/layouts/act3_z2/1x1single_room/warforge_jt.layout",
    ),
    (
        "Act 3 · Alchemist's Sanctum (Boss)",
        "第三章 · 炼金术士密室（Boss）",
        "media/layouts/dwarvenlab/1x1single_room_boss/alchemistbossroom_pb_a.layout",
    ),
    // ── Act 4: The Clockwork Core ──────────────────────────────────────────
    (
        "Act 4 · Minehead (Town)",
        "第四章 · 矿井营地（主城）",
        TOWN_ACT4_LAYOUT,
    ),
    (
        "Act 4 · Clockwork Core",
        "第四章 · 发条核心（地牢）",
        "media/layouts/clockwork/clockwork_rules.template",
    ),
    (
        "Act 4 · Heart of the Core (Netherlord)",
        "第四章 · 核心之心（冥王终战）",
        "media/layouts/clockwork/1x1single_room_boss/finalbossroom.layout",
    ),
    // ── Endgame ────────────────────────────────────────────────────────────
    (
        "Endgame · The Mapworks",
        "终局 · 地图工坊（刷图大厅）",
        MAPWORKS_LAYOUT,
    ),
    (
        "Endgame · Tarroch's Tomb",
        "终局 · 塔罗克之墓（试炼）",
        "media/layouts/act2_caves/1x1single_room_boss/tarrochs_tomb_jt.layout",
    ),
];

pub fn act_for_zone(path_or_name: &str) -> u8 {
    let l = path_or_name.to_ascii_lowercase();
    if l.contains("act4")
        || l.contains("clockwork")
        || l.contains("finalboss")
        || l.contains("maproom")
    {
        4
    } else if l.contains("act3")
        || l.contains("blightbog")
        || l.contains("scrapworks")
        || l.contains("sundered")
        || l.contains("warforge")
        || l.contains("dwarvenlab")
        || l.contains("alchemist")
        || l.contains("rottingcrypt")
    {
        3
    } else if l.contains("act2")
        || l.contains("zeryphesh")
        || l.contains("ossean")
        || l.contains("manticore")
        || l.contains("salt_barren")
        || l.contains("genie")
        || l.contains("vaultofsouls")
        || l.contains("tarroch")
        || l.contains("desert")
    {
        2
    } else {
        1
    }
}

pub fn town_for_act(act: u8) -> &'static str {
    match act {
        2 => TOWN_ACT2_LAYOUT,
        3 => TOWN_ACT3_LAYOUT,
        4 => TOWN_ACT4_LAYOUT,
        _ => TOWN_ACT1_LAYOUT,
    }
}

pub fn zone_is_town(path_or_name: &str) -> bool {
    let l = path_or_name.to_ascii_lowercase();
    l.contains("act1_town")
        || l.contains("act2_town")
        || l.contains("act3_town")
        || l.contains("act4_town")
        || l.contains("maproom.layout")
        || l.contains("maproom_rules")
}

pub fn zone_recommended_level(path_or_name: &str, ng_plus: u8) -> u32 {
    let l = path_or_name.to_ascii_lowercase();
    let base = if l.contains("tarroch") {
        65
    } else if l.contains("maproom_catacomb") || l.contains("maproom") {
        52
    } else if l.contains("finalboss") {
        48
    } else if l.contains("clockwork") {
        44
    } else if l.contains("alchemist") {
        40
    } else if l.contains("warforge") || l.contains("sundered") {
        36
    } else if l.contains("blightbog") || l.contains("scrapworks") || l.contains("act3") {
        30
    } else if l.contains("vaultofsouls") {
        26
    } else if l.contains("genie") || l.contains("salt_barren") {
        22
    } else if l.contains("manticore") {
        18
    } else if l.contains("ossean") || l.contains("act2") {
        15
    } else if l.contains("esthshrine") || l.contains("wellspring") {
        12
    } else if l.contains("frosted") {
        9
    } else if l.contains("pass3") || l.contains("crow") {
        7
    } else if l.contains("defiledcrypt") || l.contains("catacomb") {
        5
    } else if l.contains("pass2") || l.contains("steppe") {
        4
    } else {
        1
    };
    let ng_bonus = match ng_plus {
        0 => 0,
        1 => 45,
        2 => 75,
        3 => 95,
        4 => 110,
        _ => 120,
    };
    (base + ng_bonus).min(150)
}

/// Pick an authentic Torchlight II BGM filename under `music/` for any Act 1–4 / Endgame zone.
pub fn bgm_for_zone(path_or_name: &str) -> &'static str {
    let l = path_or_name.to_ascii_lowercase();
    if l.contains("maproom") {
        "5maproom.ogg"
    } else if l.contains("finalboss") {
        "4boss.ogg"
    } else if l.contains("act4_town") {
        "4town.ogg"
    } else if l.contains("clockwork") {
        "4dungeon.ogg"
    } else if l.contains("alchemist") || l.contains("warforge") {
        "3boss.ogg"
    } else if l.contains("act3_town") {
        "3day.ogg"
    } else if l.contains("blightbog") {
        "3bog.ogg"
    } else if l.contains("sundered") {
        "3battle.ogg"
    } else if l.contains("scrapworks") || l.contains("dwarven") {
        "4dwarf.ogg"
    } else if l.contains("manticore") || l.contains("vaultofsouls") || l.contains("tarroch") {
        "2boss.ogg"
    } else if l.contains("genie") || l.contains("vault") {
        "2vault.ogg"
    } else if l.contains("act2_town") || l.contains("zeryphesh") {
        "2day.ogg"
    } else if l.contains("salt_barren") {
        "2saltA.ogg"
    } else if l.contains("ossean") || l.contains("desert") {
        "2desertA.ogg"
    } else if l.contains("esthshrine") || l.contains("pass3") {
        "1boss.ogg"
    } else if l.contains("frosted") {
        "1snow.ogg"
    } else if l.contains("defiledcrypt") || l.contains("catacomb") {
        "1defiled.ogg"
    } else if l.contains("pass2") {
        "1steppes.ogg"
    } else if l.contains("phasebeast") || l.contains("phase_beast") {
        "6Nethland.ogg"
    } else {
        "1day.ogg"
    }
}

pub fn zone_display_name(path_or_name: &str, zh: bool) -> String {
    let lower = path_or_name.to_ascii_lowercase();
    let pair =
        if lower.contains("pass1") || lower.contains("echopass") || lower.contains("echo pass") {
            ("Echo Pass", "回声隘口")
        } else if lower.contains("act1_town")
            || (lower.contains("estherian") && !lower.contains("shrine"))
        {
            ("Estherian Enclave", "埃斯特里亚飞地")
        } else if lower.contains("maproom_catacomb") {
            ("Mapworks Catacombs", "地图工坊·英灵墓穴")
        } else if lower.contains("maproom") || lower.contains("mapworks") {
            ("The Mapworks", "地图工坊")
        } else if lower.contains("tarroch") {
            ("Tarroch's Tomb", "塔罗克之墓")
        } else if lower.contains("phasebeast") || lower.contains("phase_beast") {
            ("Phase Beast Realm", "相位兽秘境")
        } else if lower.contains("defiledcrypt") || lower.contains("catacomb") {
            ("Defiled Crypt", "亵渎墓穴")
        } else if lower.contains("frosted") {
            ("Frosted Hills", "霜冻山丘")
        } else if lower.contains("esthshrine") || lower.contains("wellspring") {
            ("Wellspring Temple", "涌泉神殿")
        } else if lower.contains("pass2") || lower.contains("steppe") {
            ("Temple Steppes", "神殿阶地")
        } else if lower.contains("pass3") || lower.contains("crow") {
            ("Crows' Pass", "乌鸦隘口")
        } else if lower.contains("act2_town") || lower.contains("zeryphesh") {
            ("Zeryphesh", "泽拉菲什")
        } else if lower.contains("ossean") {
            ("Ossean Wastes", "奥赛安荒原")
        } else if lower.contains("manticore") {
            ("Manticore's Lair", "曼提柯尔巢穴")
        } else if lower.contains("salt_barren") {
            ("Salt Barrens", "盐碱荒地")
        } else if lower.contains("genie") || lower.contains("luminous") {
            ("Luminous Arena", "光明竞技场")
        } else if lower.contains("vaultofsouls") {
            ("Vault of Souls", "灵魂密室")
        } else if lower.contains("desert_caves") {
            ("Desert Caves", "沙漠洞窟")
        } else if lower.contains("act3_town") {
            ("Imperial Camp", "帝国营地")
        } else if lower.contains("blightbog") {
            ("Blightbogs", "疫病沼泽")
        } else if lower.contains("scrapworks") {
            ("Scrapworks", "废料工坊")
        } else if lower.contains("sundered") {
            ("Sundered Battlefield", "破碎战场")
        } else if lower.contains("warforge") {
            ("Warforge", "战争熔炉")
        } else if lower.contains("rottingcrypt") {
            ("Rotting Crypt", "腐朽地穴")
        } else if lower.contains("alchemist") || lower.contains("dwarvenlab") {
            ("Alchemist's Sanctum", "炼金术士密室")
        } else if lower.contains("act4_town") {
            ("Minehead", "矿井营地")
        } else if lower.contains("finalboss") {
            ("Heart of the Core", "核心之心")
        } else if lower.contains("clockwork") {
            ("The Clockwork Core", "发条核心")
        } else {
            return path_or_name
                .rsplit('/')
                .next()
                .unwrap_or(path_or_name)
                .trim_end_matches(".layout")
                .trim_end_matches(".template")
                .to_string();
        };
    if zh {
        pair.1.into()
    } else {
        pair.0.into()
    }
}

/// Resolve a `.LAYOUT` warp/dungeon target name (e.g. `CrowsPass`, `Zeryphesh`, `EstherianCity`)
/// into `(layout_vfs_path, optional_bgm_vfs_path)` by reading `media/dungeons/<name>.dat` and its
/// linked `rules.template`.
pub fn resolve_dungeon_target(vfs: &Vfs, target: &str) -> Option<(String, Option<String>)> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return None;
    }
    let norm = normalize_path(trimmed);
    if (norm.ends_with(".layout")
        || norm.ends_with(".template")
        || norm.ends_with(".levelset")
        || norm.ends_with(".ruleset"))
        && vfs.exists(&norm)
    {
        return Some((norm, None));
    }
    let lower = trimmed.to_ascii_lowercase();
    let dat_cand = format!("media/dungeons/{lower}.dat");
    if let Ok(raw) = vfs.read(&dat_cand) {
        if let Ok(root) = dat::parse_auto(&raw, Some(HashDict::builtin())) {
            let mut template_path: Option<String> = None;
            fn find_tpl(n: &dat::DatNode, out: &mut Option<String>) {
                if out.is_some() {
                    return;
                }
                for p in &n.props {
                    if let Some(s) = p.value.as_str() {
                        let ln = normalize_path(s);
                        if ln.ends_with(".template") || ln.ends_with(".layout") {
                            *out = Some(ln);
                            return;
                        }
                    }
                }
                for c in &n.children {
                    find_tpl(c, out);
                }
            }
            find_tpl(&root, &mut template_path);
            if let Some(tp) = template_path {
                if tp.ends_with(".layout") && vfs.exists(&tp) {
                    return Some((tp, None));
                }
                let mut bgm = None;
                let mut is_multi_room_levelset = false;
                if let Ok(traw) = vfs.read(&tp) {
                    if let Ok(tnode) = dat::parse_auto(&traw, Some(HashDict::builtin())) {
                        if let Some(m) = tnode.prop_str("MUSIC") {
                            let cleaned = m
                                .trim()
                                .replace('\\', "/")
                                .trim_start_matches("../")
                                .trim_start_matches("./")
                                .to_string();
                            bgm = Some(normalize_path(&cleaned));
                        }
                        let ls = LevelSet::from_dat(&tnode);
                        is_multi_room_levelset = ls.pieces.len() >= 2;
                    }
                }
                let is_handcrafted = [
                    "town",
                    "city",
                    "enclave",
                    "zeryphesh",
                    "pass1",
                    "pass2",
                    "pass3",
                ]
                .iter()
                .any(|k| tp.contains(k));
                if is_multi_room_levelset && !is_handcrafted {
                    return Some((tp, bgm));
                }
                if let Some((parent, _)) = tp.rsplit_once('/') {
                    let prefix = format!("{parent}/");
                    let mut cands: Vec<String> = vfs
                        .filter_suffixes(&[".layout"])
                        .into_iter()
                        .filter(|p| {
                            p.starts_with(&prefix)
                                && !p.contains("environment")
                                && !p.contains("env.layout")
                        })
                        .collect();
                    cands.sort();
                    if let Some(hit) = cands
                        .iter()
                        .find(|p| p.contains("_lm_a") || p.contains("single_room"))
                        .or_else(|| cands.first())
                    {
                        return Some((hit.clone(), bgm));
                    }
                }
            }
        }
    }
    let fallback = match lower.as_str() {
        "estheriancity" | "estherianenclave" | "act1_town" => Some((
            "media/layouts/act1_town/1x1single_room_a/act1_town.layout",
            Some("music/1day.ogg"),
        )),
        "pathofthehonoredead" | "echopass" | "echo pass" | "act1_pass1" | "pass1" => Some((
            "media/layouts/act1_pass1/1x1single_room_a/pass1_lm_a.layout",
            Some("music/1day.ogg"),
        )),
        "templesteppes" | "act1_pass2" | "pass2" => Some((
            "media/layouts/act1_pass2/1x1single_room_b/pass2_lm_a.layout",
            Some("music/1day.ogg"),
        )),
        "crowspass" | "act1_pass3" | "pass3" => Some((
            "media/layouts/act1_pass3/1x1single_room_b/pass3_lm_a.layout",
            Some("music/1snow.ogg"),
        )),
        "defiledcrypt" | "catacombs" | "catacomb" => Some((
            "media/layouts/catacomb/defiledcrypt_small_rules.template",
            Some("music/1day.ogg"),
        )),
        "wellspring" | "wellspringtemple" | "estherianshrine" | "esthshrine" => Some((
            "media/layouts/esthshrine/rules.template",
            Some("music/townfight.ogg"),
        )),
        "zeryphesh" | "act2_town" => Some((
            "media/layouts/act2_town/1x1single_room_a/act2_town_pb_a.layout",
            Some("music/2day.ogg"),
        )),
        _ => None,
    };
    fallback.and_then(|(lp, m)| {
        vfs.exists(lp)
            .then(|| (lp.to_string(), m.map(str::to_string)))
    })
}

#[allow(dead_code)]
pub fn load_world_from_data(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    args: &RunArgs,
) -> Result<GameWorld, String> {
    load_world_with_profile(vfs, pack, args, &PlayerProfile::default(), false)
}

pub fn load_world_with_profile(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    args: &RunArgs,
    profile: &PlayerProfile,
    showcase: bool,
) -> Result<GameWorld, String> {
    load_world_with_options(vfs, pack, args, profile, showcase, None, None)
}

pub fn load_world_with_options(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    args: &RunArgs,
    profile: &PlayerProfile,
    showcase: bool,
    cached_catalog: Option<&RoomPieceCatalog>,
    cache_dir: Option<&Path>,
) -> Result<GameWorld, String> {
    let t0 = Instant::now();
    let mut world = GameWorld::new();
    let handheld = args.handheld || cfg!(target_os = "linux");
    world.particles = ParticleSystem::new(if handheld { 256 } else { 768 });
    let mut st = LoaderState::new(vfs);
    let dict = HashDict::builtin();

    if let Some(ref mesh_path) = args.mesh {
        load_mesh_preview(
            vfs,
            pack,
            &mut st,
            &mut world,
            mesh_path,
            None,
            args.anim.as_deref(),
        )?;
        eprintln!(
            "[load] mesh '{}' in {:.0} ms",
            world.scene.name,
            t0.elapsed().as_secs_f32() * 1000.0
        );
        return Ok(world);
    }
    if let Some(ref unit_path) = args.unit {
        let tpl = UnitTemplate::load(vfs, unit_path, Some(dict)).map_err(|e| e.to_string())?;
        let mesh_path = tpl
            .mesh
            .clone()
            .ok_or_else(|| format!("unit '{unit_path}' specifies no MESHFILE"))?;
        load_mesh_preview(
            vfs,
            pack,
            &mut st,
            &mut world,
            &mesh_path,
            tpl.skeleton.as_deref(),
            args.anim.as_deref(),
        )?;
        world.scene.name = if tpl.display_name.is_empty() {
            unit_path.clone()
        } else {
            tpl.display_name
        };
        return Ok(world);
    }
    if let Some(ref ls_path) = args.levelset {
        let raw = vfs.read(ls_path).map_err(|e| e.to_string())?;
        let node = dat::parse_auto(&raw, Some(dict)).map_err(|e| e.to_string())?;
        let ls = LevelSet::from_dat(&node);
        let placed = ls.stitch(args.seed);
        let owned_catalog;
        let catalog = if let Some(c) = cached_catalog {
            c
        } else {
            owned_catalog = RoomPieceCatalog::load(vfs);
            &owned_catalog
        };
        world.scene.name = format!("{} (seed={}, {} pcs)", ls.name, args.seed, placed.len());
        apply_default_environment(&mut world, ls_path);
        let diff_mult = profile.difficulty_multipliers();
        let mut loaded_any = false;
        for p in placed {
            if let Ok(layout) = LayoutScene::load(vfs, &p.layout, Some(dict)) {
                append_layout(
                    vfs,
                    pack,
                    &mut st,
                    Some(catalog),
                    &mut world,
                    &layout,
                    p.transform,
                    diff_mult,
                    showcase,
                    None,
                );
                loaded_any = true;
            }
        }
        if !loaded_any {
            if let Some((parent, _)) = ls_path.rsplit_once('/') {
                let prefix = format!("{parent}/");
                if let Some(fallback) = vfs
                    .filter_suffixes(&[".layout"])
                    .into_iter()
                    .find(|p| p.starts_with(&prefix) && !p.contains("environment"))
                {
                    if let Ok(layout) = LayoutScene::load(vfs, &fallback, Some(dict)) {
                        append_layout(
                            vfs,
                            pack,
                            &mut st,
                            Some(catalog),
                            &mut world,
                            &layout,
                            Transform::IDENTITY,
                            diff_mult,
                            showcase,
                            cache_dir,
                        );
                    }
                }
            }
        }
        world.scene.source_path = ls_path.clone();
        world.scene.shrink_static_batches();
        finalize_world_spawn(vfs, pack, &mut st, &mut world, profile, showcase);
        if !world.particles.emitters.is_empty() {
            world.particles.prewarm(0.8, 1.0 / 30.0);
        }
        return Ok(world);
    }

    let layout_path = match &args.layout {
        Some(p) => Some(p.clone()),
        None => discover_starter_layout(vfs, pack),
    };
    if let Some(lp) = layout_path {
        let t_cat = Instant::now();
        let owned_catalog;
        let catalog = if let Some(c) = cached_catalog {
            c
        } else {
            owned_catalog = RoomPieceCatalog::load(vfs);
            &owned_catalog
        };
        let cat_ms = t_cat.elapsed().as_secs_f32() * 1000.0;

        let t_lay = Instant::now();
        let layout = LayoutScene::load(vfs, &lp, Some(dict))
            .map_err(|e| format!("failed to load layout '{lp}': {e}"))?;
        let lay_ms = t_lay.elapsed().as_secs_f32() * 1000.0;

        apply_default_environment(&mut world, &lp);
        if handheld {
            let lower = lp.to_ascii_lowercase();
            if lower.contains("pass1") || lower.contains("pass2") || lower.contains("pass3") {
                world.camera.far = 86.0;
                world.scene.env.fog_far = world.scene.env.fog_far.min(78.0);
            }
        }
        if let Some(tod) = layout.preferred_daytime_env() {
            world.scene.apply_time_of_day(tod, world.camera.distance);
        } else if let Some(env_scene) = probe_sibling_environment(vfs, &lp, dict) {
            if let Some(tod) = env_scene.preferred_daytime_env() {
                world.scene.apply_time_of_day(tod, world.camera.distance);
            }
        }
        let effective_cache = if showcase { None } else { cache_dir };
        append_layout(
            vfs,
            pack,
            &mut st,
            Some(catalog),
            &mut world,
            &layout,
            Transform::IDENTITY,
            profile.difficulty_multipliers(),
            showcase,
            effective_cache,
        );
        world.scene.shrink_static_batches();
        world.scene.source_path = lp.clone();
        world.scene.name = lp.rsplit('/').next().unwrap_or(&lp).to_string();
        finalize_world_spawn(vfs, pack, &mut st, &mut world, profile, showcase);
        apply_opened_props(&mut world, &profile.opened_props);
        if !world.particles.emitters.is_empty() {
            world.particles.prewarm(0.8, 1.0 / 30.0);
        }
        let sp = world.camera.target;
        let static_verts: usize = world
            .scene
            .static_batches
            .iter()
            .map(|b| b.vertices.len())
            .sum();
        let static_tris: usize = world
            .scene
            .static_batches
            .iter()
            .map(|b| b.indices.len() / 3)
            .sum();
        eprintln!(
            "[load] '{}' in {:.0} ms (catalog {} pcs / {:.0} ms, layout {:.0} ms) | batches={} ({} verts, {} tris) entities={} lights={} walkable={} interact={} warps={} mat_dirs={} spawn=({:.1},{:.1},{:.1})",
            lp,
            t0.elapsed().as_secs_f32() * 1000.0,
            catalog.pieces.len(),
            cat_ms,
            lay_ms,
            world.scene.static_batches.len(),
            static_verts,
            static_tris,
            world.entities.len(),
            world.scene.point_lights.len(),
            world.collision.walkable_cell_count(),
            world.scene.interactables.len(),
            world.scene.warps.len(),
            st.loaded_mat_dirs.len(),
            sp.x,
            sp.y,
            sp.z,
        );
        return Ok(world);
    }

    if let Some(first_mesh) = vfs.filter_suffixes(&[".mesh"]).into_iter().next() {
        eprintln!("No .layout found; auto-previewing first mesh: {first_mesh}");
        load_mesh_preview(
            vfs,
            pack,
            &mut st,
            &mut world,
            &first_mesh,
            None,
            args.anim.as_deref(),
        )?;
        return Ok(world);
    }

    Err(format!(
        "no starter .layout or .mesh discovered in data directory ({} VFS files). Try:\n  openrunic inspect --data {} --stats --list-layouts --list-meshes",
        vfs.len(),
        args.data.as_deref().map(|p| p.display().to_string()).unwrap_or_default()
    ))
}

fn discover_starter_layout(vfs: &Vfs, pack: Option<&PackedDataset>) -> Option<String> {
    for &exact in PREFERRED_STARTER_LAYOUTS {
        if vfs.exists(exact) {
            return Some(exact.to_string());
        }
    }
    let layouts: Vec<String> = match pack {
        Some(p) if !p.index.layouts.is_empty() => p.index.layouts.clone(),
        _ => vfs.filter_suffixes(&[".layout", ".layout.cmp"]),
    };
    for kw in [
        "mainmenu_town",
        "act1_town",
        "enclave",
        "estheria",
        "town",
        "hub",
        "start",
    ] {
        if let Some(hit) = layouts
            .iter()
            .find(|l| l.starts_with("media/layouts/") && l.contains(kw))
        {
            return Some(hit.clone());
        }
    }
    for kw in ["town", "enclave", "hub", "start", "intro"] {
        if let Some(hit) = layouts.iter().find(|l| l.contains(kw)) {
            return Some(hit.clone());
        }
    }
    layouts.into_iter().next()
}

fn probe_sibling_environment(vfs: &Vfs, layout_path: &str, dict: &HashDict) -> Option<LayoutScene> {
    let norm = normalize_path(layout_path);
    let mut dir = norm.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    for _ in 0..3 {
        if dir.is_empty() {
            break;
        }
        for fname in ["environment.layout", "env.layout"] {
            let cand = format!("{dir}/{fname}");
            if vfs.exists(&cand) {
                if let Ok(raw) = vfs.read(&cand) {
                    if let Ok(scene) =
                        openrunic_formats::layout::parse_layout_bytes(&raw, &cand, Some(dict))
                    {
                        if !scene.time_of_day.is_empty() {
                            return Some(scene);
                        }
                    }
                }
            }
        }
        dir = dir.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    }
    None
}

fn apply_default_environment(world: &mut GameWorld, path: &str) {
    let lower = path.to_ascii_lowercase();
    if lower.contains("pass3")
        || lower.contains("crow")
        || lower.contains("snow")
        || lower.contains("ice")
    {
        // Crisp alpine snow lighting for Crows' Pass / frozen peaks.
        world.scene.env = EnvironmentState {
            sun_dir: Vec3::new(0.24, 0.78, -0.56).normalize_or(Vec3::Y),
            sun_color: [1.02, 1.04, 1.12],
            ambient_color: [0.80, 0.88, 1.00],
            sky_color: [0.68, 0.82, 1.00],
            ground_color: [0.46, 0.52, 0.62],
            sky_top: [0.22, 0.36, 0.62],
            sky_horizon: [0.70, 0.80, 0.92],
            fog_color: [0.64, 0.74, 0.86],
            fog_near: 38.0,
            fog_far: 92.0,
        };
        world.camera.distance = 22.0;
        world.camera.min_distance = 6.0;
        world.camera.max_distance = 48.0;
        world.camera.pitch = 46.0f32.to_radians();
        world.camera.yaw = (145.0f32).to_radians();
        world.camera.far = 104.0;
    } else if lower.contains("act2") || lower.contains("zeryphesh") || lower.contains("desert") {
        // Warm golden desert sun for Zeryphesh / Act 2.
        world.scene.env = EnvironmentState {
            sun_dir: Vec3::new(0.32, 0.84, -0.44).normalize_or(Vec3::Y),
            sun_color: [1.14, 0.98, 0.76],
            ambient_color: [0.88, 0.82, 0.72],
            sky_color: [0.88, 0.78, 0.62],
            ground_color: [0.56, 0.44, 0.32],
            sky_top: [0.28, 0.44, 0.68],
            sky_horizon: [0.88, 0.76, 0.56],
            fog_color: [0.78, 0.66, 0.48],
            fog_near: 44.0,
            fog_far: 100.0,
        };
        world.camera.distance = 22.0;
        world.camera.min_distance = 6.0;
        world.camera.max_distance = 48.0;
        world.camera.pitch = 46.0f32.to_radians();
        world.camera.yaw = (145.0f32).to_radians();
        world.camera.far = 108.0;
    } else if lower.contains("act3") || lower.contains("blight") || lower.contains("swamp") {
        // Misty emerald dusk for Act 3.
        world.scene.env = EnvironmentState {
            sun_dir: Vec3::new(0.28, 0.76, -0.58).normalize_or(Vec3::Y),
            sun_color: [0.90, 0.98, 0.82],
            ambient_color: [0.68, 0.80, 0.74],
            sky_color: [0.52, 0.68, 0.60],
            ground_color: [0.34, 0.38, 0.32],
            sky_top: [0.14, 0.24, 0.22],
            sky_horizon: [0.42, 0.56, 0.48],
            fog_color: [0.36, 0.48, 0.42],
            fog_near: 34.0,
            fog_far: 86.0,
        };
        world.camera.distance = 22.0;
        world.camera.min_distance = 6.0;
        world.camera.max_distance = 48.0;
        world.camera.pitch = 46.0f32.to_radians();
        world.camera.yaw = (145.0f32).to_radians();
        world.camera.far = 100.0;
    } else if lower.contains("act1")
        || lower.contains("town")
        || lower.contains("steppe")
        || lower.contains("overworld")
    {
        world.scene.env = EnvironmentState {
            sun_dir: Vec3::new(0.28, 0.80, -0.52).normalize_or(Vec3::Y),
            sun_color: [1.08, 1.00, 0.86],
            ambient_color: [0.84, 0.88, 0.96],
            sky_color: [0.70, 0.82, 1.00],
            ground_color: [0.48, 0.44, 0.40],
            sky_top: [0.26, 0.46, 0.76],
            sky_horizon: [0.64, 0.78, 0.92],
            fog_color: [0.56, 0.68, 0.82],
            fog_near: 42.0,
            fog_far: 96.0,
        };
        world.camera.distance = 22.0;
        world.camera.min_distance = 6.0;
        world.camera.max_distance = 48.0;
        world.camera.pitch = 46.0f32.to_radians();
        // Torchlight II isometric camera sits on the open (+X, -Z) side looking toward (-X, +Z).
        world.camera.yaw = (145.0f32).to_radians();
        world.camera.far = 108.0;
    } else {
        world.scene.env = EnvironmentState {
            sun_dir: Vec3::new(0.30, 0.82, -0.48).normalize_or(Vec3::Y),
            sun_color: [0.98, 0.92, 0.84],
            ambient_color: [0.74, 0.78, 0.88],
            sky_color: [0.58, 0.68, 0.88],
            ground_color: [0.38, 0.34, 0.32],
            sky_top: [0.10, 0.13, 0.22],
            sky_horizon: [0.22, 0.26, 0.38],
            fog_color: [0.18, 0.21, 0.30],
            fog_near: 32.0,
            fog_far: 82.0,
        };
        world.camera.distance = 20.0;
        world.camera.max_distance = 44.0;
        world.camera.pitch = 46.0f32.to_radians();
        world.camera.yaw = (145.0f32).to_radians();
        world.camera.far = 96.0;
    }
}

fn load_mesh(vfs: &Vfs, pack: Option<&PackedDataset>, path: &str) -> Result<OgreMesh, String> {
    let resolved = resolve_vfs_or_search(vfs, path);
    if let Some(pk) = pack {
        let key = resolved.as_deref().unwrap_or(path);
        if let Ok(m) = pk.read_mesh(key) {
            return Ok(m);
        }
    }
    let resolved = resolved?;
    let bytes = vfs.read(&resolved).map_err(|e| e.to_string())?;
    let mut mesh = ogre_mesh::parse_mesh(&bytes)
        .map_err(|e| format!("failed to parse mesh '{resolved}': {e}"))?;
    mesh.compact_shared_vertices();
    mesh.weld_static_vertices();
    Ok(mesh)
}

fn load_skeleton_with_anims(
    vfs: &Vfs,
    mesh_dir: &str,
    name: &str,
    extra_anim: Option<&str>,
    retarget_core: bool,
) -> Option<(String, OgreSkeleton)> {
    let norm = normalize_path(name);
    let cand = if norm.contains('/') {
        norm
    } else if !mesh_dir.is_empty() {
        format!("{mesh_dir}/{norm}")
    } else {
        norm
    };
    let resolved = resolve_vfs_or_search(vfs, &cand).ok()?;
    let bytes = vfs.read(&resolved).ok()?;
    let mut skel = ogre_skeleton::parse_skeleton(&bytes).ok()?;
    let skel_dir = resolved
        .rsplit_once('/')
        .map(|(d, _)| d)
        .unwrap_or(mesh_dir);

    let try_merge = |skel: &mut OgreSkeleton, dir: &str, fname: &str, fallback: &str| {
        if dir.is_empty() {
            return;
        }
        let p = format!("{dir}/{fname}");
        if let Ok(raw) = vfs.read(&p) {
            if let Ok(other) = ogre_skeleton::parse_skeleton(&raw) {
                skel.merge_animations_from(&other, fallback);
            }
        }
    };

    if let Some(req) = extra_anim {
        let stem = req
            .trim()
            .to_ascii_lowercase()
            .trim_end_matches(".skeleton")
            .to_string();
        if !stem.is_empty() {
            try_merge(&mut skel, skel_dir, &format!("{stem}.skeleton"), req.trim());
        }
    }
    let parent_dir = skel_dir.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    for dir in [skel_dir, parent_dir] {
        if dir.is_empty() {
            continue;
        }
        for &(fname, fallback) in SIBLING_ANIM_FILES {
            try_merge(&mut skel, dir, fname, fallback);
        }
        if skel.find_animation("Idle").is_none() {
            let mut cands = vfs.files_in_dir(dir, ".skeleton");
            cands.sort_by_key(|p| p.len());
            for p in cands {
                let base = p.rsplit('/').next().unwrap_or(&p);
                let skip = ["die", "dead", "wounded", "tied", "sit", "horse", "sleep"]
                    .iter()
                    .any(|kw| base.contains(kw));
                if base.contains("idle") && !skip {
                    if let Ok(raw) = vfs.read(&p) {
                        if let Ok(other) = ogre_skeleton::parse_skeleton(&raw) {
                            skel.merge_animations_from(&other, "Idle");
                            if skel.find_animation("Idle").is_some() {
                                break;
                            }
                        }
                    }
                }
            }
        }
        if skel.find_animation("Idle").is_some()
            && skel.find_animation("Run").is_some()
            && skel.find_animation("Attack").is_some()
        {
            break;
        }
    }
    if retarget_core {
        ensure_humanoid_core_anims(vfs, &mut skel);
    }
    Some((resolved, skel))
}

fn ensure_humanoid_core_anims(vfs: &Vfs, skel: &mut OgreSkeleton) {
    // Retarget missing core locomotion/combat clips from compatible `Bip01` humanoid donors
    // (e.g. `destroyer.skeleton` lacks its own `run.skeleton` / `attack1.skeleton` in `DATA.PAK`,
    // yet matches 49/51 `Bip01` bones with `hum_m`).
    let is_humanoid = skel.bone_handle_by_name("Bip01 L Thigh").is_some()
        || (skel.bone_handle_by_name("Bip01 Pelvis").is_some()
            && skel.bone_handle_by_name("Bip01 Spine").is_some());
    if is_humanoid
        && (skel.find_animation("Run").is_none()
            || skel.find_animation("Attack").is_none()
            || skel.find_animation("Die").is_none())
    {
        let donor_dirs = [
            "media/models/npcs/hum_m",
            "media/models/pcs/hum_m",
            "media/models/npcs/vanquishers",
            "media/models/bosses/grand_regent",
        ];
        for donor in donor_dirs {
            for &(clip_need, fname) in &[
                ("Run", "run.skeleton"),
                ("Run", "run_unarmed.skeleton"),
                ("Walk", "walk.skeleton"),
                ("Attack", "attack1.skeleton"),
                ("Attack", "staff1.skeleton"),
                ("2HAxe1", "2haxe1.skeleton"),
                ("2HSword1", "2hsword1.skeleton"),
                ("Dag_DW1", "dag_dw1.skeleton"),
                ("Staff1", "staff1.skeleton"),
                ("Pistol1", "pistol1.skeleton"),
                ("Bow1", "bow1.skeleton"),
                ("Crossbow1", "crossbow1.skeleton"),
                ("Cannon1", "cannon1.skeleton"),
                ("Hit", "gethit1.skeleton"),
                ("Hit", "hit1.skeleton"),
                ("Die", "die1.skeleton"),
            ] {
                if skel.find_animation(clip_need).is_some() {
                    continue;
                }
                let p = format!("{donor}/{fname}");
                let Ok(raw) = vfs.read(&p) else { continue };
                let Ok(other) = ogre_skeleton::parse_skeleton(&raw) else {
                    continue;
                };
                let matched = other
                    .bones
                    .iter()
                    .filter(|b| skel.bone_handle_by_name(&b.name).is_some())
                    .count();
                if matched >= 20 {
                    skel.retarget_animations_from(&other, clip_need);
                }
            }
        }
    }
}

fn resolve_vfs_or_search(vfs: &Vfs, path: &str) -> Result<String, String> {
    if let Some(r) = vfs.resolve(path) {
        return Ok(r);
    }
    let norm = normalize_path(path);
    if let Some(hit) = vfs.resolve_by_basename(&norm) {
        return Ok(hit);
    }
    let basename = norm.rsplit('/').next().unwrap_or(&norm);
    if let Some(hit) = vfs
        .search(basename)
        .into_iter()
        .find(|p| p.ends_with(basename))
    {
        return Ok(hit);
    }
    Err(format!("asset not found in VFS: {path}"))
}

fn attach_entity_skeleton(
    vfs: &Vfs,
    world: &mut GameWorld,
    mesh_dir: &str,
    skel_name: Option<&str>,
    extra_anim: Option<&str>,
    retarget_core: bool,
) -> Option<String> {
    let sn = skel_name?;
    let norm = normalize_path(sn);
    let cand = if norm.contains('/') {
        norm
    } else if !mesh_dir.is_empty() {
        format!("{mesh_dir}/{norm}")
    } else {
        norm
    };
    if let Some(resolved) = vfs.resolve(&cand) {
        if let Some(existing) = world.skeletons.get_mut(&resolved) {
            if retarget_core {
                ensure_humanoid_core_anims(vfs, existing);
            }
            return Some(resolved);
        }
    }
    let (key, skel) = load_skeleton_with_anims(vfs, mesh_dir, sn, extra_anim, retarget_core)?;
    world.skeletons.entry(key.clone()).or_insert(skel);
    Some(key)
}

fn load_mesh_preview(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    st: &mut LoaderState,
    world: &mut GameWorld,
    mesh_path: &str,
    skeleton_override: Option<&str>,
    anim_name: Option<&str>,
) -> Result<(), String> {
    let resolved = resolve_vfs_or_search(vfs, mesh_path)?;
    let mesh_dir = resolved.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let mesh = load_mesh(vfs, pack, &resolved)?;
    st.register_mesh_materials(vfs, world, mesh_dir, &mesh);

    let center = mesh.bounds.center();
    let radius = mesh
        .bounds
        .radius()
        .max(mesh.bounding_radius * 0.5)
        .max(0.5);
    let min_y = if mesh.bounds.is_valid() {
        mesh.bounds.min.y
    } else {
        center.y - radius * 0.75
    };
    let skel_ref = skeleton_override.or(mesh.skeleton_name.as_deref());
    let skel_key = attach_entity_skeleton(vfs, world, mesh_dir, skel_ref, anim_name, true);

    world.meshes.insert(resolved.clone(), mesh);
    world.scene.name = resolved.rsplit('/').next().unwrap_or(&resolved).to_string();

    // Bright neutral studio lighting so textures read crisply.
    world.scene.env = EnvironmentState {
        sun_dir: Vec3::new(0.45, 0.72, 0.52).normalize_or(Vec3::Y),
        sun_color: [1.05, 0.98, 0.90],
        ambient_color: [0.85, 0.88, 0.95],
        sky_color: [0.68, 0.76, 0.92],
        ground_color: [0.42, 0.38, 0.36],
        sky_top: [0.10, 0.13, 0.22],
        sky_horizon: [0.24, 0.28, 0.40],
        fog_color: [0.18, 0.21, 0.30],
        fog_near: (radius * 10.0).max(20.0),
        fog_far: (radius * 30.0).max(60.0),
    };

    // Subtle studio floor pad
    let pad = (radius * 2.2).max(2.0);
    world.collision.default_ground_y = min_y;
    let fv = [
        OgreVertex {
            pos: [-pad, min_y, -pad],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0, 0.0],
            color: [68, 72, 86, 255],
            ..Default::default()
        },
        OgreVertex {
            pos: [-pad, min_y, pad],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0, 1.0],
            color: [68, 72, 86, 255],
            ..Default::default()
        },
        OgreVertex {
            pos: [pad, min_y, pad],
            normal: [0.0, 1.0, 0.0],
            uv: [1.0, 1.0],
            color: [68, 72, 86, 255],
            ..Default::default()
        },
        OgreVertex {
            pos: [pad, min_y, -pad],
            normal: [0.0, 1.0, 0.0],
            uv: [1.0, 0.0],
            color: [68, 72, 86, 255],
            ..Default::default()
        },
    ];
    world
        .scene
        .push_static_geometry("preview_floor", &fv, &[0, 1, 2, 0, 2, 3], &Mat4::IDENTITY);
    world.scene.point_lights.push(PointLight::steady(
        center + Vec3::new(radius * 2.0, radius * 2.0, radius * 2.4),
        [1.0, 0.94, 0.86],
        radius * 10.0,
        1.4,
    ));
    world.scene.point_lights.push(PointLight::steady(
        center + Vec3::new(-radius * 2.2, radius * 1.2, -radius * 1.4),
        [0.62, 0.78, 1.0],
        radius * 9.0,
        0.85,
    ));

    let mut ent = Entity::new("Preview", EntityKind::Prop, Faction::Neutral, Vec3::ZERO);
    ent.mesh_key = resolved;
    ent.skeleton_key = skel_key.clone();
    ent.shadow_radius = (radius * 0.55).clamp(0.4, 3.0);
    if let Some(a) = anim_name {
        ent.anim.play(a, true, 0.0);
    } else if let Some(ref sk) = skel_key {
        if let Some(skel) = world.skeletons.get(sk) {
            if let Some(idx) = skel
                .find_animation("Idle")
                .or(if skel.animations.is_empty() {
                    None
                } else {
                    Some(0)
                })
            {
                ent.anim.play(&skel.animations[idx].name, true, 0.0);
            }
        }
    }
    world.spawn_entity(ent);
    world.camera.frame_sphere(center, radius);
    world.camera.yaw = (-18.0f32).to_radians();
    world.camera.pitch = 16.0f32.to_radians();
    world.camera.distance *= 0.80;
    world.camera.turntable_speed = 0.45;
    world.camera.free_cam = true;
    Ok(())
}

fn is_hidden_marker_mesh(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [
        "invisible",
        "collider",
        "scale_dummy",
        "scale_man",
        "scaleman",
        "human_scale",
        "ref_man",
        "refmesh",
        "placeholder",
        "editor_marker",
        "collision.mesh",
        "blocker",
        "est_m/est_m.mesh",
        "est_f/est_f.mesh",
    ]
    .iter()
    .any(|k| lower.contains(k))
}

#[allow(clippy::too_many_arguments)]
fn append_layout(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    st: &mut LoaderState,
    catalog: Option<&RoomPieceCatalog>,
    world: &mut GameWorld,
    layout: &LayoutScene,
    offset: Transform,
    diff_mult: (f32, f32),
    showcase: bool,
    cache_dir: Option<&Path>,
) {
    let t_ing = Instant::now();
    let ingest = world.scene.ingest_layout_with_catalog(layout, catalog);
    let ing_ms = t_ing.elapsed().as_secs_f32() * 1000.0;
    let offset_m = offset.to_mat4();
    let n_static = ingest.static_meshes.len();
    let n_col = ingest.collision_meshes.len();
    let n_actors = ingest.mesh_actors.len() + ingest.unit_actors.len();

    let pack_fp = pack.map_or(0u64, |pk| {
        ((pk.meshes.len() as u64) << 32) ^ (pk.textures.len() as u64) ^ 1
    });
    let cache_path = if n_static >= 16 {
        let cat_len = catalog.map(|c| c.pieces.len()).unwrap_or(0);
        let pack_hit = pack.and_then(|pk| {
            let p = scene_cache::cache_file_path(
                &pk.root.join("scenes"),
                &layout.source_path,
                n_static,
                n_col,
                cat_len,
                pack_fp,
                world.scene.weld_static,
            );
            p.is_file().then_some(p)
        });
        pack_hit.or_else(|| {
            cache_dir.map(|dir| {
                scene_cache::cache_file_path(
                    dir,
                    &layout.source_path,
                    n_static,
                    n_col,
                    cat_len,
                    pack_fp,
                    world.scene.weld_static,
                )
            })
        })
    } else {
        None
    };

    let t_sm = Instant::now();
    let loaded_from_cache = cache_path
        .as_deref()
        .filter(|p| p.is_file())
        .is_some_and(|p| scene_cache::load(p, &mut world.scene, &mut world.collision));
    if loaded_from_cache {
        eprintln!(
            "[load:sub] cache=HIT ingest={ing_ms:.0}ms restore={:.0}ms (n={n_static} col={n_col}) actors_n={n_actors}",
            t_sm.elapsed().as_secs_f32() * 1000.0,
        );
    } else {
        let mut mesh_io_ns = 0u128;
        let mut mat_reg_ns = 0u128;
        let mut push_ns = 0u128;
        for (xform, mpath, is_shadow) in ingest.static_meshes {
            let norm = normalize_path(&mpath);
            let tm0 = Instant::now();
            let mesh_arc = st.get_mesh(vfs, pack, &norm);
            mesh_io_ns += tm0.elapsed().as_nanos();
            if let Some(mesh) = mesh_arc {
                if st.registered_meshes.insert(norm.clone()) {
                    let tr0 = Instant::now();
                    let dir = norm.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                    st.register_mesh_materials(vfs, world, dir, &mesh);
                    mat_reg_ns += tr0.elapsed().as_nanos();
                }
                let tp0 = Instant::now();
                let m = offset_m * xform.to_mat4();
                world
                    .scene
                    .push_static_ogre_mesh_tagged(&mesh, &m, is_shadow);
                push_ns += tp0.elapsed().as_nanos();
            }
        }
        let sm_ms = t_sm.elapsed().as_secs_f32() * 1000.0;

        let t_col = Instant::now();
        for (xform, cpath) in ingest.collision_meshes {
            let norm = normalize_path(&cpath);
            if let Some(mesh) = st.get_mesh(vfs, pack, &norm) {
                let m = offset_m * xform.to_mat4();
                for (si, sm) in mesh.submeshes.iter().enumerate() {
                    world.collision.ingest_walkable_mesh(
                        mesh.submesh_vertices(si),
                        &sm.indices,
                        &m,
                    );
                }
            }
        }
        let col_ms = t_col.elapsed().as_secs_f32() * 1000.0;
        let saved_tag = if let Some(dir) = cache_dir.filter(|_| n_static >= 16) {
            let cat_len = catalog.map(|c| c.pieces.len()).unwrap_or(0);
            let out = scene_cache::cache_file_path(
                dir,
                &layout.source_path,
                n_static,
                n_col,
                cat_len,
                pack_fp,
                world.scene.weld_static,
            );
            let ts = Instant::now();
            if scene_cache::save(&out, &world.scene, &world.collision) {
                format!(" cache_save={:.0}ms", ts.elapsed().as_secs_f32() * 1000.0)
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        eprintln!(
            "[load:sub] ingest={ing_ms:.0}ms static={sm_ms:.0}ms (n={n_static} io={:.0} mat={:.0} push={:.0}) col={col_ms:.0}ms (n={n_col}) actors_n={n_actors}{saved_tag}",
            mesh_io_ns as f64 / 1e6,
            mat_reg_ns as f64 / 1e6,
            push_ns as f64 / 1e6,
        );
    }

    for (pos, half) in ingest.collision_boxes {
        let wp = offset_m.transform_point(pos);
        world
            .collision
            .add_aabb(wp.x - half.x, wp.x + half.x, wp.z - half.z, wp.z + half.z);
    }
    for (pos, r) in ingest.collision_circles {
        let wp = offset_m.transform_point(pos);
        world.collision.add_circle(wp.x, wp.z, r);
    }

    // Wire logic triggers, logic groups, and interactive triggerables (`0x04`).
    for (id, name, pos, extents) in ingest.triggers {
        let wp = offset_m.transform_point(pos);
        let half = Vec3::new(
            (extents.x * 0.5).max(0.5),
            (extents.y * 0.5).max(1.5),
            (extents.z * 0.5).max(0.5),
        );
        world.logic.triggers.push(TriggerBox {
            id,
            name,
            bounds: Aabb::new(wp - half, wp + half),
            once: false,
            fired: false,
            inside: false,
            target_logic_id: 0,
        });
    }
    for w in &layout.wires {
        world.logic.wires.push(LogicWire {
            source_id: w.source_guid,
            output_event: w.output_event.clone(),
            target_id: w.target_guid,
            input_event: w.input_event.clone(),
        });
    }
    for (id, name) in ingest.logic_groups {
        world.logic.groups.push(LogicGroup {
            id,
            name: name.clone(),
            op: LogicOp::Relay,
            fired: false,
            output_timelines: Vec::new(),
            output_event: name,
        });
    }
    for tr in ingest.triggerables {
        let wp = offset_m.transform_point(tr.transform.position);
        let is_portal = tr.action.eq_ignore_ascii_case("LeaveArea");
        let label = if tr.display_name.is_empty() {
            if !tr.target.is_empty() {
                tr.target.clone()
            } else {
                tr.action.clone()
            }
        } else {
            tr.display_name
        };
        if !label.is_empty() || is_portal {
            if is_portal {
                if let Some(existing) = world.scene.interactables.iter_mut().find(|x| {
                    x.action.eq_ignore_ascii_case("LeaveArea") && x.position.distance(wp) < 4.0
                }) {
                    if !label.is_empty() {
                        existing.label = label;
                    }
                    if !tr.target.is_empty() {
                        existing.target = tr.target;
                    }
                    continue;
                }
            }
            world.scene.interactables.push(Interactable {
                id: tr.id,
                label,
                action: tr.action,
                target: tr.target,
                position: wp,
                radius: if is_portal { 3.4 } else { 2.6 },
                used: false,
            });
        }
    }

    // Spawn a bounded set of hostile monsters from `0x05` spawners (skipping lootables/urns/towns/showcase).
    let (hp_mult, dmg_mult) = diff_mult;
    let is_town = layout.source_path.to_ascii_lowercase().contains("town");
    let spawn_hint = world
        .scene
        .spawns
        .first()
        .map(|s| s.transform.position)
        .or_else(|| world.scene.warps.first().map(|w| w.position));
    if !is_town && !showcase {
        let mut spawned_foes = world
            .entities
            .iter()
            .filter(|e| e.kind == EntityKind::Monster)
            .count();
        let max_foes = 12usize;
        for sp in ingest.spawners {
            if spawned_foes >= max_foes {
                break;
            }
            let up = sp.spawn_class.to_ascii_uppercase();
            if [
                "LOOTABLE",
                "BREAKABLE",
                "URN",
                "CHEST",
                "CRATE",
                "BARREL",
                "PROP",
                "SHRINE",
                "GOLD",
                "POTION",
            ]
            .iter()
            .any(|k| up.contains(k))
            {
                continue;
            }
            let wp = offset_m.transform_point(sp.transform.position);
            if spawn_hint.is_some_and(|sh| sh.distance(wp) < 8.5) {
                continue;
            }
            let mpath = if up.contains("ARCHER") || up.contains("RANGED") || up.contains("MAGE") {
                "media/models/monsters/goblins/goblin_winter_ranged01.mesh"
            } else if up.contains("CHAMP") || up.contains("BOSS") {
                "media/models/monsters/goblins/goblin_winter_champ.mesh"
            } else {
                "media/models/monsters/goblins/goblin_winter_melee01.mesh"
            };
            if !world.meshes.contains_key(mpath) {
                if let Some(m) = st.get_mesh(vfs, pack, mpath) {
                    let dir = mpath.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                    st.register_mesh_materials(vfs, world, dir, &m);
                    world.meshes.insert(mpath.to_string(), (*m).clone());
                } else {
                    continue;
                }
            }
            let skel_name = world
                .meshes
                .get(mpath)
                .and_then(|m| m.skeleton_name.clone());
            let dir = mpath.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            let skel_key =
                attach_entity_skeleton(vfs, world, dir, skel_name.as_deref(), None, false);
            let gy = world.collision.sample_ground_y_near(wp.x, wp.z, wp.y);
            let mut foe = Entity::new(
                sp.spawn_class.clone(),
                EntityKind::Monster,
                Faction::Hostile,
                Vec3::new(wp.x, gy, wp.z),
            );
            foe.mesh_key = mpath.to_string();
            foe.skeleton_key = skel_key.clone();
            foe.layout_guid = sp.id;
            foe.hp = 60.0 * hp_mult;
            foe.max_hp = 60.0 * hp_mult;
            foe.damage = 12.0 * dmg_mult;
            foe.move_speed = 4.2;
            foe.shadow_radius = 0.65;
            if let Some(ref sk) = skel_key {
                if let Some(skel) = world.skeletons.get(sk) {
                    if let Some(idx) = skel.find_animation("Idle") {
                        foe.anim.play(&skel.animations[idx].name, true, 0.0);
                        foe.anim.time = spawned_foes as f32 * 0.53;
                    }
                }
            }
            world.spawn_entity(foe);
            spawned_foes += 1;
        }
    }

    let handheld_pool = world.particles.capacity() <= 300;
    let max_emitters = if handheld_pool { 18usize } else { 42usize };
    let max_lights = if handheld_pool { 16usize } else { 32usize };
    let rate_scale = if handheld_pool { 0.65 } else { 1.0 };
    for (xform, pfile) in ingest.particles {
        let lower = pfile.to_ascii_lowercase();
        if [
            "puddle",
            "cloud",
            "leaf",
            "leaves",
            "waterrings",
            "riversparkle",
            "_none",
        ]
        .iter()
        .any(|k| lower.contains(k))
        {
            continue;
        }
        let wp = offset_m.transform_point(xform.position);
        let is_fire = ["fire", "torch", "brazier", "flame", "ember", "camp"]
            .iter()
            .any(|k| lower.contains(k));
        let is_lamp = lower.contains("lamp") || lower.contains("lantern");
        let is_portal =
            lower.contains("portal") || lower.contains("exit") || lower.contains("warp");
        let is_arcane = is_portal
            || ["aura", "healing", "crystal", "firefl", "glow", "rune"]
                .iter()
                .any(|k| lower.contains(k));
        let is_mist =
            lower.contains("waterfall") || lower.contains("mist") || lower.contains("splash");
        let is_weather = lower.contains("snow") || lower.contains("rain");

        // Try real parsed TL2 binary particle `.LAYOUT` (or OGRE `.particle`) first.
        let mut spawned_from_data = false;
        if !is_weather && world.particles.emitters.len() < max_emitters {
            let defs = st.get_particle_defs(vfs, &pfile);
            if !defs.is_empty() {
                // Keep at most 1 (handheld) or 2 (desktop) primary emitters per placement.
                let take_n = if handheld_pool { 1 } else { 2 };
                for def in defs.iter().take(take_n) {
                    if world.particles.emitters.len() >= max_emitters {
                        break;
                    }
                    world
                        .particles
                        .emitters
                        .push(ParticleEmitter::from_def(wp, def, rate_scale));
                    spawned_from_data = true;
                }
            }
        }
        if is_weather {
            if world.weather_emitter.is_none() && world.particles.emitters.len() < max_emitters {
                let mut em = ParticleEmitter::snow(wp + Vec3::new(0.0, 7.5, 0.0));
                if lower.contains("rain") {
                    em.base_vel = Vec3::new(-0.4, -7.5, 0.2);
                    em.color_start = [0.72, 0.84, 1.0, 0.45];
                    em.lifetime_min = 0.8;
                    em.lifetime_max = 1.4;
                }
                em.rate *= rate_scale;
                world.weather_emitter = Some(world.particles.emitters.len());
                world.particles.emitters.push(em);
            }
            continue;
        }
        if is_fire {
            if !spawned_from_data && world.particles.emitters.len() < max_emitters {
                let mut em = ParticleEmitter::torch_fire(wp);
                em.rate = 14.0 * rate_scale;
                world.particles.emitters.push(em);
            }
            if world.scene.point_lights.len() < max_lights {
                world.scene.point_lights.push(PointLight {
                    position: wp + Vec3::new(0.0, 0.4, 0.0),
                    color: [1.0, 0.68, 0.28],
                    radius: 8.5,
                    base_intensity: 1.05,
                    intensity: 1.05,
                    flicker_amp: 0.14,
                    flicker_speed: 6.5,
                    phase: wp.x * 0.37 + wp.z * 0.19,
                });
            }
        } else if is_lamp {
            if world.scene.point_lights.len() < max_lights {
                world.scene.point_lights.push(PointLight {
                    position: wp,
                    color: [1.0, 0.78, 0.44],
                    radius: 7.5,
                    base_intensity: 0.75,
                    intensity: 0.75,
                    flicker_amp: 0.06,
                    flicker_speed: 4.2,
                    phase: wp.x * 0.23 + wp.z * 0.41,
                });
            }
            if !spawned_from_data && world.particles.emitters.len() < max_emitters {
                let mut em = ParticleEmitter::arcane_wisps(wp);
                em.rate = 3.5;
                em.spread = 0.18;
                em.size_start = 0.18;
                em.size_end = 0.02;
                em.color_start = [1.0, 0.86, 0.48, 0.55];
                em.color_end = [1.0, 0.52, 0.14, 0.0];
                world.particles.emitters.push(em);
            }
        } else if is_arcane {
            if !spawned_from_data && world.particles.emitters.len() < max_emitters {
                let mut em = ParticleEmitter::arcane_wisps(wp);
                em.rate = 8.0;
                if lower.contains("healing") {
                    em.color_start = [0.35, 1.0, 0.58, 0.85];
                    em.color_end = [0.18, 0.72, 0.42, 0.0];
                } else if lower.contains("regent") {
                    em.color_start = [1.0, 0.88, 0.42, 0.75];
                    em.color_end = [0.95, 0.62, 0.18, 0.0];
                }
                world.particles.emitters.push(em);
            }
            if world.scene.point_lights.len() < max_lights
                && (lower.contains("crystal") || lower.contains("exit") || lower.contains("portal"))
            {
                world.scene.point_lights.push(PointLight::steady(
                    wp + Vec3::new(0.0, 0.6, 0.0),
                    [0.36, 0.84, 1.0],
                    9.0,
                    0.85,
                ));
            }
        } else if is_mist
            && !spawned_from_data
            && world.particles.capacity() > 300
            && world.particles.emitters.len() < max_emitters
        {
            world.particles.emitters.push(ParticleEmitter {
                position: wp,
                rate: 6.0,
                accum: 0.0,
                spread: 1.2,
                base_vel: Vec3::new(0.0, 0.55, 0.0),
                vel_jitter: Vec3::new(0.5, 0.35, 0.5),
                lifetime_min: 0.9,
                lifetime_max: 1.7,
                size_start: 0.9,
                size_end: 1.8,
                color_start: [0.80, 0.88, 0.96, 0.22],
                color_end: [0.80, 0.88, 0.96, 0.0],
                gravity: -0.05,
                additive: false,
                enabled: true,
                ttl: None,
            });
        }
    }

    let mut actor_count = 0usize;
    for (xform, label, mpath, anim, kind) in ingest.mesh_actors {
        let norm = normalize_path(&mpath);
        if is_hidden_marker_mesh(&norm) {
            continue;
        }
        let wx = offset.mul_transform(&xform);
        let (ek, fac, has_shadow) = match kind {
            LayoutObjectKind::Monster => (EntityKind::Monster, Faction::Hostile, true),
            LayoutObjectKind::Npc => (EntityKind::Npc, Faction::Neutral, true),
            _ => (EntityKind::Prop, Faction::Neutral, false),
        };
        if ek == EntityKind::Monster
            && (showcase || spawn_hint.is_some_and(|sh| sh.distance(wx.position) < 6.0))
        {
            continue;
        }
        let dir = norm
            .rsplit_once('/')
            .map(|(d, _)| d)
            .unwrap_or("")
            .to_string();
        let mesh_opt = if world.meshes.contains_key(&norm) {
            Some(())
        } else if let Some(m) = st.get_mesh(vfs, pack, &norm) {
            st.register_mesh_materials(vfs, world, &dir, &m);
            world.meshes.insert(norm.clone(), (*m).clone());
            Some(())
        } else {
            None
        };
        if mesh_opt.is_none() {
            continue;
        }
        let skel_name = world
            .meshes
            .get(&norm)
            .and_then(|m| m.skeleton_name.clone());
        let skel_key = if ek != EntityKind::Prop || anim.is_some() {
            attach_entity_skeleton(
                vfs,
                world,
                &dir,
                skel_name.as_deref(),
                anim.as_deref(),
                false,
            )
        } else {
            None
        };
        let label_lower = label.to_ascii_lowercase();
        let mut ent = Entity::new(label, ek, fac, wx.position);
        ent.transform = wx;
        let fwd = wx.rotation.rotate_vec3(Vec3::Z);
        ent.facing_yaw = fwd.x.atan2(fwd.z);
        ent.mesh_key = norm;
        ent.skeleton_key = skel_key.clone();
        ent.shadow_radius = if has_shadow { 0.72 } else { 0.0 };
        if label_lower.contains("nospeak") || ek != EntityKind::Npc {
            ent.can_talk = false;
        }
        if label_lower.contains("dummy") {
            ent.hp = 9999.0;
            ent.max_hp = 9999.0;
            ent.move_speed = 0.0;
            ent.damage = 0.0;
            ent.can_talk = false;
            ent.faction = Faction::Neutral;
        } else if ek == EntityKind::Monster {
            ent.hp = 50.0 * hp_mult;
            ent.max_hp = 50.0 * hp_mult;
            ent.damage = 9.0 * dmg_mult;
            ent.move_speed = 3.8;
        }
        if let Some(ref a) = anim {
            ent.anim.play(a, true, 0.0);
        } else if let Some(ref sk) = skel_key {
            if let Some(skel) = world.skeletons.get(sk) {
                if let Some(idx) = skel.find_animation("Idle") {
                    ent.anim.play(&skel.animations[idx].name, true, 0.0);
                    // Slightly offset NPC idle phases so towns feel alive.
                    ent.anim.time = (actor_count as f32) * 0.37;
                }
            }
        }
        world.spawn_entity(ent);
        actor_count += 1;
    }

    for (xform, upath, kind) in ingest.unit_actors {
        if let Ok(tpl) = UnitTemplate::load(vfs, &upath, Some(HashDict::builtin())) {
            let (ek, fac) = match kind {
                LayoutObjectKind::Monster => (EntityKind::Monster, Faction::Hostile),
                _ => (EntityKind::Npc, Faction::Neutral),
            };
            let wx = offset.mul_transform(&xform);
            let mut ent = Entity::from_template(tpl, ek, fac, wx.position);
            if is_hidden_marker_mesh(&ent.mesh_key) {
                continue;
            }
            if !ent.mesh_key.is_empty() && !world.meshes.contains_key(&ent.mesh_key) {
                if let Ok(m) = load_mesh(vfs, pack, &ent.mesh_key) {
                    let dir = ent
                        .mesh_key
                        .rsplit_once('/')
                        .map(|(d, _)| d)
                        .unwrap_or("")
                        .to_string();
                    st.register_mesh_materials(vfs, world, &dir, &m);
                    let skel_ref = ent.skeleton_key.clone().or_else(|| m.skeleton_name.clone());
                    ent.skeleton_key =
                        attach_entity_skeleton(vfs, world, &dir, skel_ref.as_deref(), None, false);
                    world.meshes.insert(ent.mesh_key.clone(), m);
                }
            }
            let fwd = wx.rotation.rotate_vec3(Vec3::Z);
            ent.facing_yaw = fwd.x.atan2(fwd.z);
            ent.transform.rotation = wx.rotation;
            world.spawn_entity(ent);
        }
    }
}

pub fn apply_opened_props(world: &mut GameWorld, opened_props: &[u64]) {
    if opened_props.is_empty() {
        return;
    }
    for it in &mut world.scene.interactables {
        if !it.action.eq_ignore_ascii_case("LeaveArea") && opened_props.contains(&it.id) {
            it.used = true;
        }
    }
}

fn finalize_world_spawn(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    st: &mut LoaderState,
    world: &mut GameWorld,
    profile: &PlayerProfile,
    showcase: bool,
) {
    let spawn_pos = world
        .scene
        .spawns
        .first()
        .map(|s| s.transform.position)
        .or_else(|| world.scene.warps.first().map(|w| w.position))
        .or_else(|| {
            world
                .entities
                .iter()
                .find(|e| e.kind == EntityKind::Npc)
                .map(|e| e.transform.position)
        })
        .or_else(|| {
            world
                .entities
                .iter()
                .find(|e| e.transform.position.y > -20.0 && e.transform.position.y < 80.0)
                .map(|e| e.transform.position)
        })
        .or_else(|| world.collision.nearest_walkable_to(Vec3::ZERO))
        .unwrap_or(Vec3::ZERO);
    world.collision.default_ground_y = spawn_pos.y;
    let grounded = Vec3::new(
        spawn_pos.x,
        world
            .collision
            .sample_ground_y_near(spawn_pos.x, spawn_pos.z, spawn_pos.y),
        spawn_pos.z,
    );
    world.showcase_mode = showcase;
    let mut player_yaw = (-45.0f32).to_radians();
    if showcase {
        if let (Some(cp), Some(ct)) = (world.scene.camera_pos, world.scene.camera_target) {
            let d = cp - ct;
            let dist = d.length().max(0.5);
            world.camera.target = ct;
            world.camera.distance = dist;
            world.camera.pitch = (d.y / dist).clamp(-0.98, 0.98).asin();
            world.camera.yaw = d.x.atan2(d.z);
            world.camera.min_distance = 1.0;
            world.camera.fov_y_deg = 38.0;
            // Shift camera target left so hero & pet sit cleanly in the unobstructed right half.
            let right = world.camera.right();
            world.camera.target -= right * 1.32;
            let to_cam = world.camera.eye() - grounded;
            player_yaw = to_cam.x.atan2(to_cam.z);
        } else {
            world.camera.target = grounded + Vec3::new(0.0, 1.1, 0.0);
            world.camera.distance = 8.5;
            world.camera.pitch = 16.0f32.to_radians();
            let to_cam = world.camera.eye() - grounded;
            player_yaw = to_cam.x.atan2(to_cam.z);
        }
    } else {
        world.camera.target = grounded + Vec3::new(0.0, 1.1, 0.0);
        if world.scene.bounds.is_valid() && world.scene.spawns.is_empty() {
            let r = world.scene.bounds.radius();
            if r < 24.0 {
                world.camera.distance = (r * 0.85).clamp(10.0, 22.0);
            }
        }
    }

    spawn_or_replace_player_and_pet_inner(
        vfs,
        pack,
        st,
        world,
        profile,
        Some(grounded),
        Some(player_yaw),
    );
    world.profile.mark_visited(&world.scene.name);
    if !showcase {
        world.fog = FogOfWar::from_bounds(&world.scene.bounds, 4.0);
        world.fog.reveal(grounded, 14.0);
        let lp = world.scene.source_path.to_ascii_lowercase();
        if (lp.contains("pass3") || lp.contains("crow")) && world.weather_emitter.is_none() {
            let mut em = ParticleEmitter::snow(grounded + Vec3::new(0.0, 7.5, 0.0));
            if world.particles.capacity() <= 300 {
                em.rate *= 0.6;
            }
            world.weather_emitter = Some(world.particles.emitters.len());
            world.particles.emitters.push(em);
        }
        // Subtle portal glow wisps at active zone exits when none were emitted nearby.
        let warp_positions: Vec<Vec3> = world.scene.warps.iter().map(|w| w.position).collect();
        for wp in warp_positions.into_iter().take(4) {
            let has_near = world
                .particles
                .emitters
                .iter()
                .any(|e| e.position.distance_sq(wp) < 16.0);
            if !has_near && world.particles.emitters.len() < 28 {
                let mut em =
                    ParticleEmitter::portal(wp + Vec3::new(0.0, 0.4, 0.0), [0.35, 0.85, 1.0]);
                if world.particles.capacity() <= 300 {
                    em.rate *= 0.6;
                }
                world.particles.emitters.push(em);
            }
        }
        // Promote ~1 in 6 monsters in pass2/pass3 to Champion tier for loot & combat variety.
        if lp.contains("pass2") || lp.contains("pass3") {
            let mut seen_m = 0usize;
            for e in &mut world.entities {
                if e.kind == EntityKind::Monster && e.is_alive() && e.damage > 0.0 {
                    seen_m += 1;
                    if seen_m == 3 || (seen_m > 3 && seen_m.is_multiple_of(6)) {
                        e.promote_tier(MonsterTier::Champion);
                        if !e.name.starts_with("Champion ") {
                            e.name = format!("Champion {}", e.name);
                        }
                    }
                }
            }
        }
        // Ensure every Act town (Act 1–4) and the Mapworks hub have reachable service NPCs
        // (Shop/Stash, Enchanter, Gambler, Transmuter, Skill Respec Mystic, Bounty Board,
        // and Fishing Hole) near spawn.
        if zone_is_town(&lp) {
            // Keep all town hubs (Acts 1-4 & Mapworks) strictly peaceful safe zones.
            world
                .entities
                .retain(|e| !(e.kind == EntityKind::Monster && e.faction == Faction::Hostile));
            spawn_town_service_npc_if_missing(
                vfs,
                pack,
                st,
                world,
                grounded,
                &["merchant", "vendor", "quartermaster", "trader", "smith"],
                "Enclave Quartermaster",
                "media/models/npcs/destroyer/destroyer.mesh",
                Vec3::new(2.2, 0.0, 3.6),
            );
            spawn_town_service_npc_if_missing(
                vfs,
                pack,
                st,
                world,
                grounded,
                &["enchanter", "borris"],
                "Borris the Enchanter",
                "media/models/npcs/est_m/grand_regent/grand_regent.mesh",
                Vec3::new(-3.4, 0.0, 2.2),
            );
            spawn_town_service_npc_if_missing(
                vfs,
                pack,
                st,
                world,
                grounded,
                &["gambler", "basko"],
                "Basko the Gambler",
                "media/models/npcs/est_m/npc_esm_town_01.mesh",
                Vec3::new(-1.6, 0.0, 4.8),
            );
            spawn_town_service_npc_if_missing(
                vfs,
                pack,
                st,
                world,
                grounded,
                &["transmut", "stoker"],
                "Professor Stoker (Transmuter)",
                "media/models/npcs/blacksmith/blacksmith.mesh",
                Vec3::new(-5.6, 0.0, 1.6),
            );
            spawn_town_service_npc_if_missing(
                vfs,
                pack,
                st,
                world,
                grounded,
                &["jurick", "dissolv", "gem"],
                "Jurick the Dissolver",
                if vfs.exists("media/models/npcs/est_m/npc_esm_town_02.mesh") {
                    "media/models/npcs/est_m/npc_esm_town_02.mesh"
                } else {
                    "media/models/npcs/est_m/npc_esm_town_01.mesh"
                },
                Vec3::new(-4.6, 0.0, -2.6),
            );
            spawn_town_service_npc_if_missing(
                vfs,
                pack,
                st,
                world,
                grounded,
                &["respec", "mystic"],
                "Enclave Respec Mystic",
                "media/models/npcs/est_f/npc_esf_town_02.mesh",
                Vec3::new(0.4, 0.0, 4.6),
            );
            spawn_town_service_npc_if_missing(
                vfs,
                pack,
                st,
                world,
                grounded,
                &["bounty", "commander", "vale"],
                "Commander Vale (Bounty Board)",
                "media/models/npcs/vanquishers/hum_vanquisher_01.mesh",
                Vec3::new(4.2, 0.0, 2.0),
            );
            if lp.contains("maproom") {
                spawn_town_service_npc_if_missing(
                    vfs,
                    pack,
                    st,
                    world,
                    grounded,
                    &["mapworks", "cartographer"],
                    "Mapworks Cartographer",
                    "media/models/npcs/est_m/grand_regent/grand_regent.mesh",
                    Vec3::new(0.0, 0.0, -3.5),
                );
            }
            // Guarantee a town Fishing Hole interactable nearby.
            if !world
                .scene
                .interactables
                .iter()
                .any(|it| it.action.eq_ignore_ascii_case("Fish"))
            {
                let fp = grounded + Vec3::new(4.8, 0.0, -2.6);
                let gy = world.collision.sample_ground_y_near(fp.x, fp.z, grounded.y);
                world
                    .scene
                    .interactables
                    .push(openrunic_world::scene::Interactable {
                        id: 0xF154_0001,
                        position: Vec3::new(fp.x, gy, fp.z),
                        radius: 2.8,
                        label: "Fishing Hole".into(),
                        action: "Fish".into(),
                        target: String::new(),
                        used: false,
                    });
            }
        } else {
            // Populate Act 1–4 overworlds, dungeons, boss rooms, Phase Beast rooms & Mapworks maps.
            populate_zone_encounters(vfs, pack, st, world, grounded, profile, &lp);
        }
        hydrate_world_quests(vfs, world);
    }
}

/// Apply zone-level HP, damage, AI role, elemental armor, Champion affix & Boss profile scaling
/// uniformly to layout-spawned hostile monsters.
fn scale_existing_zone_monsters(world: &mut GameWorld, hp_scale: f32, dmg_scale: f32) {
    let base_arm = ((hp_scale - 1.0) * 28.0).clamp(0.0, 160.0);
    for e in &mut world.entities {
        if e.kind == EntityKind::Monster && e.faction == Faction::Hostile {
            if (hp_scale - 1.0).abs() > 1e-3 || (dmg_scale - 1.0).abs() > 1e-3 {
                e.max_hp = (e.max_hp * hp_scale).max(10.0);
                e.hp = e.max_hp;
                e.damage = (e.damage * dmg_scale).max(2.0);
            }
            if e.ai_role == openrunic_world::MonsterAiRole::Melee {
                e.ai_role = openrunic_world::MonsterAiRole::infer("", &e.name, &e.mesh_key);
            }
            if e.phys_armor <= 0.1 {
                e.phys_armor = base_arm
                    * if e.tier == MonsterTier::Boss {
                        1.4
                    } else {
                        1.0
                    };
            }
            if e.tier == MonsterTier::Champion && e.elite_affix.is_none() {
                e.elite_affix = Some(openrunic_world::EliteAffix::from_seed(
                    (e.id as u64).wrapping_mul(1103515245) ^ e.name.len() as u64,
                ));
            }
            if e.tier == MonsterTier::Boss
                && e.boss_profile == openrunic_world::BossProfile::Generic
            {
                e.boss_profile = openrunic_world::BossProfile::from_name(&e.name);
            }
        }
    }
}

/// Populate Act 1–4 dungeons, overworlds, boss arenas, Phase Beast rooms, and Mapworks maps
/// with authentic Act monsters, Champions, Bosses, traps, destructibles, chests, and portals.
fn populate_zone_encounters(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    st: &mut LoaderState,
    world: &mut GameWorld,
    origin: Vec3,
    profile: &PlayerProfile,
    lp: &str,
) {
    let act = act_for_zone(lp);
    let is_boss_room = lp.contains("pass3")
        || lp.contains("crow")
        || lp.contains("esthshrine")
        || lp.contains("wellspring")
        || lp.contains("manticore")
        || lp.contains("genie")
        || lp.contains("vaultofsouls")
        || lp.contains("warforge")
        || lp.contains("alchemist")
        || lp.contains("finalboss")
        || lp.contains("tarroch");
    let is_dungeon = lp.contains("defiledcrypt")
        || lp.contains("catacomb")
        || lp.contains("esthshrine")
        || lp.contains("scrapworks")
        || lp.contains("clockwork")
        || lp.contains("dwarvenlab")
        || lp.contains("rottingcrypt")
        || lp.contains("desert_caves")
        || lp.contains("phasebeast")
        || lp.contains("phase_beast")
        || lp.contains("maproom_catacomb");
    let is_overworld_extra = lp.contains("frosted")
        || lp.contains("ossean")
        || lp.contains("salt_barren")
        || lp.contains("blightbog")
        || lp.contains("sundered");

    // Act-specific authentic monster rosters from DATA.PAK.
    let (monster_meshes, monster_label): (&[&str], &str) =
        if lp.contains("phasebeast") || lp.contains("phase_beast") {
            (
                &[
                    "media/models/monsters/bat/bat_spectral.mesh",
                    "media/models/monsters/cultists/caster/cultist_caster.mesh",
                    "media/models/monsters/bone_golem/bone_golem_glow.mesh",
                ],
                "Phase Fiend",
            )
        } else if act == 4 {
            (
                &[
                    "media/models/monsters/automatons/gen2/automaton_gen2_rusted.mesh",
                    "media/models/monsters/cultists/assassin/assassin.mesh",
                    "media/models/monsters/bone_golem/bone_golem_glow.mesh",
                    "media/models/monsters/bat/bat_fire.mesh",
                ],
                "Clockwork Sentinel",
            )
        } else if act == 3 {
            (
                &[
                    "media/models/monsters/automatons/gen1/automaton_gen1.mesh",
                    "media/models/monsters/blightslug/blightslug.mesh",
                    "media/models/monsters/cultists/brute/cultist_brute.mesh",
                    "media/models/monsters/cultists/caster/cultist_caster.mesh",
                ],
                "Grunnheim Ravager",
            )
        } else if act == 2 {
            (
                &[
                    "media/models/monsters/basilisk/basilisk.mesh",
                    "media/models/monsters/chakawary/chakawary.mesh",
                    "media/models/monsters/bone_golem/bone_golem.mesh",
                    "media/models/monsters/crab/crab01.mesh",
                ],
                "Desert Marauder",
            )
        } else if lp.contains("defiledcrypt") || lp.contains("catacomb") {
            (
            &[
                "media/models/monsters/corrupted_sturmbeorn/sturm_undead/sturm_undead_melee.mesh",
                "media/models/monsters/corrupted_sturmbeorn/sturm_undead/sturm_undead_armored.mesh",
            ],
            "Crypt Undead",
        )
        } else {
            (
                &[
                    "media/models/monsters/corrupted_sturmbeorn/c_sturm_melee/sturm_melee.mesh",
                    "media/models/monsters/corrupted_sturmbeorn/c_sturm_caster/sturm_caster.mesh",
                ],
                "Corrupted Sturmbeorn",
            )
        };

    // Scale monster level & stats by zone recommendation + difficulty + NG+ cycle.
    let zone_lvl = zone_recommended_level(lp, profile.ng_plus).max(profile.level);
    let act_hp_scale = 1.0 + (zone_lvl.saturating_sub(1) as f32) * 0.14;
    let act_dmg_scale = 1.0 + (zone_lvl.saturating_sub(1) as f32) * 0.10;
    let (hp_mult, dmg_mult) = profile.difficulty_multipliers();

    // Scale monsters already spawned from `.layout` spawners consistently with zone level & NG+
    // so later Acts, NG+, and Mapworks modifier ratios apply uniformly across all encounters.
    scale_existing_zone_monsters(world, act_hp_scale, act_dmg_scale);

    let existing_hostiles = world
        .entities
        .iter()
        .filter(|e| e.kind == EntityKind::Monster && e.faction == Faction::Hostile)
        .count();
    if (is_dungeon || is_overworld_extra || is_boss_room) && existing_hostiles < 5 {
        let mut spawned = 0usize;
        for (idx, &(r, deg)) in [
            (7.5f32, 20.0f32),
            (9.2, 82.0),
            (10.8, 148.0),
            (12.2, 215.0),
            (13.6, 288.0),
            (15.0, 342.0),
        ]
        .iter()
        .enumerate()
        {
            let rad = deg.to_radians();
            let cx = origin.x + rad.cos() * r;
            let cz = origin.z + rad.sin() * r;
            let Some(gy) = world
                .collision
                .try_sample_walkable(cx, cz, origin.y, 2.2, 2.2)
            else {
                continue;
            };
            let Some(mpath) = monster_meshes
                .iter()
                .cycle()
                .nth(idx)
                .copied()
                .filter(|p| vfs.exists(p))
            else {
                continue;
            };
            let pos = Vec3::new(cx, gy, cz);
            let is_champ = spawned == 2;
            let display_name = if is_champ {
                format!("Champion {monster_label}")
            } else {
                monster_label.to_string()
            };
            if spawn_named_monster(
                vfs,
                pack,
                st,
                world,
                mpath,
                &display_name,
                pos,
                origin,
                38.0 * act_hp_scale * hp_mult,
                7.2 * act_dmg_scale * dmg_mult,
                if is_champ {
                    MonsterTier::Champion
                } else {
                    MonsterTier::Normal
                },
            ) {
                spawned += 1;
            }
        }
    }

    // Spawn the Act/Zone Boss if this zone owns a signature boss encounter.
    if !world.entities.iter().any(|e| e.tier == MonsterTier::Boss) {
        let boss_spec: Option<(&str, &[&str], f32, f32)> = if lp.contains("finalboss") {
            Some((
                "The Netherlord",
                &[
                    "media/models/bosses/boss_netherim/boss_netherim.mesh",
                    "media/models/bosses/ordraake/ordraake.mesh",
                    "media/models/bosses/alric/alric.mesh",
                ],
                165.0 * act_hp_scale,
                16.0 * act_dmg_scale,
            ))
        } else if lp.contains("alchemist") {
            Some((
                "Dark Alchemist",
                &[
                    "media/models/bosses/dark_alch/dark_alch.mesh",
                    "media/models/bosses/alric/alric.mesh",
                    "media/models/bosses/boss_netherim/boss_netherim.mesh",
                ],
                145.0 * act_hp_scale,
                15.0 * act_dmg_scale,
            ))
        } else if lp.contains("warforge") {
            Some((
                "Ember Colossus",
                &[
                    "media/models/bosses/ember_colossus/ember_colossus.mesh",
                    "media/models/bosses/boss_robot/boss_robot.mesh",
                    "media/models/bosses/boss_sturm/boss_sturm.mesh",
                ],
                135.0 * act_hp_scale,
                14.5 * act_dmg_scale,
            ))
        } else if lp.contains("vaultofsouls") {
            Some((
                "Siege Artificer",
                &[
                    "media/models/bosses/guardian_siege/guardian_siege.mesh",
                    "media/models/bosses/boss_robot/boss_robot.mesh",
                    "media/models/bosses/boss_ezrohir/boss_ezrohir.mesh",
                ],
                130.0 * act_hp_scale,
                14.0 * act_dmg_scale,
            ))
        } else if lp.contains("genie") {
            Some((
                "Mana Guardian",
                &[
                    "media/models/bosses/guardian_mana/guardian_mana.mesh",
                    "media/models/bosses/guardian_air/guardian_air.mesh",
                    "media/models/bosses/boss_wraith/boss_wraith.mesh",
                ],
                120.0 * act_hp_scale,
                13.5 * act_dmg_scale,
            ))
        } else if lp.contains("manticore") {
            Some((
                "Manticore",
                &[
                    "media/models/bosses/boss_ezrohir/boss_ezrohir.mesh",
                    "media/models/bosses/boss_dragon/boss_dragon.mesh",
                    "media/models/bosses/troll_king/troll_king.mesh",
                ],
                115.0 * act_hp_scale,
                13.0 * act_dmg_scale,
            ))
        } else if lp.contains("tarroch") {
            Some((
                "Tarroch the Undying",
                &[
                    "media/models/bosses/boss_dragon/boss_dragon.mesh",
                    "media/models/bosses/boss_netherim/boss_netherim.mesh",
                ],
                185.0 * act_hp_scale,
                17.0 * act_dmg_scale,
            ))
        } else if lp.contains("esthshrine") || lp.contains("wellspring") {
            Some((
                "Corrupted Regent",
                &[
                    "media/models/bosses/grand_regent/grand_regent.mesh",
                    "media/models/bosses/alric/alric.mesh",
                    "media/models/bosses/boss_netherim/boss_netherim.mesh",
                ],
                120.0,
                14.0,
            ))
        } else if lp.contains("pass3") || lp.contains("crow") {
            Some((
                "General Grell",
                &[
                    "media/models/bosses/boss_sturm/boss_sturm.mesh",
                    "media/models/bosses/troll_king/troll_king.mesh",
                    "media/models/bosses/bloatfang/bloatfang.mesh",
                ],
                78.0,
                11.0,
            ))
        } else if is_dungeon {
            Some((
                "Dungeon Warden",
                &[
                    "media/models/bosses/bloatfang/bloatfang.mesh",
                    "media/models/bosses/boss_wraith/boss_wraith.mesh",
                    "media/models/bosses/boss_sturm/boss_sturm.mesh",
                ],
                96.0 * act_hp_scale,
                12.0 * act_dmg_scale,
            ))
        } else {
            None
        };
        if let Some((bname, meshes, bhp, bdmg)) = boss_spec {
            spawn_act1_boss(
                vfs, pack, st, world, origin, profile, bname, meshes, bhp, bdmg,
            );
        }
    }

    // Add smashable barrels/urns in every combat zone so melee/skills burst crates for gold & loot.
    if world.logic.destructibles.is_empty() {
        for (i, &(ox, oz)) in [
            (3.4f32, -3.2f32),
            (-4.0, -2.5),
            (5.5, 2.2),
            (-5.2, 4.4),
            (2.2, 6.2),
        ]
        .iter()
        .enumerate()
        {
            let cx = origin.x + ox;
            let cz = origin.z + oz;
            let gy = world.collision.sample_ground_y_near(cx, cz, origin.y);
            world
                .logic
                .destructibles
                .push(openrunic_world::DestructibleProp {
                    id: 0xB477_0000 + i as u64,
                    label: if act >= 3 {
                        "Ember Crate".into()
                    } else {
                        "Wooden Barrel".into()
                    },
                    pos: Vec3::new(cx, gy, cz),
                    radius: 1.05,
                    broken: false,
                    loot_tier: act,
                });
        }
    }

    // Add environmental traps inside dungeons & Clockwork Core (floor spikes / flame jets / poison vents).
    if (is_dungeon || lp.contains("clockwork")) && world.logic.traps.is_empty() {
        let (tname, elem) = if act == 4 || lp.contains("warforge") {
            ("Flame Jet", 1u8)
        } else if act == 3 {
            ("Blight Vent", 4u8)
        } else {
            ("Floor Spikes", 0u8)
        };
        for (i, &(ox, oz, phase)) in [(4.2f32, 4.5f32, 0.0f32), (-4.5, -5.0, 1.8)]
            .iter()
            .enumerate()
        {
            let cx = origin.x + ox;
            let cz = origin.z + oz;
            if let Some(gy) = world
                .collision
                .try_sample_walkable(cx, cz, origin.y, 1.8, 1.8)
            {
                world.logic.traps.push(openrunic_world::WorldTrap {
                    id: 0x77A9_0000 + i as u64,
                    name: tname.into(),
                    pos: Vec3::new(cx, gy, cz),
                    radius: 1.8,
                    period_secs: 4.5,
                    active_secs: 1.1,
                    timer: phase,
                    damage: (9.0 * act_dmg_scale * dmg_mult).round(),
                    element: elem,
                    enabled: true,
                    hit_cooldown: 0.0,
                });
            }
        }
    }

    // In overworld areas, spawn a shimmering Phase Beast Rift interactable to enter Phase Beast challenge rooms!
    if is_overworld_extra
        && !world
            .scene
            .interactables
            .iter()
            .any(|it| it.action.eq_ignore_ascii_case("PhasePortal"))
    {
        let pp = origin + Vec3::new(-6.2, 0.0, 5.2);
        let gy = world.collision.sample_ground_y_near(pp.x, pp.z, origin.y);
        let target = PHASE_BEAST_LAYOUTS
            .get(
                (act as usize)
                    .saturating_sub(1)
                    .min(PHASE_BEAST_LAYOUTS.len() - 1),
            )
            .copied()
            .unwrap_or(PHASE_BEAST_LAYOUTS[0]);
        world
            .scene
            .interactables
            .push(openrunic_world::scene::Interactable {
                id: 0x9A5E_0001,
                position: Vec3::new(pp.x, gy, pp.z),
                radius: 2.7,
                label: "Phase Beast Portal".into(),
                action: "PhasePortal".into(),
                target: target.into(),
                used: false,
            });
    }

    // Guarantee a dungeon exit portal back to the current Act's town and an interactive treasure chest.
    if is_dungeon || is_boss_room {
        let has_exit = world
            .scene
            .interactables
            .iter()
            .any(|it| it.action.eq_ignore_ascii_case("LeaveArea"));
        if !has_exit {
            let town_target = town_for_act(act);
            let ep = origin + Vec3::new(-2.8, 0.0, -2.4);
            let gy = world.collision.sample_ground_y_near(ep.x, ep.z, origin.y);
            world
                .scene
                .interactables
                .push(openrunic_world::scene::Interactable {
                    id: 0xD00D_0001,
                    position: Vec3::new(ep.x, gy, ep.z),
                    radius: 2.8,
                    label: zone_display_name(town_target, false),
                    action: "LeaveArea".into(),
                    target: town_target.into(),
                    used: false,
                });
        }
        let has_chest = world.scene.interactables.iter().any(|it| {
            !it.action.eq_ignore_ascii_case("LeaveArea")
                && !it.action.eq_ignore_ascii_case("PhasePortal")
                && !it.action.eq_ignore_ascii_case("PullLever")
        });
        if !has_chest {
            let cp = origin + Vec3::new(3.2, 0.0, 2.0);
            let gy = world.collision.sample_ground_y_near(cp.x, cp.z, origin.y);
            world
                .scene
                .interactables
                .push(openrunic_world::scene::Interactable {
                    id: 0xD00D_0002,
                    position: Vec3::new(cp.x, gy, cp.z),
                    radius: 2.6,
                    label: "Ancient Chest".into(),
                    action: "OpenChest".into(),
                    target: String::new(),
                    used: false,
                });
        }
        // Dungeon Logic VM: Visible 3D Lever + Visible 3D Gate locked collider in regular dungeons!
        // Only installs the gate collider when an actual visible gate mesh is present in VFS.
        if is_dungeon && !is_boss_room && world.logic.doors.is_empty() {
            let gate_mesh = [
                "media/levelsets/catacomb/catacomb_wall_gate_01.mesh",
                "media/levelsets/dragon/dragon_door_01.mesh",
            ]
            .into_iter()
            .find(|p| vfs.exists(p));
            let lever_mesh = [
                "media/levelsets/props/catacomb_props/catacomb_lever_01.mesh",
                "media/levelsets/dragon/dragon_floor_lever_01.mesh",
            ]
            .into_iter()
            .find(|p| vfs.exists(p));
            if let Some(gm_path) = gate_mesh {
                let lever_id = 0x1E7E_0001u64;
                let door_id = 0xD00D_0010u64;
                let lp_pos = origin + Vec3::new(-3.2, 0.0, 3.0);
                let lgy = world
                    .collision
                    .sample_ground_y_near(lp_pos.x, lp_pos.z, origin.y);
                let dp_pos = origin + Vec3::new(0.0, 0.0, 6.2);
                let dgy = world
                    .collision
                    .sample_ground_y_near(dp_pos.x, dp_pos.z, origin.y);
                let gdir = gm_path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                if !world.meshes.contains_key(gm_path) {
                    if let Ok(m) = load_mesh(vfs, pack, gm_path) {
                        st.register_mesh_materials(vfs, world, gdir, &m);
                        world.meshes.insert(gm_path.to_string(), m);
                    }
                }
                if world.meshes.contains_key(gm_path) {
                    let mut gate_ent = Entity::new(
                        "Dungeon Vault Gate",
                        EntityKind::Prop,
                        Faction::Neutral,
                        Vec3::new(dp_pos.x, dgy, dp_pos.z),
                    );
                    gate_ent.mesh_key = gm_path.to_string();
                    gate_ent.layout_guid = door_id;
                    gate_ent.invulnerable = true;
                    gate_ent.shadow_radius = 1.2;
                    world.spawn_entity(gate_ent);

                    if let Some(lm_path) = lever_mesh {
                        let ldir = lm_path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                        if !world.meshes.contains_key(lm_path) {
                            if let Ok(m) = load_mesh(vfs, pack, lm_path) {
                                st.register_mesh_materials(vfs, world, ldir, &m);
                                world.meshes.insert(lm_path.to_string(), m);
                            }
                        }
                        if world.meshes.contains_key(lm_path) {
                            let mut lev_ent = Entity::new(
                                "Dungeon Gate Lever",
                                EntityKind::Prop,
                                Faction::Neutral,
                                Vec3::new(lp_pos.x, lgy, lp_pos.z),
                            );
                            lev_ent.mesh_key = lm_path.to_string();
                            lev_ent.layout_guid = lever_id;
                            lev_ent.invulnerable = true;
                            lev_ent.shadow_radius = 0.55;
                            world.spawn_entity(lev_ent);
                        }
                    }

                    world.collision.add_dynamic_aabb(
                        door_id,
                        dp_pos.x - 1.1,
                        dp_pos.x + 1.1,
                        dp_pos.z - 0.5,
                        dp_pos.z + 0.5,
                    );
                    world.logic.doors.push(openrunic_world::LockedDoor {
                        id: door_id,
                        label: "Dungeon Vault Gate".into(),
                        pos: Vec3::new(dp_pos.x, dgy, dp_pos.z),
                        collider_id: door_id,
                        locked: true,
                        lever_id: Some(lever_id),
                        unlock_on_wave_clear: false,
                    });
                    world
                        .scene
                        .interactables
                        .push(openrunic_world::scene::Interactable {
                            id: lever_id,
                            position: Vec3::new(lp_pos.x, lgy, lp_pos.z),
                            radius: 2.5,
                            label: "Dungeon Gate Lever".into(),
                            action: "PullLever".into(),
                            target: String::new(),
                            used: false,
                        });
                }
            }
        }
        // Phase Beast challenge rooms: 2-wave WaveRoom arena + 45s timed survival trial!
        if (lp.contains("phasebeast") || lp.contains("phase_beast"))
            && world.logic.wave_rooms.is_empty()
        {
            world.logic.wave_rooms.push(openrunic_world::WaveRoom {
                id: 0x9A5E_1001,
                name: "Phase Beast Arena".into(),
                center: origin,
                radius: 8.5,
                waves_total: 2,
                waves_spawned: 0,
                active: false,
                cleared: false,
                door_ids: Vec::new(),
            });
            world.logic.survival = Some(openrunic_world::SurvivalObjective {
                id: 0x9A5E_2001,
                label_en: "Phase Beast Survival Trial".into(),
                label_zh: "相位兽秘境生存试炼".into(),
                total_secs: 45.0,
                remaining_secs: 45.0,
                active: true,
                completed: false,
            });
        }
    }
}

/// If the loaded world is Floor 1 of a multi-floor dungeon in `atlas`, spawn a glowing
/// `"Descend to Floor 2"` portal leading directly into the next floor!
pub fn attach_multifloor_portal(world: &mut GameWorld, atlas: &[DungeonAtlasEntry]) {
    let cur = normalize_path(&world.scene.source_path);
    for entry in atlas {
        if entry.floors.len() >= 2 {
            if let Some(pos) = entry.floors.iter().position(|f| f == &cur) {
                if let Some(next_floor) = entry.floors.get(pos + 1) {
                    if world
                        .scene
                        .interactables
                        .iter()
                        .any(|it| normalize_path(&it.target) == *next_floor)
                    {
                        return;
                    }
                    let origin = world
                        .player()
                        .map(|p| p.transform.position)
                        .unwrap_or(Vec3::ZERO);
                    let ppos = origin + Vec3::new(4.2, 0.0, -3.6);
                    let gy = world
                        .collision
                        .sample_ground_y_near(ppos.x, ppos.z, origin.y);
                    world
                        .scene
                        .interactables
                        .push(openrunic_world::scene::Interactable {
                            id: 0xF100_0000 + (pos as u64 + 2),
                            position: Vec3::new(ppos.x, gy, ppos.z),
                            radius: 2.8,
                            label: format!("Descend: Floor {}", pos + 2),
                            action: "LeaveArea".into(),
                            target: next_floor.clone(),
                            used: false,
                        });
                    return;
                }
            }
        }
    }
}

/// Spawn enraged-boss adds beside `boss_pos` during a Phase-2 boss roar.
pub fn spawn_boss_adds(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    world: &mut GameWorld,
    boss_pos: Vec3,
    count: usize,
    profile: &PlayerProfile,
) {
    let mesh_path = [
        "media/models/monsters/corrupted_sturmbeorn/c_sturm_melee/sturm_melee.mesh",
        "media/models/monsters/corrupted_sturmbeorn/sturm_undead/sturm_undead_melee.mesh",
    ]
    .into_iter()
    .find(|p| vfs.exists(p));
    let Some(mesh_path) = mesh_path else {
        return;
    };
    let mut st = LoaderState::new(vfs);
    let (hp_mult, dmg_mult) = profile.difficulty_multipliers();
    let ppos = world
        .player()
        .map(|p| p.transform.position)
        .unwrap_or(boss_pos);
    for i in 0..count.min(4) {
        let ang = (i as f32 / count.max(1) as f32) * std::f32::consts::TAU + 0.6;
        let cx = boss_pos.x + ang.cos() * 2.6;
        let cz = boss_pos.z + ang.sin() * 2.6;
        let gy = world.collision.sample_ground_y_near(cx, cz, boss_pos.y);
        let pos = Vec3::new(cx, gy, cz);
        spawn_named_monster(
            vfs,
            pack,
            &mut st,
            world,
            mesh_path,
            "Sturmbeorn Raider",
            pos,
            ppos,
            26.0 * hp_mult,
            6.5 * dmg_mult,
            MonsterTier::Normal,
        );
        world.particles.spawn_burst(
            pos + Vec3::new(0.0, 0.9, 0.0),
            14,
            [1.0, 0.28, 0.18, 1.0],
            4.0,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_named_monster(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    st: &mut LoaderState,
    world: &mut GameWorld,
    mesh_path: &str,
    name: &str,
    pos: Vec3,
    face_target: Vec3,
    hp: f32,
    damage: f32,
    tier: MonsterTier,
) -> bool {
    let dir = mesh_path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    if !world.meshes.contains_key(mesh_path) {
        if let Ok(m) = load_mesh(vfs, pack, mesh_path) {
            st.register_mesh_materials(vfs, world, dir, &m);
            world.meshes.insert(mesh_path.to_string(), m);
        } else {
            return false;
        }
    }
    let skel_ref = world
        .meshes
        .get(mesh_path)
        .and_then(|m| m.skeleton_name.clone());
    let skel_key = attach_entity_skeleton(vfs, world, dir, skel_ref.as_deref(), None, false);
    let mut mob = Entity::new(name, EntityKind::Monster, Faction::Hostile, pos);
    mob.mesh_key = mesh_path.to_string();
    mob.skeleton_key = skel_key.clone();
    mob.hp = hp;
    mob.max_hp = hp;
    mob.damage = damage;
    mob.move_speed = 4.3;
    mob.ai_role = openrunic_world::MonsterAiRole::infer("", name, mesh_path);
    // Assign authentic 5-element armor profiles based on monster archetype & theme.
    let base_arm = (hp * 0.14).clamp(6.0, 140.0);
    let lc = format!(
        "{} {}",
        name.to_ascii_lowercase(),
        mesh_path.to_ascii_lowercase()
    );
    mob.phys_armor = base_arm
        * if mob.ai_role == openrunic_world::MonsterAiRole::Shielded {
            1.45
        } else {
            1.0
        };
    mob.elem_armor = [
        if lc.contains("fire")
            || lc.contains("ember")
            || lc.contains("warforge")
            || lc.contains("nether")
        {
            base_arm * 1.4
        } else {
            base_arm * 0.45
        },
        if lc.contains("frost")
            || lc.contains("ice")
            || lc.contains("sturm")
            || lc.contains("wraith")
        {
            base_arm * 1.4
        } else {
            base_arm * 0.45
        },
        if lc.contains("clockwork")
            || lc.contains("automaton")
            || lc.contains("alchemist")
            || lc.contains("siege")
        {
            base_arm * 1.35
        } else {
            base_arm * 0.45
        },
        if lc.contains("blight")
            || lc.contains("manticore")
            || lc.contains("spider")
            || lc.contains("undead")
        {
            base_arm * 1.4
        } else {
            base_arm * 0.45
        },
    ];
    if tier != MonsterTier::Normal {
        mob.promote_tier(tier);
    }
    if tier == MonsterTier::Champion {
        let seed = (pos.x.to_bits() as u64).wrapping_mul(0x9e37_79b9)
            ^ (pos.z.to_bits() as u64)
            ^ (name.len() as u64);
        mob.elite_affix = Some(openrunic_world::EliteAffix::from_seed(seed));
    } else if tier == MonsterTier::Boss {
        mob.boss_profile = openrunic_world::BossProfile::from_name(name);
    }
    let to_p = face_target - pos;
    mob.facing_yaw = to_p.x.atan2(to_p.z);
    mob.sync_rotation_from_yaw();
    if let Some(ref sk) = skel_key {
        if let Some(skel) = world.skeletons.get(sk) {
            if let Some(idx) = skel.find_animation("Idle") {
                mob.anim.play(&skel.animations[idx].name, true, 0.0);
            }
        }
    }
    world.spawn_entity(mob);
    true
}

#[allow(clippy::too_many_arguments)]
fn spawn_town_service_npc_if_missing(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    st: &mut LoaderState,
    world: &mut GameWorld,
    origin: Vec3,
    keywords: &[&str],
    name: &str,
    mesh_path: &str,
    offset: Vec3,
) {
    let exists = world.entities.iter().any(|e| {
        e.kind == EntityKind::Npc
            && e.can_talk
            && e.transform.position.distance(origin) <= 14.0
            && keywords
                .iter()
                .any(|k| e.name.to_ascii_lowercase().contains(k))
    });
    if exists || !vfs.exists(mesh_path) {
        return;
    }
    let cand = origin + offset;
    let gy = world
        .collision
        .try_sample_walkable(cand.x, cand.z, origin.y, 1.5, 1.5)
        .unwrap_or_else(|| {
            world
                .collision
                .sample_ground_y_near(cand.x, cand.z, origin.y)
        });
    let pos = Vec3::new(cand.x, gy, cand.z);
    let dir = mesh_path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    if !world.meshes.contains_key(mesh_path) {
        if let Ok(m) = load_mesh(vfs, pack, mesh_path) {
            st.register_mesh_materials(vfs, world, dir, &m);
            world.meshes.insert(mesh_path.to_string(), m);
        } else {
            return;
        }
    }
    let skel_ref = world
        .meshes
        .get(mesh_path)
        .and_then(|m| m.skeleton_name.clone());
    let skel_key = attach_entity_skeleton(vfs, world, dir, skel_ref.as_deref(), None, false);
    let mut npc = Entity::new(name, EntityKind::Npc, Faction::Neutral, pos);
    npc.mesh_key = mesh_path.to_string();
    npc.skeleton_key = skel_key.clone();
    npc.can_talk = true;
    npc.shadow_radius = 0.72;
    let to_player = origin - pos;
    npc.facing_yaw = to_player.x.atan2(to_player.z);
    npc.sync_rotation_from_yaw();
    if let Some(ref sk) = skel_key {
        if let Some(skel) = world.skeletons.get(sk) {
            if let Some(idx) = skel.find_animation("Idle") {
                npc.anim.play(&skel.animations[idx].name, true, 0.0);
            }
        }
    }
    world.spawn_entity(npc);
}

#[allow(clippy::too_many_arguments)]
fn spawn_act1_boss(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    st: &mut LoaderState,
    world: &mut GameWorld,
    origin: Vec3,
    profile: &PlayerProfile,
    boss_name: &str,
    candidates: &[&str],
    base_hp: f32,
    base_dmg: f32,
) {
    let mesh_path = candidates.iter().copied().find(|p| vfs.exists(p));
    let Some(mesh_path) = mesh_path else {
        return;
    };
    let mut pos = origin + Vec3::new(0.0, 0.0, -10.5);
    let mut found = false;
    for r in [9.5f32, 11.5, 13.5, 15.5, 7.5] {
        for step in 0..12 {
            let ang = (step as f32 / 12.0) * std::f32::consts::TAU;
            let cx = origin.x + ang.cos() * r;
            let cz = origin.z + ang.sin() * r;
            if let Some(gy) = world
                .collision
                .try_sample_walkable(cx, cz, origin.y, 1.8, 1.8)
            {
                pos = Vec3::new(cx, gy, cz);
                found = true;
                break;
            }
        }
        if found {
            break;
        }
    }
    if !found {
        pos.y = world.collision.sample_ground_y_near(pos.x, pos.z, origin.y);
    }
    let (hp_mult, dmg_mult) = profile.difficulty_multipliers();
    spawn_named_monster(
        vfs,
        pack,
        st,
        world,
        mesh_path,
        boss_name,
        pos,
        origin,
        base_hp * hp_mult,
        base_dmg * dmg_mult,
        MonsterTier::Boss,
    );
}

pub fn hydrate_world_quests(vfs: &Vfs, world: &mut GameWorld) {
    const MAP: &[(&str, &str)] = &[
        // Act 1
        (
            "q_echo_pass",
            "media/quests/tl2mainquest/act1/a1-startofgame.dat",
        ),
        (
            "q_grand_regent",
            "media/quests/tl2mainquest/act1/a1-gototown_talktoregent.dat",
        ),
        (
            "q_temple_steppes",
            "media/quests/tl2mainquest/act1/a1-talktowaterguardian.dat",
        ),
        (
            "q_defeat_boss",
            "media/quests/tl2mainquest/act1/a1-defeatgrell.dat",
        ),
        (
            "q_wellspring_temple",
            "media/quests/tl2mainquest/act1/a1-defeat_regent.dat",
        ),
        // Act 2
        (
            "q_act2_arrival",
            "media/quests/tl2mainquest/act2/a2-vanquisher_send_to_act2.dat",
        ),
        (
            "q_act2_manticore",
            "media/quests/tl2mainquest/act2/a2-kill_manticore.dat",
        ),
        (
            "q_act2_djinni",
            "media/quests/tl2mainquest/act2/a2-find_djinni.dat",
        ),
        (
            "q_act2_artificer",
            "media/quests/tl2mainquest/act2/a2-fight_artificer.dat",
        ),
        // Act 3
        (
            "q_act3_arrival",
            "media/quests/tl2mainquest/act3/a3-townarrival.dat",
        ),
        (
            "q_act3_blightbogs",
            "media/quests/tl2mainquest/act3/a3-rechargepowersource.dat",
        ),
        (
            "q_act3_warforge",
            "media/quests/tl2mainquest/act3/a3-opendoor.dat",
        ),
        (
            "q_act3_alchemist",
            "media/quests/tl2mainquest/act4/a4-defeat_alchemist.dat",
        ),
        // Act 4
        (
            "q_act4_arrival",
            "media/quests/tl2mainquest/act4/a4-intro_to_act4.dat",
        ),
        (
            "q_act4_core",
            "media/quests/tl2mainquest/act4/a4-defeat_nether-regent.dat",
        ),
        (
            "q_act4_netherlord",
            "media/quests/tl2mainquest/act4/a4-defeat_nether-regent.dat",
        ),
        // Bounties & Sidequests
        ("q_bounty_sturmbeorn", "media/quests/a1z1-bountyboard2.dat"),
        (
            "q_bounty_crypt",
            "media/quests/bountyboard/bountyboard-kill-defiledcrypt.dat",
        ),
    ];
    for &(qid, path) in MAP {
        if world.quests.dat_titles.contains_key(qid) {
            continue;
        }
        if let Ok(raw) = vfs.read(path) {
            if let Some(qd) = QuestDef::parse_bytes(&raw) {
                let dlg = if !qd.dialog_text.is_empty() {
                    qd.dialog_text.as_str()
                } else {
                    qd.summary.as_str()
                };
                world
                    .quests
                    .hydrate_from_dat(qid, &qd.title, dlg, qd.reward_xp, qd.reward_gold);
            }
        }
    }
}

/// Hydrate playable dynamic sidequests from all 184 `MEDIA/QUESTS/*.DAT` files in `DATA.PAK`.
pub fn hydrate_all_dat_quests(
    vfs: &Vfs,
    item_db: &mut openrunic_formats::rpg_data::ItemDatabase,
    world: &mut GameWorld,
) {
    if !world.quests.dat_sidequests.is_empty() {
        return;
    }
    let all_q = item_db.load_all_quests(vfs);
    for qd in all_q {
        if qd.id.is_empty()
            || qd.title.trim().is_empty()
            || qd.is_main
            || qd.id.contains("test")
            || qd.id.contains("debug")
            || qd.id.contains("tutorial")
        {
            continue;
        }
        let hint = if !qd.objective_hint.is_empty() {
            qd.objective_hint.as_str()
        } else if !qd.summary.is_empty() {
            qd.summary.as_str()
        } else {
            qd.title.as_str()
        };
        world.quests.register_dat_sidequest(
            &qd.id,
            &qd.title,
            qd.act_hint,
            qd.reward_xp,
            qd.reward_gold,
            hint,
        );
    }
}

/// Spawn or live-swap the hero & pet companion (used during character creation and zone loads).
/// Returns `(old_player_id, old_pet_id)` so callers can evict stale renderer GPU skin buffers.
pub fn spawn_or_replace_player_and_pet(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    world: &mut GameWorld,
    profile: &PlayerProfile,
    pos_override: Option<Vec3>,
    yaw_override: Option<f32>,
) -> (Option<u32>, Option<u32>) {
    let mut st = LoaderState::new(vfs);
    spawn_or_replace_player_and_pet_inner(
        vfs,
        pack,
        &mut st,
        world,
        profile,
        pos_override,
        yaw_override,
    )
}

fn spawn_or_replace_player_and_pet_inner(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    st: &mut LoaderState,
    world: &mut GameWorld,
    profile: &PlayerProfile,
    pos_override: Option<Vec3>,
    yaw_override: Option<f32>,
) -> (Option<u32>, Option<u32>) {
    let old_player = world.player_id.take();
    let old_pet = world.pet_id.take();
    let prev_pos = old_player
        .and_then(|id| world.entities.iter().find(|e| e.id == id))
        .map(|e| e.transform.position);
    let prev_yaw = old_player
        .and_then(|id| world.entities.iter().find(|e| e.id == id))
        .map(|e| e.facing_yaw);
    if old_player.is_some() || old_pet.is_some() {
        world
            .entities
            .retain(|e| Some(e.id) != old_player && Some(e.id) != old_pet);
    }

    let pos = pos_override.or(prev_pos).unwrap_or(Vec3::ZERO);
    let yaw = yaw_override
        .or(prev_yaw)
        .unwrap_or_else(|| (-45.0f32).to_radians());

    let cls = hero_class(profile.class_id);
    let mut next_prof = profile.clone();
    next_prof.class_id = cls.id;
    next_prof.class_name = cls.name.to_string();
    next_prof.weapon_name = cls.weapon_name.to_string();
    world.profile = next_prof;

    let mut player = Entity::new(&profile.name, EntityKind::Player, Faction::Player, pos);
    player.facing_yaw = yaw;
    player.sync_rotation_from_yaw();
    player.hp = cls.max_hp;
    player.max_hp = cls.max_hp;
    player.mp = cls.max_mp;
    player.max_mp = cls.max_mp;
    player.damage = cls.damage;
    player.move_speed = cls.move_speed;
    player.radius = 0.45;
    player.shadow_radius = 0.85;

    let base_list = if profile.gender == 1 {
        cls.meshes_female
    } else {
        cls.meshes
    };
    let ordered = base_list.iter().chain(HERO_MESH_CANDIDATES.iter());

    for &cand in ordered {
        if !vfs.exists(cand) {
            continue;
        }
        let dir = cand.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        if !world.meshes.contains_key(cand) {
            let Ok(mesh) = load_mesh(vfs, pack, cand) else {
                continue;
            };
            st.register_mesh_materials(vfs, world, dir, &mesh);
            world.meshes.insert(cand.to_string(), mesh);
        }
        let skel_ref = world.meshes.get(cand).and_then(|m| m.skeleton_name.clone());
        let skel_key = attach_entity_skeleton(vfs, world, dir, skel_ref.as_deref(), None, true);
        player.mesh_key = cand.to_string();
        player.skeleton_key = skel_key.clone();
        if let Some(ref sk) = skel_key {
            if let Some(skel) = world.skeletons.get(sk) {
                if let Some(idx) = skel.find_animation("Idle") {
                    player.anim.play(&skel.animations[idx].name, true, 0.0);
                }
            }
        }
        attach_weapon_mesh(
            vfs,
            pack,
            st,
            world,
            &mut player,
            cls.weapon_mesh,
            &["tag_righthand", "Bip01 R Hand", "R_Hand", "RightHand"],
        );
        player.weapon_style = WeaponAnimStyle::from_weapon_path(cls.weapon_mesh);
        if let Some(ht) = probe_anim_hit_time(vfs, dir, player.weapon_style.attack_clip()) {
            player.attack_hit_time = ht.clamp(0.08, 0.34);
        }
        apply_hero_style_visuals(vfs, pack, st, world, &mut player, profile);
        break;
    }
    world.spawn_entity(player);

    // Spawn pet companion at showcase Point of Interest or beside the hero.
    let pdef = pet_def(profile.pet_id);
    let pet_raw = if world.showcase_mode {
        world
            .scene
            .pet_spawn
            .map(|t| t.position)
            .unwrap_or_else(|| pos + Vec3::new(-1.05, 0.0, -1.1))
    } else {
        pos + Vec3::new(1.35, 0.0, 0.95)
    };
    let pet_pos = Vec3::new(
        pet_raw.x,
        world
            .collision
            .sample_ground_y_near(pet_raw.x, pet_raw.z, pet_raw.y),
        pet_raw.z,
    );
    let pet_label = if profile.pet_name.is_empty() {
        pdef.default_pet_name_en
    } else {
        profile.pet_name.as_str()
    };
    let mut pet = Entity::new(pet_label, EntityKind::Pet, Faction::Player, pet_pos);
    pet.facing_yaw = yaw;
    pet.sync_rotation_from_yaw();
    pet.transform.scale = Vec3::splat(pdef.scale);
    pet.hp = 180.0;
    pet.max_hp = 180.0;
    pet.damage = 10.0;
    pet.move_speed = 7.6;
    pet.radius = 0.40;
    pet.shadow_radius = 0.55;
    pet.can_talk = false;
    for &pmesh in &[pdef.mesh, "media/models/pets/dog/dog.mesh"] {
        if !vfs.exists(pmesh) {
            continue;
        }
        let dir = pmesh.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        if !world.meshes.contains_key(pmesh) {
            let Ok(mesh) = load_mesh(vfs, pack, pmesh) else {
                continue;
            };
            st.register_mesh_materials(vfs, world, dir, &mesh);
            world.meshes.insert(pmesh.to_string(), mesh);
        }
        let skel_ref = world
            .meshes
            .get(pmesh)
            .and_then(|m| m.skeleton_name.clone());
        let skel_key = attach_entity_skeleton(vfs, world, dir, skel_ref.as_deref(), None, false);
        pet.mesh_key = pmesh.to_string();
        pet.skeleton_key = skel_key.clone();
        if let Some(ref sk) = skel_key {
            if let Some(skel) = world.skeletons.get(sk) {
                if let Some(idx) = skel.find_animation("Idle") {
                    pet.anim.play(&skel.animations[idx].name, true, 0.0);
                }
            }
        }
        break;
    }
    world.spawn_entity(pet);
    world.inventory.ensure_starter_gear(cls.id);
    world.skills.ensure_class(cls.id);
    hydrate_world_skills(vfs, world);
    recompute_world_stats(world);
    sync_player_equipment_visuals(vfs, pack, world);

    (old_player, old_pet)
}

pub fn hydrate_world_skills(vfs: &Vfs, world: &mut GameWorld) {
    let tpls = skill_fmt::load_class_skills(vfs, world.profile.class_id);
    if !tpls.is_empty() {
        world.skills.hydrate_from_templates(&tpls);
    }
}

pub fn recompute_world_stats(world: &mut GameWorld) {
    let cls = hero_class(world.profile.class_id);
    world.recompute_player_stats(cls.max_hp, cls.max_mp, cls.damage, cls.move_speed);
}

pub fn sync_player_equipment_visuals(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    world: &mut GameWorld,
) {
    let Some(pid) = world.player_id else {
        return;
    };
    let Some(idx) = world.entities.iter().position(|e| e.id == pid) else {
        return;
    };
    let cls = hero_class(world.profile.class_id);
    let profile = world.profile.clone();
    let inventory = world.inventory.clone();

    let mh_mesh = inventory
        .get_equipped(EquipSlot::MainHand)
        .map(|it| it.mesh.clone())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| cls.weapon_mesh.to_string());
    let oh_mesh = inventory.get_equipped(EquipSlot::OffHand).map(|it| {
        if !it.mesh.is_empty() && vfs.exists(&normalize_path(&it.mesh)) {
            it.mesh.clone()
        } else {
            let n = (it.level as usize % 9) + 1;
            format!("media/models/weapons/_shields/shield0{n}.mesh")
        }
    });

    let mut player = world.entities.swap_remove(idx);
    let mut st = LoaderState::new(vfs);

    // Sync MainHand weapon + OffHand shield bone attachments.
    player.attachments.clear();
    attach_weapon_mesh(
        vfs,
        pack,
        &mut st,
        world,
        &mut player,
        &mh_mesh,
        &["tag_righthand", "Bip01 R Hand", "R_Hand", "RightHand"],
    );
    if player.attachments.is_empty() && mh_mesh != cls.weapon_mesh {
        attach_weapon_mesh(
            vfs,
            pack,
            &mut st,
            world,
            &mut player,
            cls.weapon_mesh,
            &["tag_righthand", "Bip01 R Hand", "R_Hand", "RightHand"],
        );
    }
    if let Some(ref shield_path) = oh_mesh {
        attach_weapon_mesh(
            vfs,
            pack,
            &mut st,
            world,
            &mut player,
            shield_path,
            &["tag_lefthand", "Bip01 L Hand", "L_Hand", "LeftHand"],
        );
    }
    player.weapon_style = WeaponAnimStyle::from_weapon_path(&mh_mesh);
    let dir = player
        .mesh_key
        .rsplit_once('/')
        .map(|(d, _)| d)
        .unwrap_or("");
    if let Some(ht) = probe_anim_hit_time(vfs, dir, player.weapon_style.attack_clip()) {
        player.attack_hit_time = ht.clamp(0.08, 0.34);
    }

    // Re-assemble full modular wardrobe (head/hair + starter set + per-slot equipped armor swaps).
    assemble_hero_wardrobe(vfs, pack, &mut st, world, &mut player, &profile, &inventory);
    world.entities.push(player);
}

pub fn attach_weapon_mesh(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    st: &mut LoaderState,
    world: &mut GameWorld,
    entity: &mut Entity,
    weapon_path: &str,
    bone_candidates: &[&str],
) {
    let Some(ref sk) = entity.skeleton_key else {
        return;
    };
    let bone_name = world.skeletons.get(sk).and_then(|skel| {
        bone_candidates
            .iter()
            .find(|&&b| skel.bone_index_by_name(b).is_some())
            .map(|&b| b.to_string())
    });
    let Some(bone_name) = bone_name else {
        return;
    };
    let norm = normalize_path(weapon_path);
    if !world.meshes.contains_key(&norm) {
        let Ok(mesh) = load_mesh(vfs, pack, &norm) else {
            return;
        };
        let dir = norm.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        st.register_mesh_materials(vfs, world, dir, &mesh);
        world.meshes.insert(norm.clone(), mesh);
    }
    entity.attachments.push(BoneAttachment {
        bone_name,
        mesh_key: norm,
        local_offset: Transform::IDENTITY,
    });
}

/// Apply authentic `hum_m`/`hum_f` sculpted class head, hairstyle, starter armor set, and any
/// equipped armor pieces onto `entity`.
pub fn apply_hero_style_visuals(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    st: &mut LoaderState,
    world: &mut GameWorld,
    entity: &mut Entity,
    profile: &PlayerProfile,
) {
    let inv = world.inventory.clone();
    assemble_hero_wardrobe(vfs, pack, st, world, entity, profile, &inv);
}

fn ensure_wardrobe_material(
    world: &mut GameWorld,
    tex_path: &str,
    composite_over_body: bool,
    double_sided: bool,
    alpha_reject: f32,
) -> String {
    let norm = normalize_path(tex_path);
    let body_base = "media/wardrobe/human/body.png";
    let tex_spec = if composite_over_body && norm != body_base {
        format!("composite://{body_base}+{norm}")
    } else {
        norm.clone()
    };
    let key = format!("wardrobe_mat://{tex_spec}");
    if world.scene.material(&key).is_none() {
        let dir = norm.rsplit_once('/').map(|(d, _)| d.to_string());
        world.scene.add_material(SceneMaterial {
            name: key.clone(),
            texture: Some(tex_spec),
            texture_dir: dir,
            cull: if double_sided {
                openrunic_formats::ogre_material::CullHardware::None
            } else {
                openrunic_formats::ogre_material::CullHardware::Clockwise
            },
            alpha_rejection: alpha_reject,
            vertex_colour: false,
            ..Default::default()
        });
    }
    key
}

/// Discover sibling body-slot skin textures (`*_chest.png`, `*_pant*.png`, `*_boot*.png`,
/// `*_glove*.png`, `*_helm*.png`) next to a TL2 wardrobe armor mesh.
fn collect_armor_slot_materials(
    vfs: &Vfs,
    world: &mut GameWorld,
    mesh_path: &str,
    gender_prefix: &str,
) -> Vec<(u16, String)> {
    let norm = normalize_path(mesh_path);
    let dir = norm.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let files = vfs.files_in_dir(dir, ".png");
    let mut chest = None;
    let mut chest_any = None;
    let mut pant = None;
    let mut boot = None;
    let mut glove = None;
    let mut helm = None;
    for p in &files {
        let base = p.rsplit('/').next().unwrap_or(p).to_ascii_lowercase();
        if base.starts_with("null") {
            continue;
        }
        if base.contains("chest") {
            if base.starts_with(gender_prefix) {
                chest = Some(p.clone());
            } else if chest_any.is_none() {
                chest_any = Some(p.clone());
            }
        } else if base.contains("pant") && pant.is_none() {
            pant = Some(p.clone());
        } else if base.contains("boot") && boot.is_none() {
            boot = Some(p.clone());
        } else if base.contains("glove") && glove.is_none() {
            glove = Some(p.clone());
        } else if base.contains("helm") && helm.is_none() {
            helm = Some(p.clone());
        }
    }
    let mut out = Vec::new();
    let fallback_body = "media/wardrobe/human/body.png";
    let chest_tex = chest
        .or(chest_any)
        .unwrap_or_else(|| fallback_body.to_string());
    if vfs.exists(&chest_tex) {
        out.push((
            wardrobe_slot::CHEST,
            ensure_wardrobe_material(world, &chest_tex, true, false, 0.0),
        ));
    }
    let pant_tex = pant.unwrap_or_else(|| "media/wardrobe/human/base_pants.png".to_string());
    if vfs.exists(&pant_tex) {
        out.push((
            wardrobe_slot::PANTS,
            ensure_wardrobe_material(world, &pant_tex, true, false, 0.0),
        ));
    }
    if let Some(bt) = boot {
        out.push((
            wardrobe_slot::BOOTS,
            ensure_wardrobe_material(world, &bt, true, false, 0.0),
        ));
    }
    if let Some(gt) = glove {
        out.push((
            wardrobe_slot::GLOVES,
            ensure_wardrobe_material(world, &gt, true, false, 0.0),
        ));
    }
    if let Some(ht) = helm {
        out.push((
            wardrobe_slot::HELM,
            ensure_wardrobe_material(world, &ht, true, false, 0.0),
        ));
    }
    out
}

fn load_modular_mesh(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    st: &mut LoaderState,
    world: &mut GameWorld,
    mesh_path: &str,
) -> Option<String> {
    let norm = normalize_path(mesh_path);
    if !vfs.exists(&norm) {
        return None;
    }
    if !world.meshes.contains_key(&norm) {
        let mesh = load_mesh(vfs, pack, &norm).ok()?;
        let dir = norm.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        st.register_mesh_materials(vfs, world, dir, &mesh);
        world.meshes.insert(norm.clone(), mesh);
    }
    Some(norm)
}

fn resolve_equipped_wardrobe_mesh(
    vfs: &Vfs,
    raw_wardrobe: &str,
    prefix: &str,
    slot: EquipSlot,
    level: u32,
    name_hash: usize,
) -> Option<String> {
    if !raw_wardrobe.is_empty() {
        let mut norm = normalize_path(raw_wardrobe);
        if prefix == "huf" {
            let alt = norm.replace("/hum_", "/huf_");
            if vfs.exists(&alt) {
                norm = alt;
            }
        } else {
            let alt = norm.replace("/huf_", "/hum_");
            if vfs.exists(&alt) {
                norm = alt;
            }
        }
        if vfs.exists(&norm) {
            return Some(norm);
        }
    }
    // Map looted armor items without an explicit wardrobe mesh onto official `_lvls1_10` gear sets
    // so every equipped Helm/Chest/Shoulders/Gloves/Belt/Boots visibly transforms the 3D hero!
    const TIER_SETS: &[&str] = &[
        "heavy_01",
        "heavy_a",
        "medium_01",
        "medium_a",
        "light_01",
        "light_a",
        "cloth_a",
        "sturm_01",
    ];
    let idx = if slot == EquipSlot::Helm {
        // Prefer sets that have an explicit 3D `Helmet` submesh (`heavy_01`, `medium_01`, `sturm_01`).
        [0usize, 2, 7][((level as usize) + name_hash) % 3]
    } else {
        ((level as usize) + name_hash) % TIER_SETS.len()
    };
    let set_name = TIER_SETS[idx];
    let cand = format!("media/wardrobe/_lvls1_10/{set_name}/{prefix}_{set_name}.mesh");
    if vfs.exists(&cand) {
        Some(cand)
    } else {
        None
    }
}

fn assemble_hero_wardrobe(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    st: &mut LoaderState,
    world: &mut GameWorld,
    entity: &mut Entity,
    profile: &PlayerProfile,
    inventory: &PlayerInventory,
) {
    entity.tint = [1.0, 1.0, 1.0];
    entity.modular_parts.clear();
    if !entity.mesh_key.contains("models/pcs/hum_") {
        entity.hide_base_mesh = false;
        return;
    }

    let prefix = if profile.gender == 1 { "huf" } else { "hum" };
    let cls_code = match profile.class_id {
        0 => "eng",
        1 => "wan",
        2 => "cas",
        _ => "ber",
    };
    let starter_set = match profile.class_id {
        0 => "engineer_01",
        1 => "wanderer_01",
        2 => "caster_01",
        _ => "berserker_01",
    };
    let style_num = (profile.style_id as usize % 4) + 1;

    // 1. Face & hair materials for authentic class + gender + style head.
    let face_candidates = [
        format!("media/wardrobe/human/{prefix}_face_{cls_code}0{style_num}.png"),
        format!("media/wardrobe/human/{prefix}_face_{cls_code}01.png"),
        format!("media/wardrobe/human/{prefix}_face_ber01.png"),
    ];
    let face_tex = face_candidates
        .iter()
        .find(|p| vfs.exists(p))
        .cloned()
        .unwrap_or_else(|| "media/wardrobe/human/body.png".to_string());
    let face_mat = ensure_wardrobe_material(world, &face_tex, true, false, 0.0);

    const HAIR_COLORS: &[&str] = &[
        "media/wardrobe/human/hair01_brown.dds",
        "media/wardrobe/human/hair01_black.dds",
        "media/wardrobe/human/hair01_blonde.dds",
        "media/wardrobe/human/hair01_red.dds",
    ];
    let hair_tex = HAIR_COLORS[(profile.style_id as usize) % HAIR_COLORS.len()];
    let hair_mat = ensure_wardrobe_material(world, hair_tex, false, true, 0.35);

    // 2. Check equipped armor slots (`Helm`, `Chest`, `Shoulders`, `Gloves`, `Belt`, `Boots`).
    let mut starter_mask = wardrobe_slot::BODY_ARMOR;
    let mut equipped_parts: Vec<ModularPart> = Vec::new();
    let mut has_3d_helm = false;

    for eslot in [
        EquipSlot::Helm,
        EquipSlot::Chest,
        EquipSlot::Shoulders,
        EquipSlot::Gloves,
        EquipSlot::Belt,
        EquipSlot::Boots,
    ] {
        let Some(item) = inventory.get_equipped(eslot) else {
            continue;
        };
        let slot_bit = wardrobe_slot::from_equip_slot(eslot);
        if slot_bit == 0 {
            continue;
        }
        let nhash = item
            .name
            .bytes()
            .fold(0usize, |a, b| a.wrapping_add(b as usize));
        let Some(wpath) = resolve_equipped_wardrobe_mesh(
            vfs,
            &item.wardrobe_mesh,
            prefix,
            eslot,
            item.level,
            nhash,
        ) else {
            continue;
        };
        let Some(norm) = load_modular_mesh(vfs, pack, st, world, &wpath) else {
            continue;
        };
        let has_slot_submesh = world.meshes.get(&norm).is_some_and(|m| {
            m.submeshes
                .iter()
                .any(|sm| (wardrobe_slot::from_material_name(&sm.material) & slot_bit) != 0)
        });
        if !has_slot_submesh {
            continue;
        }
        let slot_materials = collect_armor_slot_materials(vfs, world, &norm, prefix);
        if eslot == EquipSlot::Helm {
            has_3d_helm = true;
        } else {
            starter_mask &= !slot_bit;
        }
        equipped_parts.push(ModularPart {
            mesh_key: norm,
            slot_mask: slot_bit,
            slot_materials,
            force_override: false,
        });
    }

    // 3. Sculpted class + style head (`Eyes`, `Jaw`, `Scalp`, `Ears`, `Hair`, `Beard`).
    let head_candidates = [
        format!("media/wardrobe/human/{prefix}_head_{cls_code}0{style_num}.mesh"),
        format!("media/wardrobe/human/{prefix}_head_{cls_code}01.mesh"),
    ];
    let mut head_has_jaw = false;
    let mut head_has_jawside = false;
    if let Some(hpath) = head_candidates.iter().find(|p| vfs.exists(p)) {
        if let Some(hnorm) = load_modular_mesh(vfs, pack, st, world, hpath) {
            if let Some(hm) = world.meshes.get(&hnorm) {
                for sm in &hm.submeshes {
                    let s = sm
                        .material
                        .rsplit('/')
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if s == "jaw" {
                        head_has_jaw = true;
                    } else if s == "jawside" {
                        head_has_jawside = true;
                    }
                }
            }
            let head_mask = if has_3d_helm {
                wardrobe_slot::HEAD
            } else {
                wardrobe_slot::FULL_HEAD
            };
            entity.modular_parts.push(ModularPart {
                mesh_key: hnorm,
                slot_mask: head_mask,
                slot_materials: vec![
                    (wardrobe_slot::HEAD, face_mat.clone()),
                    (wardrobe_slot::HAIR, hair_mat.clone()),
                ],
                force_override: true,
            });
        }
    }

    // 4. Class starter armor set for all armor slots not overridden by equipped gear.
    let starter_path =
        format!("media/wardrobe/_lvls1_10/{starter_set}/{prefix}_{starter_set}.mesh");
    let mut starter_mats = Vec::new();
    let mut starter_has_head = false;
    if let Some(snorm) = load_modular_mesh(vfs, pack, st, world, &starter_path) {
        starter_mats = collect_armor_slot_materials(vfs, world, &snorm, prefix);
        if let Some(smesh) = world.meshes.get(&snorm) {
            starter_has_head = smesh.submeshes.iter().any(|sm| {
                let s = sm
                    .material
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                s == "jaw"
            });
        }
        let mut smask = starter_mask;
        // If head mesh lacks `Jaw` (e.g. female Outlander), render `Jaw` from starter/base with face texture.
        if !head_has_jaw && starter_has_head {
            smask |= wardrobe_slot::HEAD;
            starter_mats.push((wardrobe_slot::HEAD, face_mat.clone()));
        }
        entity.modular_parts.push(ModularPart {
            mesh_key: snorm,
            slot_mask: smask,
            slot_materials: starter_mats.clone(),
            force_override: false,
        });
    }

    // 5. Equipped per-slot armor overrides (Helm, Chest, Shoulders, Gloves, Belt, Boots).
    entity.modular_parts.extend(equipped_parts);

    // 6. If the sculpted head mesh omitted lower-face geometry (or no head mesh loaded), add
    // base `hum_m`/`hum_f` HEAD submeshes textured with the hero's authentic face PNG.
    if (!head_has_jaw && !starter_has_head) || !head_has_jawside {
        let mut fallback_mats = starter_mats;
        fallback_mats.push((wardrobe_slot::HEAD, face_mat));
        fallback_mats.push((wardrobe_slot::HAIR, hair_mat));
        if entity.modular_parts.is_empty() {
            entity.modular_parts.push(ModularPart {
                mesh_key: entity.mesh_key.clone(),
                slot_mask: wardrobe_slot::BODY_ARMOR | wardrobe_slot::HEAD,
                slot_materials: fallback_mats,
                force_override: false,
            });
        } else if !head_has_jaw && !starter_has_head {
            entity.modular_parts.push(ModularPart {
                mesh_key: entity.mesh_key.clone(),
                slot_mask: wardrobe_slot::HEAD,
                slot_materials: fallback_mats,
                force_override: false,
            });
        }
    }

    entity.hide_base_mesh = !entity.modular_parts.is_empty();
}

/// Resolve and spawn official Torchlight II skill particle `.LAYOUT` emitter(s) on skill cast.
pub fn spawn_skill_vfx(vfs: &Vfs, world: &mut GameWorld, skill_id: &str, pos: Vec3) {
    let curated: &[&str] = match skill_id {
        "flamehammer" => &[
            "media/particles/playerskills/flamehammer/flamehammerfire.layout",
            "media/particles/playerskills/flamehammer/impact.layout",
        ],
        "seismicslam" | "quake" => &[
            "media/particles/playerskills/emberquake/impact.layout",
            "media/particles/playerskills/engineer/emberquake/smash.layout",
        ],
        "onslaught" => &[
            "media/particles/playerskills/railmanburst/proc.layout",
            "media/particles/playerskills/engineer/emberquake/cracks.layout",
        ],
        "blastcannon" | "fusillade" => &["media/particles/playerskills/engineercannon/hit.layout"],
        "shieldbash" => &["media/particles/playerskills/engineer/shieldbash/firebash.layout"],
        "repairbot" | "forcefield" => &["media/particles/playerskills/railmanburst/charge.layout"],
        "glaivethrow" | "shatterglaive" => &["media/particles/playerskills/glaive/fire.layout"],
        "dash" => &["media/particles/playerskills/wanderer/backflip/detonate.layout"],
        "venomoushail" => &["media/particles/playerskills/wanderer/poisonarrows/arrows.layout"],
        "stonepact" | "sandstorm" => {
            &["media/particles/playerskills/wanderer/pacts/stoneimpact.layout"]
        }
        "rapidfire" | "bladerush" => {
            &["media/particles/playerskills/wanderer/curseddirk/impact.layout"]
        }
        "prismaticbolt" => &["media/particles/playerskills/arbiter/prismaticbolt/fire.layout"],
        "magmaspear" | "pillaroffire" => {
            &["media/particles/playerskills/arbiter/firebomb/detonate.layout"]
        }
        "arcbeam" | "shockingorb" | "thunderlocus" => {
            &["media/particles/playerskills/arbiter/arcbeam/mainbeam_hit.layout"]
        }
        "frostwave" | "icyblast" | "hailstorm" => {
            &["media/particles/playerskills/berserker/winterhowl/icewave.layout"]
        }
        "eviscerate" => &["media/particles/playerskills/berserker/eviscerate.layout"],
        "raze" => &["media/particles/playerskills/berserker/bigstrike/strike.layout"],
        "howl" => &["media/particles/playerskills/berserker/howl.layout"],
        "frostbreath" | "northernrage" => &["media/particles/playerskills/berserker/breath.layout"],
        "shadowburst" | "shadowleap" | "wolfstrike" => {
            &["media/particles/playerskills/berserker/aoeslash/aoeslash.layout"]
        }
        _ => &[],
    };

    let mut spawned = false;
    for &p in curated {
        if let Ok(bytes) = vfs.read(p) {
            let defs = particle::parse_particle_auto(&bytes);
            if !defs.is_empty() {
                world.spawn_timed_emitter(pos + Vec3::new(0.0, 0.35, 0.0), &defs, 1.15);
                spawned = true;
            }
        }
    }
    if !spawned {
        // Fallback: search `media/particles/playerskills/` for a `.layout` matching `skill_id`.
        let needle = skill_id.to_ascii_lowercase();
        if let Some(found) = vfs
            .filter_suffixes(&[".layout"])
            .into_iter()
            .find(|p| p.starts_with("media/particles/playerskills/") && p.contains(&needle))
        {
            if let Ok(bytes) = vfs.read(&found) {
                let defs = particle::parse_particle_auto(&bytes);
                if !defs.is_empty() {
                    world.spawn_timed_emitter(pos + Vec3::new(0.0, 0.35, 0.0), &defs, 1.15);
                }
            }
        }
    }
}

/// Hydrate all 88 official `MEDIA/SETS/*.DAT` item sets + `MEDIA/AFFIXES/` bonuses into `world.sets`.
pub fn hydrate_world_sets(
    vfs: &Vfs,
    item_db: &mut openrunic_formats::rpg_data::ItemDatabase,
    world: &mut GameWorld,
) {
    if world.sets.sets.len() > 24 {
        return;
    }
    let dat_sets = item_db.load_all_sets(vfs);
    for ds in dat_sets {
        if ds.id.is_empty() {
            continue;
        }
        // Group raw `SetBonusTier`s by `pieces_required`.
        let mut by_count: std::collections::BTreeMap<u8, Vec<String>> =
            std::collections::BTreeMap::new();
        for bt in &ds.tiers {
            by_count
                .entry(bt.pieces_required.clamp(2, 8))
                .or_default()
                .push(bt.affix_name.clone());
        }
        let mut tiers: Vec<openrunic_world::RegisteredSetTier> = Vec::new();
        for (req_count, affix_names) in by_count {
            let mut tier = openrunic_world::RegisteredSetTier {
                pieces_required: req_count,
                ..Default::default()
            };
            let mut summary_parts: Vec<String> = Vec::new();
            for aname in &affix_names {
                if let Some(af) = item_db.get_affix(vfs, aname) {
                    for ef in &af.effects {
                        let val = ((ef.min + ef.max) * 0.5).max(ef.min);
                        let ty = ef.effect_type.to_ascii_uppercase();
                        if ty.contains("ARMOR") {
                            let v = val.clamp(6.0, 220.0);
                            tier.stats.push((openrunic_world::StatKind::Armor, v));
                            summary_parts.push(format!("+{:.0} ARM", v));
                        } else if ty.contains("HEALTH") || ty.contains("HP") {
                            let v = val.clamp(15.0, 800.0);
                            tier.stats.push((openrunic_world::StatKind::MaxHp, v));
                            summary_parts.push(format!("+{:.0} HP", v));
                        } else if ty.contains("MANA") || ty.contains("MP") {
                            let v = val.clamp(10.0, 300.0);
                            tier.stats.push((openrunic_world::StatKind::MaxMp, v));
                            summary_parts.push(format!("+{:.0} MP", v));
                        } else if ty.contains("CRITICAL") || ty.contains("CRIT") {
                            let v = val.clamp(2.0, 18.0);
                            tier.stats.push((openrunic_world::StatKind::CritChance, v));
                            summary_parts.push(format!("+{:.0}% CRIT", v));
                        } else if ty.contains("MAGIC FIND") || ty.contains("GOLD FIND") {
                            let v = val.clamp(5.0, 50.0);
                            tier.stats.push((openrunic_world::StatKind::GoldFind, v));
                            summary_parts.push(format!("+{:.0}% GF", v));
                        } else if ty.contains("STRENGTH") {
                            let v = val.clamp(3.0, 40.0);
                            tier.stats.push((openrunic_world::StatKind::Strength, v));
                            summary_parts.push(format!("+{:.0} STR", v));
                        } else if ty.contains("DEXTERITY") {
                            let v = val.clamp(3.0, 40.0);
                            tier.stats.push((openrunic_world::StatKind::Dexterity, v));
                            summary_parts.push(format!("+{:.0} DEX", v));
                        } else if ty.contains("FOCUS") || ty.contains("MAGIC") {
                            let v = val.clamp(3.0, 40.0);
                            tier.stats.push((openrunic_world::StatKind::Focus, v));
                            summary_parts.push(format!("+{:.0} FOC", v));
                        } else if ty.contains("VITALITY") || ty.contains("DEFENSE") {
                            let v = val.clamp(3.0, 40.0);
                            tier.stats.push((openrunic_world::StatKind::Vitality, v));
                            summary_parts.push(format!("+{:.0} VIT", v));
                        } else if ty.contains("BLOCK") {
                            let v = val.clamp(3.0, 20.0);
                            tier.block_pct += v;
                            summary_parts.push(format!("+{:.0}% BLK", v));
                        } else if ty.contains("DODGE") {
                            let v = val.clamp(3.0, 20.0);
                            tier.dodge_pct += v;
                            summary_parts.push(format!("+{:.0}% DOD", v));
                        } else if ty.contains("EXECUTE") {
                            let v = val.clamp(4.0, 22.0);
                            tier.execute_pct += v;
                            summary_parts.push(format!("+{:.0}% EXE", v));
                        } else if ty.contains("PERCENT DAMAGE") {
                            let v = (val * 0.01).clamp(0.05, 0.35);
                            tier.dmg_pct += v;
                            summary_parts.push(format!("+{:.0}% DMG", v * 100.0));
                        } else if ty.contains("DAMAGE") {
                            let v = val.clamp(5.0, 140.0);
                            if ef.damage_type.is_empty()
                                || ef.damage_type.eq_ignore_ascii_case("PHYSICAL")
                            {
                                tier.stats.push((openrunic_world::StatKind::Damage, v));
                                summary_parts.push(format!("+{:.0} DMG", v));
                            } else {
                                tier.stats.push((openrunic_world::StatKind::ElemDmg, v));
                                summary_parts.push(format!("+{:.0} ELEM", v));
                            }
                        }
                    }
                }
            }
            // Guarantee meaningful scaling even if a set references an opaque hash-only affix.
            if tier.stats.is_empty() && tier.dmg_pct <= 0.01 {
                let pc = tier.pieces_required as f32;
                tier.stats
                    .push((openrunic_world::StatKind::Armor, pc * 10.0));
                tier.stats
                    .push((openrunic_world::StatKind::Damage, pc * 6.0));
                tier.stats
                    .push((openrunic_world::StatKind::MaxHp, pc * 22.0));
                if tier.pieces_required >= 4 {
                    tier.stats
                        .push((openrunic_world::StatKind::CritChance, 6.0));
                }
                summary_parts.push(format!("+{:.0} DMG +{:.0} ARM", pc * 6.0, pc * 10.0));
            }
            summary_parts.truncate(3);
            tier.summary = summary_parts.join(" ");
            tiers.push(tier);
        }
        if !tiers.is_empty() {
            world.sets.insert(openrunic_world::RegisteredSet {
                id: ds.id.clone(),
                name_en: ds.display_name.clone(),
                name_zh: ds.display_name,
                tiers,
            });
        }
    }
}

/// Spawn any class summon (`healbot`, `spidermines`, `gunbot`, `sledgebot`, `wolfshade`,
/// `astralally`, `shadowbrute`, `spell:skeleton`) scaled by skill `rank` using authentic `DATA.PAK` meshes.
pub fn spawn_player_summon(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    world: &mut GameWorld,
    skill_id: &str,
    rank: u8,
    near_pos: Vec3,
) {
    let tier = openrunic_world::skills::SkillDef::tier_level(rank.max(1));
    let rank_dmg_scale = 1.0 + rank.saturating_sub(1) as f32 * 0.12;
    let rank_ttl_bonus = rank.saturating_sub(1) as f32 * 1.5;
    let is_ranged = matches!(skill_id, "gunbot" | "astralally");
    let (name, candidates, ttl, is_combat, explodes, dmg_mult, count): (
        &str,
        &[&str],
        f32,
        bool,
        bool,
        f32,
        usize,
    ) = match skill_id {
        "healbot" | "repairbot" => (
            "Healing Bot",
            &["media/models/pets/healbot/healbot.mesh"],
            24.0 + rank_ttl_bonus,
            false,
            false,
            0.0,
            1,
        ),
        "spidermines" => (
            "Spider Mine",
            &[
                "media/models/monsters/crab/crab01.mesh",
                "media/models/pets/healbot/healbot.mesh",
            ],
            14.0 + rank_ttl_bonus * 0.5,
            true,
            true,
            1.45 * rank_dmg_scale,
            (2 + (tier >= 1) as usize + (tier >= 3) as usize).min(4),
        ),
        "gunbot" => (
            "Gun Bot",
            &[
                "media/models/monsters/automatons/gen1/automaton_gen1.mesh",
                "media/models/pets/healbot/healbot.mesh",
            ],
            22.0 + rank_ttl_bonus,
            true,
            false,
            0.95 * rank_dmg_scale,
            1,
        ),
        "sledgebot" => (
            "Sledgebot",
            &[
                "media/models/monsters/automatons/gen2/automaton_gen2.mesh",
                "media/models/bosses/boss_robot/boss_robot.mesh",
            ],
            26.0 + rank_ttl_bonus,
            true,
            false,
            1.55 * rank_dmg_scale,
            1,
        ),
        "wolfshade" => (
            "Wolf Shade",
            &[
                "media/models/pets/wolf/wolf.mesh",
                "media/models/pets/dog/dog.mesh",
            ],
            22.0 + rank_ttl_bonus,
            true,
            false,
            1.30 * rank_dmg_scale,
            1,
        ),
        "astralally" => (
            "Astral Ally",
            &[
                "media/models/monsters/bone_golem/bone_golem_glow.mesh",
                "media/models/monsters/cultists/caster/cultist_caster.mesh",
            ],
            22.0 + rank_ttl_bonus,
            true,
            false,
            1.40 * rank_dmg_scale,
            1,
        ),
        "shadowbrute" => (
            "Shadowling Brute",
            &[
                "media/models/monsters/bone_golem/bone_golem.mesh",
                "media/models/monsters/cultists/brute/cultist_brute.mesh",
            ],
            24.0 + rank_ttl_bonus,
            true,
            false,
            1.45 * rank_dmg_scale,
            1,
        ),
        "spell:skeleton" | "skeleton" => (
            "Skeleton Warrior",
            &[
                "media/models/monsters/corrupted_sturmbeorn/sturm_undead/sturm_undead_melee.mesh",
                "media/models/monsters/bone_golem/bone_golem.mesh",
            ],
            26.0 + rank_ttl_bonus,
            true,
            false,
            1.30 * rank_dmg_scale,
            1,
        ),
        _ => return,
    };

    let Some(mesh_path) = candidates.iter().copied().find(|p| vfs.exists(p)) else {
        return;
    };
    let max_active = if skill_id == "spidermines" { 5 } else { 4 };
    let mut existing_summons: Vec<u32> = world
        .entities
        .iter()
        .filter(|e| e.summon_ttl.is_some())
        .map(|e| e.id)
        .collect();
    while existing_summons.len() + count > max_active {
        if let Some(old_id) = existing_summons.first().copied() {
            world.entities.retain(|e| e.id != old_id);
            existing_summons.remove(0);
        } else {
            break;
        }
    }

    let dir = mesh_path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let mut st = LoaderState::new(vfs);
    if !world.meshes.contains_key(mesh_path) {
        let Ok(mesh) = load_mesh(vfs, pack, mesh_path) else {
            return;
        };
        st.register_mesh_materials(vfs, world, dir, &mesh);
        world.meshes.insert(mesh_path.to_string(), mesh);
    }
    let skel_ref = world
        .meshes
        .get(mesh_path)
        .and_then(|m| m.skeleton_name.clone());
    let skel_key = attach_entity_skeleton(vfs, world, dir, skel_ref.as_deref(), None, false);
    let base_dmg = world.player().map(|p| p.damage).unwrap_or(24.0);
    let pet_bonus = 1.0 + world.skills.all_passive_bonuses().pet_dmg_pct;

    for i in 0..count {
        let ang = (i as f32) * 1.4 - 0.7;
        let raw = near_pos + Vec3::new(ang.cos() * 1.3, 0.0, ang.sin() * 1.3);
        let pos = world.collision.move_and_slide(raw, [0.0, 0.0], 0.38);
        let mut bot = Entity::new(name, EntityKind::Pet, Faction::Player, pos);
        bot.mesh_key = mesh_path.to_string();
        bot.skeleton_key = skel_key.clone();
        bot.invulnerable = true;
        bot.radius = 0.38;
        bot.shadow_radius = 0.58;
        bot.move_speed = if explodes { 8.4 } else { 7.4 };
        bot.damage = (base_dmg * dmg_mult * pet_bonus).max(10.0);
        bot.summon_ttl = Some(ttl);
        bot.summon_is_combat = is_combat;
        bot.summon_is_ranged = is_ranged;
        bot.summon_explodes = explodes;
        bot.heal_pulse_timer = if is_combat { 0.3 } else { 1.2 };
        if skill_id == "wolfshade" || skill_id == "astralally" {
            bot.tint = [0.55, 0.85, 1.0];
        }
        if let Some(ref sk) = skel_key {
            if let Some(skel) = world.skeletons.get(sk) {
                if let Some(idx) = skel.find_animation("Idle") {
                    bot.anim.play(&skel.animations[idx].name, true, 0.0);
                }
            }
        }
        world.particles.spawn_burst(
            pos + Vec3::new(0.0, 0.85, 0.0),
            18,
            [0.32, 0.98, 0.58, 1.0],
            4.2,
        );
        world.spawn_entity(bot);
    }
}

#[allow(dead_code)]
pub fn spawn_healing_bot(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    world: &mut GameWorld,
    near_pos: Vec3,
) {
    spawn_player_summon(vfs, pack, world, "healbot", 1, near_pos);
}

/// Roll a fish catch hydrated from the 48 official `MEDIA/UNITS/ITEMS/FISH/*.DAT` entries when available.
pub fn roll_caught_fish(
    vfs: &Vfs,
    item_db: &mut openrunic_formats::rpg_data::ItemDatabase,
    seed: u64,
    uid: u64,
) -> openrunic_world::ItemInstance {
    let mut item = openrunic_world::roll_caught_fish(seed, uid);
    if !item_db.fish_items.is_empty() {
        let idx = (seed as usize) % item_db.fish_items.len();
        if let Some(fdef) = item_db.load_fish_at(vfs, idx) {
            let name_lc = fdef.id.to_ascii_lowercase();
            let form_id = if fdef.is_return_fish || name_lc.contains("dog") {
                openrunic_world::FISH_RETURN_FORM_ID
            } else if fdef.transform_unit.is_none() && !fdef.stat_buffs.is_empty() {
                let bt = fdef.stat_buffs[0].0.to_ascii_uppercase();
                // Align with `fish_form_info`: 12=Crit, 13=Armor, 14=Gold Find, 15=Speed.
                if bt.contains("CRIT") {
                    12
                } else if bt.contains("ARMOR") || bt.contains("DEFENSE") || bt.contains("RESIST") {
                    13
                } else if bt.contains("GOLD") || bt.contains("MAGIC") {
                    14
                } else {
                    15
                }
            } else {
                // Map parsed `transform_unit` onto the exact matching runtime monster form (`0..=11`),
                // falling back to hash only for species not yet in the 12-form roster.
                let unit_lc = fdef
                    .transform_unit
                    .as_deref()
                    .unwrap_or(&name_lc)
                    .to_ascii_lowercase();
                if unit_lc.contains("crab") {
                    2
                } else if unit_lc.contains("spider") || unit_lc.contains("widow") {
                    6
                } else if unit_lc.contains("basilisk")
                    || unit_lc.contains("lizard")
                    || unit_lc.contains("vark")
                {
                    1
                } else if unit_lc.contains("sturm")
                    || unit_lc.contains("beorn")
                    || unit_lc.contains("troll")
                    || unit_lc.contains("warsnout")
                {
                    0
                } else if unit_lc.contains("fire") && unit_lc.contains("bat")
                    || unit_lc.contains("ember")
                {
                    3
                } else if unit_lc.contains("bat")
                    || unit_lc.contains("wraith")
                    || unit_lc.contains("ghost")
                {
                    7
                } else if unit_lc.contains("golem")
                    || unit_lc.contains("bone")
                    || unit_lc.contains("mimic")
                {
                    4
                } else if unit_lc.contains("automaton")
                    || unit_lc.contains("robot")
                    || unit_lc.contains("clockwork")
                {
                    5
                } else if unit_lc.contains("slug")
                    || unit_lc.contains("blight")
                    || unit_lc.contains("gel")
                {
                    8
                } else if unit_lc.contains("assassin")
                    || unit_lc.contains("shadow")
                    || unit_lc.contains("stalker")
                {
                    10
                } else if unit_lc.contains("brute") || unit_lc.contains("cultist") {
                    9
                } else if unit_lc.contains("chakawary")
                    || unit_lc.contains("bird")
                    || unit_lc.contains("strider")
                {
                    11
                } else {
                    let mut h = 0usize;
                    for b in unit_lc.bytes() {
                        h = h.wrapping_mul(31).wrapping_add(b as usize);
                    }
                    (h % 12) as u8
                }
            };
            let is_perm = fdef.permanent || (!fdef.is_return_fish && seed.is_multiple_of(7));
            item.kind = openrunic_world::ItemKind::Fish {
                form_id,
                permanent: is_perm
                    && !openrunic_world::fish_is_stat_boost(form_id)
                    && form_id != openrunic_world::FISH_RETURN_FORM_ID,
            };
            if !fdef.display_name.is_empty() {
                item.name = fdef.display_name;
            }
            if !fdef.icon.is_empty() {
                item.icon = fdef.icon;
            }
            if fdef.value > 0 {
                item.value = fdef.value;
            }
        }
    }
    item
}

/// Apply a caught fish (`ItemKind::Fish`):
/// - `form_id == FISH_RETURN_FORM_ID` (Dogfish): reverts pet back to its original species even if permanently transformed!
/// - `form_id in 12..=15`: grants a 3-minute hero combat buff (`world.fish_buff`).
/// - `form_id in 0..=11`: transforms the pet companion into that monster form (timed or permanent).
pub fn apply_pet_fish_transform(
    vfs: &Vfs,
    pack: Option<&PackedDataset>,
    world: &mut GameWorld,
    form_id: u8,
    permanent: bool,
) -> Option<(&'static str, &'static str)> {
    // 1. Specialty hero stat-boost fish (`12..=15`)!
    if openrunic_world::fish_is_stat_boost(form_id) {
        let (en, cn, _, _, _) = openrunic_world::fish_form_info(form_id);
        world.fish_buff = Some((form_id, 180.0));
        if let Some(pp) = world.player().map(|p| p.transform.position) {
            world.particles.spawn_burst(
                pp + Vec3::new(0.0, 1.0, 0.0),
                22,
                [1.0, 0.84, 0.28, 1.0],
                4.8,
            );
            world.push_floating_text(pp + Vec3::new(0.0, 2.3, 0.0), en, [1.0, 0.86, 0.30, 1.0]);
        }
        return Some((en, cn));
    }

    let pid = world.pet_id?;
    // 2. Dogfish (`FISH_RETURN_FORM_ID = 255`): reverts pet even if permanently transformed!
    if form_id == openrunic_world::FISH_RETURN_FORM_ID {
        let mut burst_pos = None;
        if let Some(pet) = world.entities.iter_mut().find(|e| e.id == pid) {
            if let Some(tf) = pet.pet_transform.take() {
                if !tf.orig_mesh_key.is_empty() {
                    pet.mesh_key = tf.orig_mesh_key;
                }
                pet.skeleton_key = tf.orig_skeleton_key;
                pet.anim.play("Idle", true, 0.0);
            }
            burst_pos = Some(pet.transform.position);
        }
        if let Some(bp) = burst_pos {
            world.particles.spawn_burst(
                bp + Vec3::new(0.0, 0.9, 0.0),
                20,
                [0.65, 0.92, 1.0, 1.0],
                4.2,
            );
        }
        return Some(("Original Form", "恢复原貌"));
    }

    // 3. Monster transform fish (`0..=11`)!
    let (en, cn, mesh_path, dmg_mult, speed_mult) = openrunic_world::fish_form_info(form_id);
    if vfs.exists(mesh_path) && !world.meshes.contains_key(mesh_path) {
        if let Ok(mesh) = load_mesh(vfs, pack, mesh_path) {
            let dir = mesh_path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            let mut st = LoaderState::new(vfs);
            st.register_mesh_materials(vfs, world, dir, &mesh);
            world.meshes.insert(mesh_path.to_string(), mesh);
        }
    }
    let skel_key = if vfs.exists(mesh_path) {
        let dir = mesh_path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        let skel_ref = world
            .meshes
            .get(mesh_path)
            .and_then(|m| m.skeleton_name.clone());
        attach_entity_skeleton(vfs, world, dir, skel_ref.as_deref(), None, false)
    } else {
        None
    };
    let mut burst_pos = None;
    if let Some(pet) = world.entities.iter_mut().find(|e| e.id == pid) {
        let (orig_mesh_key, orig_skeleton_key) = if let Some(ref existing) = pet.pet_transform {
            (
                existing.orig_mesh_key.clone(),
                existing.orig_skeleton_key.clone(),
            )
        } else {
            (pet.mesh_key.clone(), pet.skeleton_key.clone())
        };
        if world.meshes.contains_key(mesh_path) {
            pet.mesh_key = mesh_path.to_string();
            if let Some(sk) = skel_key {
                pet.skeleton_key = Some(sk);
            }
        }
        pet.pet_transform = Some(openrunic_world::PetTransform {
            form_id,
            form_name_en: en.into(),
            form_name_zh: cn.into(),
            mesh_key: mesh_path.into(),
            orig_mesh_key,
            orig_skeleton_key,
            dmg_mult,
            speed_mult,
            remaining: if permanent { None } else { Some(180.0) },
        });
        burst_pos = Some(pet.transform.position);
    }
    if let Some(bp) = burst_pos {
        world.particles.spawn_burst(
            bp + Vec3::new(0.0, 0.9, 0.0),
            24,
            [0.36, 0.88, 1.0, 1.0],
            4.8,
        );
    }
    Some((en, cn))
}

fn probe_anim_hit_time(vfs: &Vfs, mesh_dir: &str, clip: &str) -> Option<f32> {
    for dir in [mesh_dir, "media/models/pcs/hum_m", "media/models/pcs/hum_f"] {
        if dir.is_empty() {
            continue;
        }
        for path in vfs.files_in_dir(dir, ".animation") {
            if let Ok(bytes) = vfs.read(&path) {
                if let Some(tbl) = AnimationEventTable::parse_bytes(&bytes) {
                    if let Some(t) = tbl.hit_time(clip).or_else(|| tbl.hit_time("attack1")) {
                        return Some(t);
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires OPENRUNIC_DATA pointing at a local Torchlight II install"]
    fn act1_town_collision_and_dungeon_resolve_smoke() {
        let Some(root) = std::env::var_os("OPENRUNIC_DATA") else {
            return;
        };
        let vfs = Vfs::open_game_dir(std::path::Path::new(&root)).unwrap();
        let args = RunArgs {
            data: Some(root.into()),
            ..Default::default()
        };
        let world = load_world_from_data(&vfs, None, &args).unwrap();
        let start = world.player().unwrap().transform.position;
        assert!(
            world
                .collision
                .try_sample_walkable(start.x, start.z, start.y, 0.85, 0.72)
                .is_some(),
            "spawn {start:?} is not on a walkable cell"
        );
        let mut max_travel = 0.0f32;
        for deg in (0..360).step_by(45) {
            let rad = (deg as f32).to_radians();
            let dx = rad.cos() * 0.25;
            let dz = rad.sin() * 0.25;
            let mut p = start;
            let mut prev_y = p.y;
            for _ in 0..24 {
                p = world.collision.move_and_slide(p, [dx, dz], 0.45);
                let dy = prev_y - p.y;
                assert!(
                    dy <= 0.75,
                    "dir {deg} dropped {dy:.2}m in a single step: {prev_y:.2} -> {:.2} at {p:?}",
                    p.y
                );
                prev_y = p.y;
            }
            let dist = ((p.x - start.x).powi(2) + (p.z - start.z).powi(2)).sqrt();
            eprintln!(
                "  walk deg={deg:>3} -> ({:.2}, {:.2}, {:.2}) dist={dist:.2}",
                p.x, p.y, p.z
            );
            max_travel = max_travel.max(dist);
        }
        assert!(
            max_travel > 2.5,
            "hero appears trapped near spawn (max_travel={max_travel:.2})"
        );
        assert!(resolve_dungeon_target(&vfs, "CrowsPass").is_some());
        assert!(resolve_dungeon_target(&vfs, "Zeryphesh").is_some());
    }

    #[test]
    #[ignore = "requires OPENRUNIC_DATA pointing at a local Torchlight II install"]
    fn all_hero_classes_and_pets_have_core_anims() {
        let Some(root) = std::env::var_os("OPENRUNIC_DATA") else {
            return;
        };
        let vfs = Vfs::open_game_dir(std::path::Path::new(&root)).unwrap();
        for c in &HERO_CLASSES {
            for (g, list) in [(0, c.meshes), (1, c.meshes_female)] {
                let Some(&mpath) = list.first() else { continue };
                let mesh = load_mesh(&vfs, None, mpath).unwrap();
                let dir = mpath.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                let (_, skel) = load_skeleton_with_anims(
                    &vfs,
                    dir,
                    mesh.skeleton_name.as_deref().unwrap(),
                    None,
                    true,
                )
                .unwrap();
                for req in ["Idle", "Run", "Attack"] {
                    let idx = skel.find_animation(req).unwrap_or_else(|| {
                        let names: Vec<&str> =
                            skel.animations.iter().map(|a| a.name.as_str()).collect();
                        panic!("{} g={} ({mpath}) missing '{req}': {names:?}", c.name, g);
                    });
                    assert!(
                        skel.animations[idx].tracks.len() >= 10,
                        "{} g={} '{req}' has too few tracks",
                        c.name,
                        g
                    );
                }
            }
        }
        for p in &PET_DEFS {
            let mesh = load_mesh(&vfs, None, p.mesh).unwrap();
            let dir = p.mesh.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            let (_, skel) = load_skeleton_with_anims(
                &vfs,
                dir,
                mesh.skeleton_name.as_deref().unwrap(),
                None,
                false,
            )
            .unwrap();
            for req in ["Idle", "Run", "Attack"] {
                assert!(
                    skel.find_animation(req).is_some(),
                    "pet {} missing '{req}'",
                    p.name_en
                );
            }
        }
    }

    #[test]
    fn mapworks_modifier_scales_encounter_level_stats_and_champions() {
        let mut world = GameWorld::new();
        world.scene.source_path = "media/layouts/esthshrine/rules.template".into();
        let prof = PlayerProfile {
            level: 10,
            ng_plus: 0,
            ..Default::default()
        };

        let mut m1 = Entity::new("Mob1", EntityKind::Monster, Faction::Hostile, Vec3::ZERO);
        m1.hp = 100.0;
        m1.max_hp = 100.0;
        m1.damage = 10.0;
        m1.move_speed = 4.0;
        let id1 = world.spawn_entity(m1);

        let map = mapworks_modifier(3, 0); // Rotting Crypts Lv.65, +60% MF, Champion Packs
        assert_eq!(map.level, 65);
        assert_eq!(map.mf_bonus, 60);
        assert!(map.extra_champions);
        apply_mapworks_modifier(&mut world, &prof, map);

        let scaled = world.entities.iter().find(|e| e.id == id1).unwrap();
        assert_eq!(scaled.tier, MonsterTier::Champion);
        assert!(
            scaled.max_hp > 400.0,
            "Lv.65 map + champion scaling should raise HP dramatically, got {}",
            scaled.max_hp
        );
        assert!(scaled.damage > 25.0);
        assert_eq!(world.active_map.as_ref().unwrap().level, 65);

        // Layout-spawned monsters receive baseline zone-level scaling uniformly.
        let mut world2 = GameWorld::new();
        let mut lm = Entity::new(
            "LayoutMob",
            EntityKind::Monster,
            Faction::Hostile,
            Vec3::ZERO,
        );
        lm.hp = 60.0;
        lm.max_hp = 60.0;
        lm.damage = 12.0;
        let lmid = world2.spawn_entity(lm);
        let lv = zone_recommended_level("media/layouts/act3_bogs/blightbogs.layout", 1); // Act 3 NG+
        let hp_s = 1.0 + (lv.saturating_sub(1) as f32) * 0.14;
        let dmg_s = 1.0 + (lv.saturating_sub(1) as f32) * 0.10;
        scale_existing_zone_monsters(&mut world2, hp_s, dmg_s);
        let lm_after = world2.entities.iter().find(|e| e.id == lmid).unwrap();
        assert!(lm_after.max_hp > 300.0 && lm_after.damage > 45.0);
    }

    #[test]
    #[ignore = "requires OPENRUNIC_DATA pointing at a local Torchlight II install"]
    fn q1_q3_pak_hydration_sets_fish_dungeons_and_quests() {
        let Some(root) = std::env::var_os("OPENRUNIC_DATA") else {
            return;
        };
        let vfs = Vfs::open_game_dir(std::path::Path::new(&root)).unwrap();
        let mut db = openrunic_formats::rpg_data::ItemDatabase::index(&vfs);
        let mut world = GameWorld::new();
        hydrate_world_sets(&vfs, &mut db, &mut world);
        eprintln!(
            "[q1-q3-test] sets={} fish_files={} dungeon_files={} quest_files={}",
            world.sets.sets.len(),
            db.fish_items.len(),
            db.dungeons.len(),
            db.quests.len()
        );
        assert!(
            world.sets.sets.len() >= 80,
            "expected >= 80 hydrated item sets, got {}",
            world.sets.sets.len()
        );
        assert!(
            db.fish_items.len() >= 40,
            "expected >= 40 fish .DAT entries, got {}",
            db.fish_items.len()
        );
        let atlas = build_dungeon_atlas(&vfs, &mut db);
        eprintln!("[q1-q3-test] playable atlas entries={}", atlas.len());
        assert!(
            atlas.len() >= 45,
            "expected >= 45 playable World Atlas dungeons/overworlds, got {}",
            atlas.len()
        );
        hydrate_all_dat_quests(&vfs, &mut db, &mut world);
        let side_n = world.quests.available_sidequests(0).len();
        eprintln!("[q1-q3-test] playable sidequests={side_n}");
        assert!(
            side_n >= 50,
            "expected >= 50 playable sidequests (30 curated + DAT-hydrated), got {side_n}"
        );
    }
}
