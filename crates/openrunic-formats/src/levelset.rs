//! `.RULESET` / `.LEVELSET` / `MEDIA/DUNGEONS/*.DAT` parser and deterministic seeded room-piece
//! stitcher.

use std::collections::{HashMap, HashSet};

use crate::dat::{self, DatNode, HashDict};
use crate::math::{Quat, Transform, Vec3};
use crate::normalize_path;
use crate::vfs::Vfs;

/// Mesh variants and optional collision mesh for a Torchlight II `MEDIA/LEVELSETS/*.DAT` `[PIECE]`.
#[derive(Clone, Debug, Default)]
pub struct RoomPieceEntry {
    pub files: Vec<String>,
    pub collision: Option<String>,
}

/// Catalog mapping signed 64-bit room-piece GUIDs to `.mesh` paths, loaded from the top-level
/// `media/levelsets/*.dat` files in the VFS.
#[derive(Clone, Debug, Default)]
pub struct RoomPieceCatalog {
    pub pieces: HashMap<i64, RoomPieceEntry>,
    pub files_loaded: usize,
}

impl RoomPieceCatalog {
    pub fn load(vfs: &Vfs) -> Self {
        let mut cat = Self::default();
        let dict = HashDict::builtin();
        for path in vfs.files_in_dir("media/levelsets", ".dat") {
            let Ok(raw) = vfs.read(&path) else {
                continue;
            };
            let Ok(root) = dat::parse_auto(&raw, Some(dict)) else {
                continue;
            };
            cat.files_loaded += 1;
            cat.ingest_node(&root);
        }
        cat
    }

    fn ingest_node(&mut self, node: &DatNode) {
        if node.name.eq_ignore_ascii_case("PIECE") {
            if let Some(guid) = node.prop_i64("GUID") {
                let mut files: Vec<String> = node
                    .props_named("FILE")
                    .filter_map(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(normalize_path)
                    .collect();
                if files.is_empty() {
                    if let Some(m) = node.prop_str("MESH").or_else(|| node.prop_str("MESHFILE")) {
                        if !m.trim().is_empty() {
                            files.push(normalize_path(m));
                        }
                    }
                }
                let collision = node
                    .prop_str("COLLISIONFILE")
                    .filter(|s| !s.trim().is_empty())
                    .map(normalize_path);
                if !files.is_empty() || collision.is_some() {
                    self.pieces
                        .insert(guid, RoomPieceEntry { files, collision });
                }
            }
        }
        for c in &node.children {
            self.ingest_node(c);
        }
    }

    /// Resolve a room-piece GUID and variant index to its primary `.mesh` path.
    pub fn resolve_mesh(&self, guid: i64, variant: usize) -> Option<&str> {
        let entry = self.pieces.get(&guid)?;
        entry
            .files
            .get(variant)
            .or_else(|| entry.files.first())
            .map(String::as_str)
    }

    /// Resolve a room-piece GUID to its optional collision `.mesh` path.
    pub fn resolve_collision(&self, guid: i64) -> Option<&str> {
        self.pieces.get(&guid)?.collision.as_deref()
    }
}

#[derive(Clone, Debug)]
pub struct RoomPieceDef {
    pub name: String,
    pub layout: String,
    pub weight: f32,
    pub width: f32,
    pub depth: f32,
    pub exits: Vec<[i32; 2]>, // cardinal offsets: (1,0), (-1,0), (0,1), (0,-1)
}

#[derive(Clone, Debug, Default)]
pub struct LevelSet {
    pub name: String,
    pub tile_size: f32,
    pub min_pieces: usize,
    pub max_pieces: usize,
    pub pieces: Vec<RoomPieceDef>,
}

#[derive(Clone, Debug)]
pub struct PlacedPiece {
    pub grid: [i32; 2],
    pub piece_index: usize,
    pub layout: String,
    pub transform: Transform,
}

impl LevelSet {
    pub fn from_dat(root: &DatNode) -> Self {
        let mut ls = Self {
            name: root
                .prop_str("NAME")
                .or_else(|| root.prop_str("DISPLAYNAME"))
                .unwrap_or("levelset")
                .to_string(),
            tile_size: root
                .prop_f32("TILESIZE")
                .or_else(|| root.prop_f32("CHUNKSIZE"))
                .unwrap_or(16.0),
            min_pieces: root.prop_i64("MINPIECES").unwrap_or(4).max(1) as usize,
            max_pieces: root.prop_i64("MAXPIECES").unwrap_or(12).max(1) as usize,
            pieces: Vec::new(),
        };
        collect_pieces(root, &mut ls.pieces, ls.tile_size);
        ls
    }

