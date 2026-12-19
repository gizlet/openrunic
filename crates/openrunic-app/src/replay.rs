//! Deterministic scriptable input replay & assertion runner for headless macOS/CI testing.
//!
//! Script format (one command per line, `#` comments, blank lines ignored):
//! - `wait <frames>`
//! - `press <up|down|left|right|confirm|cancel|pause|bag|attack|interact|hp|mp>`
//! - `move <right> <forward> <frames>`
//! - `shot <path.ppm>`
//! - `dump`
//! - `assert screen=<name>`
//! - `assert zone=<substr>`
//! - `assert has_save=<true|false>`
//! - `assert min_dist=<f32>`
//! - `assert max_drop=<f32>`
//! - `assert gold>=<u32>`
//! - `assert level>=<u32>`
//! - `assert hp<=<f32>` / `assert hp>=<f32>`
//! - `assert pet=<true|false>`
//! - `assert quest_active=<id>` / `assert quest_done=<id>`
//! - `assert lang=<en|zh>`
//! - `assert interact_not=<substr>`
//! - `quit`

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplayKey {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Cancel,
    Pause,
    Bag,
    Attack,
    Interact,
    HpPotion,
    MpPotion,
    Delete,
    Skills,
    Skill1,
    Skill2,
    TabL,
    TabR,
    Portal,
}

#[derive(Clone, Debug)]
pub enum ReplayCmd {
    Wait(u32),
    Press(ReplayKey),
    Move([f32; 2], u32),
    Shot(PathBuf),
    Dump,
    Assert(String),
    Quit,
}

#[derive(Clone, Debug, Default)]
pub struct ReplayRunner {
    cmds: Vec<ReplayCmd>,
    pc: usize,
    remaining: u32,
    active_move: Option<[f32; 2]>,
    pub start_pos: Option<[f32; 3]>,
    pub prev_y: Option<f32>,
    pub max_step_drop: f32,
    pub errors: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ReplayFrame {
    pub press: Option<ReplayKey>,
    pub move_axis: [f32; 2],
    pub shot: Option<PathBuf>,
    pub dump: bool,
    pub asserts: Vec<String>,
    pub quit: bool,
}

impl Default for ReplayFrame {
    fn default() -> Self {
        Self {
            press: None,
            move_axis: [0.0, 0.0],
            shot: None,
            dump: false,
            asserts: Vec::new(),
            quit: false,
        }
    }
}

pub struct ReplaySnapshot<'a> {
    pub screen: &'a str,
    pub zone: &'a str,
    pub lang: &'a str,
    pub pos: [f32; 3],
    pub hp: f32,
    pub mp: f32,
    pub level: u32,
    pub gold: u32,
    pub bag_count: usize,
    pub skill_ranks: u32,
    pub stash_gold: u32,
    pub has_save: bool,
    pub has_pet: bool,
    pub has_portal: bool,
    pub interact_prompt: Option<&'a str>,
    pub active_quests: &'a [String],
    pub completed_quests: &'a [String],
}

