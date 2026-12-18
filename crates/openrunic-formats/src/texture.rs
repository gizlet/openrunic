//! Unified texture loader (DDS via `game_kit_pack::dds`, PNG via `png`, and uncompressed/RLE TGA)
//! producing top-down RGBA8 [`DecodedTexture`] with optional `max_dim` downsampling.

use std::io::Cursor;

pub use game_kit_pack::dds::DecodedTexture;

use crate::{FormatError, Result};

/// Decode DDS, PNG, or TGA bytes into top-down RGBA8, downsampling if `max_dim > 0`.
pub fn decode_texture(data: &[u8], hint_name: &str, max_dim: u32) -> Result<DecodedTexture> {
    if data.starts_with(b"DDS ") {
        return Ok(game_kit_pack::dds::decode_dds(data, max_dim)?);
    }
    if data.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        let tex = decode_png(data)?;
        return Ok(limit_dim(tex, max_dim));
    }
    let lower = hint_name.to_ascii_lowercase();
    if lower.ends_with(".tga") || looks_like_tga(data) {
        let tex = decode_tga(data)?;
        return Ok(limit_dim(tex, max_dim));
    }
    Err(FormatError::Unsupported(format!(
        "unrecognized texture format for '{hint_name}' ({} bytes)",
        data.len()
    )))
}

fn looks_like_tga(data: &[u8]) -> bool {
    if data.len() < 18 {
        return false;
    }
    let img_type = data[2];
    let bpp = data[16];
    matches!(img_type, 1 | 2 | 3 | 9 | 10 | 11) && matches!(bpp, 8 | 16 | 24 | 32)
}

