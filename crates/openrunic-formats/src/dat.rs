//! Runic Games `.DAT` tree parser & writer (text UTF-16LE/UTF-8 and compiled binary `.DAT.ADM` /
//! `.LAYOUT` / `.TEMPLATE` / `.RAW` / `.HIE` / `.ANIMATION` / `.TRANSLATION`), plus localization
//! string-table loading.

use std::collections::HashMap;
use std::fmt;

use crate::{hex_preview, FormatError, Result};

/// Typed property value inside a Runic `.DAT` node.
#[derive(Clone, Debug, PartialEq)]
pub enum DatValue {
    Int(i32),
    Float(f32),
    Double(f64),
    UnsignedInt(u32),
    Int64(i64),
    String(String),
    Bool(bool),
    Translate(String),
    Note(String),
}

impl DatValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) | Self::Translate(s) | Self::Note(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_f32(&self) -> Option<f32> {
        match *self {
            Self::Float(v) => Some(v),
            Self::Double(v) => Some(v as f32),
            Self::Int(v) => Some(v as f32),
            Self::UnsignedInt(v) => Some(v as f32),
            Self::Int64(v) => Some(v as f32),
            Self::String(ref s) => s.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Self::Int(v) => Some(v as i64),
            Self::UnsignedInt(v) => Some(v as i64),
            Self::Int64(v) => Some(v),
            Self::Float(v) => Some(v as i64),
            Self::Double(v) => Some(v as i64),
            Self::Bool(b) => Some(i64::from(b)),
            Self::String(ref s) => s.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            Self::Int(v) => Some(*v != 0),
            Self::UnsignedInt(v) => Some(*v != 0),
            Self::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" => Some(true),
                "false" | "0" | "no" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn type_tag(&self) -> &'static str {
        match self {
            Self::Int(_) => "INTEGER",
            Self::Float(_) => "FLOAT",
            Self::Double(_) => "DOUBLE",
            Self::UnsignedInt(_) => "UNSIGNED INT",
            Self::Int64(_) => "INTEGER64",
            Self::String(_) => "STRING",
            Self::Bool(_) => "BOOL",
            Self::Translate(_) => "TRANSLATE",
            Self::Note(_) => "NOTE",
        }
    }

    pub fn type_code(&self) -> u32 {
        match self {
            Self::Int(_) => 1,
            Self::Float(_) => 2,
            Self::Double(_) => 3,
            Self::UnsignedInt(_) => 4,
            Self::String(_) => 5,
            Self::Bool(_) => 6,
            Self::Int64(_) => 7,
            Self::Translate(_) => 8,
            Self::Note(_) => 9,
        }
    }
}

impl fmt::Display for DatValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(v) => write!(f, "{v}"),
            Self::Float(v) => write!(f, "{v}"),
            Self::Double(v) => write!(f, "{v}"),
            Self::UnsignedInt(v) => write!(f, "{v}"),
            Self::Int64(v) => write!(f, "{v}"),
            Self::String(s) | Self::Translate(s) | Self::Note(s) => write!(f, "{s}"),
            Self::Bool(b) => write!(f, "{}", if *b { "true" } else { "false" }),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DatProp {
    pub key: String,
    pub value: DatValue,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DatNode {
    pub name: String,
    pub props: Vec<DatProp>,
    pub children: Vec<DatNode>,
}

impl DatNode {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            props: Vec::new(),
            children: Vec::new(),
        }
    }

    pub fn prop(&self, key: &str) -> Option<&DatValue> {
        self.props
            .iter()
            .find(|p| p.key.eq_ignore_ascii_case(key))
            .map(|p| &p.value)
    }

    pub fn props_named<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a DatValue> {
        self.props
            .iter()
            .filter(move |p| p.key.eq_ignore_ascii_case(key))
            .map(|p| &p.value)
    }

    pub fn prop_str(&self, key: &str) -> Option<&str> {
        self.prop(key).and_then(DatValue::as_str)
    }

    pub fn prop_f32(&self, key: &str) -> Option<f32> {
        self.prop(key).and_then(DatValue::as_f32)
    }

    pub fn prop_i64(&self, key: &str) -> Option<i64> {
        self.prop(key).and_then(DatValue::as_i64)
    }

    pub fn prop_bool(&self, key: &str) -> Option<bool> {
        self.prop(key).and_then(DatValue::as_bool)
    }

    pub fn child(&self, name: &str) -> Option<&DatNode> {
        self.children
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a DatNode> {
        self.children
            .iter()
            .filter(move |c| c.name.eq_ignore_ascii_case(name))
    }

    pub fn dump_text(&self) -> String {
        let mut out = String::new();
        self.write_text(&mut out, 0);
        out
    }

    fn write_text(&self, out: &mut String, depth: usize) {
        use std::fmt::Write as _;
        let indent = "\t".repeat(depth);
        let _ = writeln!(out, "{indent}[{}]", self.name);
        for p in &self.props {
            let _ = writeln!(
                out,
                "{indent}\t<{}>{}:{}",
                p.value.type_tag(),
                p.key,
                p.value
            );
        }
        for c in &self.children {
            c.write_text(out, depth + 1);
        }
        let _ = writeln!(out, "{indent}[/{}]", self.name);
    }
}

/// Runic 32-bit rotate-left-5 XOR tag hash (seeded with string length).
pub fn runic_tag_hash(s: &str) -> u32 {
    let mut h = s.len() as u32;
    for b in s.bytes() {
        h = h.rotate_left(5) ^ (b as u32);
    }
    h
}

/// Optional dictionary mapping 32-bit tag hashes back to human-readable ASCII/UTF-8 names.
#[derive(Clone, Debug, Default)]
pub struct HashDict {
    map: HashMap<u32, String>,
}

const BUILTIN_TAGS: &[&str] = &[
    "UNIT",
    "UNITS",
    "BASEFILE",
    "NAME",
    "DISPLAYNAME",
    "UNITTYPE",
    "UNIT_GUID",
    "RESOURCEDIRECTORY",
    "MESHFILE",
    "MESH",
    "SKELETONFILE",
    "ANIMATIONFILE",
    "ANIMATIONS",
    "ANIMATION",
    "FILE",
    "TYPE",
    "SPEED",
    "LOOP",
    "SCALE",
    "SCALEX",
    "SCALEY",
    "SCALEZ",
    "HP",
    "BASEHP",
    "MANA",
    "MP",
    "RUNSPEED",
    "WALKSPEED",
    "ATTACKRANGE",
    "REACH",
    "DAMAGE",
    "MINDAMAGE",
    "MAXDAMAGE",
    "COLLISIONRADIUS",
    "RADIUS",
    "ALIGNMENT",
    "LEVEL",
    "PIECE",
    "PIECES",
    "LEVELSET",
    "LEVELSETS",
    "LEVELTHEME",
    "GUID",
    "COLLISIONFILE",
    "COLLISION",
    "LAYOUT",
    "LAYOUTFILE",
    "WEIGHT",
    "WIDTH",
    "HEIGHT",
    "DEPTH",
    "LENGTH",
    "TILESIZE",
    "CHUNKSIZE",
    "MINPIECES",
    "MAXPIECES",
    "NORTH",
    "SOUTH",
    "EAST",
    "WEST",
    "OBJECTS",
    "BASEOBJECT",
    "PROPERTIES",
    "CHILDREN",
    "DESCRIPTOR",
    "ID",
    "ENABLED",
    "POSITION",
    "ORIENTATION",
    "RIGHT",
    "UP",
    "FORWARD",
    "ANGLE",
    "YAW",
    "COLOR",
    "DIFFUSE",
    "AMBIENT",
    "AMBIENTCOLOR",
    "FOGCOLOR",
    "FOGNEAR",
    "FOGFAR",
    "RANGE",
    "INTENSITY",
    "SOUND",
    "SOUNDS",
    "VOLUME",
    "TRANSLATION",
    "TRANSLATIONS",
    "ORIGINAL",
    "STRING",
    "STRINGS",
    "AFFIX",
    "AFFIXES",
    "SKILL",
    "SKILLS",
    "EFFECT",
    "EFFECTS",
    "DESCRIPTION",
    "ICON",
    "CATEGORY",
    "TAG",
    "TAGS",
    "HERO",
    "FLAGS",
    "TITLE",
    "PI",
    "RULE",
    "RULES",
    "DUNGEON",
    "DUNGEONS",
    "THEME",
    "SKYBOX",
    "MUSIC",
    "DAY",
    "NIGHT",
    // P1-P4 Runic RPG / Quest / Skill / Set / Recipe / Graph tags
    "QUEST",
    "QUESTS",
    "QUESTDIALOG",
    "TEXT",
    "REWARDXP",
    "REWARDGOLD",
    "MINLEVEL",
    "MAXLEVEL",
    "COUNT",
    "SET",
    "SETS",
    "RECIPE",
    "RECIPES",
    "INGREDIENT",
    "OUTPUT",
    "SPAWNCLASS",
    "SPAWNCLASSES",
    "GRAPH",
    "POINT",
    "X",
    "Y",
    "Z",
    "STAT",
    "STATS",
    "VALUE",
    "MIN",
    "MAX",
    "CHANCE",
    "DURATION",
    "COOLDOWN",
    "MANACOST",
    "SKILL_ICON",
    "SKILL_ICON_INACTIVE",
    "TIER1_DESCRIPTION",
    "TIER2_DESCRIPTION",
    "TIER3_DESCRIPTION",
    "MISSILE",
    "MISSILES",
    "EVENTS",
    "TRIGGER",
    "DELAY",
    "RANDOM",
    "DIFFICULTY",
    "RULESET",
    "ACT",
    "REGION",
    "PASSIVE",
    "ACTIVE",
    "WEAPON",
    "ARMOR",
    "FISH",
    "SPELL",
    "SOCKETABLE",
];

impl HashDict {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_builtin_tags() -> Self {
        let mut d = Self::new();
        d.load_from_strings(BUILTIN_TAGS.iter().copied());
        d
    }

    pub fn builtin() -> &'static Self {
        static CACHE: std::sync::OnceLock<HashDict> = std::sync::OnceLock::new();
        CACHE.get_or_init(Self::with_builtin_tags)
    }

    pub fn insert(&mut self, name: &str) {
        self.map.insert(runic_tag_hash(name), name.to_string());
    }

    pub fn insert_hash(&mut self, hash: u32, name: String) {
        self.map.insert(hash, name);
    }

    pub fn resolve(&self, hash: u32) -> Option<&str> {
        self.map.get(&hash).map(String::as_str)
    }

    pub fn load_from_strings<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        for n in names {
            let t = n.trim();
            if !t.is_empty() {
                self.insert(t);
            }
        }
    }
}

