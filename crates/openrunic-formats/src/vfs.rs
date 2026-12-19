//! Case-insensitive virtual filesystem (VFS) supporting:
//! - Torchlight II `PAKS/*.PAK` + `*.PAK.MAN` (lazy random-access `File` reads, zlib via `flate2`)
//! - Torchlight II `*.MOD` archives (embedded manifest + payload)
//! - Loose directory overlays (including `TRANSLATIONS/`)
//! - Torchlight I `.ZIP` archives (store + deflate via `flate2`, lazy random-access `File` reads)

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use flate2::read::{DeflateDecoder, ZlibDecoder};
use flate2::write::ZlibEncoder;
use flate2::Compression;

use crate::{hex_preview, normalize_path, FormatError, Result};

/// Entry type byte stored in a Torchlight II `.PAK.MAN` manifest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PakEntryType {
    Dat,
    Layout,
    Mesh,
    Skeleton,
    Dds,
    Png,
    Audio,
    Directory,
    Material,
    Raw,
    Imageset,
    Ttf,
    Font,
    Animation,
    Hie,
    Scheme,
    LookNFeel,
    Mpp,
    Jpg,
    Unknown(u8),
}

impl PakEntryType {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0x00 => Self::Dat,
            0x01 => Self::Layout,
            0x02 => Self::Mesh,
            0x03 => Self::Skeleton,
            0x04 => Self::Dds,
            0x05 => Self::Png,
            0x06 => Self::Audio,
            0x07 => Self::Directory,
            0x08 => Self::Material,
            0x09 => Self::Raw,
            0x0B => Self::Imageset,
            0x0C => Self::Ttf,
            0x0D => Self::Font,
            0x10 => Self::Animation,
            0x11 => Self::Hie,
            0x13 => Self::Scheme,
            0x14 => Self::LookNFeel,
            0x15 => Self::Mpp,
            0x18 => Self::Jpg,
            other => Self::Unknown(other),
        }
    }

    pub fn to_u8(self) -> u8 {
        match self {
            Self::Dat => 0x00,
            Self::Layout => 0x01,
            Self::Mesh => 0x02,
            Self::Skeleton => 0x03,
            Self::Dds => 0x04,
            Self::Png => 0x05,
            Self::Audio => 0x06,
            Self::Directory => 0x07,
            Self::Material => 0x08,
            Self::Raw => 0x09,
            Self::Imageset => 0x0B,
            Self::Ttf => 0x0C,
            Self::Font => 0x0D,
            Self::Animation => 0x10,
            Self::Hie => 0x11,
            Self::Scheme => 0x13,
            Self::LookNFeel => 0x14,
            Self::Mpp => 0x15,
            Self::Jpg => 0x18,
            Self::Unknown(v) => v,
        }
    }

    pub fn is_directory(self) -> bool {
        matches!(self, Self::Directory)
    }

    pub fn from_extension(path: &str) -> Self {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".dat") || lower.ends_with(".adm") || lower.ends_with(".template") {
            Self::Dat
        } else if lower.ends_with(".layout") || lower.ends_with(".cmp") {
            Self::Layout
        } else if lower.ends_with(".mesh") {
            Self::Mesh
        } else if lower.ends_with(".skeleton") {
            Self::Skeleton
        } else if lower.ends_with(".dds") {
            Self::Dds
        } else if lower.ends_with(".png") {
            Self::Png
        } else if lower.ends_with(".wav") || lower.ends_with(".ogg") {
            Self::Audio
        } else if lower.ends_with(".material") {
            Self::Material
        } else if lower.ends_with(".raw") {
            Self::Raw
        } else if lower.ends_with(".hie") {
            Self::Hie
        } else if lower.ends_with(".animation") {
            Self::Animation
        } else if lower.ends_with(".jpg") {
            Self::Jpg
        } else {
            Self::Unknown(0xFF)
        }
    }
}

#[derive(Clone, Debug)]
pub struct PakEntry {
    pub path: String,
    pub checksum: u32,
    pub entry_type: PakEntryType,
    pub offset: u64,
    pub size: u32,
    pub filetime: u64,
}

#[derive(Clone, Debug)]
pub struct PakManifest {
    pub version: u16,
    pub checksum: u32,
    pub root: String,
    pub entries: Vec<PakEntry>,
}

