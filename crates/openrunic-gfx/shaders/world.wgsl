struct WorldFrame {
    view_proj: mat4x4<f32>,
    cam_pos: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    ambient_color: vec4<f32>,
    sky_color: vec4<f32>,
    ground_color: vec4<f32>,
    fog_color: vec4<f32>,
    // (fog_near, fog_far, num_lights, 0.0)
    fog_params: vec4<f32>,
    // world-space position relative to cam_pos (xyz) + radius (w)
    light_rel_rad: array<vec4<f32>, 8>,
    // rgb + intensity (w)
    light_col_int: array<vec4<f32>, 8>,
    // (player_world - cam_pos).xyz + cutout cylinder radius (w <= 0 disables)
    occlude_rel_rad: vec4<f32>,
};

struct WorldDraw {
    model: mat4x4<f32>,
    // (alpha_ref, unlit, rim_strength, fog_mode: 0=scene, 1=white/modulate, 2=black/additive)
    params: vec4<f32>,
    tint: vec4<f32>,
    // rgb + w (w > 0.5: multiply emissive by albedo for OgreMax self-illumination)
    emissive: vec4<f32>,
    // (u_off, v_off, occlude_dither_strength, is_identity_model)
    uv_scroll: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_frame: WorldFrame;
@group(0) @binding(1) var<uniform> u_draw: WorldDraw;

@group(1) @binding(0) var u_tex: texture_2d<f32>;
@group(1) @binding(1) var u_smp: sampler;

struct VertexIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
};

fn eval_lighting(n: vec3<f32>, rel: vec3<f32>, max_lights: i32, stylized: bool) -> vec3<f32> {
    let sun_dir = u_frame.sun_dir.xyz;
    let raw_ndl = max(dot(n, sun_dir), 0.0);
    // Subtle stylized Torchlight-inspired band lift for crisp painted silhouettes.
    let ndl = select(raw_ndl, mix(raw_ndl, smoothstep(0.08, 0.62, raw_ndl), 0.42), stylized);
    let back_fill = max(-dot(n, sun_dir), 0.0) * 0.16;
    let hemi = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
    let amb = mix(u_frame.ground_color.xyz, u_frame.sky_color.xyz, hemi) * u_frame.ambient_color.xyz;
    var light_sum = amb + u_frame.sun_color.xyz * (ndl + back_fill);

    let nlights = min(i32(u_frame.fog_params.z + 0.5), max_lights);
    if (nlights > 0) {
        for (var i: i32 = 0; i < 8; i = i + 1) {
            if (i >= nlights) {
                break;
            }
            let lr = u_frame.light_rel_rad[i];
            let lc = u_frame.light_col_int[i];
            let lvec = lr.xyz - rel;
            let rad = max(lr.w, 0.25);
            let d2 = dot(lvec, lvec);
            if (d2 < rad * rad) {
                let dist = sqrt(d2);
                let att_lin = 1.0 - dist / rad;
                let att = att_lin * att_lin;
                let ldir = lvec / max(dist, 0.001);
                let wrap_ndl = max(dot(n, ldir), 0.0) * 0.78 + 0.22;
                light_sum = light_sum + lc.rgb * (lc.w * att * wrap_ndl);
            }
        }
    }

    return light_sum / (vec3<f32>(1.0) + light_sum * 0.22);
}

// ---------------------------------------------------------------------------
// Desktop path: per-pixel hemi + sun + stylized rim + up to 8 point lights.
// ---------------------------------------------------------------------------
struct DesktopOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) rel_pos: vec3<f32>,
    @location(4) dist: f32,
};

@vertex
fn vs_desktop(inp: VertexIn) -> DesktopOut {
    let world_p = u_draw.model * vec4<f32>(inp.pos, 1.0);
    let rel = world_p.xyz - u_frame.cam_pos.xyz;
    let m3 = mat3x3<f32>(
        u_draw.model[0].xyz,
        u_draw.model[1].xyz,
        u_draw.model[2].xyz,
    );
    var out: DesktopOut;
    out.clip_pos = u_frame.view_proj * world_p;
    out.normal = m3 * inp.normal;
    out.uv = inp.uv + u_draw.uv_scroll.xy;
    out.color = inp.color * u_draw.tint;
    out.rel_pos = rel;
    out.dist = length(rel);
    return out;
}

fn bayer4x4(p: vec2<f32>) -> f32 {
    let x = u32(p.x) & 3u;
    let y = u32(p.y) & 3u;
    let m = ((x ^ y) & 1u) * 8u + (y & 1u) * 4u + ((x ^ y) & 2u) + ((y & 2u) >> 1u);
    return (f32(m) + 0.5) / 16.0;
}

fn should_dither_occluder(rel: vec3<f32>, clip_xy: vec2<f32>) -> bool {
    let strength = u_draw.uv_scroll.z;
    let rad = u_frame.occlude_rel_rad.w;
    if (strength <= 0.01 || rad <= 0.01) {
        return false;
    }
    let p = u_frame.occlude_rel_rad.xyz;
    let plen2 = max(dot(p, p), 1e-4);
    let t = dot(rel, p) / plen2;
    if (t <= 0.05 || t >= 0.94) {
        return false;
    }
    let diff = rel - p * t;
    let d = length(diff);
    let fade = (1.0 - smoothstep(rad * 0.40, rad, d)) * strength;
    return fade > 0.02 && bayer4x4(clip_xy) < fade;
}