pub fn decode_png(data: &[u8]) -> Result<DecodedTexture> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_transformations(
        png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA,
    );
    let mut reader = decoder
        .read_info()
        .map_err(|e| FormatError::InvalidData(format!("PNG header error: {e}")))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| FormatError::InvalidData(format!("PNG decode error: {e}")))?;
    let src = &buf[..info.buffer_size()];
    let px_count = (info.width as usize) * (info.height as usize);
    let mut rgba = Vec::with_capacity(px_count * 4);
    match info.color_type {
        png::ColorType::Rgba => rgba.extend_from_slice(src),
        png::ColorType::Rgb => {
            for c in src.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for c in src.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[c[0], c[0], c[0], c[1]]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in src {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
        other => {
            return Err(FormatError::Unsupported(format!(
                "unsupported PNG color type {other:?}"
            )));
        }
    }
    let has_alpha = rgba.as_chunks::<4>().0.iter().any(|p| p[3] < 255);
    Ok(DecodedTexture {
        width: info.width,
        height: info.height,
        has_alpha,
        rgba,
    })
}

/// Pure-Rust TGA decoder supporting uncompressed (2, 3) and RLE (10, 11) truecolor/grayscale
/// (8/16/24/32-bit) and both bottom-left and top-left origins.
pub fn decode_tga(data: &[u8]) -> Result<DecodedTexture> {
    if data.len() < 18 {
        return Err(FormatError::InvalidData("TGA header truncated".into()));
    }
    let id_len = data[0] as usize;
    let color_map_type = data[1];
    let img_type = data[2];
    let cmap_len = u16::from_le_bytes([data[5], data[6]]) as usize;
    let cmap_entry_bits = data[7] as usize;
    let width = u16::from_le_bytes([data[12], data[13]]) as u32;
    let height = u16::from_le_bytes([data[14], data[15]]) as u32;
    let bpp = data[16] as usize;
    let descriptor = data[17];
    let top_origin = (descriptor & 0x20) != 0;

    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        return Err(FormatError::InvalidData(format!(
            "invalid TGA dimensions {width}x{height}"
        )));
    }
    if color_map_type != 0 {
        return Err(FormatError::Unsupported(
            "color-mapped TGA is not supported".into(),
        ));
    }
    let is_rle = matches!(img_type, 10 | 11);
    let is_gray = matches!(img_type, 3 | 11);
    if !matches!(img_type, 2 | 3 | 10 | 11) {
        return Err(FormatError::Unsupported(format!(
            "unsupported TGA image type {img_type}"
        )));
    }
    let bytes_pp = bpp / 8;
    if !matches!(bytes_pp, 1..=4) {
        return Err(FormatError::Unsupported(format!(
            "unsupported TGA bit depth {bpp}"
        )));
    }
    let cmap_bytes = if color_map_type != 0 {
        cmap_len * cmap_entry_bits.div_ceil(8)
    } else {
        0
    };
    let mut pos = 18 + id_len + cmap_bytes;
    let total_px = (width as usize) * (height as usize);
    let mut rgba = vec![0u8; total_px * 4];
    let mut out_idx = 0usize;

    let decode_px = |src: &[u8]| -> [u8; 4] {
        if is_gray {
            match bytes_pp {
                1 => [src[0], src[0], src[0], 255],
                _ => [src[0], src[0], src[0], src[1]],
            }
        } else {
            match bytes_pp {
                2 => {
                    let v = u16::from_le_bytes([src[0], src[1]]);
                    let r = (((v >> 10) & 0x1F) * 255 / 31) as u8;
                    let g = (((v >> 5) & 0x1F) * 255 / 31) as u8;
                    let b = ((v & 0x1F) * 255 / 31) as u8;
                    let a = if (descriptor & 0x0F) > 0 && (v & 0x8000) == 0 {
                        0
                    } else {
                        255
                    };
                    [r, g, b, a]
                }
                3 => [src[2], src[1], src[0], 255],
                4 => [src[2], src[1], src[0], src[3]],
                _ => [255, 0, 255, 255],
            }
        }
    };

    if !is_rle {
        let need = total_px * bytes_pp;
        if pos + need > data.len() {
            return Err(FormatError::InvalidData("TGA pixel data truncated".into()));
        }
        while out_idx < total_px {
            let px = decode_px(&data[pos..pos + bytes_pp]);
            rgba[out_idx * 4..out_idx * 4 + 4].copy_from_slice(&px);
            pos += bytes_pp;
            out_idx += 1;
        }
    } else {
        while out_idx < total_px {
            if pos >= data.len() {
                return Err(FormatError::InvalidData("TGA RLE packet truncated".into()));
            }
            let pkt = data[pos];
            pos += 1;
            let count = ((pkt & 0x7F) as usize + 1).min(total_px - out_idx);
            if (pkt & 0x80) != 0 {
                if pos + bytes_pp > data.len() {
                    return Err(FormatError::InvalidData("TGA RLE pixel truncated".into()));
                }
                let px = decode_px(&data[pos..pos + bytes_pp]);
                pos += bytes_pp;
                for _ in 0..count {
                    rgba[out_idx * 4..out_idx * 4 + 4].copy_from_slice(&px);
                    out_idx += 1;
                }
            } else {
                let need = count * bytes_pp;
                if pos + need > data.len() {
                    return Err(FormatError::InvalidData("TGA raw run truncated".into()));
                }
                for _ in 0..count {
                    let px = decode_px(&data[pos..pos + bytes_pp]);
                    pos += bytes_pp;
                    rgba[out_idx * 4..out_idx * 4 + 4].copy_from_slice(&px);
                    out_idx += 1;
                }
            }
        }
    }

    if !top_origin {
        let row_bytes = (width as usize) * 4;
        let h = height as usize;
        for y in 0..h / 2 {
            let a = y * row_bytes;
            let b = (h - 1 - y) * row_bytes;
            for i in 0..row_bytes {
                rgba.swap(a + i, b + i);
            }
        }
    }
    let has_alpha = rgba.as_chunks::<4>().0.iter().any(|p| p[3] < 255);
    Ok(DecodedTexture {
        width,
        height,
        has_alpha,
        rgba,
    })
}