/// Cursor helper for parsing little-endian UTF-16LE manifest data.
struct ManCursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ManCursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn take(&mut self, n: usize, ctx: &'static str) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| FormatError::InvalidData(format!("{ctx}: offset overflow")))?;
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

    fn u16(&mut self, ctx: &'static str) -> Result<u16> {
        let b = self.take(2, ctx)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self, ctx: &'static str) -> Result<u32> {
        let b = self.take(4, ctx)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&mut self, ctx: &'static str) -> Result<u64> {
        let b = self.take(8, ctx)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn utf16le_u16len(&mut self, ctx: &'static str) -> Result<String> {
        let count = self.u16(ctx)? as usize;
        let bytes = self.take(count.saturating_mul(2), ctx)?;
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Ok(String::from_utf16_lossy(&units)
            .trim_end_matches('\0')
            .to_string())
    }
}

/// Parse a Torchlight II `.PAK.MAN` manifest (version 1 or 2).
pub fn parse_pak_manifest(data: &[u8]) -> Result<PakManifest> {
    if data.len() < 12 {
        return Err(FormatError::InvalidData(format!(
            "PAK.MAN too short ({} bytes), bytes: {}",
            data.len(),
            hex_preview(data, 0)
        )));
    }
    let mut c = ManCursor::new(data);
    let version = c.u16("PAK.MAN version")?;
    if version != 1 && version != 2 {
        return Err(FormatError::Unsupported(format!(
            "unsupported PAK.MAN version {version} (0x{version:04x}) at 0x0; header: {}",
            hex_preview(data, 0)
        )));
    }
    let checksum = c.u32("PAK.MAN checksum")?;
    let root = c.utf16le_u16len("PAK.MAN root")?;
    let total_hint = if version >= 2 {
        c.u32("PAK.MAN total_entry_count")? as usize
    } else {
        0
    };
    let dir_count = c.u32("PAK.MAN dir_count")? as usize;
    if dir_count > 1_000_000 {
        return Err(FormatError::InvalidData(format!(
            "PAK.MAN dir_count {dir_count} is unreasonable at 0x{:x}; bytes: {}",
            c.pos,
            hex_preview(data, c.pos.saturating_sub(4))
        )));
    }

    let mut entries = Vec::with_capacity(total_hint.min(2_000_000));
    for _ in 0..dir_count {
        let dir_name = c.utf16le_u16len("PAK.MAN dir_name")?;
        let file_count = c.u32("PAK.MAN file_count")? as usize;
        if file_count > 2_000_000 {
            return Err(FormatError::InvalidData(format!(
                "PAK.MAN file_count {file_count} is unreasonable in dir '{dir_name}' at 0x{:x}",
                c.pos
            )));
        }
        let dir_prefix = normalize_dir_prefix(&root, &dir_name);
        for _ in 0..file_count {
            let entry_checksum = c.u32("PAK.MAN entry checksum")?;
            let raw_type = c.u8("PAK.MAN entry type")?;
            let entry_type = PakEntryType::from_u8(raw_type);
            let name = c.utf16le_u16len("PAK.MAN entry name")?;
            let offset = c.u32("PAK.MAN entry offset")? as u64;
            let size = c.u32("PAK.MAN entry size")?;
            let filetime = if version >= 2 {
                c.u64("PAK.MAN entry filetime")?
            } else {
                0
            };
            if entry_type.is_directory() && size == 0 {
                continue;
            }
            if name.ends_with('/') || name.ends_with('\\') {
                continue;
            }
            let full = if dir_prefix.is_empty() {
                normalize_path(&name)
            } else {
                normalize_path(&format!("{dir_prefix}/{name}"))
            };
            if !full.is_empty() {
                entries.push(PakEntry {
                    path: full,
                    checksum: entry_checksum,
                    entry_type,
                    offset,
                    size,
                    filetime,
                });
            }
        }
    }

    Ok(PakManifest {
        version,
        checksum,
        root,
        entries,
    })
}

fn normalize_dir_prefix(root: &str, dir: &str) -> String {
    let r = normalize_path(root).trim_matches('/').to_string();
    let d = normalize_path(dir).trim_matches('/').to_string();
    match (r.is_empty(), d.is_empty()) {
        (true, true) => String::new(),
        (true, false) => d,
        (false, true) => r,
        (false, false) => {
            if d.starts_with(&format!("{r}/")) || d == r {
                d
            } else {
                format!("{r}/{d}")
            }
        }
    }
}

/// Write a synthetic Torchlight II v2 `.PAK` + `.PAK.MAN` pair (used for tests & tooling).
pub fn write_pak_pair(
    pak_path: &Path,
    man_path: &Path,
    root: &str,
    files: &[(&str, &[u8], bool)],
) -> Result<()> {
    let mut pak = File::create(pak_path)?;
    let mut offset = 0u64;
    let mut by_dir: BTreeMap<String, Vec<(String, PakEntryType, u32, u32)>> = BTreeMap::new();

    for &(raw_path, content, compress) in files {
        let norm = normalize_path(raw_path);
        let (dir, name) = match norm.rfind('/') {
            Some(i) => (norm[..i].to_string(), norm[i + 1..].to_string()),
            None => (String::new(), norm.clone()),
        };
        let uncompressed_size = content.len() as u32;
        let payload = if compress {
            let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
            enc.write_all(content)?;
            enc.finish()?
        } else {
            content.to_vec()
        };
        let compressed_size = if compress { payload.len() as u32 } else { 0 };
        let entry_offset = offset as u32;
        pak.write_all(&uncompressed_size.to_le_bytes())?;
        pak.write_all(&compressed_size.to_le_bytes())?;
        pak.write_all(&payload)?;
        offset += 8 + payload.len() as u64;

        let etype = PakEntryType::from_extension(&norm);
        by_dir
            .entry(dir)
            .or_default()
            .push((name, etype, entry_offset, uncompressed_size));
    }

    let mut man = Vec::new();
    man.extend_from_slice(&2u16.to_le_bytes()); // version
    man.extend_from_slice(&0u32.to_le_bytes()); // checksum
    write_utf16le_u16len(&mut man, root);
    let total_entries: u32 = by_dir.values().map(|v| v.len() as u32).sum();
    man.extend_from_slice(&total_entries.to_le_bytes());
    man.extend_from_slice(&(by_dir.len() as u32).to_le_bytes());
    for (dir, items) in by_dir {
        let dir_label = if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        };
        write_utf16le_u16len(&mut man, &dir_label);
        man.extend_from_slice(&(items.len() as u32).to_le_bytes());
        for (name, etype, off, sz) in items {
            man.extend_from_slice(&0u32.to_le_bytes()); // checksum
            man.push(etype.to_u8());
            write_utf16le_u16len(&mut man, &name);
            man.extend_from_slice(&off.to_le_bytes());
            man.extend_from_slice(&sz.to_le_bytes());
            man.extend_from_slice(&0u64.to_le_bytes()); // filetime
        }
    }
    fs::write(man_path, &man)?;
    Ok(())
}