fn apply_fog(lit: vec3<f32>, fog: f32) -> vec3<f32> {
    if (u_draw.params.w > 1.5) {
        return mix(lit, vec3<f32>(0.0), fog);
    }
    if (u_draw.params.w > 0.5) {
        return mix(lit, vec3<f32>(1.0), fog);
    }
    return mix(lit, u_frame.fog_color.xyz, fog);
}

fn shade_desktop(inp: DesktopOut, front_facing: bool, tex: vec4<f32>) -> vec4<f32> {
    let alpha = tex.a * inp.color.a;
    let albedo = tex.rgb * inp.color.rgb;
    let em = select(u_draw.emissive.rgb, albedo * u_draw.emissive.rgb, u_draw.emissive.w > 0.5);
    var lit: vec3<f32>;
    if (u_draw.params.y > 0.5) {
        lit = albedo + em;
    } else {
        let len_n = length(inp.normal);
        var n = select(vec3<f32>(0.0, 1.0, 0.0), inp.normal / max(len_n, 1e-6), len_n > 1e-6);
        if (!front_facing) {
            n = -n;
        }
        let view_dir = -inp.rel_pos / max(inp.dist, 0.001);
        let ndv = clamp(dot(n, view_dir), 0.0, 1.0);
        let rim = pow(1.0 - ndv, 2.6) * u_draw.params.z;
        let rim_col = mix(u_frame.sky_color.xyz, u_frame.sun_color.xyz, 0.55) * rim;
        lit = albedo * eval_lighting(n, inp.rel_pos, 8, true) + em + rim_col;
    }
    let fog = clamp(
        (inp.dist - u_frame.fog_params.x) / max(u_frame.fog_params.y - u_frame.fog_params.x, 1.0),
        0.0,
        1.0,
    );
    return vec4<f32>(apply_fog(lit, fog), alpha);
}

@fragment
fn fs_desktop_opaque(inp: DesktopOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let tex = textureSample(u_tex, u_smp, inp.uv);
    return shade_desktop(inp, front_facing, tex);
}

@fragment
fn fs_desktop_alpha(inp: DesktopOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    if (should_dither_occluder(inp.rel_pos, inp.clip_pos.xy)) {
        discard;
    }
    let tex = textureSample(u_tex, u_smp, inp.uv);
    let alpha = tex.a * inp.color.a;
    if (u_draw.params.x > 0.0 && alpha < u_draw.params.x) {
        discard;
    }
    return shade_desktop(inp, front_facing, tex);
}

// ---------------------------------------------------------------------------
// Handheld path (Mali-G31): per-vertex hemi + sun + 4 point lights + fog,
// zero `discard` in opaque fragment entry to preserve Early-Z.
// ---------------------------------------------------------------------------
struct HandheldOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) light: vec3<f32>,
    @location(2) emissive: vec3<f32>,
    @location(3) alpha: f32,
    @location(4) fog: f32,
    @location(5) rel_pos: vec3<f32>,
};

@vertex
fn vs_handheld(inp: VertexIn) -> HandheldOut {
    let is_id = u_draw.uv_scroll.w > 0.5;
    let world_p = select(u_draw.model * vec4<f32>(inp.pos, 1.0), vec4<f32>(inp.pos, 1.0), is_id);
    let rel = world_p.xyz - u_frame.cam_pos.xyz;
    let dist = length(rel);
    let col = inp.color * u_draw.tint;

    var light: vec3<f32>;
    if (u_draw.params.y > 0.5) {
        light = col.rgb;
    } else if (is_id) {
        light = col.rgb * eval_lighting(inp.normal, rel, 4, false);
    } else {
        let m3 = mat3x3<f32>(
            u_draw.model[0].xyz,
            u_draw.model[1].xyz,
            u_draw.model[2].xyz,
        );
        let rn = m3 * inp.normal;
        let len_n = length(rn);
        let n = select(vec3<f32>(0.0, 1.0, 0.0), rn / max(len_n, 1e-6), len_n > 1e-6);
        light = col.rgb * eval_lighting(n, rel, 4, false);
    }

    var out: HandheldOut;
    out.clip_pos = u_frame.view_proj * world_p;
    out.uv = inp.uv + u_draw.uv_scroll.xy;
    out.light = light;
    out.emissive = select(u_draw.emissive.rgb, col.rgb * u_draw.emissive.rgb, u_draw.emissive.w > 0.5);
    out.alpha = col.a;
    out.fog = clamp(
        (dist - u_frame.fog_params.x) / max(u_frame.fog_params.y - u_frame.fog_params.x, 1.0),
        0.0,
        1.0,
    );
    out.rel_pos = rel;
    return out;
}

@fragment
fn fs_handheld_opaque(inp: HandheldOut) -> @location(0) vec4<f32> {
    let tex = textureSample(u_tex, u_smp, inp.uv);
    let em = select(inp.emissive, tex.rgb * inp.emissive, u_draw.emissive.w > 0.5);
    let lit = tex.rgb * inp.light + em;
    return vec4<f32>(apply_fog(lit, inp.fog), tex.a * inp.alpha);
}

@fragment
fn fs_handheld_alpha(inp: HandheldOut) -> @location(0) vec4<f32> {
    if (should_dither_occluder(inp.rel_pos, inp.clip_pos.xy)) {
        discard;
    }
    let tex = textureSample(u_tex, u_smp, inp.uv);
    let alpha = tex.a * inp.alpha;
    if (u_draw.params.x > 0.0 && alpha < u_draw.params.x) {
        discard;
    }
    let em = select(inp.emissive, tex.rgb * inp.emissive, u_draw.emissive.w > 0.5);
    let lit = tex.rgb * inp.light + em;
    return vec4<f32>(apply_fog(lit, inp.fog), alpha);
}
