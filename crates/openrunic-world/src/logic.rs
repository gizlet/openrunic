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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogicOp {
    Relay,
    Once,
    Counter { target: u32, current: u32 },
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

#[derive(Clone, Debug, Default)]
pub struct LogicRuntime {
    pub triggers: Vec<TriggerBox>,
    pub groups: Vec<LogicGroup>,
    pub timelines: Vec<Timeline>,
    pub fired_events: Vec<String>,
}

impl LogicRuntime {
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

    pub fn step(&mut self, dt: f32, actor_pos: Vec3) {
        let mut triggered = Vec::new();
        for tb in &mut self.triggers {
            let now_in = actor_pos.x >= tb.bounds.min.x
                && actor_pos.x <= tb.bounds.max.x
                && actor_pos.y >= tb.bounds.min.y
                && actor_pos.y <= tb.bounds.max.y
                && actor_pos.z >= tb.bounds.min.z
                && actor_pos.z <= tb.bounds.max.z;
            if now_in && !tb.inside && (!tb.once || !tb.fired) {
                tb.fired = true;
                triggered.push(tb.target_logic_id);
            }
            tb.inside = now_in;
        }
        for lid in triggered {
            self.trigger_logic(lid);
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
    }
}
