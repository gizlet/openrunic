//! OGRE 3D `.MATERIAL` script parser and `MaterialLibrary` with inheritance & texture alias
//! resolution.

use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlendMode {
    #[default]
    Opaque,
    AlphaBlend,
    Additive,
    Modulate,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AddressMode {
    #[default]
    Wrap,
    Clamp,
    Mirror,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FilterMode {
    None,
    #[default]
    Bilinear,
    Trilinear,
    Anisotropic,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CullHardware {
    #[default]
    Clockwise,
    Anticlockwise,
    None,
}

#[derive(Clone, Debug)]
pub struct MaterialPass {
    pub texture: Option<String>,
    pub texture_alias: Option<String>,
    pub address_u: AddressMode,
    pub address_v: AddressMode,
    pub filtering: FilterMode,
    pub blend: BlendMode,
    pub alpha_rejection: f32,
    pub cull: CullHardware,
    pub depth_write: bool,
    pub depth_check: bool,
    pub lighting: bool,
    pub ambient: [f32; 4],
    pub diffuse: [f32; 4],
    pub specular: [f32; 3],
    pub shininess: f32,
    pub emissive: [f32; 3],
    pub scroll_anim: [f32; 2],
    /// True when the material explicitly reads per-vertex diffuse/ambient/emissive color
    /// (`diffuse vertexcolour`, `track_vertex_colour_type`, etc.). In OGRE fixed-function
    /// lighting, vertex color is otherwise ignored even if the mesh contains a `VES_DIFFUSE`
    /// stream (which OgreMax frequently leaves as `[0, 0, 0, 0]`).
    pub vertex_colour: bool,
}

impl Default for MaterialPass {
    fn default() -> Self {
        Self {
            texture: None,
            texture_alias: None,
            address_u: AddressMode::Wrap,
            address_v: AddressMode::Wrap,
            filtering: FilterMode::Bilinear,
            blend: BlendMode::Opaque,
            alpha_rejection: 0.0,
            cull: CullHardware::Clockwise,
            depth_write: true,
            depth_check: true,
            lighting: true,
            ambient: [1.0; 4],
            diffuse: [1.0; 4],
            specular: [0.0; 3],
            shininess: 0.0,
            emissive: [0.0; 3],
            scroll_anim: [0.0; 2],
            vertex_colour: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct OgreMaterial {
    pub name: String,
    pub is_abstract: bool,
    pub parent: Option<String>,
    pub source_dir: Option<String>,
    pub aliases: HashMap<String, String>,
    pub pass: MaterialPass,
    pub has_explicit_pass: bool,
}

/// Collection of parsed OGRE `.MATERIAL` definitions with inheritance resolution.
#[derive(Clone, Debug, Default)]
pub struct MaterialLibrary {
    raw: HashMap<String, OgreMaterial>,
    pub imports: Vec<(String, String)>,
}

impl MaterialLibrary {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.raw.len()
    }

    pub fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }

    pub fn insert(&mut self, mat: OgreMaterial) {
        self.raw.insert(mat.name.to_ascii_lowercase(), mat);
    }

    /// Parse an OGRE `.material` script and merge all definitions into the library.
    pub fn parse_script(&mut self, script: &str) {
        self.parse_script_with_dir(script, None);
    }

    /// Parse an OGRE `.material` script, recording `source_dir` for relative texture lookups.
    pub fn parse_script_with_dir(&mut self, script: &str, source_dir: Option<&str>) {
        let mut lines = script
            .lines()
            .map(strip_comment)
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .peekable();

        while let Some(line) = lines.next() {
            if line.starts_with("import ") {
                if let Some((sym, from_file)) = parse_import(line) {
                    self.imports.push((sym, from_file));
                }
                continue;
            }
            let (is_abstract, rest) = if let Some(r) = line.strip_prefix("abstract ") {
                (true, r.trim())
            } else {
                (false, line)
            };
            if let Some(after) = rest.strip_prefix("material ") {
                let header = after.trim_end_matches('{').trim();
                let (name, parent) = match header.find(':') {
                    Some(c) => (
                        unquote(header[..c].trim()),
                        Some(unquote(header[c + 1..].trim())),
                    ),
                    None => (unquote(header), None),
                };
                let mut depth = i32::from(line.contains('{')) - i32::from(line.contains('}'));
                if depth <= 0 && lines.peek().is_some_and(|l| l.starts_with('{')) {
                    let open = lines.next().unwrap();
                    depth += open.matches('{').count() as i32 - open.matches('}').count() as i32;
                }
                let mut body = Vec::new();
                while depth > 0 {
                    let Some(bl) = lines.next() else { break };
                    depth += bl.matches('{').count() as i32 - bl.matches('}').count() as i32;
                    if depth >= 1 {
                        body.push(bl);
                    }
                }
                let mut mat = parse_material_body(name, is_abstract, parent, &body);
                mat.source_dir = source_dir.filter(|s| !s.is_empty()).map(str::to_string);
                self.insert(mat);
            } else if line.contains('{') || lines.peek().is_some_and(|l| l.starts_with('{')) {
                // Skip top-level vertex_program / fragment_program / etc.
                let mut depth = line.matches('{').count() as i32 - line.matches('}').count() as i32;
                if depth == 0 {
                    if let Some(open) = lines.next() {
                        depth +=
                            open.matches('{').count() as i32 - open.matches('}').count() as i32;
                    }
                }
                while depth > 0 {
                    let Some(bl) = lines.next() else { break };
                    depth += bl.matches('{').count() as i32 - bl.matches('}').count() as i32;
                }
            }
        }
    }

    /// Resolve a material by name (case-insensitive), merging inherited parent properties and
    /// `set_texture_alias` overrides (cycle-guarded to depth 16).
    pub fn resolve(
        &self,
        name: &str,
        submesh_aliases: Option<&HashMap<String, String>>,
    ) -> Option<OgreMaterial> {
        let mut chain = Vec::new();
        let mut cur_name = name.to_ascii_lowercase();
        for _ in 0..16 {
            let mat = self.raw.get(&cur_name)?;
            chain.push(mat);
            match &mat.parent {
                Some(p) => {
                    let pl = p.to_ascii_lowercase();
                    if pl == cur_name || !self.raw.contains_key(&pl) {
                        break;
                    }
                    cur_name = pl;
                }
                None => break,
            }
        }
        chain.reverse(); // base -> derived
        let mut resolved = chain[0].clone();
        for derived in &chain[1..] {
            resolved.name = derived.name.clone();
            resolved.is_abstract = derived.is_abstract;
            resolved.parent = derived.parent.clone();
            if derived.source_dir.is_some() {
                resolved.source_dir = derived.source_dir.clone();
            }
            for (k, v) in &derived.aliases {
                resolved.aliases.insert(k.clone(), v.clone());
            }
            if derived.has_explicit_pass {
                let mut p = resolved.pass.clone();
                let dp = &derived.pass;
                if dp.texture.is_some() {
                    p.texture = dp.texture.clone();
                }
                if dp.texture_alias.is_some() {
                    p.texture_alias = dp.texture_alias.clone();
                }
                p.address_u = dp.address_u;
                p.address_v = dp.address_v;
                p.filtering = dp.filtering;
                if dp.blend != BlendMode::Opaque {
                    p.blend = dp.blend;
                }
                if dp.alpha_rejection > 0.0 {
                    p.alpha_rejection = dp.alpha_rejection;
                }
                p.cull = dp.cull;
                p.depth_write = dp.depth_write;
                p.depth_check = dp.depth_check;
                p.lighting = dp.lighting;
                p.ambient = dp.ambient;
                p.diffuse = dp.diffuse;
                if dp.shininess > 0.0 {
                    p.specular = dp.specular;
                    p.shininess = dp.shininess;
                }
                p.emissive = dp.emissive;
                p.scroll_anim = dp.scroll_anim;
                if dp.vertex_colour {
                    p.vertex_colour = true;
                }
                resolved.pass = p;
                resolved.has_explicit_pass = true;
            }
        }
        if let Some(extra) = submesh_aliases {
            for (k, v) in extra {
                resolved
                    .aliases
                    .insert(k.to_ascii_lowercase(), v.to_string());
            }
        }
        // Apply texture alias substitution if present.
        if let Some(alias) = resolved.pass.texture_alias.as_deref() {
            if let Some(mapped) = resolved.aliases.get(&alias.to_ascii_lowercase()) {
                resolved.pass.texture = Some(mapped.clone());
            }
        }
        if resolved.pass.texture.is_none() {
            if let Some(first) = resolved
                .aliases
                .get("diffuse")
                .or_else(|| resolved.aliases.get("albedo"))
                .or_else(|| resolved.aliases.get("color"))
                .or_else(|| resolved.aliases.values().next())
            {
                resolved.pass.texture = Some(first.clone());
            }
        }
        Some(resolved)
    }
}

fn parse_material_body(
    name: String,
    is_abstract: bool,
    parent: Option<String>,
    body: &[&str],
) -> OgreMaterial {
    let mut mat = OgreMaterial {
        name,
        is_abstract,
        parent,
        ..Default::default()
    };

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Scope {
        Material,
        Technique,
        Pass,
        TexUnit,
        Skip,
    }
    let mut stack = vec![Scope::Material];
    let mut pending_scope: Option<Scope> = None;
    let mut took_first_pass = false;
    let mut took_first_tex = false;

    for &line in body {
        if line == "{" {
            let s = pending_scope.take().unwrap_or(Scope::Skip);
            stack.push(s);
            continue;
        }
        if line == "}" {
            if stack.len() > 1 {
                stack.pop();
            }
            continue;
        }
        let open_here = line.ends_with('{');
        let clean = line.trim_end_matches('{').trim();
        let cur = *stack.last().unwrap_or(&Scope::Material);
        let tokens: Vec<&str> = clean.split_whitespace().collect();
        if tokens.is_empty() {
            if open_here {
                stack.push(pending_scope.take().unwrap_or(Scope::Skip));
            }
            continue;
        }
        let kw = tokens[0].to_ascii_lowercase();

        match (cur, kw.as_str()) {
            (Scope::Material, "set_texture_alias") if tokens.len() >= 3 => {
                mat.aliases
                    .insert(unquote(tokens[1]).to_ascii_lowercase(), unquote(tokens[2]));
            }
            (Scope::Material, "technique") => {
                pending_scope = Some(Scope::Technique);
            }
            (Scope::Technique, "pass") => {
                if !took_first_pass {
                    took_first_pass = true;
                    mat.has_explicit_pass = true;
                    pending_scope = Some(Scope::Pass);
                } else {
                    pending_scope = Some(Scope::Skip);
                }
            }
            (Scope::Pass, "texture_unit") => {
                if !took_first_tex {
                    took_first_tex = true;
                    pending_scope = Some(Scope::TexUnit);
                    if tokens.len() >= 2 && mat.pass.texture_alias.is_none() {
                        mat.pass.texture_alias = Some(unquote(tokens[1]));
                    }
                } else {
                    pending_scope = Some(Scope::Skip);
                }
            }
            (
                Scope::Pass,
                "vertex_program_ref" | "fragment_program_ref" | "shadow_caster_vertex_program_ref",
            ) => {
                pending_scope = Some(Scope::Skip);
            }
            (Scope::Pass, "scene_blend") if tokens.len() >= 2 => {
                mat.pass.blend = match tokens[1].to_ascii_lowercase().as_str() {
                    "alpha_blend" => BlendMode::AlphaBlend,
                    "add" => BlendMode::Additive,
                    "modulate" => BlendMode::Modulate,
                    "dst_color"
                        if tokens
                            .get(2)
                            .is_some_and(|t| t.eq_ignore_ascii_case("zero")) =>
                    {
                        BlendMode::Modulate
                    }
                    "zero"
                        if tokens
                            .get(2)
                            .is_some_and(|t| t.eq_ignore_ascii_case("src_color")) =>
                    {
                        BlendMode::Modulate
                    }
                    "src_alpha" if tokens.get(2).is_some_and(|t| t.eq_ignore_ascii_case("one")) => {
                        BlendMode::Additive
                    }
                    "src_alpha" => BlendMode::AlphaBlend,
                    "one" if tokens.get(2).is_some_and(|t| t.eq_ignore_ascii_case("one")) => {
                        BlendMode::Additive
                    }
                    _ => BlendMode::Opaque,
                };
            }
            (Scope::Pass, "alpha_rejection") if tokens.len() >= 3 => {
                if let Ok(v) = tokens[2].parse::<f32>() {
                    mat.pass.alpha_rejection = if v > 1.0 { v / 255.0 } else { v };
                }
            }
            (Scope::Pass, "cull_hardware") if tokens.len() >= 2 => {
                mat.pass.cull = match tokens[1].to_ascii_lowercase().as_str() {
                    "none" => CullHardware::None,
                    "anticlockwise" => CullHardware::Anticlockwise,
                    _ => CullHardware::Clockwise,
                };
            }
            (Scope::Pass, "depth_write") if tokens.len() >= 2 => {
                mat.pass.depth_write = !tokens[1].eq_ignore_ascii_case("off");
            }
            (Scope::Pass, "depth_check") if tokens.len() >= 2 => {
                mat.pass.depth_check = !tokens[1].eq_ignore_ascii_case("off");
            }
            (Scope::Pass, "lighting") if tokens.len() >= 2 => {
                mat.pass.lighting = !tokens[1].eq_ignore_ascii_case("off");
            }
            (Scope::Pass, "ambient") => {
                if tokens.get(1).is_some_and(|t| is_vertex_colour_tok(t)) {
                    mat.pass.vertex_colour = true;
                    mat.pass.ambient = [1.0; 4];
                } else if let Some(c) = parse_color4(&tokens[1..]) {
                    mat.pass.ambient = c;
                }
            }
            (Scope::Pass, "diffuse") => {
                if tokens.get(1).is_some_and(|t| is_vertex_colour_tok(t)) {
                    mat.pass.vertex_colour = true;
                    mat.pass.diffuse = [1.0; 4];
                } else if let Some(c) = parse_color4(&tokens[1..]) {
                    mat.pass.diffuse = c;
                }
            }
            (Scope::Pass, "specular") if tokens.len() >= 4 => {
                // OGRE syntax: `specular <r> <g> <b> [a] <shininess>`
                if let (Ok(r), Ok(g), Ok(b)) = (
                    tokens[1].parse::<f32>(),
                    tokens[2].parse::<f32>(),
                    tokens[3].parse::<f32>(),
                ) {
                    let shininess = if tokens.len() >= 6 {
                        tokens[5].parse::<f32>().unwrap_or(16.0)
                    } else if tokens.len() >= 5 {
                        tokens[4].parse::<f32>().unwrap_or(16.0)
                    } else {
                        16.0
                    };
                    if r.max(g).max(b) > 0.01 && shininess > 0.5 {
                        mat.pass.specular =
                            [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)];
                        mat.pass.shininess = shininess.clamp(2.0, 128.0);
                    }
                }
            }
            (Scope::Pass, "emissive") => {
                if tokens.get(1).is_some_and(|t| is_vertex_colour_tok(t)) {
                    mat.pass.vertex_colour = true;
                } else if let Some(c) = parse_color4(&tokens[1..]) {
                    mat.pass.emissive = [c[0], c[1], c[2]];
                }
            }
            (Scope::Pass, "track_vertex_colour_type" | "track_vertex_color_type") => {
                mat.pass.vertex_colour =
                    tokens[1..].iter().any(|t| !t.eq_ignore_ascii_case("none"));
            }
            (Scope::TexUnit, "texture") if tokens.len() >= 2 => {
                mat.pass.texture = Some(unquote(tokens[1]));
            }
            (Scope::TexUnit, "texture_alias") if tokens.len() >= 2 => {
                mat.pass.texture_alias = Some(unquote(tokens[1]));
            }
            (Scope::TexUnit, "tex_address_mode") if tokens.len() >= 2 => {
                let u = parse_addr(tokens[1]);
                let v = tokens.get(2).map(|t| parse_addr(t)).unwrap_or(u);
                mat.pass.address_u = u;
                mat.pass.address_v = v;
            }
            (Scope::TexUnit, "filtering") if tokens.len() >= 2 => {
                mat.pass.filtering = match tokens[1].to_ascii_lowercase().as_str() {
                    "none" | "point" => FilterMode::None,
                    "trilinear" => FilterMode::Trilinear,
                    "anisotropic" => FilterMode::Anisotropic,
                    _ => FilterMode::Bilinear,
                };
            }
            (Scope::TexUnit, "scroll_anim") if tokens.len() >= 3 => {
                let u = tokens[1].parse().unwrap_or(0.0);
                let v = tokens[2].parse().unwrap_or(0.0);
                mat.pass.scroll_anim = [u, v];
            }
            (Scope::TexUnit, "wave_xform") if tokens.len() >= 6 => {
                // e.g. `wave_xform scroll_x sine 1.0 0.07 0.0 -0.1` -> gentle UV drift on water.
                let kind = tokens[1].to_ascii_lowercase();
                let freq: f32 = tokens[4].parse().unwrap_or(0.0);
                let amp: f32 = tokens.get(6).and_then(|t| t.parse().ok()).unwrap_or(0.08);
                let rate = (freq * amp.signum() * amp.abs().clamp(0.03, 0.4)).clamp(-0.35, 0.35);
                if kind == "scroll_x" {
                    mat.pass.scroll_anim[0] = rate;
                } else if kind == "scroll_y" {
                    mat.pass.scroll_anim[1] = rate;
                }
            }
            _ => {}
        }

        if open_here {
            stack.push(pending_scope.take().unwrap_or(Scope::Skip));
        }
    }

    mat
}

fn parse_addr(s: &str) -> AddressMode {
    match s.to_ascii_lowercase().as_str() {
        "clamp" | "border" => AddressMode::Clamp,
        "mirror" => AddressMode::Mirror,
        _ => AddressMode::Wrap,
    }
}

fn is_vertex_colour_tok(t: &str) -> bool {
    t.eq_ignore_ascii_case("vertexcolour") || t.eq_ignore_ascii_case("vertexcolor")
}

fn parse_color4(tokens: &[&str]) -> Option<[f32; 4]> {
    if tokens.len() < 3 {
        return None;
    }
    let r = tokens[0].parse().ok()?;
    let g = tokens[1].parse().ok()?;
    let b = tokens[2].parse().ok()?;
    let a = tokens.get(3).and_then(|t| t.parse().ok()).unwrap_or(1.0);
    Some([r, g, b, a])
}

fn parse_import(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix("import ")?;
    let idx = rest.find(" from ")?;
    let sym = unquote(rest[..idx].trim());
    let file = unquote(rest[idx + 6..].trim());
    Some((sym, file))
}

fn strip_comment(line: &str) -> &str {
    match line.find("//") {
        Some(i) => &line[..i],
        None => line,
    }
}

fn unquote(s: &str) -> String {
    s.trim().trim_matches('"').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_inheritance_and_texture_alias() {
        let script = r#"
import * from "Master.material"

abstract material BaseUnit
{
    technique
    {
        pass
        {
            alpha_rejection greater_equal 128
            cull_hardware none
            diffuse 0.9 0.8 0.7 1.0
            specular 0.45 0.40 0.35 1.0 32.0
            vertex_program_ref Ogre/SkinVS
            {
                param_named_auto wvp worldviewproj_matrix
            }
            texture_unit Diffuse
            {
                texture_alias DiffuseMap
                tex_address_mode clamp
                scroll_anim 0.5 -0.25
            }
        }
    }
}

material HeroWarrior : BaseUnit
{
    set_texture_alias DiffuseMap hero_warrior.dds
}
"#;
        let mut lib = MaterialLibrary::new();
        lib.parse_script(script);
        assert_eq!(lib.imports.len(), 1);
        let hero = lib.resolve("herowarrior", None).unwrap();
        assert_eq!(hero.pass.texture.as_deref(), Some("hero_warrior.dds"));
        assert!((hero.pass.alpha_rejection - 128.0 / 255.0).abs() < 1e-4);
        assert_eq!(hero.pass.cull, CullHardware::None);
        assert_eq!(hero.pass.address_u, AddressMode::Clamp);
        assert_eq!(hero.pass.scroll_anim, [0.5, -0.25]);
        assert!(!hero.pass.vertex_colour);
        assert!((hero.pass.specular[0] - 0.45).abs() < 1e-4);
        assert!((hero.pass.shininess - 32.0).abs() < 1e-4);

        lib.parse_script(
            r#"
material TerrainBlend
{
    technique
    {
        pass
        {
            diffuse vertexcolour
        }
    }
}
material TrackExplicit
{
    technique
    {
        pass
        {
            track_vertex_colour_type diffuse
        }
    }
}
material TrackNone
{
    technique
    {
        pass
        {
            diffuse 0.588 0.588 0.588
            track_vertex_colour_type none
        }
    }
}
"#,
        );
        assert!(
            lib.resolve("terrainblend", None)
                .unwrap()
                .pass
                .vertex_colour
        );
        assert!(
            lib.resolve("trackexplicit", None)
                .unwrap()
                .pass
                .vertex_colour
        );
        assert!(!lib.resolve("tracknone", None).unwrap().pass.vertex_colour);
    }
}
