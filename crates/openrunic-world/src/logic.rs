//! Engine substrate for data-driven Runic gameplay:
//! `TriggerBox`, `LogicGroup`, `Timeline` keyframe runner, and `SkillEvent` / `Affix` hook structs.

use openrunic_formats::math::{Aabb, Vec3};

#[derive(Clone, Debug)]
pub struct TriggerBox {
    pub id: u64,
    pub name: String,
    pub bounds: Aabb,
    pub once: bool,
    pub fired: bool,
    pub inside: bool,
    pub target_logic_id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LogicOp {
    Relay,
    Once,
    Counter {
        target: u32,
        current: u32,
    },
    Delay {
        seconds: f32,
        remaining: f32,
        armed: bool,
    },
    Random {
        chance: f32,
        seed: u64,
    },
    Gate {
        open: bool,
    },
}

/// Periodic environmental dungeon hazard (floor spikes, poison vent, flame jet).
#[derive(Clone, Debug)]
pub struct WorldTrap {
    pub id: u64,
    pub name: String,
    pub pos: Vec3,
    pub radius: f32,
    pub period_secs: f32,
    pub active_secs: f32,
    pub timer: f32,
    pub damage: f32,
    pub element: u8, // 0=Physical, 1=Fire, 2=Ice, 3=Electric, 4=Poison
    pub enabled: bool,
    pub hit_cooldown: f32,
}

impl WorldTrap {
    pub fn is_firing(&self) -> bool {
        if !self.enabled || self.period_secs <= 0.05 {
            return false;
        }
        let phase = self.timer.rem_euclid(self.period_secs);
        phase >= (self.period_secs - self.active_secs).max(0.0)
    }