impl ReplayRunner {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("read replay script: {e}"))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut cmds = Vec::new();
        for (idx, raw) in text.lines().enumerate() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            let ln = idx + 1;
            match parts[0].to_ascii_lowercase().as_str() {
                "wait" => {
                    let n: u32 = parts
                        .get(1)
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("replay line {ln}: wait requires frame count"))?;
                    cmds.push(ReplayCmd::Wait(n.max(1)));
                }
                "press" => {
                    let k = match parts.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                        Some("up") => ReplayKey::Up,
                        Some("down") => ReplayKey::Down,
                        Some("left") => ReplayKey::Left,
                        Some("right") => ReplayKey::Right,
                        Some("confirm" | "a" | "enter") => ReplayKey::Confirm,
                        Some("cancel" | "b" | "esc") => ReplayKey::Cancel,
                        Some("pause" | "start") => ReplayKey::Pause,
                        Some("bag" | "select" | "i") => ReplayKey::Bag,
                        Some("attack" | "x" | "space") => ReplayKey::Attack,
                        Some("interact" | "f") => ReplayKey::Interact,
                        Some("hp" | "l2" | "1") => ReplayKey::HpPotion,
                        Some("mp" | "r2" | "2") => ReplayKey::MpPotion,
                        Some("delete" | "y") => ReplayKey::Delete,
                        Some("skills" | "k") => ReplayKey::Skills,
                        Some("skill1" | "3") => ReplayKey::Skill1,
                        Some("skill2" | "4") => ReplayKey::Skill2,
                        Some("tab_l" | "l1") => ReplayKey::TabL,
                        Some("tab_r" | "r1") => ReplayKey::TabR,
                        Some("portal" | "tp" | "t") => ReplayKey::Portal,
                        _ => return Err(format!("replay line {ln}: unknown key")),
                    };
                    cmds.push(ReplayCmd::Press(k));
                }
                "move" => {
                    let rx: f32 = parts
                        .get(1)
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("replay line {ln}: move rx ry frames"))?;
                    let ry: f32 = parts
                        .get(2)
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("replay line {ln}: move rx ry frames"))?;
                    let n: u32 = parts
                        .get(3)
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("replay line {ln}: move rx ry frames"))?;
                    cmds.push(ReplayCmd::Move([rx, ry], n.max(1)));
                }
                "shot" => {
                    let rest = line[4..].trim();
                    if rest.is_empty() {
                        return Err(format!("replay line {ln}: shot requires path"));
                    }
                    cmds.push(ReplayCmd::Shot(PathBuf::from(rest)));
                }
                "dump" => cmds.push(ReplayCmd::Dump),
                "assert" => {
                    let expr = line[6..].trim();
                    if expr.is_empty() {
                        return Err(format!("replay line {ln}: assert requires expression"));
                    }
                    cmds.push(ReplayCmd::Assert(expr.to_string()));
                }
                "quit" => cmds.push(ReplayCmd::Quit),
                other => return Err(format!("replay line {ln}: unknown command '{other}'")),
            }
        }
        Ok(Self {
            cmds,
            ..Default::default()
        })
    }

    pub fn is_finished(&self) -> bool {
        self.remaining == 0 && self.pc >= self.cmds.len()
    }

    pub fn reset_walk_tracking(&mut self, pos: [f32; 3]) {
        self.start_pos = Some(pos);
        self.prev_y = Some(pos[1]);
        self.max_step_drop = 0.0;
    }

    pub fn track_pos(&mut self, pos: [f32; 3]) {
        if self.start_pos.is_none() {
            self.start_pos = Some(pos);
        }
        if let Some(py) = self.prev_y {
            let drop = py - pos[1];
            if drop > self.max_step_drop {
                self.max_step_drop = drop;
            }
        }
        self.prev_y = Some(pos[1]);
    }

    pub fn next_frame(&mut self) -> ReplayFrame {
        let mut out = ReplayFrame::default();
        if self.remaining > 0 {
            self.remaining -= 1;
            if let Some(mv) = self.active_move {
                out.move_axis = mv;
            }
            if self.remaining == 0 {
                self.active_move = None;
            }
            return out;
        }
        while self.pc < self.cmds.len() {
            let cmd = self.cmds[self.pc].clone();
            self.pc += 1;
            match cmd {
                ReplayCmd::Wait(n) => {
                    self.remaining = n.saturating_sub(1);
                    self.active_move = None;
                    return out;
                }
                ReplayCmd::Press(k) => {
                    out.press = Some(k);
                    return out;
                }
                ReplayCmd::Move(axis, n) => {
                    out.move_axis = axis;
                    if n > 1 {
                        self.remaining = n - 1;
                        self.active_move = Some(axis);
                    }
                    return out;
                }
                ReplayCmd::Shot(p) => {
                    out.shot = Some(p);
                    return out;
                }
                ReplayCmd::Dump => out.dump = true,
                ReplayCmd::Assert(expr) => out.asserts.push(expr),
                ReplayCmd::Quit => {
                    out.quit = true;
                    return out;
                }
            }
        }
        out
    }

    pub fn check_assert(&mut self, expr: &str, snap: &ReplaySnapshot<'_>) {
        let ok = if let Some(v) = expr.strip_prefix("screen=") {
            snap.screen.eq_ignore_ascii_case(v.trim())
        } else if let Some(v) = expr.strip_prefix("zone=") {
            snap.zone
                .to_ascii_lowercase()
                .contains(&v.trim().to_ascii_lowercase())
        } else if let Some(v) = expr.strip_prefix("lang=") {
            snap.lang
                .to_ascii_lowercase()
                .starts_with(&v.trim().to_ascii_lowercase())
        } else if let Some(v) = expr.strip_prefix("has_save=") {
            snap.has_save == (v.trim() == "true")
        } else if let Some(v) = expr.strip_prefix("pet=") {
            snap.has_pet == (v.trim() == "true")
        } else if let Some(v) = expr.strip_prefix("has_portal=") {
            snap.has_portal == (v.trim() == "true")
        } else if let Some(v) = expr.strip_prefix("min_dist=") {
            let need: f32 = v.trim().parse().unwrap_or(0.0);
            let sp = self.start_pos.unwrap_or(snap.pos);
            let d = ((snap.pos[0] - sp[0]).powi(2) + (snap.pos[2] - sp[2]).powi(2)).sqrt();
            d >= need
        } else if let Some(v) = expr.strip_prefix("max_drop=") {
            let lim: f32 = v.trim().parse().unwrap_or(10.0);
            self.max_step_drop <= lim
        } else if let Some(v) = expr.strip_prefix("gold>=") {
            let need: u32 = v.trim().parse().unwrap_or(0);
            snap.gold >= need
        } else if let Some(v) = expr.strip_prefix("bag>=") {
            let need: usize = v.trim().parse().unwrap_or(0);
            snap.bag_count >= need
        } else if let Some(v) = expr.strip_prefix("skills>=") {
            let need: u32 = v.trim().parse().unwrap_or(0);
            snap.skill_ranks >= need
        } else if let Some(v) = expr.strip_prefix("stash_gold>=") {
            let need: u32 = v.trim().parse().unwrap_or(0);
            snap.stash_gold >= need
        } else if let Some(v) = expr.strip_prefix("level>=") {
            let need: u32 = v.trim().parse().unwrap_or(1);
            snap.level >= need
        } else if let Some(v) = expr.strip_prefix("hp>=") {
            let need: f32 = v.trim().parse().unwrap_or(0.0);
            snap.hp >= need
        } else if let Some(v) = expr.strip_prefix("hp<=") {
            let lim: f32 = v.trim().parse().unwrap_or(f32::INFINITY);
            snap.hp <= lim
        } else if let Some(v) = expr.strip_prefix("mp>=") {
            let need: f32 = v.trim().parse().unwrap_or(0.0);
            snap.mp >= need
        } else if let Some(v) = expr.strip_prefix("mp<=") {
            let lim: f32 = v.trim().parse().unwrap_or(f32::INFINITY);
            snap.mp <= lim
        } else if let Some(v) = expr.strip_prefix("quest_active=") {
            snap.active_quests.iter().any(|q| q == v.trim())
        } else if let Some(v) = expr.strip_prefix("quest_done=") {
            snap.completed_quests.iter().any(|q| q == v.trim())
        } else if let Some(v) = expr.strip_prefix("interact_not=") {
            let bad = v.trim().to_ascii_lowercase();
            snap.interact_prompt
                .is_none_or(|p| !p.to_ascii_lowercase().contains(&bad))
        } else {
            self.errors.push(format!("unknown assertion: {expr}"));
            return;
        };
        if !ok {
            self.errors.push(format!(
                "assertion failed: `{expr}` (screen={}, zone={}, lang={}, pos={:?}, gold={}, lv={}, hp={:.1}, pet={}, has_save={}, max_drop={:.2}, prompt={:?})",
                snap.screen,
                snap.zone,
                snap.lang,
                snap.pos,
                snap.gold,
                snap.level,
                snap.hp,
                snap.has_pet,
                snap.has_save,
                self.max_step_drop,
                snap.interact_prompt,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_parses_and_steps_deterministically() {
        let mut r = ReplayRunner::parse(
            "
            # boot test
            wait 2
            press confirm
            move 1.0 0.0 2
            assert screen=playing
            quit
            ",
        )
        .unwrap();
        assert!(r.next_frame().press.is_none());
        assert!(r.next_frame().press.is_none());
        assert_eq!(r.next_frame().press, Some(ReplayKey::Confirm));
        assert_eq!(r.next_frame().move_axis, [1.0, 0.0]);
        assert_eq!(r.next_frame().move_axis, [1.0, 0.0]);
        let f = r.next_frame();
        assert_eq!(f.asserts, vec!["screen=playing"]);
        assert!(f.quit);
    }
}
