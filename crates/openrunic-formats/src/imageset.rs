//! Zero-dependency parser for CEGUI XML `.imageset` sprite-atlas manifests used by `media/ui/`.

use std::collections::HashMap;

use crate::vfs::Vfs;
use crate::{dat, normalize_path};

/// Pixel rectangle of a single named sprite inside a `.imageset` texture atlas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpriteRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Imageset {
    pub name: String,
    pub imagefile: String,
    pub native_w: u32,
    pub native_h: u32,
    pub sprites: HashMap<String, SpriteRect>,
}

/// Parse a CEGUI `.imageset` UTF-8/UTF-16 XML document into an [`Imageset`].
pub fn parse_imageset(bytes: &[u8]) -> Imageset {
    let text = dat::decode_text(bytes);
    let mut set = Imageset::default();
    let mut rest = text.as_str();
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt + 1..];
        let Some(gt) = rest.find('>') else {
            break;
        };
        let tag = rest[..gt].trim();
        rest = &rest[gt + 1..];
        if tag.starts_with('?') || tag.starts_with('!') || tag.starts_with('/') {
            continue;
        }
        let body = tag.trim_end_matches('/').trim();
        let (tag_name, attrs) = body
            .find(|c: char| c.is_whitespace())
            .map(|i| (&body[..i], &body[i..]))
            .unwrap_or((body, ""));
        if tag_name.eq_ignore_ascii_case("Imageset") {
            if let Some(n) = find_attr(attrs, "Name") {
                set.name = n;
            }
            if let Some(f) = find_attr(attrs, "Imagefile") {
                set.imagefile = normalize_path(&f);
            }
            if let Some(w) = find_attr(attrs, "NativeHorzRes").and_then(|s| s.parse().ok()) {
                set.native_w = w;
            }
            if let Some(h) = find_attr(attrs, "NativeVertRes").and_then(|s| s.parse().ok()) {
                set.native_h = h;
            }
        } else if tag_name.eq_ignore_ascii_case("Image") {
            let Some(name) = find_attr(attrs, "Name") else {
                continue;
            };
            let x = find_attr(attrs, "XPos")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let y = find_attr(attrs, "YPos")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let width = find_attr(attrs, "Width")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let height = find_attr(attrs, "Height")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            if width > 0 && height > 0 {
                set.sprites.insert(
                    name.to_ascii_lowercase(),
                    SpriteRect {
                        x,
                        y,
                        width,
                        height,
                    },
                );
            }
        }
    }
    set
}

fn find_attr(attrs: &str, key: &str) -> Option<String> {
    let mut s = attrs;
    while !s.is_empty() {
        s = s.trim_start();
        if s.is_empty() {
            break;
        }
        let eq = s.find('=')?;
        let name = s[..eq].trim();
        s = s[eq + 1..].trim_start();
        let quote = s.chars().next()?;
        if quote != '"' && quote != '\'' {
            let end = s.find(|c: char| c.is_whitespace()).unwrap_or(s.len());
            let val = &s[..end];
            s = &s[end..];
            if name.eq_ignore_ascii_case(key) {
                return Some(val.to_string());
            }
            continue;
        }
        s = &s[quote.len_utf8()..];
        let end = s.find(quote)?;
        let val = &s[..end];
        s = &s[end + quote.len_utf8()..];
        if name.eq_ignore_ascii_case(key) {
            return Some(val.to_string());
        }
    }
    None
}

/// Multi-sheet lookup mapping lowercase sprite names to `(imagefile_vfs_path, SpriteRect)`.
#[derive(Clone, Debug, Default)]
pub struct ImagesetCatalog {
    entries: HashMap<String, (String, SpriteRect)>,
    sheets_loaded: usize,
}

impl ImagesetCatalog {
    pub fn load_paths(vfs: &Vfs, paths: &[&str]) -> Self {
        let mut cat = Self::default();
        for &p in paths {
            if let Ok(bytes) = vfs.read(p) {
                let set = parse_imageset(&bytes);
                if set.imagefile.is_empty() {
                    continue;
                }
                cat.sheets_loaded += 1;
                for (name, rect) in set.sprites {
                    cat.entries
                        .entry(name)
                        .or_insert_with(|| (set.imagefile.clone(), rect));
                }
            }
        }
        cat
    }

    pub fn get(&self, sprite_name: &str) -> Option<(&str, SpriteRect)> {
        self.entries
            .get(&sprite_name.to_ascii_lowercase())
            .map(|(f, r)| (f.as_str(), *r))
    }

    pub fn sheets_loaded(&self) -> usize {
        self.sheets_loaded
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
    fn parses_cegui_imageset_xml() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<Imageset Name= "MainMenuTextureSheets" Imagefile="media/ui/hud/mainmenutexturesheets.dds" NativeHorzRes="1024" NativeVertRes="768">
    <Image Name="mainmenu_logo" XPos="1" YPos="287" Width="616" Height="216" />
    <Image Name="runiclogolarge" XPos="619" YPos="287" Width="100" Height="133" />
</Imageset>"#;
        let set = parse_imageset(xml.as_bytes());
        assert_eq!(set.name, "MainMenuTextureSheets");
        assert_eq!(set.imagefile, "media/ui/hud/mainmenutexturesheets.dds");
        assert_eq!(set.native_w, 1024);
        assert_eq!(set.sprites.len(), 2);
        let logo = set.sprites["mainmenu_logo"];
        assert_eq!(
            logo,
            SpriteRect {
                x: 1,
                y: 287,
                width: 616,
                height: 216
            }
        );
    }
}