    pub fn is_warning(&self) -> bool {
        if !self.enabled || self.period_secs <= 0.05 {
            return false;
        }
        let phase = self.timer.rem_euclid(self.period_secs);
        let warn_start = (self.period_secs - self.active_secs - 0.75).max(0.0);
        phase >= warn_start && !self.is_firing()
    }
}

/// Smashable dungeon barrel, crate, urn, or ember crystal that bursts for loot/gold.
#[derive(Clone, Debug)]
pub struct DestructibleProp {
    pub id: u64,
    pub label: String,
    pub pos: Vec3,
    pub radius: f32,
    pub broken: bool,
    pub loot_tier: u8,
}

/// Interactive dungeon gate/door linked to a lever, pressure plate, or wave-clear room lock.
#[derive(Clone, Debug)]
pub struct LockedDoor {
    pub id: u64,
    pub label: String,
    pub pos: Vec3,
    pub collider_id: u64,
    pub locked: bool,
    pub lever_id: Option<u64>,
    pub unlock_on_wave_clear: bool,
}

/// Arena wave-spawn lock: stepping inside seals `door_ids` and spawns waves until cleared!
#[derive(Clone, Debug)]
pub struct WaveRoom {
    pub id: u64,
    pub name: String,
    pub center: Vec3,
    pub radius: f32,
    pub waves_total: u8,
    pub waves_spawned: u8,
    pub active: bool,
    pub cleared: bool,
    pub door_ids: Vec<u64>,
}

/// Timed survival / escort defense objective inside a challenge room or dungeon event.
#[derive(Clone, Debug)]
pub struct SurvivalObjective {
    pub id: u64,
    pub label_en: String,
    pub label_zh: String,
    pub total_secs: f32,
    pub remaining_secs: f32,
    pub active: bool,
    pub completed: bool,
}

#[derive(Clone, Debug)]
pub struct LogicGroup {
    pub id: u64,
    pub name: String,
    pub op: LogicOp,
    pub fired: bool,
    pub output_timelines: Vec<u64>,
    pub output_event: String,
}

#[derive(Clone, Debug)]
pub struct TimelineKey {
    pub time: f32,
    pub value: f32,
    pub event_tag: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Timeline {
    pub id: u64,
    pub name: String,
    pub duration: f32,
    pub looping: bool,
    pub playing: bool,
    pub elapsed: f32,
    pub keys: Vec<TimelineKey>,
}

impl Timeline {
    pub fn sample(&self) -> f32 {
        if self.keys.is_empty() {
            return 0.0;
        }
        if self.keys.len() == 1 || self.elapsed <= self.keys[0].time {
            return self.keys[0].value;
        }
        let last = self.keys.len() - 1;
        if self.elapsed >= self.keys[last].time {
            return self.keys[last].value;
        }
        let mut hi = 1;
        while hi < last && self.keys[hi].time < self.elapsed {
            hi += 1;
        }
        let a = &self.keys[hi - 1];
        let b = &self.keys[hi];
        let t = ((self.elapsed - a.time) / (b.time - a.time).max(1e-6)).clamp(0.0, 1.0);
        a.value + (b.value - a.value) * t
    }
}

/// Data-driven skill event descriptor (hook for future skill system expansion).
#[derive(Clone, Debug, Default)]
pub struct SkillEvent {
    pub skill_id: String,
    pub event_type: String,
    pub damage_scale: f32,
    pub radius: f32,
    pub mana_cost: f32,
    pub cooldown: f32,
}

/// Data-driven item/unit affix modifier (hook for future loot & stat expansion).
#[derive(Clone, Debug, Default)]
pub struct Affix {
    pub name: String,
    pub effect_type: String,
    pub min_value: f32,
    pub max_value: f32,
    pub duration: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogicWire {
    pub source_id: u64,
    pub output_event: String,
    pub target_id: u64,
    pub input_event: String,
}

#[derive(Clone, Debug, Default)]
pub struct LogicRuntime {
    pub triggers: Vec<TriggerBox>,
    pub groups: Vec<LogicGroup>,
    pub timelines: Vec<Timeline>,
    pub wires: Vec<LogicWire>,
    pub traps: Vec<WorldTrap>,
    pub destructibles: Vec<DestructibleProp>,
    pub doors: Vec<LockedDoor>,
    pub wave_rooms: Vec<WaveRoom>,
    pub survival: Option<SurvivalObjective>,
    /// Queued `(target_guid, input_event)` commands dispatched by fired wires for the host loop.
    pub pending_actions: Vec<(u64, String)>,
    pub fired_events: Vec<String>,
}

impl LogicRuntime {
    /// Propagate a named output event from `source_id` across all matching [`LogicWire`]s
    /// (cycle-guarded to depth 16).
    pub fn emit_event(&mut self, source_id: u64, output_event: &str) {
        self.emit_event_depth(source_id, output_event, 0);
    }

    fn emit_event_depth(&mut self, source_id: u64, output_event: &str, depth: usize) {
        if depth >= 16 || source_id == 0 || output_event.is_empty() {
            return;
        }
        let matches: Vec<(u64, String)> = self
            .wires
            .iter()
            .filter(|w| {
                w.source_id == source_id && w.output_event.eq_ignore_ascii_case(output_event)
            })
            .map(|w| (w.target_id, w.input_event.clone()))
            .collect();
        for (target_id, input_event) in matches {
            let is_group = self.groups.iter().any(|g| g.id == target_id);
            let is_tl = self.timelines.iter().any(|t| t.id == target_id);
            if is_group
                && (input_event.eq_ignore_ascii_case("Add")
                    || input_event.eq_ignore_ascii_case("Activate")
                    || input_event.eq_ignore_ascii_case("Enable")
                    || input_event.eq_ignore_ascii_case("Trigger"))
            {
                let prev_fired = self
                    .groups
                    .iter()
                    .find(|g| g.id == target_id)
                    .is_some_and(|g| g.fired);
                self.trigger_logic(target_id);
                let now_fired = self
                    .groups
                    .iter()
                    .find(|g| g.id == target_id)
                    .is_some_and(|g| g.fired);
                if now_fired && !prev_fired {
                    self.emit_event_depth(target_id, "Activated", depth + 1);
                }
            } else if is_group && input_event.eq_ignore_ascii_case("Reset") {
                if let Some(g) = self.groups.iter_mut().find(|g| g.id == target_id) {
                    g.fired = false;
                    match &mut g.op {
                        LogicOp::Counter { current, .. } => *current = 0,
                        LogicOp::Delay {
                            seconds,
                            remaining,
                            armed,
                        } => {
                            *remaining = *seconds;
                            *armed = false;
                        }
                        _ => {}
                    }
                }
            } else if is_group
                && (input_event.eq_ignore_ascii_case("Open")
                    || input_event.eq_ignore_ascii_case("Close"))
            {
                let open = input_event.eq_ignore_ascii_case("Open");
                if let Some(g) = self.groups.iter_mut().find(|g| g.id == target_id) {
                    if let LogicOp::Gate { open: ref mut flag } = g.op {
                        *flag = open;
                    }
                }
            } else if is_tl && input_event.eq_ignore_ascii_case("Play") {
                if let Some(tl) = self.timelines.iter_mut().find(|t| t.id == target_id) {
                    tl.playing = true;
                    tl.elapsed = 0.0;
                }
            } else {
                self.pending_actions.push((target_id, input_event));
            }
        }
    }

