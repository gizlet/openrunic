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

pub fn make_quest(id: &str) -> Option<QuestState> {
    match id {
        "q_echo_pass" => Some(QuestState {
            id: "q_echo_pass".into(),
            title_en: "The Estherian Enclave".into(),
            title_zh: "埃斯特里亚飞地".into(),
            objectives: vec![
                QuestObjective {
                    id: "talk_guard".into(),
                    label_en: "Speak with a Vanquisher guard".into(),
                    label_zh: "与征服者守卫交谈".into(),
                    current: 0,
                    target: 1,
                },
                QuestObjective {
                    id: "slay_foes".into(),
                    label_en: "Defeat Corrupted Sturmbeorn".into(),
                    label_zh: "击败腐化的风暴熊人".into(),
                    current: 0,
                    target: 3,
                },
                QuestObjective {
                    id: "enter_town".into(),
                    label_en: "Reach the Estherian Enclave".into(),
                    label_zh: "抵达埃斯特里亚飞地".into(),
                    current: 0,
                    target: 1,
                },
            ],
            reward_xp: 90,
            reward_gold: 100,
        }),
        "q_grand_regent" => Some(QuestState {
            id: "q_grand_regent".into(),
            title_en: "The Guardian of the Valley".into(),
            title_zh: "山谷守护者".into(),
            objectives: vec![
                QuestObjective {
                    id: "talk_regent".into(),
                    label_en: "Speak with the Grand Regent".into(),
                    label_zh: "与大摄政官交谈".into(),
                    current: 0,
                    target: 1,
                },
                QuestObjective {
                    id: "visit_pass2".into(),
                    label_en: "Travel to the Temple Steppes".into(),
                    label_zh: "前往神殿阶地".into(),
                    current: 0,
                    target: 1,
                },
            ],
            reward_xp: 140,
            reward_gold: 180,
        }),
        "q_temple_steppes" => Some(QuestState {
            id: "q_temple_steppes".into(),
            title_en: "Into the Temple Steppes".into(),
            title_zh: "深入神殿阶地".into(),
            objectives: vec![
                QuestObjective {
                    id: "slay_foes".into(),
                    label_en: "Clear raiders in the Steppes".into(),
                    label_zh: "清除阶地的劫掠者".into(),
                    current: 0,
                    target: 3,
                },
                QuestObjective {
                    id: "visit_pass3".into(),
                    label_en: "Advance to Crows' Pass".into(),
                    label_zh: "前往乌鸦隘口".into(),
                    current: 0,
                    target: 1,
                },
            ],
            reward_xp: 220,
            reward_gold: 260,
        }),
        "q_defeat_boss" => Some(QuestState {
            id: "q_defeat_boss".into(),
            title_en: "Protect the Guardian!".into(),
            title_zh: "守护水之守护者".into(),
            objectives: vec![QuestObjective {
                id: "defeat_boss".into(),
                label_en: "Defeat General Grell".into(),
                label_zh: "击败格雷尔将军".into(),
                current: 0,
                target: 1,
            }],
            reward_xp: 400,
            reward_gold: 450,
        }),
        "q_wellspring_temple" => Some(QuestState {
            id: "q_wellspring_temple".into(),
            title_en: "The Wellspring Temple".into(),
            title_zh: "涌泉神殿决战".into(),
            objectives: vec![
                QuestObjective {
                    id: "visit_wellspring".into(),
                    label_en: "Enter the Wellspring Temple".into(),
                    label_zh: "深入涌泉神殿地牢".into(),
                    current: 0,
                    target: 1,
                },
                QuestObjective {
                    id: "defeat_guardian".into(),
                    label_en: "Defeat the Corrupted Regent".into(),
                    label_zh: "击败腐化的神殿主宰".into(),
                    current: 0,
                    target: 1,
                },
            ],
            reward_xp: 750,
            reward_gold: 900,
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
                let next_id = match q.id.as_str() {
                    "q_echo_pass" => Some("q_grand_regent"),
                    "q_grand_regent" => Some("q_temple_steppes"),
                    "q_temple_steppes" => Some("q_defeat_boss"),
                    "q_defeat_boss" => Some("q_wellspring_temple"),
                    _ => None,
                };
                self.completed.push(q.id.clone());
                finished.push((q.id, q.title_en, q.title_zh, q.reward_xp, q.reward_gold));
                if let Some(nid) = next_id {
                    if !self.completed.iter().any(|c| c == nid) {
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
            let Some((qid, rest)) = raw.split_once(':') else {
                continue;
            };
            let Some(mut q) = make_quest(qid) else {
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
        assert!(log2.active.is_empty());
    }
}