fn limit_dim(mut tex: DecodedTexture, max_dim: u32) -> DecodedTexture {
    if max_dim == 0 {
        return tex;
    }
    while tex.width > max_dim || tex.height > max_dim {
        let nw = (tex.width / 2).max(1);
        let nh = (tex.height / 2).max(1);
        let mut dst = vec![0u8; (nw as usize) * (nh as usize) * 4];
        for y in 0..nh {
            let sy0 = (y * 2).min(tex.height - 1) as usize;
            let sy1 = (y * 2 + 1).min(tex.height - 1) as usize;
            for x in 0..nw {
                let sx0 = (x * 2).min(tex.width - 1) as usize;
                let sx1 = (x * 2 + 1).min(tex.width - 1) as usize;
                let w = tex.width as usize;
                let p00 = (sy0 * w + sx0) * 4;
                let p10 = (sy0 * w + sx1) * 4;
                let p01 = (sy1 * w + sx0) * 4;
                let p11 = (sy1 * w + sx1) * 4;
                let o = (y as usize * nw as usize + x as usize) * 4;
                for c in 0..4 {
                    dst[o + c] = ((tex.rgba[p00 + c] as u16
                        + tex.rgba[p10 + c] as u16
                        + tex.rgba[p01 + c] as u16
                        + tex.rgba[p11 + c] as u16)
                        / 4) as u8;
                }
            }
        }
        tex.width = nw;
        tex.height = nh;
        tex.rgba = dst;
        if nw == 1 && nh == 1 {
            break;
        }
    }
    tex.has_alpha = tex.rgba.as_chunks::<4>().0.iter().any(|p| p[3] < 255);
    tex
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tga_rle_bottom_origin_and_downsample() {
        // 4x2 RLE 32-bit BGRA TGA (bottom-left origin): bottom row red, top row blue semi-transparent.
        let mut tga = vec![0u8; 18];
        tga[2] = 10; // RLE truecolor
        tga[12..14].copy_from_slice(&4u16.to_le_bytes());
        tga[14..16].copy_from_slice(&2u16.to_le_bytes());
        tga[16] = 32;
        tga[17] = 0x08; // 8 alpha bits, bottom-left origin
                        // 4x red (B=0,G=0,R=255,A=255)
        tga.push(0x80 | 3);
        tga.extend_from_slice(&[0, 0, 255, 255]);
        // 4x blue (B=255,G=0,R=0,A=128)
        tga.push(0x80 | 3);
        tga.extend_from_slice(&[255, 0, 0, 128]);

        let tex = decode_texture(&tga, "test.tga", 0).unwrap();
        assert_eq!((tex.width, tex.height), (4, 2));
        assert!(tex.has_alpha);
        // After flip, row 0 is blue, row 1 is red.
        assert_eq!(&tex.rgba[0..4], &[0, 0, 255, 128]);
        assert_eq!(&tex.rgba[16..20], &[255, 0, 0, 255]);

        let small = decode_texture(&tga, "test.tga", 2).unwrap();
        assert_eq!((small.width, small.height), (2, 1));
    }

    #[test]
    fn png_roundtrip_via_encoder() {
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[10, 20, 30, 255].repeat(4)).unwrap();
        }
        let tex = decode_texture(&bytes, "x.png", 0).unwrap();
        assert_eq!((tex.width, tex.height), (2, 2));
        assert!(!tex.has_alpha);
        assert_eq!(&tex.rgba[0..4], &[10, 20, 30, 255]);
    }

    #[test]
    fn dds_uncompressed_decodes_via_unified_loader() {
        let mut dds = vec![0u8; 128 + 16];
        dds[0..4].copy_from_slice(b"DDS ");
        dds[4..8].copy_from_slice(&124u32.to_le_bytes());
        dds[12..16].copy_from_slice(&2u32.to_le_bytes());
        dds[16..20].copy_from_slice(&2u32.to_le_bytes());
        dds[28..32].copy_from_slice(&1u32.to_le_bytes());
        dds[76..80].copy_from_slice(&32u32.to_le_bytes());
        dds[80..84].copy_from_slice(&0x41u32.to_le_bytes()); // RGB + ALPHAPIXELS
        dds[88..92].copy_from_slice(&32u32.to_le_bytes());
        dds[92..96].copy_from_slice(&0x00FF_0000u32.to_le_bytes());
        dds[96..100].copy_from_slice(&0x0000_FF00u32.to_le_bytes());
        dds[100..104].copy_from_slice(&0x0000_00FFu32.to_le_bytes());
        dds[104..108].copy_from_slice(&0xFF00_0000u32.to_le_bytes());
        for px in dds[128..].as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[30, 60, 200, 180]);
        }
        let tex = decode_texture(&dds, "albedo.dds", 256).unwrap();
        assert_eq!((tex.width, tex.height), (2, 2));
        assert!(tex.has_alpha);
        assert_eq!(&tex.rgba[0..4], &[200, 60, 30, 180]);
    }
}