    pub fn trigger_logic(&mut self, logic_id: u64) {
        let mut start_timelines = Vec::new();
        for g in &mut self.groups {
            if g.id != logic_id {
                continue;
            }
            let fire = match &mut g.op {
                LogicOp::Relay => true,
                LogicOp::Once => !g.fired,
                LogicOp::Counter { target, current } => {
                    *current += 1;
                    *current >= *target && !g.fired
                }
                LogicOp::Delay {
                    seconds,
                    remaining,
                    armed,
                } => {
                    if !*armed {
                        *remaining = (*seconds).max(0.0);
                        *armed = true;
                    }
                    *remaining <= 0.0
                }
                LogicOp::Random { chance, seed } => {
                    *seed = seed
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    let roll = ((*seed >> 33) as f32) / (u32::MAX as f32 * 0.5);
                    roll <= chance.clamp(0.0, 1.0)
                }
                LogicOp::Gate { open } => *open,
            };
            if fire {
                g.fired = true;
                start_timelines.extend_from_slice(&g.output_timelines);
                if !g.output_event.is_empty() {
                    self.fired_events.push(g.output_event.clone());
                }
            }
        }
        for tid in start_timelines {
            if let Some(tl) = self.timelines.iter_mut().find(|t| t.id == tid) {
                tl.playing = true;
                tl.elapsed = 0.0;
            }
        }
    }

    /// Smash any unbroken destructible props within `radius` of `origin` and return them.
    pub fn hit_destructibles(&mut self, origin: Vec3, radius: f32) -> Vec<(u64, String, Vec3, u8)> {
        let mut broken = Vec::new();
        for d in &mut self.destructibles {
            if d.broken {
                continue;
            }
            if origin.distance(d.pos) <= radius + d.radius {
                d.broken = true;
                broken.push((d.id, d.label.clone(), d.pos, d.loot_tier));
            }
        }
        broken
    }

    /// Pull a lever / pressure plate (`lever_id`), unlocking any linked [`LockedDoor`]s and
    /// propagating `"Activated"` across logic wires. Returns unlocked `(door_id, collider_id)`.
    pub fn activate_lever(&mut self, lever_id: u64) -> Vec<(u64, u64)> {
        let mut unlocked = Vec::new();
        for d in &mut self.doors {
            if d.locked && d.lever_id == Some(lever_id) {
                d.locked = false;
                unlocked.push((d.id, d.collider_id));
                self.fired_events.push(format!("door_unlocked:{}", d.id));
            }
        }
        self.emit_event(lever_id, "Activated");
        unlocked
    }

