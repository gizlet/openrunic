//! Parsers for Torchlight II binary `0x0B` particle `.LAYOUT` systems and standard OGRE 3D text
//! `.particle` scripts.
//!
//! Zero `unsafe`. Produces compact [`ParticleEmitterDef`] records that map cleanly onto
//! `openrunic-world`'s capped CPU billboard particle pool.

use crate::normalize_path;

/// Parsed particle emitter descriptor (from a TL2 binary particle `.LAYOUT` or OGRE `.particle`).
#[derive(Clone, Debug)]
pub struct ParticleEmitterDef {
    pub name: String,
    pub texture: Option<String>,
    pub additive: bool,
    pub offset: [f32; 3],
    pub direction: [f32; 3],
    pub spread: f32,
    pub rate: f32,
    pub quota: u32,
    pub ttl_min: f32,
    pub ttl_max: f32,
    pub velocity_min: f32,
    pub velocity_max: f32,
    pub angle_deg: f32,
    pub width: f32,
    pub height: f32,
    pub scale_start: f32,
    pub scale_end: f32,
    pub gravity: f32,
    pub color_start: [f32; 4],
    pub color_end: [f32; 4],
}

impl Default for ParticleEmitterDef {
    fn default() -> Self {
        Self {
            name: String::new(),
            texture: None,
            additive: true,
            offset: [0.0, 0.0, 0.0],
            direction: [0.0, 1.0, 0.0],
            spread: 0.25,
            rate: 10.0,
            quota: 32,
            ttl_min: 0.6,
            ttl_max: 1.2,
            velocity_min: 0.5,
            velocity_max: 1.2,
            angle_deg: 20.0,
            width: 0.45,
            height: 0.45,
            scale_start: 1.0,
            scale_end: 0.2,
            gravity: 0.0,
            color_start: [1.0, 0.9, 0.7, 0.9],
            color_end: [1.0, 0.5, 0.2, 0.0],
        }
    }
}

/// Auto-detect and parse either a compiled TL2 binary `0x0B` particle `.LAYOUT` or a UTF-8/UTF-16
/// OGRE `.particle` script.
pub fn parse_particle_auto(bytes: &[u8]) -> Vec<ParticleEmitterDef> {
    if bytes.len() >= 8 && bytes[0] == 0x0B && bytes[1] <= 0x10 {
        let parsed = parse_particle_layout(bytes);
        if !parsed.is_empty() {
            return parsed;
        }
    }
    let text = crate::dat::decode_text(bytes);
    parse_particle_script(&text)
}

/// Parse a Torchlight II compiled binary `0x0B` particle `.LAYOUT` file (`0x12` ParticleSystem,
/// `0x13` Emitter, `0x18` LinearForce, `0x1A` Scale, `0x1F` Color affectors).
pub fn parse_particle_layout(bytes: &[u8]) -> Vec<ParticleEmitterDef> {
    if bytes.len() < 8 || bytes[0] != 0x0B {
        return Vec::new();
    }
    let logic_off = u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]) as usize;
    let root_count = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
    let limit = if logic_off > 0 && logic_off <= bytes.len() {
        logic_off
    } else {
        bytes.len()
    };
    let mut out = Vec::new();
    let mut pos = 8usize;
    for _ in 0..root_count.min(256) {
        if pos + 16 > limit {
            break;
        }
        pos = walk_particle_obj(bytes, pos, limit, 0, None, &mut out);
    }
    out
}