fn write_utf16le_u16len(out: &mut Vec<u8>, s: &str) {
    let units: Vec<u16> = s.encode_utf16().collect();
    out.extend_from_slice(&(units.len() as u16).to_le_bytes());
    for u in units {
        out.extend_from_slice(&u.to_le_bytes());
    }
}

/// Lazy random-access reader for one `.PAK` (or `.MOD`) archive.
pub struct PakArchive {
    path: PathBuf,
    file: File,
    file_len: u64,
    pub manifest: PakManifest,
}

impl PakArchive {
    pub fn open(pak_path: &Path, man_path: &Path) -> Result<Self> {
        let man_bytes = fs::read(man_path)?;
        let manifest = parse_pak_manifest(&man_bytes)?;
        let file = File::open(pak_path)?;
        let file_len = file.metadata()?.len();
        Ok(Self {
            path: pak_path.to_path_buf(),
            file,
            file_len,
            manifest,
        })
    }

    /// Open a Torchlight II `.MOD` archive (header + payload + embedded manifest).
    pub fn open_mod(mod_path: &Path) -> Result<Self> {
        let file = File::open(mod_path)?;
        let file_len = file.metadata()?.len();
        if file_len < 32 {
            return Err(FormatError::InvalidData(format!(
                "MOD file {} too short ({file_len} bytes)",
                mod_path.display()
            )));
        }
        let probe_len = (file_len as usize).min(64 * 1024);
        let mut hdr = vec![0u8; probe_len];
        read_exact_at(&file, 0, &mut hdr)?;
        let mut c = ManCursor::new(&hdr);
        let version = c.u16("MOD version")?;
        if version != 2 && version != 3 {
            return Err(FormatError::Unsupported(format!(
                "unsupported MOD version {version} in {}; header: {}",
                mod_path.display(),
                hex_preview(&hdr, 0)
            )));
        }
        let _checksum = c.u32("MOD checksum")?;
        let _game_ver = c.take(8, "MOD game_version")?; // 4 * u16
        let _mod_id = c.u64("MOD id")?;
        let _mod_ver = c.u16("MOD mod_version")?;
        // title, author, description, website, download_url
        for _ in 0..5 {
            let _ = c.utf16le_u16len("MOD metadata string")?;
        }
        let _flags = c.u16("MOD flags")?;
        let manifest_offset = c.u32("MOD manifest_offset")? as u64;
        if manifest_offset >= file_len {
            return Err(FormatError::InvalidData(format!(
                "MOD manifest_offset 0x{manifest_offset:x} out of range (len 0x{file_len:x}) in {}",
                mod_path.display()
            )));
        }
        let man_len = (file_len - manifest_offset) as usize;
        let mut man_bytes = vec![0u8; man_len];
        read_exact_at(&file, manifest_offset, &mut man_bytes)?;
        let manifest = parse_pak_manifest(&man_bytes)?;
        Ok(Self {
            path: mod_path.to_path_buf(),
            file,
            file_len,
            manifest,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn read_entry(&self, entry: &PakEntry) -> Result<Vec<u8>> {
        read_pak_record(
            &self.file,
            self.file_len,
            entry.offset,
            entry.size,
            &entry.path,
        )
    }
}

fn read_pak_record(
    file: &File,
    file_len: u64,
    offset: u64,
    size: u32,
    label: &str,
) -> Result<Vec<u8>> {
    if offset == 0 && size == 0 {
        return Ok(Vec::new());
    }
    if offset + 8 > file_len {
        return Err(FormatError::UnexpectedEof {
            context: "PAK record header",
            offset: offset as usize,
            need: 8,
            len: file_len as usize,
        });
    }
    let mut rec = [0u8; 8];
    read_exact_at(file, offset, &mut rec)?;
    let size_unpacked = u32::from_le_bytes([rec[0], rec[1], rec[2], rec[3]]) as usize;
    let size_packed = u32::from_le_bytes([rec[4], rec[5], rec[6], rec[7]]) as usize;

    if size_unpacked == 0 && size_packed == 0 {
        return Ok(Vec::new());
    }
    if size_packed == 0 {
        let need = size_unpacked;
        if offset + 8 + need as u64 > file_len {
            return Err(FormatError::UnexpectedEof {
                context: "PAK raw payload",
                offset: (offset + 8) as usize,
                need,
                len: file_len as usize,
            });
        }
        let mut raw = vec![0u8; need];
        read_exact_at(file, offset + 8, &mut raw)?;
        return Ok(raw);
    }

    if offset + 8 + size_packed as u64 > file_len {
        return Err(FormatError::UnexpectedEof {
            context: "PAK compressed payload",
            offset: (offset + 8) as usize,
            need: size_packed,
            len: file_len as usize,
        });
    }
    let mut packed = vec![0u8; size_packed];
    read_exact_at(file, offset + 8, &mut packed)?;

    let mut decoder = ZlibDecoder::new(packed.as_slice());
    let mut out = Vec::with_capacity(size_unpacked.min(64 * 1024 * 1024));
    match decoder.read_to_end(&mut out) {
        Ok(_) => Ok(out),
        Err(e) if size_packed == size_unpacked => {
            // Some tools write raw data with size_packed == size_unpacked.
            let _ = e;
            Ok(packed)
        }
        Err(e) => Err(FormatError::InvalidData(format!(
            "zlib inflate failed for '{label}' at 0x{offset:x} (packed={size_packed}, unpacked={size_unpacked}): {e}; bytes: {}",
            hex_preview(&packed, 0)
        ))),
    }
}

/// Minimal pure-Rust ZIP archive reader (store & deflate) for Torchlight I compatibility.
pub struct ZipArchive {
    path: PathBuf,
    file: File,
    file_len: u64,
    entries: Vec<ZipEntry>,
}

#[derive(Clone, Debug)]
pub struct ZipEntry {
    pub path: String,
    pub method: u16,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub local_header_offset: u64,
}

impl ZipArchive {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path)?;
        let file_len = file.metadata()?.len();
        if file_len < 22 {
            return Err(FormatError::InvalidData("ZIP file too short".into()));
        }
        let search_len = (file_len as usize).min(65557);
        let search_start = file_len - search_len as u64;
        let mut tail = vec![0u8; search_len];
        file.seek(SeekFrom::Start(search_start))?;
        file.read_exact(&mut tail)?;

        let mut eocd_pos = None;
        for i in (0..=search_len - 22).rev() {
            if &tail[i..i + 4] == b"PK\x05\x06" {
                eocd_pos = Some(i);
                break;
            }
        }
        let pos = eocd_pos.ok_or_else(|| FormatError::InvalidData("ZIP EOCD not found".into()))?;
        let total_entries = u16::from_le_bytes([tail[pos + 10], tail[pos + 11]]) as usize;
        let cd_size = u32::from_le_bytes([
            tail[pos + 12],
            tail[pos + 13],
            tail[pos + 14],
            tail[pos + 15],
        ]) as usize;
        let cd_offset = u32::from_le_bytes([
            tail[pos + 16],
            tail[pos + 17],
            tail[pos + 18],
            tail[pos + 19],
        ]) as u64;
        if cd_offset + cd_size as u64 > file_len {
            return Err(FormatError::InvalidData(
                "ZIP central directory out of range".into(),
            ));
        }

        let mut cd = vec![0u8; cd_size];
        read_exact_at(&file, cd_offset, &mut cd)?;
        let mut cur = 0usize;
        let mut entries = Vec::with_capacity(total_entries);
        for _ in 0..total_entries {
            if cur + 46 > cd.len() || &cd[cur..cur + 4] != b"PK\x01\x02" {
                return Err(FormatError::InvalidData(
                    "bad ZIP central directory entry signature".into(),
                ));
            }
            let method = u16::from_le_bytes([cd[cur + 10], cd[cur + 11]]);
            let comp =
                u32::from_le_bytes([cd[cur + 20], cd[cur + 21], cd[cur + 22], cd[cur + 23]]) as u64;
            let uncomp =
                u32::from_le_bytes([cd[cur + 24], cd[cur + 25], cd[cur + 26], cd[cur + 27]]) as u64;
            let name_len = u16::from_le_bytes([cd[cur + 28], cd[cur + 29]]) as usize;
            let extra_len = u16::from_le_bytes([cd[cur + 30], cd[cur + 31]]) as usize;
            let comment_len = u16::from_le_bytes([cd[cur + 32], cd[cur + 33]]) as usize;
            let lho =
                u32::from_le_bytes([cd[cur + 42], cd[cur + 43], cd[cur + 44], cd[cur + 45]]) as u64;
            let name_start = cur + 46;
            let name_end = name_start + name_len;
            if name_end > cd.len() {
                return Err(FormatError::InvalidData(
                    "ZIP entry name out of bounds".into(),
                ));
            }
            let raw_name = String::from_utf8_lossy(&cd[name_start..name_end]);
            if !raw_name.ends_with('/') {
                let norm = normalize_path(&raw_name);
                entries.push(ZipEntry {
                    path: norm,
                    method,
                    compressed_size: comp,
                    uncompressed_size: uncomp,
                    local_header_offset: lho,
                });
            }
            cur = name_end + extra_len + comment_len;
        }

        Ok(Self {
            path: path.to_path_buf(),
            file,
            file_len,
            entries,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn read_entry(&self, entry: &ZipEntry) -> Result<Vec<u8>> {
        if entry.local_header_offset + 30 > self.file_len {
            return Err(FormatError::InvalidData(
                "ZIP local header out of bounds".into(),
            ));
        }
        let mut lh = [0u8; 30];
        read_exact_at(&self.file, entry.local_header_offset, &mut lh)?;
        if &lh[0..4] != b"PK\x03\x04" {
            return Err(FormatError::InvalidData(
                "bad ZIP local header signature".into(),
            ));
        }
        let name_len = u16::from_le_bytes([lh[26], lh[27]]) as u64;
        let extra_len = u16::from_le_bytes([lh[28], lh[29]]) as u64;
        let data_off = entry.local_header_offset + 30 + name_len + extra_len;
        let comp = entry.compressed_size as usize;
        if data_off + entry.compressed_size > self.file_len {
            return Err(FormatError::InvalidData(
                "ZIP entry payload out of bounds".into(),
            ));
        }
        let mut raw = vec![0u8; comp];
        read_exact_at(&self.file, data_off, &mut raw)?;
        match entry.method {
            0 => Ok(raw),
            8 => {
                let mut dec = DeflateDecoder::new(raw.as_slice());
                let mut out =
                    Vec::with_capacity((entry.uncompressed_size as usize).min(64 * 1024 * 1024));
                dec.read_to_end(&mut out)?;
                Ok(out)
            }
            m => Err(FormatError::Unsupported(format!(
                "unsupported ZIP compression method {m} for '{}'",
                entry.path
            ))),
        }
    }
}

/// Compact mounted PAK handle holding only `(offset, size)` per entry (16 bytes vs `PakEntry`'s
/// 56 bytes + duplicated `String`).
#[derive(Clone, Copy, Debug)]
struct PakRecord {
    offset: u64,
    size: u32,
}

struct MountedPak {
    file: File,
    file_len: u64,
    records: Vec<PakRecord>,
}

/// Compact source locator (8 bytes instead of 32 bytes with inline `PathBuf`).
#[derive(Clone, Copy, Debug)]
enum VfsSource {
    Pak(u16, u32),
    Zip(u16, u32),
    Loose(u32),
}

#[derive(Clone, Debug, Default)]
pub struct VfsStats {
    pub pak_archives: usize,
    pub mod_archives: usize,
    pub zip_archives: usize,
    pub loose_files: usize,
    pub total_files: usize,
    pub by_extension: BTreeMap<String, usize>,
    pub warnings: Vec<String>,
}

/// Layered, case-insensitive VFS. Later mounts override earlier mounts.
pub struct Vfs {
    paks: Vec<MountedPak>,
    zips: Vec<ZipArchive>,
    loose_paths: Vec<Box<Path>>,
    mod_count: usize,
    loose_count: usize,
    index: HashMap<Arc<str>, VfsSource>,
    /// Basename (lowercase) -> most recently mounted full VFS path (for O(1) OGRE asset lookups).
    basename_index: HashMap<Box<str>, Arc<str>>,
    /// Directory prefix (lowercase, no trailing slash) -> normalized file paths in that directory.
    dir_files: HashMap<Box<str>, Vec<Arc<str>>>,
    warnings: Vec<String>,
}

impl Default for Vfs {
    fn default() -> Self {
        Self::new()
    }
}

/// Resolve an optional macOS `.app` bundle wrapper down to the Torchlight II game directory.
pub fn resolve_game_root(root: &Path) -> PathBuf {
    let nested = root.join(
        "Contents/Resources/Game/Game.app/Contents/SharedSupport/prefix/drive_c/Games/torchlightii",
    );
    if nested.is_dir() && find_child_ci(&nested, "paks").is_some() {
        return nested;
    }
    root.to_path_buf()
}

fn is_ignored_loose_file(lower: &str) -> bool {
    const IGNORED: &[&str] = &[
        ".exe", ".dll", ".bin", ".nfo", ".ini", ".cab", ".msi", ".so", ".dylib", ".bat", ".cmd",
        ".url", ".lnk", ".log",
    ];
    IGNORED.iter().any(|ext| lower.ends_with(ext))
}

impl Vfs {
    pub fn new() -> Self {
        Self {
            paks: Vec::new(),
            zips: Vec::new(),
            loose_paths: Vec::new(),
            mod_count: 0,
            loose_count: 0,
            index: HashMap::new(),
            basename_index: HashMap::new(),
            dir_files: HashMap::new(),
            warnings: Vec::new(),
        }
    }

    fn insert_entry(&mut self, path: &str, source: VfsSource) {
        if let Some(existing) = self.index.get_mut(path) {
            *existing = source;
            return;
        }
        let shared: Arc<str> = Arc::from(path);
        self.index.insert(Arc::clone(&shared), source);
        let (dir, base) = match path.rfind('/') {
            Some(i) => (&path[..i], &path[i + 1..]),
            None => ("", path),
        };
        if !base.is_empty() {
            // Prefer non-translation / shorter paths unless already newer override.
            let should_set = match self.basename_index.get(base) {
                None => true,
                Some(prev) => {
                    !path.starts_with("media/translations/")
                        || prev.starts_with("media/translations/")
                }
            };
            if should_set {
                self.basename_index
                    .insert(Box::from(base), Arc::clone(&shared));
            }
        }
        if let Some(list) = self.dir_files.get_mut(dir) {
            list.push(shared);
        } else {
            self.dir_files.insert(Box::from(dir), vec![shared]);
        }
    }

    /// Auto-mount a Torchlight II or Torchlight I installation/data directory:
    /// 1. `PAKS/*.PAK` (+ `.PAK.MAN`) in sorted order (`DATA.PAK` first if present)
    /// 2. `*.zip` (TL1 `Pak.zip`)
    /// 3. `PAKS/*.MOD` and `MODS/*.MOD`
    /// 4. Loose `MEDIA/`, `TRANSLATIONS/`, and `music/` overlays (never scanning root executables)
    pub fn open_game_dir(root: &Path) -> Result<Self> {
        let resolved_root = resolve_game_root(root);
        let root = resolved_root.as_path();
        let mut vfs = Self::new();
        if !root.is_dir() {
            return Err(FormatError::NotFound(format!(
                "data directory not found: {}",
                root.display()
            )));
        }

        // 1. PAKS/*.PAK (case-insensitive)
        let paks_dir = find_child_ci(root, "paks");
        let mut has_archive_container = paks_dir.is_some();
        if let Some(pd) = &paks_dir {
            let mut pak_files = collect_ext_ci(pd, "pak");
            pak_files.sort_by_key(|p| {
                let name = p
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_ascii_lowercase();
                (name != "data.pak", name)
            });
            for pak in pak_files {
                let man = PathBuf::from(format!("{}.MAN", pak.display()));
                let man_lower = PathBuf::from(format!("{}.man", pak.display()));
                let man_path = if man.is_file() {
                    Some(man)
                } else if man_lower.is_file() {
                    Some(man_lower)
                } else {
                    None
                };
                if let Some(mp) = man_path {
                    if let Err(e) = vfs.mount_pak(&pak, &mp) {
                        vfs.warnings
                            .push(format!("failed to mount {}: {e}", pak.display()));
                    }
                } else {
                    vfs.warnings
                        .push(format!("skipping {} (missing .PAK.MAN)", pak.display()));
                }
            }
        }

        // 2. TL1 ZIP archives (root/*.zip)
        let mut zips = collect_ext_ci(root, "zip");
        zips.sort();
        if !zips.is_empty() {
            has_archive_container = true;
        }
        for z in zips {
            if let Err(e) = vfs.mount_zip(&z) {
                vfs.warnings
                    .push(format!("failed to mount {}: {e}", z.display()));
            }
        }

        // 3. MOD overlays
        for d in [&paks_dir, &find_child_ci(root, "mods")]
            .into_iter()
            .flatten()
        {
            let mut mods = collect_ext_ci(d, "mod");
            mods.sort();
            for m in mods {
                if let Err(e) = vfs.mount_mod(&m) {
                    vfs.warnings
                        .push(format!("failed to mount {}: {e}", m.display()));
                }
            }
        }

        // 4. Loose directory overlays (MEDIA/, TRANSLATIONS/, music/)
        let media = find_child_ci(root, "media");
        if let Some(ref m) = media {
            vfs.mount_dir(m, "media")?;
        }
        if let Some(trans) = find_child_ci(root, "translations") {
            vfs.mount_dir(&trans, "translations")?;
        }
        if let Some(music) = find_child_ci(root, "music") {
            vfs.mount_dir(&music, "music")?;
        }
        // Only fall back to scanning root directly for synthetic loose-only asset folders.
        if !has_archive_container && media.is_none() {
            vfs.mount_dir(root, "")?;
        }

        Ok(vfs)
    }

    fn mount_pak_archive(&mut self, archive: PakArchive) -> usize {
        let idx = self.paks.len() as u16;
        let entries = archive.manifest.entries;
        let count = entries.len();
        self.index.reserve(count);
        self.basename_index.reserve(count);
        let mut records = Vec::with_capacity(count);
        for (ei, entry) in entries.into_iter().enumerate() {
            records.push(PakRecord {
                offset: entry.offset,
                size: entry.size,
            });
            self.insert_entry(&entry.path, VfsSource::Pak(idx, ei as u32));
        }
        self.paks.push(MountedPak {
            file: archive.file,
            file_len: archive.file_len,
            records,
        });
        count
    }

    pub fn mount_pak(&mut self, pak_path: &Path, man_path: &Path) -> Result<usize> {
        let archive = PakArchive::open(pak_path, man_path)?;
        Ok(self.mount_pak_archive(archive))
    }

    pub fn mount_mod(&mut self, mod_path: &Path) -> Result<usize> {
        let archive = PakArchive::open_mod(mod_path)?;
        let count = self.mount_pak_archive(archive);
        self.mod_count += 1;
        Ok(count)
    }

    pub fn mount_zip(&mut self, zip_path: &Path) -> Result<usize> {
        let archive = ZipArchive::open(zip_path)?;
        let idx = self.zips.len() as u16;
        let count = archive.entries.len();
        let paths: Vec<String> = archive.entries.iter().map(|e| e.path.clone()).collect();
        self.zips.push(archive);
        for (ei, p) in paths.into_iter().enumerate() {
            self.insert_entry(&p, VfsSource::Zip(idx, ei as u32));
        }
        Ok(count)
    }

    pub fn mount_dir(&mut self, dir: &Path, virtual_prefix: &str) -> Result<usize> {
        let mut added = 0usize;
        let mut stack = vec![(dir.to_path_buf(), normalize_path(virtual_prefix))];
        while let Some((cur_dir, prefix)) = stack.pop() {
            let Ok(rd) = fs::read_dir(&cur_dir) else {
                continue;
            };
            let mut items: Vec<_> = rd.flatten().collect();
            items.sort_by_key(|e| e.file_name());
            for entry in items {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                let lower = name.to_ascii_lowercase();
                let vpath = if prefix.is_empty() {
                    lower.clone()
                } else {
                    format!("{prefix}/{lower}")
                };
                if path.is_dir() {
                    stack.push((path, vpath));
                } else if path.is_file() {
                    if is_ignored_loose_file(&lower) {
                        continue;
                    }
                    // Skip container files when scanning root loosely.
                    if prefix.is_empty()
                        && (lower.ends_with(".pak")
                            || lower.ends_with(".man")
                            || lower.ends_with(".mod")
                            || lower.ends_with(".zip"))
                    {
                        continue;
                    }
                    let li = self.loose_paths.len() as u32;
                    self.loose_paths.push(path.into_boxed_path());
                    self.insert_entry(&vpath, VfsSource::Loose(li));
                    self.loose_count += 1;
                    added += 1;
                }
            }
        }
        Ok(added)
    }

    /// O(1) lookup of all normalized file paths directly inside `dir` ending with `suffix`.
    pub fn files_in_dir(&self, dir: &str, suffix: &str) -> Vec<String> {
        let d = normalize_path(dir);
        let suf = suffix.to_ascii_lowercase();
        let Some(list) = self.dir_files.get(d.as_str()) else {
            return Vec::new();
        };
        list.iter()
            .filter(|p| p.ends_with(&suf))
            .map(|p| p.to_string())
            .collect()
    }

    /// O(1) lookup by lowercase basename.
    pub fn resolve_by_basename(&self, name: &str) -> Option<String> {
        let norm = normalize_path(name);
        let base = norm.rsplit('/').next()?;
        self.basename_index.get(base).map(|p| p.to_string())
    }

    /// Resolve an OGRE material texture reference (handling relative `..`, `preferred_dir`,
    /// `media/sharedtextures/`, basename fallback, and Runic's `.png`/`.tga`/`.jpg` → `.dds`
    /// compilation remapping).
    pub fn resolve_texture(&self, raw_ref: &str, preferred_dir: Option<&str>) -> Option<String> {
        let cleaned = raw_ref.trim().trim_matches('"').replace('\\', "/");
        if cleaned.is_empty() {
            return None;
        }
        let mut candidates: Vec<String> = Vec::with_capacity(8);
        if let Some(dir) = preferred_dir {
            if !dir.is_empty() {
                candidates.push(normalize_path(&format!("{dir}/{cleaned}")));
                if let Some((parent, _)) = dir.rsplit_once('/') {
                    candidates.push(normalize_path(&format!("{parent}/{cleaned}")));
                }
            }
        }
        let norm = normalize_path(&cleaned);
        candidates.push(norm.clone());
        let base = norm.rsplit('/').next().unwrap_or(&norm);
        if let Some(dir) = preferred_dir {
            if !dir.is_empty() {
                candidates.push(normalize_path(&format!("{dir}/{base}")));
            }
        }
        candidates.push(format!("media/sharedtextures/{base}"));

        for cand in &candidates {
            if let Some(hit) = self.resolve_with_tex_ext_swap(cand) {
                return Some(hit);
            }
        }
        // Final O(1) basename fallback (with extension swap).
        if let Some(hit) = self.resolve_by_basename(base) {
            return Some(hit);
        }
        if let Some((stem, _)) = base.rsplit_once('.') {
            for ext in ["dds", "png", "tga"] {
                if let Some(hit) = self.resolve_by_basename(&format!("{stem}.{ext}")) {
                    return Some(hit);
                }
            }
        }
        None
    }

    fn resolve_with_tex_ext_swap(&self, path: &str) -> Option<String> {
        if let Some(hit) = self.resolve(path) {
            return Some(hit);
        }
        if let Some((stem, _)) = path.rsplit_once('.') {
            for ext in ["dds", "png", "tga"] {
                let alt = format!("{stem}.{ext}");
                if let Some(hit) = self.resolve(&alt) {
                    return Some(hit);
                }
            }
        }
        None
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn exists(&self, path: &str) -> bool {
        let norm = normalize_path(path);
        self.index.contains_key(norm.as_str())
    }

    /// Resolve a path directly, or try appending/stripping `media/` and `.adm`/`.cmp`.
    pub fn resolve(&self, path: &str) -> Option<String> {
        let norm = normalize_path(path);
        if self.index.contains_key(norm.as_str()) {
            return Some(norm);
        }
        if !norm.starts_with("media/") {
            let with_media = format!("media/{norm}");
            if self.index.contains_key(with_media.as_str()) {
                return Some(with_media);
            }
        }
        None
    }

    /// Return the backing filesystem path if `path` resolves to a loose file on disk (e.g.
    /// `music/*.ogg`), allowing callers to stream large assets without buffering them in RAM.
    pub fn loose_path(&self, path: &str) -> Option<&Path> {
        let resolved = self.resolve(path)?;
        match self.index.get(resolved.as_str())? {
            VfsSource::Loose(li) => self.loose_paths.get(*li as usize).map(|p| p.as_ref()),
            _ => None,
        }
    }

    /// Read a file by case-insensitive virtual path.
    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        let resolved = self
            .resolve(path)
            .ok_or_else(|| FormatError::NotFound(format!("VFS file not found: {path}")))?;
        match self.index[resolved.as_str()] {
            VfsSource::Pak(pi, ei) => {
                let pak = &self.paks[pi as usize];
                let rec = pak.records[ei as usize];
                read_pak_record(&pak.file, pak.file_len, rec.offset, rec.size, &resolved)
            }
            VfsSource::Zip(zi, ei) => {
                let zip = &self.zips[zi as usize];
                zip.read_entry(&zip.entries[ei as usize])
            }
            VfsSource::Loose(li) => Ok(fs::read(&self.loose_paths[li as usize])?),
        }
    }

    /// Return all normalized virtual paths sorted lexicographically.
    pub fn list(&self) -> Vec<String> {
        let mut out: Vec<String> = self.index.keys().map(|k| k.to_string()).collect();
        out.sort();
        out
    }

    /// Find paths containing `needle` (case-insensitive).
    pub fn search(&self, needle: &str) -> Vec<String> {
        let q = normalize_path(needle);
        let mut out: Vec<String> = self
            .index
            .keys()
            .filter(|k| k.contains(&q))
            .map(|k| k.to_string())
            .collect();
        out.sort();
        out
    }

    /// Find paths ending with any of `suffixes` (case-insensitive, e.g. `[".layout", ".layout.cmp"]`).
    pub fn filter_suffixes(&self, suffixes: &[&str]) -> Vec<String> {
        let lower: Vec<String> = suffixes.iter().map(|s| s.to_ascii_lowercase()).collect();
        let mut out: Vec<String> = self
            .index
            .keys()
            .filter(|k| lower.iter().any(|s| k.ends_with(s)))
            .map(|k| k.to_string())
            .collect();
        out.sort();
        out
    }

    pub fn stats(&self) -> VfsStats {
        let mut by_ext: BTreeMap<String, usize> = BTreeMap::new();
        for k in self.index.keys() {
            let ext = match k.rfind('.') {
                Some(i) => k[i + 1..].to_string(),
                None => "(none)".to_string(),
            };
            *by_ext.entry(ext).or_insert(0) += 1;
        }
        VfsStats {
            pak_archives: self.paks.len().saturating_sub(self.mod_count),
            mod_archives: self.mod_count,
            zip_archives: self.zips.len(),
            loose_files: self.loose_count,
            total_files: self.index.len(),
            by_extension: by_ext,
            warnings: self.warnings.clone(),
        }
    }
}

fn find_child_ci(dir: &Path, name_lower: &str) -> Option<PathBuf> {
    let rd = fs::read_dir(dir).ok()?;
    for entry in rd.flatten() {
        if entry.file_name().to_string_lossy().to_ascii_lowercase() == name_lower
            && entry.path().is_dir()
        {
            return Some(entry.path());
        }
    }
    None
}

fn collect_ext_ci(dir: &Path, ext_lower: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(dir) else {
        return out;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_file() {
            if let Some(ext) = p.extension() {
                if ext.to_string_lossy().to_ascii_lowercase() == ext_lower {
                    out.push(p);
                }
            }
        }
    }
    out
}

#[cfg(unix)]
pub(crate) fn read_exact_at(
    file: &File,
    mut offset: u64,
    mut buf: &mut [u8],
) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    while !buf.is_empty() {
        let n = file.read_at(buf, offset)?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "unexpected EOF in read_at",
            ));
        }
        offset += n as u64;
        buf = &mut buf[n..];
    }
    Ok(())
}

