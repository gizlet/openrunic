//! Parser for Torchlight II `MEDIA/SOUNDS/*.DAT` sound bank manifests (`[SOUND]` entries with
//! `NAME`, `VOLUME`, `RADIUS`, and child `FILE` variant lists).

use std::collections::HashMap;

use crate::dat::{self, DatNode, HashDict};
use crate::normalize_path;

#[derive(Clone, Debug)]
pub struct SoundEntry {
    pub volume: f32,
    pub radius: f32,
    pub files: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SoundBank {
    entries: HashMap<String, SoundEntry>,
}

impl SoundBank {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn ingest_bytes(&mut self, bytes: &[u8]) {
        if let Ok(root) = dat::parse_auto(bytes, Some(HashDict::builtin())) {
            self.ingest_node(&root);
        }
    }

    fn ingest_node(&mut self, node: &DatNode) {
        if node.name.eq_ignore_ascii_case("SOUND") {
            if let Some(name) = node.prop_str("NAME").filter(|s| !s.trim().is_empty()) {
                let volume = node.prop_f32("VOLUME").unwrap_or(0.65).clamp(0.05, 1.5);
                let radius = node.prop_f32("RADIUS").unwrap_or(18.0).clamp(4.0, 80.0);
                let mut files: Vec<String> = node
                    .props_named("FILE")
                    .filter_map(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(normalize_path)
                    .collect();
                for ch in &node.children {
                    for v in ch.props_named("FILE") {
                        if let Some(s) = v.as_str().filter(|s| !s.trim().is_empty()) {
                            files.push(normalize_path(s));
                        }
                    }
                }
                if !files.is_empty() {
                    self.entries.insert(
                        name.trim().to_ascii_lowercase(),
                        SoundEntry {
                            volume,
                            radius,
                            files,
                        },
                    );
                }
            }
            return;
        }
        for ch in &node.children {
            self.ingest_node(ch);
        }
    }

    /// Pick a sound variant `(vfs_path, volume, radius)` by logical name (case-insensitive).
    pub fn pick(&self, name: &str, seed: usize) -> Option<(&str, f32, f32)> {
        let entry = self.entries.get(&name.trim().to_ascii_lowercase())?;
        let file = entry.files.get(seed % entry.files.len())?;
        Some((file.as_str(), entry.volume, entry.radius))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sound_bank_dat() {
        let txt = r#"
[SOUNDS]
  [SOUND]
    <STRING>NAME:SwordSwing
    <FLOAT>VOLUME:0.45
    <FLOAT>RADIUS:12
    [FILES]
      <STRING>FILE:media/sounds/swoosh/a.wav
      <STRING>FILE:media/sounds/swoosh/b.wav
    [/FILES]
  [/SOUND]
[/SOUNDS]
"#;
        let mut bank = SoundBank::default();
        bank.ingest_bytes(txt.as_bytes());
        assert_eq!(bank.len(), 1);
        let (p0, v0, r0) = bank.pick("swordswing", 0).unwrap();
        let (p1, _, _) = bank.pick("SWORDSWING", 1).unwrap();
        assert_eq!(p0, "media/sounds/swoosh/a.wav");
        assert_eq!(p1, "media/sounds/swoosh/b.wav");
        assert!((v0 - 0.45).abs() < 1e-4 && (r0 - 12.0).abs() < 1e-4);
    }
}
