//! Clean-room, pure-Rust parsers for Runic Games / OGRE 3D asset formats.
//!
//! Primary target: Torchlight II (`.PAK`/`.PAK.MAN`/`.MOD`, compiled and text `.DAT`/`.ADM`,
//! `.LAYOUT`, `.RULESET`/`.LEVELSET`, `.ANIMATION`, OGRE `.MESH`/`.SKELETON`/`.MATERIAL`,
//! `.DDS`/`.PNG`/`.TGA`), with a `.ZIP` VFS backend for Torchlight I archives.

pub mod animation;
pub mod dat;
pub mod imageset;
pub mod l10n;
pub mod layout;
pub mod levelset;
pub mod math;
pub mod ogre_material;
pub mod ogre_mesh;
pub mod ogre_skeleton;
pub mod particle;
pub mod rpg_data;
pub mod skills;
pub mod sound_bank;
pub mod texture;
pub mod units;
pub mod vfs;

use std::fmt;

/// Unified error type for all format parsers and archive readers.
#[derive(Debug)]
pub enum FormatError {
    Io(std::io::Error),
    InvalidData(String),
    NotFound(String),
    Unsupported(String),
    UnexpectedEof {
        context: &'static str,
        offset: usize,
        need: usize,
        len: usize,
    },
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::InvalidData(msg) => write!(f, "invalid data: {msg}"),
            Self::NotFound(msg) => write!(f, "not found: {msg}"),
            Self::Unsupported(msg) => write!(f, "unsupported format: {msg}"),
            Self::UnexpectedEof {
                context,
                offset,
                need,
                len,
            } => write!(
                f,
                "unexpected EOF in {context} at 0x{offset:x}: need {need} bytes, total {len}"
            ),
        }
    }
}

impl std::error::Error for FormatError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for FormatError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<game_kit_pack::PackError> for FormatError {
    fn from(e: game_kit_pack::PackError) -> Self {
        match e {
            game_kit_pack::PackError::Io(io) => Self::Io(io),
            game_kit_pack::PackError::InvalidData(s) => Self::InvalidData(s),
            game_kit_pack::PackError::NotFound(s) => Self::NotFound(s),
            game_kit_pack::PackError::Unsupported(s) => Self::Unsupported(s),
        }
    }
}

pub type Result<T> = std::result::Result<T, FormatError>;

/// Normalize a virtual asset path to lowercase forward-slash form with leading `./` and `/`
/// stripped, duplicate slashes collapsed, and `..` / `.` segments resolved.
pub fn normalize_path(path: &str) -> String {
    let raw = game_kit_pack::normalize_asset_path(path);
    let mut parts: Vec<&str> = Vec::new();
    for seg in raw.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Format up to 16 bytes around `offset` as hex for diagnostic parser errors.
pub fn hex_preview(data: &[u8], offset: usize) -> String {
    if offset >= data.len() {
        return "<eof>".to_string();
    }
    let end = (offset + 16).min(data.len());
    let mut out = String::with_capacity((end - offset) * 3);
    for (i, b) in data[offset..end].iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_path_handles_slashes_and_case() {
        assert_eq!(
            normalize_path("MEDIA\\UNITS\\PLAYERS//Hero.DAT"),
            "media/units/players/hero.dat"
        );
        assert_eq!(normalize_path("./MEDIA/Foo.mesh\0"), "media/foo.mesh");
        assert_eq!(
            normalize_path("media/levelsets/z1town/../building_01.png"),
            "media/levelsets/building_01.png"
        );
    }

    #[test]
    fn hex_preview_formats_slice() {
        assert_eq!(hex_preview(&[0x01, 0xab, 0xff], 1), "ab ff");
        assert_eq!(hex_preview(&[0x01], 4), "<eof>");
    }
}