fn walk_particle_obj(
    b: &[u8],
    pos: usize,
    limit: usize,
    depth: usize,
    cur_idx: Option<usize>,
    out: &mut Vec<ParticleEmitterDef>,
) -> usize {
    if depth > 16 || pos + 16 > limit {
        return limit;
    }
    let sz = u32::from_le_bytes([b[pos], b[pos + 1], b[pos + 2], b[pos + 3]]) as usize;
    if sz < 16 {
        return limit;
    }
    let oe = pos.saturating_add(sz).min(limit);
    let ot = b[pos + 4];
    let nlen = u16::from_le_bytes([b[pos + 13], b[pos + 14]]) as usize;
    let name_start = pos + 15;
    let name_end = name_start.saturating_add(nlen.saturating_mul(2));
    if name_end >= oe {
        return oe;
    }
    let name = decode_utf16le(&b[name_start..name_end]);
    let mut p = name_end;
    let pc = b[p] as usize;
    p += 1;

    let active_idx = if ot == 0x12 {
        out.push(ParticleEmitterDef {
            name,
            ..Default::default()
        });
        Some(out.len() - 1)
    } else {
        cur_idx
    };

    for _ in 0..pc {
        if p + 3 > oe {
            break;
        }
        let psz = u16::from_le_bytes([b[p], b[p + 1]]) as usize;
        p += 2;
        if psz == 0 || p + psz > oe {
            break;
        }
        let pid = b[p];
        let pl = &b[p + 1..p + psz];
        p += psz;

        if let Some(idx) = active_idx {
            apply_particle_prop(ot, pid, pl, &mut out[idx]);
        }
    }

    if p + 4 <= oe {
        let esz = u32::from_le_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]]) as usize;
        p = p.saturating_add(4).saturating_add(esz);
    }
    if p + 2 <= oe {
        let cc = u16::from_le_bytes([b[p], b[p + 1]]) as usize;
        p += 2;
        for _ in 0..cc.min(128) {
            if p >= oe {
                break;
            }
            p = walk_particle_obj(b, p, oe, depth + 1, active_idx, out);
        }
    }
    oe
}

fn apply_particle_prop(ot: u8, pid: u8, pl: &[u8], def: &mut ParticleEmitterDef) {
    match (ot, pid) {
        // Common offset / direction
        (0x12 | 0x13, 0x2A) if pl.len() == 12 => {
            let v = read_vec3(pl);
            def.offset = [
                (def.offset[0] + v[0]).clamp(-20.0, 20.0),
                (def.offset[1] + v[1]).clamp(-20.0, 20.0),
                (def.offset[2] + v[2]).clamp(-20.0, 20.0),
            ];
        }
        (0x12, 0x28) if pl.len() == 12 => {
            let v = read_vec3(pl);
            let l2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
            if l2 > 1e-4 {
                let l = l2.sqrt();
                def.direction = [v[0] / l, v[1] / l, v[2] / l];
            }
        }
        // 0x12 ParticleSystem
        (0x12, 0x62) if pl.len() == 4 => {
            let v = read_f32(pl);
            if v.is_finite() && (0.01..=20.0).contains(&v) {
                def.width = v;
            }
        }
        (0x12, 0x64) if pl.len() == 4 => {
            let v = read_f32(pl);
            if v.is_finite() && (0.01..=20.0).contains(&v) {
                def.height = v;
            }
        }
        (0x12, 0x6E) if pl.len() == 4 => {
            let q = u32::from_le_bytes([pl[0], pl[1], pl[2], pl[3]]);
            if (1..=4096).contains(&q) {
                def.quota = q;
            }
        }
        (0x12, 0x6F) => {
            if let Some(s) = read_utf16_prop(pl).filter(|s| !s.trim().is_empty()) {
                def.texture = Some(normalize_path(&s));
            }
        }
        (0x12, 0x70) => {
            if let Some(s) = read_utf16_prop(pl) {
                let lc = s.to_ascii_lowercase();
                def.additive = lc.contains("add") || lc.contains("screen");
            }
        }
        // 0x13 Emitter (DynamicAttribute: u16 float_count, kind f32 [0=fixed,1=rand,2=curve], values...)
        (0x13, 0x64) => {
            if let Some((lo, hi)) = read_dyn_attr(pl) {
                def.spread = ((lo + hi) * 0.15).clamp(0.02, 4.0);
            }
        }
        (0x13, 0x68) => {
            if let Some((lo, hi)) = read_dyn_attr(pl) {
                if hi.is_finite() && hi >= 0.0 {
                    // TL2 emitter speeds in decimeters/world units — clamp sensibly for billboards.
                    def.velocity_min = (lo * 0.25).clamp(0.0, 12.0);
                    def.velocity_max = (hi * 0.25).clamp(def.velocity_min, 14.0);
                }
            }
        }
        (0x13, 0x69) => {
            if let Some((_, hi)) = read_dyn_attr(pl) {
                def.angle_deg = hi.abs().clamp(0.0, 180.0);
            }
        }
        (0x13, 0x70) => {
            if let Some((lo, hi)) = read_dyn_attr(pl) {
                if hi > 0.01 && hi.is_finite() {
                    def.ttl_min = lo.clamp(0.05, 8.0);
                    def.ttl_max = hi.clamp(def.ttl_min, 10.0);
                }
            }
        }
        (0x13, 0x72) => {
            if let Some((lo, hi)) = read_dyn_attr(pl) {
                let r = (lo + hi) * 0.5;
                if r.is_finite() && r >= 0.0 {
                    def.rate = r.clamp(0.2, 60.0);
                }
            }
        }
        // 0x18 LinearForce (downward gravity magnitude)
        (0x18, 0x62) => {
            if let Some((lo, hi)) = read_dyn_attr(pl) {
                def.gravity = ((lo + hi) * 0.5).clamp(-10.0, 18.0);
            }
        }
        // 0x1A Scale affector
        (0x1A, 0x62) => {
            if let Some((s0, s1)) = read_dyn_curve_endpoints(pl) {
                def.scale_start = s0.clamp(0.05, 6.0);
                def.scale_end = s1.clamp(0.01, 6.0);
            }
        }
        // 0x1F Color affector: u16 float_count, N stops of (t, r, g, b, a)
        (0x1F, 0x61) => {
            if let Some((c0, c1)) = read_color_ramp(pl) {
                def.color_start = c0;
                def.color_end = c1;
            }
        }
        _ => {}
    }
}