#[cfg(not(unix))]
pub(crate) fn read_exact_at(file: &File, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        let mut off = offset;
        let mut slice = buf;
        while !slice.is_empty() {
            let n = file.seek_read(slice, off)?;
            if n == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "unexpected EOF in seek_read",
                ));
            }
            off += n as u64;
            slice = &mut slice[n..];
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let mut cloned = file.try_clone()?;
        cloned.seek(SeekFrom::Start(offset))?;
        cloned.read_exact(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("openrunic_vfs_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn pak_man_roundtrip_and_loose_overlay() {
        let dir = temp_dir("pak");
        let paks = dir.join("PAKS");
        fs::create_dir_all(&paks).unwrap();
        let pak = paks.join("DATA.PAK");
        let man = paks.join("DATA.PAK.MAN");

        write_pak_pair(
            &pak,
            &man,
            "",
            &[
                ("MEDIA/UNITS/HERO.DAT", b"[UNIT]\n[/UNIT]\n", true),
                ("MEDIA/MODELS/BOX.MESH", b"mesh-raw-bytes", false),
            ],
        )
        .unwrap();

        let media = dir.join("MEDIA/UNITS");
        fs::create_dir_all(&media).unwrap();
        fs::write(media.join("hero.dat"), b"[UNIT]\n<INTEGER>HP:99\n[/UNIT]\n").unwrap();

        let vfs = Vfs::open_game_dir(&dir).unwrap();
        assert_eq!(vfs.stats().pak_archives, 1);
        assert_eq!(vfs.stats().total_files, 2);
        // Loose overlay overrides PAK entry case-insensitively.
        assert_eq!(
            vfs.read("MEDIA\\UNITS\\HERO.DAT").unwrap(),
            b"[UNIT]\n<INTEGER>HP:99\n[/UNIT]\n"
        );
        assert_eq!(vfs.read("models/box.mesh").unwrap(), b"mesh-raw-bytes");
        assert_eq!(vfs.filter_suffixes(&[".mesh"]).len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn zip_store_roundtrip() {
        let dir = temp_dir("zip");
        let zp = dir.join("Pak.zip");
        let name = b"MEDIA/TEST.TXT";
        let payload = b"hello-tl1";
        let mut buf = Vec::new();
        // Local file header
        buf.extend_from_slice(b"PK\x03\x04");
        buf.extend_from_slice(&20u16.to_le_bytes()); // version
        buf.extend_from_slice(&0u16.to_le_bytes()); // flags
        buf.extend_from_slice(&0u16.to_le_bytes()); // method = store
        buf.extend_from_slice(&0u32.to_le_bytes()); // time/date
        buf.extend_from_slice(&0u32.to_le_bytes()); // crc
        buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(name.len() as u16).to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(name);
        buf.extend_from_slice(payload);
        let cd_off = buf.len() as u32;
        // Central directory header
        buf.extend_from_slice(b"PK\x01\x02");
        buf.extend_from_slice(&20u16.to_le_bytes());
        buf.extend_from_slice(&20u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(name.len() as u16).to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes()); // local header offset
        buf.extend_from_slice(name);
        let cd_size = buf.len() as u32 - cd_off;
        // EOCD
        buf.extend_from_slice(b"PK\x05\x06");
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&cd_size.to_le_bytes());
        buf.extend_from_slice(&cd_off.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        fs::write(&zp, &buf).unwrap();

        let vfs = Vfs::open_game_dir(&dir).unwrap();
        assert_eq!(vfs.read("media/test.txt").unwrap(), payload);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pak_manifest_rejects_unknown_version_with_hex_context() {
        let mut bad = vec![0u8; 16];
        bad[0..2].copy_from_slice(&99u16.to_le_bytes());
        let err = parse_pak_manifest(&bad).unwrap_err().to_string();
        assert!(err.contains("99"));
        assert!(err.contains("63 00"));
    }

    #[test]
    fn later_mount_dir_overrides_earlier_layer() {
        let root = std::env::temp_dir().join(format!("openrunic_vfs_prio_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("base")).unwrap();
        fs::create_dir_all(root.join("mod_layer")).unwrap();
        fs::create_dir_all(root.join("loose")).unwrap();
        fs::write(root.join("base/test.txt"), b"pak").unwrap();
        fs::write(root.join("mod_layer/test.txt"), b"mod").unwrap();
        fs::write(root.join("loose/test.txt"), b"loose").unwrap();
        let mut vfs = Vfs::new();
        vfs.mount_dir(&root.join("base"), "media").unwrap();
        assert_eq!(vfs.read("media/test.txt").unwrap(), b"pak");
        vfs.mount_dir(&root.join("mod_layer"), "media").unwrap();
        assert_eq!(vfs.read("media/test.txt").unwrap(), b"mod");
        vfs.mount_dir(&root.join("loose"), "media").unwrap();
        assert_eq!(vfs.read("media/test.txt").unwrap(), b"loose");
        let _ = fs::remove_dir_all(&root);
    }
}