    /// Step all [`WaveRoom`] encounters:
    /// - Activates when the player enters `center` within `radius` (sealing linked doors & spawning Wave 1).
    /// - When `living_hostiles == 0` inside an active room, spawns the next wave or clears the room
    ///   and unlocks all linked `door_ids`.
    ///
    /// Returns `(waves_to_spawn, door_collider_updates)`.
    #[allow(clippy::type_complexity)]
    pub fn step_wave_rooms(
        &mut self,
        player_pos: Vec3,
        living_hostiles: usize,
    ) -> (Vec<(Vec3, usize)>, Vec<(u64, bool)>) {
        let mut spawns = Vec::new();
        let mut door_updates = Vec::new();
        for room in &mut self.wave_rooms {
            if room.cleared {
                continue;
            }
            if !room.active {
                if player_pos.distance(room.center) <= room.radius {
                    room.active = true;
                    room.waves_spawned = 1;
                    for &did in &room.door_ids {
                        if let Some(d) = self.doors.iter_mut().find(|d| d.id == did) {
                            d.locked = true;
                            door_updates.push((d.collider_id, true));
                        }
                    }
                    spawns.push((room.center, 3));
                    self.fired_events.push(format!("wave_start:{}:1", room.id));
                }
            } else if living_hostiles == 0 {
                if room.waves_spawned < room.waves_total {
                    room.waves_spawned += 1;
                    spawns.push((room.center, 3 + room.waves_spawned as usize));
                    self.fired_events
                        .push(format!("wave_start:{}:{}", room.id, room.waves_spawned));
                } else {
                    room.cleared = true;
                    room.active = false;
                    for &did in &room.door_ids {
                        if let Some(d) = self.doors.iter_mut().find(|d| d.id == did) {
                            if d.locked {
                                d.locked = false;
                                door_updates.push((d.collider_id, false));
                            }
                        }
                    }
                    self.fired_events.push(format!("wave_cleared:{}", room.id));
                }
            }
        }
        (spawns, door_updates)
    }

    /// Tick active timed survival/escort objective; returns `true` on the frame it completes.
    pub fn step_survival(&mut self, dt: f32) -> bool {
        if let Some(ref mut surv) = self.survival {
            if surv.active && !surv.completed {
                surv.remaining_secs = (surv.remaining_secs - dt).max(0.0);
                if surv.remaining_secs <= 0.0 {
                    surv.active = false;
                    surv.completed = true;
                    self.fired_events.push(format!("survival_done:{}", surv.id));
                    return true;
                }
            }
        }
        false
    }

    /// Advance all active world traps and return `(trap_name, pos, damage, element)` hits on `actor_pos`.
    pub fn step_traps(&mut self, dt: f32, actor_pos: Vec3) -> Vec<(String, Vec3, f32, u8)> {
        let mut hits = Vec::new();
        for t in &mut self.traps {
            if !t.enabled {
                continue;
            }
            t.timer += dt;
            t.hit_cooldown = (t.hit_cooldown - dt).max(0.0);
            if t.is_firing() && t.hit_cooldown <= 0.0 {
                let dx = actor_pos.x - t.pos.x;
                let dz = actor_pos.z - t.pos.z;
                if dx * dx + dz * dz <= t.radius * t.radius && (actor_pos.y - t.pos.y).abs() < 2.2 {
                    t.hit_cooldown = 0.75;
                    hits.push((t.name.clone(), t.pos, t.damage, t.element));
                }
            }
        }
        hits
    }