fn read_f32(b: &[u8]) -> f32 {
    f32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn read_vec3(b: &[u8]) -> [f32; 3] {
    [read_f32(&b[0..4]), read_f32(&b[4..8]), read_f32(&b[8..12])]
}

fn decode_utf16le(b: &[u8]) -> String {
    let units: Vec<u16> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    String::from_utf16_lossy(&units)
}

fn read_utf16_prop(pl: &[u8]) -> Option<String> {
    if pl.len() < 2 {
        return None;
    }
    let n = u16::from_le_bytes([pl[0], pl[1]]) as usize;
    if 2 + n * 2 != pl.len() {
        return None;
    }
    Some(decode_utf16le(&pl[2..]))
}

fn read_dyn_floats(pl: &[u8]) -> Option<Vec<f32>> {
    if pl.len() < 6 {
        return None;
    }
    let count = u16::from_le_bytes([pl[0], pl[1]]) as usize;
    if !(2..=256).contains(&count) || 2 + count * 4 > pl.len() {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for c in pl[2..2 + count * 4].as_chunks::<4>().0 {
        let f = f32::from_le_bytes(*c);
        if !f.is_finite() {
            return None;
        }
        out.push(f);
    }
    Some(out)
}

fn read_dyn_attr(pl: &[u8]) -> Option<(f32, f32)> {
    let fs = read_dyn_floats(pl)?;
    let kind = fs[0].round() as i32;
    match kind {
        0 => Some((fs[1], fs[1])),
        1 if fs.len() >= 3 => Some((fs[1].min(fs[2]), fs[1].max(fs[2]))),
        2 if fs.len() >= 3 => {
            let mut lo = f32::INFINITY;
            let mut hi = f32::NEG_INFINITY;
            let mut i = 2;
            while i < fs.len() {
                lo = lo.min(fs[i]);
                hi = hi.max(fs[i]);
                i += 2;
            }
            (lo <= hi).then_some((lo, hi))
        }
        _ => Some((fs[1], fs[1])),
    }
}

fn read_dyn_curve_endpoints(pl: &[u8]) -> Option<(f32, f32)> {
    let fs = read_dyn_floats(pl)?;
    let kind = fs[0].round() as i32;
    if kind == 2 && fs.len() >= 3 {
        let first = fs[2];
        let last_idx = if (fs.len() - 1).is_multiple_of(2) {
            fs.len() - 1
        } else {
            fs.len() - 2
        };
        let last = fs[last_idx.max(2)];
        return Some((first, last));
    }
    read_dyn_attr(pl)
}

fn read_color_ramp(pl: &[u8]) -> Option<([f32; 4], [f32; 4])> {
    let fs = read_dyn_floats(pl)?;
    if fs.len() < 5 || !fs.len().is_multiple_of(5) {
        return None;
    }
    let stops = fs.len() / 5;
    let first = [
        fs[1].clamp(0.0, 1.0),
        fs[2].clamp(0.0, 1.0),
        fs[3].clamp(0.0, 1.0),
        fs[4].clamp(0.0, 1.0),
    ];
    let li = (stops - 1) * 5;
    let last = [
        fs[li + 1].clamp(0.0, 1.0),
        fs[li + 2].clamp(0.0, 1.0),
        fs[li + 3].clamp(0.0, 1.0),
        fs[li + 4].clamp(0.0, 1.0),
    ];
    // Pick the brightest stop when the ramp fades in from alpha=0 at t=0.
    let mut best = first;
    let mut best_a = first[3];
    for s in 0..stops {
        let o = s * 5;
        let a = fs[o + 4].clamp(0.0, 1.0);
        if a > best_a + 0.05 && s + 1 < stops {
            best = [
                fs[o + 1].clamp(0.0, 1.0),
                fs[o + 2].clamp(0.0, 1.0),
                fs[o + 3].clamp(0.0, 1.0),
                a,
            ];
            best_a = a;
        }
    }
    if best[0] + best[1] + best[2] < 0.02 && best[3] < 0.02 {
        return None;
    }
    Some((best, [last[0], last[1], last[2], last[3].min(0.25)]))
}

/// Parse standard OGRE 3D / ParticleUniverse text `.particle` scripts (TL1 / mods / tests).
pub fn parse_particle_script(script: &str) -> Vec<ParticleEmitterDef> {
    let mut out = Vec::new();
    let mut cur: Option<ParticleEmitterDef> = None;
    let mut depth = 0i32;

    for raw_line in script.lines() {
        let line = match raw_line.find("//") {
            Some(i) => &raw_line[..i],
            None => raw_line,
        }
        .trim();
        if line.is_empty() {
            continue;
        }
        let opens = line.matches('{').count() as i32;
        let closes = line.matches('}').count() as i32;
        let clean = line.trim_matches(|c| c == '{' || c == '}').trim();
        let toks: Vec<&str> = clean.split_whitespace().collect();

        if depth == 0 && !toks.is_empty() {
            if let Some(rest) = clean.strip_prefix("particle_system ") {
                let name = rest.trim().trim_matches('"').to_string();
                cur = Some(ParticleEmitterDef {
                    name,
                    ..Default::default()
                });
            }
        } else if let Some(def) = cur.as_mut() {
            if let Some(&kw) = toks.first() {
                match kw.to_ascii_lowercase().as_str() {
                    "quota" if toks.len() >= 2 => {
                        if let Ok(q) = toks[1].parse::<u32>() {
                            def.quota = q.clamp(1, 4096);
                        }
                    }
                    "particle_width" if toks.len() >= 2 => {
                        if let Ok(v) = toks[1].parse::<f32>() {
                            def.width = v.clamp(0.01, 20.0);
                        }
                    }
                    "particle_height" if toks.len() >= 2 => {
                        if let Ok(v) = toks[1].parse::<f32>() {
                            def.height = v.clamp(0.01, 20.0);
                        }
                    }
                    "material" if toks.len() >= 2 => {
                        def.texture = Some(normalize_path(toks[1]));
                        let lc = toks[1].to_ascii_lowercase();
                        if lc.contains("smoke") || lc.contains("alpha") || lc.contains("dust") {
                            def.additive = false;
                        }
                    }
                    "emission_rate" if toks.len() >= 2 => {
                        if let Ok(v) = toks[1].parse::<f32>() {
                            def.rate = v.clamp(0.1, 120.0);
                        }
                    }
                    "time_to_live" if toks.len() >= 2 => {
                        if let Ok(v) = toks[1].parse::<f32>() {
                            def.ttl_min = v.clamp(0.05, 10.0);
                            def.ttl_max = def.ttl_min;
                        }
                    }
                    "time_to_live_min" if toks.len() >= 2 => {
                        if let Ok(v) = toks[1].parse::<f32>() {
                            def.ttl_min = v.clamp(0.05, 10.0);
                        }
                    }
                    "time_to_live_max" if toks.len() >= 2 => {
                        if let Ok(v) = toks[1].parse::<f32>() {
                            def.ttl_max = v.clamp(def.ttl_min, 12.0);
                        }
                    }
                    "velocity" if toks.len() >= 2 => {
                        if let Ok(v) = toks[1].parse::<f32>() {
                            def.velocity_min = v.clamp(0.0, 20.0);
                            def.velocity_max = def.velocity_min;
                        }
                    }
                    "velocity_min" if toks.len() >= 2 => {
                        if let Ok(v) = toks[1].parse::<f32>() {
                            def.velocity_min = v.clamp(0.0, 20.0);
                        }
                    }
                    "velocity_max" if toks.len() >= 2 => {
                        if let Ok(v) = toks[1].parse::<f32>() {
                            def.velocity_max = v.clamp(def.velocity_min, 24.0);
                        }
                    }
                    "angle" if toks.len() >= 2 => {
                        if let Ok(v) = toks[1].parse::<f32>() {
                            def.angle_deg = v.abs().clamp(0.0, 180.0);
                        }
                    }
                    "direction" if toks.len() >= 4 => {
                        if let (Ok(x), Ok(y), Ok(z)) = (
                            toks[1].parse::<f32>(),
                            toks[2].parse::<f32>(),
                            toks[3].parse::<f32>(),
                        ) {
                            let l = (x * x + y * y + z * z).sqrt();
                            if l > 1e-4 {
                                def.direction = [x / l, y / l, z / l];
                            }
                        }
                    }
                    "colour" | "colour_range_start" if toks.len() >= 4 => {
                        if let Some(c) = parse_rgba(&toks[1..]) {
                            def.color_start = c;
                        }
                    }
                    "colour_range_end" if toks.len() >= 4 => {
                        if let Some(c) = parse_rgba(&toks[1..]) {
                            def.color_end = c;
                        }
                    }
                    "force_vector" if toks.len() >= 4 => {
                        if let Ok(y) = toks[2].parse::<f32>() {
                            def.gravity = (-y).clamp(-15.0, 20.0);
                        }
                    }
                    "rate" if toks.len() >= 2 && depth >= 2 => {
                        if let Ok(r) = toks[1].parse::<f32>() {
                            def.scale_end = (def.scale_start + r * def.ttl_max).clamp(0.01, 6.0);
                        }
                    }
                    _ => {}
                }
            }
        }

        depth += opens - closes;
        if depth <= 0 {
            depth = 0;
            if let Some(done) = cur.take() {
                if opens > 0 || closes > 0 {
                    out.push(done);
                } else {
                    cur = Some(done);
                }
            }
        }
    }
    if let Some(done) = cur {
        out.push(done);
    }
    out
}

fn parse_rgba(toks: &[&str]) -> Option<[f32; 4]> {
    let r: f32 = toks[0].parse().ok()?;
    let g: f32 = toks[1].parse().ok()?;
    let b: f32 = toks[2].parse().ok()?;
    let a: f32 = toks.get(3).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    Some([
        r.clamp(0.0, 1.0),
        g.clamp(0.0, 1.0),
        b.clamp(0.0, 1.0),
        a.clamp(0.0, 1.0),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_text_ogre_particle_script() {
        let script = r#"
particle_system Torch/Flame
{
    quota 40
    material Examples/Flare
    particle_width 0.5
    particle_height 0.5
    emitter Point
    {
        emission_rate 22
        time_to_live_min 0.4
        time_to_live_max 0.9
        velocity 2.5
        angle 15
        direction 0 1 0
        colour_range_start 1 0.8 0.2 1
        colour_range_end 1 0.1 0 0
    }
    affector LinearForce
    {
        force_vector 0 -4.0 0
    }
}
"#;
        let defs = parse_particle_script(script);
        assert_eq!(defs.len(), 1);
        let d = &defs[0];
        assert_eq!(d.name, "Torch/Flame");
        assert_eq!(d.quota, 40);
        assert!((d.rate - 22.0).abs() < 1e-4);
        assert!((d.gravity - 4.0).abs() < 1e-4);
        assert!((d.color_start[1] - 0.8).abs() < 1e-4);
    }

    #[test]
    fn parses_binary_0x0b_particle_layout() {
        // Minimal 0x0B layout containing one 0x12 ParticleSystem + one 0x13 Emitter + 0x1F Color.
        fn utf16(s: &str) -> Vec<u8> {
            let mut v = Vec::new();
            v.extend_from_slice(&(s.len() as u16).to_le_bytes());
            for u in s.encode_utf16() {
                v.extend_from_slice(&u.to_le_bytes());
            }
            v
        }
        fn prop(id: u8, payload: &[u8]) -> Vec<u8> {
            let mut v = Vec::new();
            v.extend_from_slice(&((1 + payload.len()) as u16).to_le_bytes());
            v.push(id);
            v.extend_from_slice(payload);
            v
        }
        fn obj(ot: u8, name: &str, props: &[Vec<u8>], children: &[Vec<u8>]) -> Vec<u8> {
            let mut body = Vec::new();
            body.push(ot);
            body.extend_from_slice(&1i64.to_le_bytes());
            body.extend_from_slice(&utf16(name));
            body.push(props.len() as u8);
            for pr in props {
                body.extend_from_slice(pr);
            }
            body.extend_from_slice(&0u32.to_le_bytes()); // extra
            body.extend_from_slice(&(children.len() as u16).to_le_bytes());
            for ch in children {
                body.extend_from_slice(ch);
            }
            let total = (4 + body.len()) as u32;
            let mut out = total.to_le_bytes().to_vec();
            out.extend_from_slice(&body);
            out
        }
        let mut rate_pl = 2u16.to_le_bytes().to_vec();
        rate_pl.extend_from_slice(&0.0f32.to_le_bytes());
        rate_pl.extend_from_slice(&18.0f32.to_le_bytes());
        let mut col_pl = 10u16.to_le_bytes().to_vec();
        for f in [0.0f32, 0.2, 0.6, 1.0, 0.9, 1.0, 0.1, 0.2, 0.8, 0.0] {
            col_pl.extend_from_slice(&f.to_le_bytes());
        }
        let col = obj(0x1F, "Color", &[prop(0x61, &col_pl)], &[]);
        let em = obj(0x13, "Em", &[prop(0x72, &rate_pl)], &[col]);
        let ps = obj(
            0x12,
            "Portal",
            &[
                prop(0x62, &1.2f32.to_le_bytes()),
                prop(0x6E, &24u32.to_le_bytes()),
                prop(0x6F, &utf16("media/particles/glow.dds")),
                prop(0x70, &utf16("Additive")),
            ],
            &[em],
        );
        let mut file = vec![0x0B, 0x03];
        file.extend_from_slice(&0u32.to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&ps);

        let defs = parse_particle_auto(&file);
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].name, "Portal");
        assert_eq!(defs[0].quota, 24);
        assert!((defs[0].rate - 18.0).abs() < 1e-4);
        assert!(defs[0].additive);
        assert!((defs[0].color_start[2] - 1.0).abs() < 1e-4);
    }
}