    /// Deterministically stitch a connected graph of room pieces using `seed`.
    pub fn stitch(&self, seed: u64) -> Vec<PlacedPiece> {
        if self.pieces.is_empty() {
            return Vec::new();
        }
        let mut rng = SplitMix64(seed);
        let span = self.max_pieces.saturating_sub(self.min_pieces) + 1;
        let target = self.min_pieces + (rng.next_u64() as usize % span);

        let mut placed = Vec::with_capacity(target);
        let mut occupied: HashSet<[i32; 2]> = HashSet::new();
        let mut frontier: Vec<[i32; 2]> = vec![[0, 0]];

        let total_weight: f32 = self.pieces.iter().map(|p| p.weight.max(0.01)).sum();
        while placed.len() < target && !frontier.is_empty() {
            let fi = rng.next_u64() as usize % frontier.len();
            let cell = frontier.swap_remove(fi);
            if !occupied.insert(cell) {
                continue;
            }
            let mut pick = rng.next_f32() * total_weight;
            let mut chosen = 0usize;
            for (i, p) in self.pieces.iter().enumerate() {
                pick -= p.weight.max(0.01);
                if pick <= 0.0 {
                    chosen = i;
                    break;
                }
            }
            let def = &self.pieces[chosen];
            let world_pos = Vec3::new(
                cell[0] as f32 * self.tile_size,
                0.0,
                cell[1] as f32 * self.tile_size,
            );
            placed.push(PlacedPiece {
                grid: cell,
                piece_index: chosen,
                layout: def.layout.clone(),
                transform: Transform {
                    position: world_pos,
                    rotation: Quat::IDENTITY,
                    scale: Vec3::ONE,
                },
            });
            for &[dx, dz] in &def.exits {
                let nb = [cell[0] + dx, cell[1] + dz];
                if !occupied.contains(&nb) {
                    frontier.push(nb);
                }
            }
        }
        placed
    }
}

fn collect_pieces(node: &DatNode, out: &mut Vec<RoomPieceDef>, default_size: f32) {
    let upper = node.name.to_ascii_uppercase();
    if upper == "PIECE" || upper == "LEVELPIECE" || upper == "CHUNK" {
        if let Some(layout) = node
            .prop_str("LAYOUT")
            .or_else(|| node.prop_str("FILE"))
            .or_else(|| node.prop_str("LAYOUTFILE"))
        {
            let mut exits = Vec::new();
            for (k, dir) in [
                ("NORTH", [0, -1]),
                ("SOUTH", [0, 1]),
                ("EAST", [1, 0]),
                ("WEST", [-1, 0]),
            ] {
                if node.prop_bool(k).unwrap_or(false) {
                    exits.push(dir);
                }
            }
            if exits.is_empty() {
                exits = vec![[1, 0], [-1, 0], [0, 1], [0, -1]];
            }
            out.push(RoomPieceDef {
                name: node.prop_str("NAME").unwrap_or("piece").to_string(),
                layout: normalize_path(layout),
                weight: node.prop_f32("WEIGHT").unwrap_or(1.0),
                width: node.prop_f32("WIDTH").unwrap_or(default_size),
                depth: node.prop_f32("DEPTH").unwrap_or(default_size),
                exits,
            });
        }
    }
    for c in &node.children {
        collect_pieces(c, out, default_size);
    }
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dat::parse_text;

    #[test]
    fn levelset_seeded_stitch_is_deterministic() {
        let dat = parse_text(
            r#"
[LEVELSET]
<STRING>NAME:Crypt
<FLOAT>TILESIZE:12
<INTEGER>MINPIECES:5
<INTEGER>MAXPIECES:8
[PIECE]
<STRING>NAME:Hall
<STRING>FILE:media/levels/hall.layout
<FLOAT>WEIGHT:2.0
[/PIECE]
[PIECE]
<STRING>NAME:Room
<STRING>FILE:media/levels/room.layout
<FLOAT>WEIGHT:1.0
[/PIECE]
[/LEVELSET]
"#,
        )
        .unwrap();
        let ls = LevelSet::from_dat(&dat);
        let a = ls.stitch(12345);
        let b = ls.stitch(12345);
        let c = ls.stitch(99999);
        assert!((5..=8).contains(&a.len()));
        assert_eq!(a.len(), b.len());
        assert_eq!(a[2].grid, b[2].grid);
        assert!(
            a.iter().map(|p| p.grid).collect::<Vec<_>>()
                != c.iter().map(|p| p.grid).collect::<Vec<_>>()
                || a.len() != c.len()
        );
    }
}