/// Auto-detect text (UTF-16LE with/without BOM or UTF-8) vs compiled binary `.DAT` (`.ADM`).
pub fn parse_auto(data: &[u8], dict: Option<&HashDict>) -> Result<DatNode> {
    if data.is_empty() {
        return Err(FormatError::InvalidData("empty DAT payload".into()));
    }
    if looks_like_text(data) {
        let text = decode_text(data);
        parse_text(&text)
    } else {
        parse_binary(data, dict)
    }
}

fn looks_like_text(data: &[u8]) -> bool {
    // UTF-16LE BOM or UTF-8 BOM
    if data.starts_with(&[0xFF, 0xFE]) || data.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return true;
    }
    // UTF-16LE without BOM starting with whitespace or '[' or '<'
    if data.len() >= 4 && data[1] == 0 && data[3] == 0 {
        let first = data[0];
        if first == b'['
            || first == b'<'
            || first == b' '
            || first == b'\t'
            || first == b'\r'
            || first == b'\n'
        {
            return true;
        }
    }
    // ASCII / UTF-8 text starting with whitespace or '[' or '<'
    let first_non_ws = data
        .iter()
        .copied()
        .find(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'));
    matches!(first_non_ws, Some(b'[' | b'<'))
}

pub fn decode_text(data: &[u8]) -> String {
    if let Some(rest) = data.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = data.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if data.len() >= 4 && data[1] == 0 && data[3] == 0 && data.len().is_multiple_of(2) {
        let units: Vec<u16> = data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(data).into_owned()
}

/// Parse text `.DAT` / `.LAYOUT` (`[TAG]`, `<TYPE>KEY:VALUE`, `[/TAG]`).
pub fn parse_text(text: &str) -> Result<DatNode> {
    let mut stack: Vec<DatNode> = vec![DatNode::new("ROOT")];
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with('#') {
            continue;
        }
        if let Some(inner) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let tag = inner.trim();
            if tag.starts_with('/') {
                if stack.len() > 1 {
                    let finished = stack.pop().expect("len > 1");
                    stack.last_mut().expect("non-empty").children.push(finished);
                }
            } else if !tag.is_empty() {
                stack.push(DatNode::new(tag));
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix('<') {
            if let Some(gt) = rest.find('>') {
                let ty = rest[..gt].trim().to_ascii_uppercase();
                let kv = &rest[gt + 1..];
                let (key, val_str) = match kv.find(':') {
                    Some(c) => (kv[..c].trim(), &kv[c + 1..]),
                    None => (kv.trim(), ""),
                };
                let value = parse_typed_value(&ty, val_str.trim());
                if let Some(cur) = stack.last_mut() {
                    cur.props.push(DatProp {
                        key: key.to_string(),
                        value,
                    });
                }
            }
        }
    }
    while stack.len() > 1 {
        let finished = stack.pop().expect("len > 1");
        stack.last_mut().expect("non-empty").children.push(finished);
    }
    let mut root = stack.pop().expect("root");
    if root.props.is_empty() && root.children.len() == 1 {
        Ok(root.children.remove(0))
    } else {
        Ok(root)
    }
}

fn parse_typed_value(ty: &str, raw: &str) -> DatValue {
    match ty {
        "INTEGER" | "INT" => DatValue::Int(raw.parse().unwrap_or(0)),
        "FLOAT" => DatValue::Float(raw.parse().unwrap_or(0.0)),
        "DOUBLE" => DatValue::Double(raw.parse().unwrap_or(0.0)),
        "UNSIGNED INT" | "UINT" | "DWORD" => DatValue::UnsignedInt(raw.parse().unwrap_or(0)),
        "INTEGER64" | "INT64" => DatValue::Int64(raw.parse().unwrap_or(0)),
        "BOOL" | "BOOLEAN" => DatValue::Bool(matches!(
            raw.to_ascii_lowercase().as_str(),
            "true" | "1" | "yes"
        )),
        "TRANSLATE" => DatValue::Translate(raw.to_string()),
        "NOTE" => DatValue::Note(raw.to_string()),
        _ => DatValue::String(raw.to_string()),
    }
}

struct BinCursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BinCursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn take(&mut self, n: usize, ctx: &'static str) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| FormatError::InvalidData(format!("{ctx}: overflow")))?;
        if end > self.data.len() {
            return Err(FormatError::UnexpectedEof {
                context: ctx,
                offset: self.pos,
                need: n,
                len: self.data.len(),
            });
        }
        let s = &self.data[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn u8(&mut self, ctx: &'static str) -> Result<u8> {
        Ok(self.take(1, ctx)?[0])
    }

    fn u32(&mut self, ctx: &'static str) -> Result<u32> {
        let b = self.take(4, ctx)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn i32(&mut self, ctx: &'static str) -> Result<i32> {
        Ok(self.u32(ctx)? as i32)
    }

    fn i64(&mut self, ctx: &'static str) -> Result<i64> {
        let b = self.take(8, ctx)?;
        Ok(i64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn f32(&mut self, ctx: &'static str) -> Result<f32> {
        Ok(f32::from_bits(self.u32(ctx)?))
    }

    fn f64(&mut self, ctx: &'static str) -> Result<f64> {
        let b = self.take(8, ctx)?;
        Ok(f64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn u16(&mut self, ctx: &'static str) -> Result<u16> {
        let b = self.take(2, ctx)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn utf16le_u16len(&mut self, ctx: &'static str) -> Result<String> {
        let len = self.u16(ctx)? as usize;
        let b = self.take(len.saturating_mul(2), ctx)?;
        let units: Vec<u16> = b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Ok(String::from_utf16_lossy(&units))
    }

    fn utf8_u32len(&mut self, ctx: &'static str) -> Result<String> {
        let len = self.u32(ctx)? as usize;
        if len > 16 * 1024 * 1024 {
            return Err(FormatError::InvalidData(format!(
                "{ctx}: string length {len} exceeds 16 MiB at 0x{:x}",
                self.pos
            )));
        }
        let b = self.take(len, ctx)?;
        Ok(String::from_utf8_lossy(b).into_owned())
    }

    fn utf16le_u32len(&mut self, ctx: &'static str) -> Result<String> {
        let len = self.u32(ctx)? as usize;
        if len > 8 * 1024 * 1024 {
            return Err(FormatError::InvalidData(format!(
                "{ctx}: UTF-16 string length {len} exceeds limit at 0x{:x}",
                self.pos
            )));
        }
        let b = self.take(len.saturating_mul(2), ctx)?;
        let units: Vec<u16> = b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Ok(String::from_utf16_lossy(&units))
    }
}

/// Parse a compiled binary Torchlight II `.DAT` / `.TEMPLATE` / `.ANIMATION` / `.HIE` / `.ADM`.
///
/// Primary Torchlight II format (`version: u32 = 2`):
/// - `str_count: u32`, followed by `str_count` entries of `(id: u32, len: u16, utf16le[len])`.
/// - Recursive node tree: `(name_hash: u32, prop_count: u32, props[(key_hash: u32, type: u32, val)], child_count: u32, children)`.
///
/// Also supports legacy `version: u32 = 1` and `version: u8 = 1/2` ADM variants.
pub fn parse_binary(data: &[u8], dict: Option<&HashDict>) -> Result<DatNode> {
    if data.len() < 8 {
        return Err(FormatError::InvalidData(format!(
            "binary DAT too short ({} bytes): {}",
            data.len(),
            hex_preview(data, 0)
        )));
    }
    let effective_dict = Some(match dict {
        Some(d) => d,
        None => HashDict::builtin(),
    });
    let v32 = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let v8 = data[0];
    // Torchlight II canonical v2 binary DAT (`u32 version = 2`, `u16`-length UTF-16LE string table).
    if v32 == 2 {
        if let Ok((node, end)) = parse_binary_tl2_v2(data, effective_dict) {
            if end == data.len() {
                return Ok(node);
            }
        }
    }
    if v8 == 1 || v8 == 2 {
        if let Ok((node, end)) = parse_binary_tl2_byte_ver(data, v8, effective_dict) {
            if end == data.len() {
                return Ok(node);
            }
        }
    }
    if v32 == 1 || v32 == 2 {
        if let Ok(node) = parse_binary_v32(data, v32, effective_dict) {
            return Ok(node);
        }
    }
    if v8 == 1 || v8 == 2 {
        if let Ok((node, _)) = parse_binary_tl2_byte_ver(data, v8, effective_dict) {
            return Ok(node);
        }
    }
    Err(FormatError::Unsupported(format!(
        "unrecognized binary DAT header (v8={v8}, v32=0x{v32:08x}, len={}); bytes: {}",
        data.len(),
        hex_preview(data, 0)
    )))
}

fn parse_binary_tl2_v2(data: &[u8], dict: Option<&HashDict>) -> Result<(DatNode, usize)> {
    let mut c = BinCursor::new(data);
    let _ = c.u32("DAT v2 version")?;
    let str_count = c.u32("DAT v2 string_count")? as usize;
    if str_count > 1_000_000 {
        return Err(FormatError::InvalidData(
            "DAT v2 string_count too large".into(),
        ));
    }
    let mut strings: HashMap<u32, String> = HashMap::with_capacity(str_count.min(4096));
    for _ in 0..str_count {
        let id = c.u32("DAT v2 string id")?;
        let s = c.utf16le_u16len("DAT v2 string text")?;
        strings.insert(id, s);
    }
    let node = read_binary_node(&mut c, &strings, dict, 0, true)?;
    Ok((node, c.pos))
}

fn parse_binary_tl2_byte_ver(
    data: &[u8],
    version: u8,
    dict: Option<&HashDict>,
) -> Result<(DatNode, usize)> {
    let mut c = BinCursor::new(data);
    let _ = c.u8("ADM version")?;
    let str_count = c.u32("ADM string_count")? as usize;
    if str_count > 1_000_000 {
        return Err(FormatError::InvalidData(
            "ADM string_count too large".into(),
        ));
    }
    let mut strings: HashMap<u32, String> = HashMap::with_capacity(str_count);
    for i in 0..str_count {
        if version == 1 {
            let id = c.u32("ADM string id")?;
            let s = c.utf16le_u32len("ADM string text")?;
            strings.insert(id, s);
        } else {
            let s = c.utf8_u32len("ADM string text")?;
            strings.insert(i as u32, s);
        }
    }
    let node = read_binary_node(&mut c, &strings, dict, 0, true)?;
    Ok((node, c.pos))
}

fn parse_binary_v32(data: &[u8], version: u32, dict: Option<&HashDict>) -> Result<DatNode> {
    let mut c = BinCursor::new(data);
    let _ = c.u32("ADM version")?;
    let str_count = c.u32("ADM string_count")? as usize;
    if str_count > 1_000_000 {
        return Err(FormatError::InvalidData(
            "ADM string_count too large".into(),
        ));
    }
    let mut strings: HashMap<u32, String> = HashMap::with_capacity(str_count);
    for i in 0..str_count {
        if version == 1 {
            let id = c.u32("ADM string id")?;
            let s = c.utf16le_u32len("ADM string text")?;
            strings.insert(id, s);
        } else {
            let s = c.utf8_u32len("ADM string text")?;
            strings.insert(i as u32, s);
        }
    }
    read_binary_node(&mut c, &strings, dict, 0, version == 1)
}

fn lookup_str(id: u32, strings: &HashMap<u32, String>, dict: Option<&HashDict>) -> String {
    if id == u32::MAX {
        return String::new();
    }
    if let Some(d) = dict {
        if let Some(s) = d.resolve(id) {
            return s.to_string();
        }
    }
    if let Some(s) = strings.get(&id) {
        return s.clone();
    }
    format!("0x{id:08X}")
}

fn read_binary_node(
    c: &mut BinCursor<'_>,
    strings: &HashMap<u32, String>,
    dict: Option<&HashDict>,
    depth: usize,
    use_dict_for_names: bool,
) -> Result<DatNode> {
    if depth > 64 {
        return Err(FormatError::InvalidData(
            "binary DAT nesting depth exceeds 64".into(),
        ));
    }
    let name_id = c.u32("ADM node name")?;
    let name = lookup_str(
        name_id,
        strings,
        if use_dict_for_names { dict } else { None },
    );
    let prop_count = c.u32("ADM prop_count")? as usize;
    if prop_count > 500_000 {
        return Err(FormatError::InvalidData(format!(
            "ADM prop_count {prop_count} unreasonable at 0x{:x}",
            c.pos
        )));
    }
    let mut props = Vec::with_capacity(prop_count.min(1024));
    for _ in 0..prop_count {
        let key_id = c.u32("ADM prop key")?;
        let key = lookup_str(
            key_id,
            strings,
            if use_dict_for_names { dict } else { None },
        );
        let ty = c.u32("ADM prop type")?;
        let value = match ty {
            1 => DatValue::Int(c.i32("ADM int")?),
            2 => DatValue::Float(c.f32("ADM float")?),
            3 => DatValue::Double(c.f64("ADM double")?),
            4 => DatValue::UnsignedInt(c.u32("ADM uint")?),
            5 => DatValue::String(lookup_str(c.u32("ADM string")?, strings, None)),
            6 => DatValue::Bool(c.u32("ADM bool")? != 0),
            7 => DatValue::Int64(c.i64("ADM int64")?),
            8 => DatValue::Translate(lookup_str(c.u32("ADM translate")?, strings, None)),
            9 => DatValue::Note(lookup_str(c.u32("ADM note")?, strings, None)),
            other => {
                return Err(FormatError::Unsupported(format!(
                    "unknown binary DAT value type {other} at 0x{:x}; bytes: {}",
                    c.pos,
                    hex_preview(c.data, c.pos.saturating_sub(4))
                )));
            }
        };
        props.push(DatProp { key, value });
    }
    let child_count = c.u32("ADM child_count")? as usize;
    if child_count > 500_000 {
        return Err(FormatError::InvalidData(format!(
            "ADM child_count {child_count} unreasonable at 0x{:x}",
            c.pos
        )));
    }
    let mut children = Vec::with_capacity(child_count.min(256));
    for _ in 0..child_count {
        children.push(read_binary_node(
            c,
            strings,
            dict,
            depth + 1,
            use_dict_for_names,
        )?);
    }
    Ok(DatNode {
        name,
        props,
        children,
    })
}

/// Encode a `DatNode` tree into binary `.DAT.ADM` v1 (UTF-16LE keyed string table + typed nodes).
pub fn encode_binary(root: &DatNode) -> Vec<u8> {
    let mut table: Vec<String> = Vec::new();
    let mut ids: HashMap<String, u32> = HashMap::new();
    fn intern(s: &str, table: &mut Vec<String>, ids: &mut HashMap<String, u32>) -> u32 {
        if s.is_empty() {
            return u32::MAX;
        }
        if let Some(&id) = ids.get(s) {
            return id;
        }
        let id = table.len() as u32;
        table.push(s.to_string());
        ids.insert(s.to_string(), id);
        id
    }
    fn collect(n: &DatNode, table: &mut Vec<String>, ids: &mut HashMap<String, u32>) {
        intern(&n.name, table, ids);
        for p in &n.props {
            intern(&p.key, table, ids);
            if let Some(s) = p.value.as_str() {
                intern(s, table, ids);
            }
        }
        for ch in &n.children {
            collect(ch, table, ids);
        }
    }
    collect(root, &mut table, &mut ids);

    let mut out = Vec::new();
    out.push(1u8); // version 1
    out.extend_from_slice(&(table.len() as u32).to_le_bytes());
    for (i, s) in table.iter().enumerate() {
        out.extend_from_slice(&(i as u32).to_le_bytes());
        let units: Vec<u16> = s.encode_utf16().collect();
        out.extend_from_slice(&(units.len() as u32).to_le_bytes());
        for u in units {
            out.extend_from_slice(&u.to_le_bytes());
        }
    }
    fn write_node(n: &DatNode, out: &mut Vec<u8>, ids: &HashMap<String, u32>) {
        let lookup = |s: &str| {
            if s.is_empty() {
                u32::MAX
            } else {
                ids[s]
            }
        };
        out.extend_from_slice(&lookup(&n.name).to_le_bytes());
        out.extend_from_slice(&(n.props.len() as u32).to_le_bytes());
        for p in &n.props {
            out.extend_from_slice(&lookup(&p.key).to_le_bytes());
            out.extend_from_slice(&p.value.type_code().to_le_bytes());
            match &p.value {
                DatValue::Int(v) => out.extend_from_slice(&v.to_le_bytes()),
                DatValue::Float(v) => out.extend_from_slice(&v.to_le_bytes()),
                DatValue::Double(v) => out.extend_from_slice(&v.to_le_bytes()),
                DatValue::UnsignedInt(v) => out.extend_from_slice(&v.to_le_bytes()),
                DatValue::Int64(v) => out.extend_from_slice(&v.to_le_bytes()),
                DatValue::Bool(b) => out.extend_from_slice(&u32::from(*b).to_le_bytes()),
                DatValue::String(s) | DatValue::Translate(s) | DatValue::Note(s) => {
                    out.extend_from_slice(&lookup(s).to_le_bytes())
                }
            }
        }
        out.extend_from_slice(&(n.children.len() as u32).to_le_bytes());
        for ch in &n.children {
            write_node(ch, out, ids);
        }
    }
    write_node(root, &mut out, &ids);
    out
}

/// Localization string table parsed from `TRANSLATION.DAT` / `TRANSLATIONS/`.
#[derive(Clone, Debug, Default)]
pub struct TranslationTable {
    entries: HashMap<String, String>,
}

impl TranslationTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn load_dat(&mut self, root: &DatNode) {
        for child in &root.children {
            if child.name.eq_ignore_ascii_case("TRANSLATION")
                || child.name.eq_ignore_ascii_case("STRING")
            {
                if let (Some(orig), Some(trans)) =
                    (child.prop_str("ORIGINAL"), child.prop_str("TRANSLATION"))
                {
                    if !trans.is_empty() {
                        self.entries.insert(orig.to_string(), trans.to_string());
                    }
                }
            } else {
                self.load_dat(child);
            }
        }
    }

    pub fn translate<'a>(&'a self, original: &'a str) -> &'a str {
        self.entries
            .get(original)
            .map(String::as_str)
            .unwrap_or(original)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_utf16_and_binary_adm_roundtrip() {
        let src = "[UNIT]\r\n\t<STRING>NAME:Embermage\r\n\t<INTEGER>LEVEL:5\r\n\t<FLOAT>SPEED:6.5\r\n\t<DOUBLE>PI:3.14159\r\n\t<UNSIGNED INT>FLAGS:42\r\n\t<INTEGER64>GUID:9001002003\r\n\t<BOOL>HERO:true\r\n\t<TRANSLATE>TITLE:Arcane Striker\r\n\t[SKILL]\r\n\t\t<STRING>ID:magma_spear\r\n\t[/SKILL]\r\n[/UNIT]\r\n";
        let mut utf16 = vec![0xFF, 0xFE];
        for u in src.encode_utf16() {
            utf16.extend_from_slice(&u.to_le_bytes());
        }
        let tree = parse_auto(&utf16, None).unwrap();
        assert_eq!(tree.name, "UNIT");
        assert_eq!(tree.prop_str("NAME"), Some("Embermage"));
        assert_eq!(tree.prop_i64("GUID"), Some(9001002003));
        assert_eq!(tree.prop_bool("HERO"), Some(true));
        assert_eq!(tree.children.len(), 1);
        assert_eq!(tree.children[0].prop_str("ID"), Some("magma_spear"));

        let bin = encode_binary(&tree);
        let round = parse_auto(&bin, None).unwrap();
        assert_eq!(tree, round);
    }

    #[test]
    fn translation_table_lookup() {
        let dat = parse_text(
            "[TRANSLATIONS]\n[TRANSLATION]\n<STRING>ORIGINAL:Health Potion\n<STRING>TRANSLATION:生命药水\n[/TRANSLATION]\n[/TRANSLATIONS]",
        )
        .unwrap();
        let mut tbl = TranslationTable::new();
        tbl.load_dat(&dat);
        assert_eq!(tbl.len(), 1);
        assert_eq!(tbl.translate("Health Potion"), "生命药水");
        assert_eq!(tbl.translate("Unknown"), "Unknown");
    }

    #[test]
    fn tag_hash_dict_resolves_names() {
        let mut dict = HashDict::new();
        dict.load_from_strings(["UNIT", "BASEFILE", "DISPLAYNAME"]);
        let h = runic_tag_hash("BASEFILE");
        assert_eq!(dict.resolve(h), Some("BASEFILE"));
    }
}
