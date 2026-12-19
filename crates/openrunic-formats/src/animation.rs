//! Parser for Torchlight II `.ANIMATION` `.DAT` files extracting named keyframe event times
//! (`HIT`, `ATTACKSOUND`, `FOOTSTEP`, `STEP`, `EFFORT`, `PARTICLE`).

use std::collections::HashMap;

use crate::dat::{self, DatNode, HashDict};
use crate::normalize_path;

/// Standard Runic animation keyframe rate (3ds Max export at 30 fps).
const ANIM_FPS: f32 = 30.0;

#[derive(Clone, Debug)]
pub struct AnimEvent {
    pub name: String,
    pub time_secs: f32,
}

#[derive(Clone, Debug, Default)]
pub struct AnimClipEvents {
    pub file: String,
    pub duration: f32,
    pub events: Vec<AnimEvent>,
}

/// Lookup table mapping lowercase clip/skeleton-stem names to their parsed keyframe events.
#[derive(Clone, Debug, Default)]
pub struct AnimationEventTable {
    clips: HashMap<String, AnimClipEvents>,
}

impl AnimationEventTable {
    pub fn parse_bytes(bytes: &[u8]) -> Option<Self> {
        let root = dat::parse_auto(bytes, Some(HashDict::builtin())).ok()?;
        Some(Self::from_dat(&root))
    }

    pub fn from_dat(root: &DatNode) -> Self {
        let mut table = Self::default();
        collect_clips(root, &mut table.clips);
        table
    }

    pub fn len(&self) -> usize {
        self.clips.len()
    }

    pub fn is_empty(&self) -> bool {
        self.clips.is_empty()
    }

    /// Return the first `HIT` keyframe time (seconds) for `clip_or_stem` (case-insensitive).
    pub fn hit_time(&self, clip_or_stem: &str) -> Option<f32> {
        let key = clip_or_stem
            .trim()
            .to_ascii_lowercase()
            .trim_end_matches(".skeleton")
            .to_string();
        let clip = self.clips.get(&key).or_else(|| {
            self.clips
                .iter()
                .find(|(k, _)| k.contains(&key) || key.contains(k.as_str()))
                .map(|(_, v)| v)
        })?;
        clip.events
            .iter()
            .find(|e| {
                let u = e.name.to_ascii_uppercase();
                u == "HIT" || u == "FIRE" || u == "ATTACKHIT" || u == "LAUNCH"
            })
            .map(|e| e.time_secs)
    }

    pub fn events_for(&self, clip_or_stem: &str) -> &[AnimEvent] {
        let key = clip_or_stem
            .trim()
            .to_ascii_lowercase()
            .trim_end_matches(".skeleton")
            .to_string();
        self.clips
            .get(&key)
            .map(|c| c.events.as_slice())
            .unwrap_or(&[])
    }
}

fn collect_clips(node: &DatNode, out: &mut HashMap<String, AnimClipEvents>) {
    if node.name.eq_ignore_ascii_case("ANIMATION") {
        let name = node.prop_str("NAME").unwrap_or("").trim().to_string();
        let file = node
            .prop_str("FILE")
            .map(normalize_path)
            .unwrap_or_default();
        let duration = node
            .prop_f32("LENGTH")
            .or_else(|| node.prop_f32("DURATION"))
            .or_else(|| node.prop_f32("0xE03B279B"))
            .unwrap_or(0.0)
            .max(0.0);
        let mut events = Vec::new();
        for ch in &node.children {
            if let Some(ev_name) = ch.prop_str("NAME").filter(|s| !s.trim().is_empty()) {
                let frame = ch
                    .prop_f32("FRAME")
                    .or_else(|| ch.prop_f32("TIME"))
                    .or_else(|| ch.prop_f32("0x0E480DE5"));
                if let Some(f) = frame {
                    let secs = if f > 2.5 || (duration > 0.0 && f > duration) {
                        f / ANIM_FPS
                    } else {
                        f
                    };
                    let clamped = if duration > 0.05 {
                        secs.clamp(0.0, duration)
                    } else {
                        secs.max(0.0)
                    };
                    events.push(AnimEvent {
                        name: ev_name.trim().to_string(),
                        time_secs: clamped,
                    });
                }
            }
        }
        events.sort_by(|a, b| a.time_secs.total_cmp(&b.time_secs));
        let entry = AnimClipEvents {
            file: file.clone(),
            duration,
            events,
        };
        if !name.is_empty() {
            out.insert(name.to_ascii_lowercase(), entry.clone());
        }
        if !file.is_empty() {
            let stem = file
                .rsplit('/')
                .next()
                .unwrap_or(&file)
                .trim_end_matches(".skeleton");
            if !stem.is_empty() {
                out.entry(stem.to_string()).or_insert(entry);
            }
        }
        return;
    }
    for ch in &node.children {
        collect_clips(ch, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_animation_hit_events() {
        let txt = r#"
[ANIMATIONS]
  [ANIMATION]
    <STRING>FILE:2haxe1.skeleton
    <STRING>NAME:2HAxe1
    <FLOAT>0xE03B279B:1.16667
    [0x0000A4F9]
      <STRING>NAME:HIT
      <FLOAT>0x0E480DE5:15.0
    [/0x0000A4F9]
    [0x0000A4F9]
      <STRING>NAME:ATTACKSOUND
      <FLOAT>0x0E480DE5:9.0
    [/0x0000A4F9]
  [/ANIMATION]
[/ANIMATIONS]
"#;
        let tbl = AnimationEventTable::parse_bytes(txt.as_bytes()).unwrap();
        assert!((tbl.hit_time("2HAxe1").unwrap() - 0.5).abs() < 1e-3);
        assert_eq!(tbl.events_for("2haxe1").len(), 2);
        assert_eq!(tbl.events_for("2haxe1")[0].name, "ATTACKSOUND");
    }
}