    pub fn step(&mut self, dt: f32, actor_pos: Vec3) {
        let mut triggered = Vec::new();
        let mut entered_boxes: Vec<(u64, bool)> = Vec::new();
        for tb in &mut self.triggers {
            let now_in = actor_pos.x >= tb.bounds.min.x
                && actor_pos.x <= tb.bounds.max.x
                && actor_pos.y >= tb.bounds.min.y
                && actor_pos.y <= tb.bounds.max.y
                && actor_pos.z >= tb.bounds.min.z
                && actor_pos.z <= tb.bounds.max.z;
            if now_in && !tb.inside && (!tb.once || !tb.fired) {
                let first = !tb.fired;
                tb.fired = true;
                triggered.push(tb.target_logic_id);
                entered_boxes.push((tb.id, first));
            }
            tb.inside = now_in;
        }
        for lid in triggered {
            self.trigger_logic(lid);
        }
        for (bid, first) in entered_boxes {
            if first {
                self.emit_event(bid, "Triggered First Time");
            }
            self.emit_event(bid, "Triggered");
        }

        // Advance Delay logic groups and emit "Activated" once their countdown elapses.
        let mut delayed_done = Vec::new();
        let mut delayed_timelines = Vec::new();
        for g in &mut self.groups {
            if let LogicOp::Delay {
                ref mut remaining,
                ref mut armed,
                ..
            } = g.op
            {
                if *armed {
                    *remaining -= dt;
                    if *remaining <= 0.0 {
                        *armed = false;
                        g.fired = true;
                        delayed_done.push(g.id);
                        delayed_timelines.extend_from_slice(&g.output_timelines);
                        if !g.output_event.is_empty() {
                            self.fired_events.push(g.output_event.clone());
                        }
                    }
                }
            }
        }
        for tid in delayed_timelines {
            if let Some(tl) = self.timelines.iter_mut().find(|t| t.id == tid) {
                tl.playing = true;
                tl.elapsed = 0.0;
            }
        }
        for gid in delayed_done {
            self.emit_event(gid, "Activated");
        }

        for tl in &mut self.timelines {
            if !tl.playing {
                continue;
            }
            let prev = tl.elapsed;
            tl.elapsed += dt;
            for k in &tl.keys {
                if k.time > prev && k.time <= tl.elapsed {
                    if let Some(tag) = &k.event_tag {
                        self.fired_events.push(tag.clone());
                    }
                }
            }
            if tl.elapsed >= tl.duration {
                if tl.looping && tl.duration > 1e-4 {
                    tl.elapsed = tl.elapsed.rem_euclid(tl.duration);
                } else {
                    tl.elapsed = tl.duration;
                    tl.playing = false;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_dispatches_logic_and_timeline() {
        let mut rt = LogicRuntime::default();
        rt.triggers.push(TriggerBox {
            id: 1,
            name: "GateTrigger".into(),
            bounds: Aabb::new(Vec3::splat(-1.0), Vec3::splat(1.0)),
            once: true,
            fired: false,
            inside: false,
            target_logic_id: 10,
        });
        rt.groups.push(LogicGroup {
            id: 10,
            name: "OpenGate".into(),
            op: LogicOp::Once,
            fired: false,
            output_timelines: vec![20],
            output_event: "gate_triggered".into(),
        });
        rt.timelines.push(Timeline {
            id: 20,
            name: "GateLift".into(),
            duration: 1.0,
            looping: false,
            playing: false,
            elapsed: 0.0,
            keys: vec![
                TimelineKey {
                    time: 0.0,
                    value: 0.0,
                    event_tag: None,
                },
                TimelineKey {
                    time: 0.5,
                    value: 2.0,
                    event_tag: Some("gate_half".into()),
                },
            ],
        });

        rt.step(0.1, Vec3::ZERO);
        assert_eq!(rt.fired_events, vec!["gate_triggered"]);
        rt.step(0.45, Vec3::ZERO);
        assert!(rt.fired_events.contains(&"gate_half".to_string()));
        assert!((rt.timelines[0].sample() - 2.0).abs() < 1e-4);

        rt.wires.push(LogicWire {
            source_id: 100,
            output_event: "Triggered First Time".into(),
            target_id: 200,
            input_event: "Open".into(),
        });
        rt.emit_event(100, "Triggered First Time");
        assert_eq!(rt.pending_actions, vec![(200, "Open".into())]);

        // Delay group, world trap, and destructible prop verification.
        rt.groups.push(LogicGroup {
            id: 50,
            name: "DelayDoor".into(),
            op: LogicOp::Delay {
                seconds: 0.5,
                remaining: 0.5,
                armed: false,
            },
            fired: false,
            output_timelines: Vec::new(),
            output_event: "delay_done".into(),
        });
        rt.trigger_logic(50);
        rt.step(0.25, Vec3::ZERO);
        assert!(!rt.fired_events.contains(&"delay_done".to_string()));
        rt.step(0.30, Vec3::ZERO);
        assert!(rt.fired_events.contains(&"delay_done".to_string()));

        rt.destructibles.push(DestructibleProp {
            id: 77,
            label: "Barrel".into(),
            pos: Vec3::new(1.0, 0.0, 0.0),
            radius: 0.8,
            broken: false,
            loot_tier: 1,
        });
        assert_eq!(rt.hit_destructibles(Vec3::ZERO, 1.2).len(), 1);
        assert!(rt.hit_destructibles(Vec3::ZERO, 1.2).is_empty());

        rt.traps.push(WorldTrap {
            id: 88,
            name: "Flame Jet".into(),
            pos: Vec3::ZERO,
            radius: 2.0,
            period_secs: 4.0,
            active_secs: 1.0,
            timer: 3.1,
            damage: 15.0,
            element: 1,
            enabled: true,
            hit_cooldown: 0.0,
        });
        assert_eq!(rt.step_traps(0.1, Vec3::ZERO).len(), 1);
        assert!(rt.step_traps(0.1, Vec3::ZERO).is_empty());
    }

    #[test]
    fn locked_doors_wave_rooms_and_survival_vm_work() {
        let mut rt = LogicRuntime::default();
        rt.doors.push(LockedDoor {
            id: 501,
            label: "Crypt Gate".into(),
            pos: Vec3::new(0.0, 0.0, 5.0),
            collider_id: 901,
            locked: true,
            lever_id: Some(601),
            unlock_on_wave_clear: false,
        });
        let unlocked = rt.activate_lever(601);
        assert_eq!(unlocked, vec![(501, 901)]);
        assert!(!rt.doors[0].locked);

        // Wave room locks door 502 on enter, spawns 2 waves, then unlocks door 502 on clear.
        rt.doors.push(LockedDoor {
            id: 502,
            label: "Arena Gate".into(),
            pos: Vec3::new(10.0, 0.0, 0.0),
            collider_id: 902,
            locked: false,
            lever_id: None,
            unlock_on_wave_clear: true,
        });
        rt.wave_rooms.push(WaveRoom {
            id: 701,
            name: "Trial Arena".into(),
            center: Vec3::new(10.0, 0.0, 0.0),
            radius: 4.0,
            waves_total: 2,
            waves_spawned: 0,
            active: false,
            cleared: false,
            door_ids: vec![502],
        });
        let (sp1, du1) = rt.step_wave_rooms(Vec3::new(10.0, 0.0, 0.0), 0);
        assert_eq!(sp1.len(), 1);
        assert_eq!(du1, vec![(902, true)]);
        assert!(rt.doors[1].locked);
        // Enemies still alive -> no new wave yet.
        let (sp_wait, du_wait) = rt.step_wave_rooms(Vec3::new(10.0, 0.0, 0.0), 2);
        assert!(sp_wait.is_empty() && du_wait.is_empty());
        // Wave 1 cleared -> Wave 2 spawns!
        let (sp2, _) = rt.step_wave_rooms(Vec3::new(10.0, 0.0, 0.0), 0);
        assert_eq!(sp2.len(), 1);
        // Wave 2 cleared -> room cleared & door 502 unlocked!
        let (sp3, du3) = rt.step_wave_rooms(Vec3::new(10.0, 0.0, 0.0), 0);
        assert!(sp3.is_empty());
        assert_eq!(du3, vec![(902, false)]);
        assert!(!rt.doors[1].locked);
        assert!(rt.wave_rooms[0].cleared);

        // Timed survival objective completes cleanly.
        rt.survival = Some(SurvivalObjective {
            id: 801,
            label_en: "Survive the Phase Rift".into(),
            label_zh: "坚守相位裂隙".into(),
            total_secs: 2.0,
            remaining_secs: 2.0,
            active: true,
            completed: false,
        });
        assert!(!rt.step_survival(1.0));
        assert!(rt.step_survival(1.2));
        assert!(rt.survival.as_ref().unwrap().completed);
    }
}
