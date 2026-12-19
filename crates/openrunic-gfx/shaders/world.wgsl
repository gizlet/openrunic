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
    // Directional sun shadow map matrix (world -> shadow clip, z in [0, 1])
    light_vp: mat4x4<f32>,
    // (inv_shadow_res, base_bias, shadow_strength, origin_top_left)
    shadow_params: vec4<f32>,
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
    // (spec_r, spec_g, spec_b, shininess)
    specular: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_frame: WorldFrame;
@group(0) @binding(1) var<uniform> u_draw: WorldDraw;

@group(1) @binding(0) var u_tex: texture_2d<f32>;
@group(1) @binding(1) var u_smp: sampler;
@group(1) @binding(2) var u_shadow_tex: texture_2d<f32>;
@group(1) @binding(3) var u_shadow_smp: sampler;

struct VertexIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
};

// Fast handheld point lights (up to 2 nearest lights, zero `sqrt` / `div` via smooth
// quartic falloff `(1 - d^2/r^2)^2`). When `use_normal` is false (foliage/alpha cards),
// avoids `inverseSqrt` entirely using an isotropic wrap factor.
fn eval_point_lights_handheld(n: vec3<f32>, rel: vec3<f32>, use_normal: bool) -> vec3<f32> {
    let nlights = min(i32(u_frame.fog_params.z + 0.5), 2);
    if (nlights <= 0) {
        return vec3<f32>(0.0);
    }
    var pt_sum = vec3<f32>(0.0);
    {
        let lr = u_frame.light_rel_rad[0];
        let lvec = lr.xyz - rel;
        let rad = max(lr.w, 0.25);
        let r2 = rad * rad;
        let d2 = dot(lvec, lvec);
        if (d2 < r2) {
            let t = 1.0 - d2 / r2;
            let att = t * t;
            var wrap_ndl = 0.68;
            if (use_normal) {
                let ldir = lvec * inverseSqrt(max(d2, 1e-4));
                wrap_ndl = max(dot(n, ldir), 0.0) * 0.78 + 0.22;
            }
            let lc = u_frame.light_col_int[0];
            pt_sum = pt_sum + lc.rgb * (lc.w * att * wrap_ndl);
        }
    }
    if (nlights > 1) {
        let lr = u_frame.light_rel_rad[1];
        let lvec = lr.xyz - rel;
        let rad = max(lr.w, 0.25);
        let r2 = rad * rad;
        let d2 = dot(lvec, lvec);
        if (d2 < r2) {
            let t = 1.0 - d2 / r2;
            let att = t * t;
            var wrap_ndl = 0.68;
            if (use_normal) {
                let ldir = lvec * inverseSqrt(max(d2, 1e-4));
                wrap_ndl = max(dot(n, ldir), 0.0) * 0.78 + 0.22;
            }
            let lc = u_frame.light_col_int[1];
            pt_sum = pt_sum + lc.rgb * (lc.w * att * wrap_ndl);
        }
    }
    return pt_sum;
}

fn eval_point_lights(n: vec3<f32>, rel: vec3<f32>, max_lights: i32) -> vec3<f32> {
    var pt_sum = vec3<f32>(0.0);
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
                pt_sum = pt_sum + lc.rgb * (lc.w * att * wrap_ndl);
            }
        }
    }
    return pt_sum;
}

fn unpack_depth16(c: vec4<f32>) -> f32 {
    return c.r + c.g * (1.0 / 255.0);
}

fn shadow_uv_from_ndc(ndc: vec2<f32>) -> vec2<f32> {
    let v = select(ndc.y * 0.5 + 0.5, 0.5 - ndc.y * 0.5, u_frame.shadow_params.w > 0.5);
    return vec2<f32>(ndc.x * 0.5 + 0.5, v);
}

fn sample_shadow_5tap(light_clip: vec3<f32>, raw_ndl: f32) -> f32 {
    let strength = u_frame.shadow_params.z;
    if (strength <= 0.001) {
        return 1.0;
    }
    let edge = max(abs(light_clip.x), abs(light_clip.y));
    if (edge >= 0.99 || light_clip.z <= 0.0 || light_clip.z >= 0.995) {
        return 1.0;
    }
    let uv = shadow_uv_from_ndc(light_clip.xy);
    let texel = u_frame.shadow_params.x;
    let bias = u_frame.shadow_params.y * (1.0 + (1.0 - raw_ndl) * 1.6);
    let cur = light_clip.z - bias;
    let o = texel * 1.1;
    var lit = 0.0;
    lit = lit + select(0.0, 1.0, cur <= unpack_depth16(textureSample(u_shadow_tex, u_shadow_smp, uv)));
    lit = lit + select(0.0, 1.0, cur <= unpack_depth16(textureSample(u_shadow_tex, u_shadow_smp, uv + vec2<f32>(-o, -o))));
    lit = lit + select(0.0, 1.0, cur <= unpack_depth16(textureSample(u_shadow_tex, u_shadow_smp, uv + vec2<f32>(o, -o))));
    lit = lit + select(0.0, 1.0, cur <= unpack_depth16(textureSample(u_shadow_tex, u_shadow_smp, uv + vec2<f32>(-o, o))));
    lit = lit + select(0.0, 1.0, cur <= unpack_depth16(textureSample(u_shadow_tex, u_shadow_smp, uv + vec2<f32>(o, o))));
    let vis = lit * 0.2;
    let fade = 1.0 - smoothstep(0.82, 0.98, edge);
    return mix(1.0, mix(1.0 - strength, 1.0, vis), fade);
}

fn eval_specular(n: vec3<f32>, view_dir: vec3<f32>, sun_dir: vec3<f32>, raw_ndl: f32) -> vec3<f32> {
    let shin = u_draw.specular.w;
    if (shin <= 0.5 || raw_ndl <= 0.001) {
        return vec3<f32>(0.0);
    }
    let half_v = normalize(sun_dir + view_dir);
    let ndh = max(dot(n, half_v), 0.0);
    let spec = pow(ndh, shin) * smoothstep(0.0, 0.18, raw_ndl);
    return u_draw.specular.rgb * u_frame.sun_color.xyz * spec;
}

fn tone_grade(col: vec3<f32>) -> vec3<f32> {
    // Smooth highlight shoulder (s / (1 + s^4)^0.25) + subtle painterly saturation lift:
    // preserves midtone luminance while compressing bright specular/torch flares softly.
    let s = max(col, vec3<f32>(0.0)) * 1.08;
    let s2 = s * s;
    let mapped = s * inverseSqrt(sqrt(vec3<f32>(1.0) + s2 * s2));
    let lum = dot(mapped, vec3<f32>(0.299, 0.587, 0.114));
    return clamp(mix(vec3<f32>(lum), mapped, 1.08), vec3<f32>(0.0), vec3<f32>(1.0));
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
    return mix(tone_grade(lit), u_frame.fog_color.xyz, fog);
}

// ---------------------------------------------------------------------------
// Desktop path: per-pixel hemi + sun + 5-tap PCF shadow + specular + rim + 8 point lights.
// ---------------------------------------------------------------------------
struct DesktopOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) rel_pos: vec3<f32>,
    @location(4) dist: f32,
    @location(5) light_clip: vec3<f32>,
};

@vertex
fn vs_desktop(inp: VertexIn) -> DesktopOut {
    let is_id = u_draw.uv_scroll.w > 0.5;
    let world_p = select(u_draw.model * vec4<f32>(inp.pos, 1.0), vec4<f32>(inp.pos, 1.0), is_id);
    let rel = world_p.xyz - u_frame.cam_pos.xyz;
    let m3 = mat3x3<f32>(
        u_draw.model[0].xyz,
        u_draw.model[1].xyz,
        u_draw.model[2].xyz,
    );
    let lclip = u_frame.light_vp * world_p;
    var out: DesktopOut;
    out.clip_pos = u_frame.view_proj * world_p;
    out.normal = select(m3 * inp.normal, inp.normal, is_id);
    out.uv = inp.uv + u_draw.uv_scroll.xy;
    out.color = inp.color * u_draw.tint;
    out.rel_pos = rel;
    out.dist = length(rel);
    out.light_clip = lclip.xyz / max(lclip.w, 1e-6);
    return out;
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
        let sun_dir = u_frame.sun_dir.xyz;
        let raw_ndl = max(dot(n, sun_dir), 0.0);
        let ndl = mix(raw_ndl, smoothstep(0.06, 0.62, raw_ndl), 0.38);
        let back_fill = max(-dot(n, sun_dir), 0.0) * 0.16;
        let hemi = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
        let amb = mix(u_frame.ground_color.xyz, u_frame.sky_color.xyz, hemi) * u_frame.ambient_color.xyz;
        let sh = sample_shadow_5tap(inp.light_clip, raw_ndl);
        let pt_light = eval_point_lights(n, inp.rel_pos, 8);
        let light_sum = amb + u_frame.sun_color.xyz * (ndl * sh + back_fill) + pt_light;
        let light_bal = light_sum / (vec3<f32>(1.0) + light_sum * 0.22);

        let view_dir = -inp.rel_pos / max(inp.dist, 0.001);
        let ndv = clamp(dot(n, view_dir), 0.0, 1.0);
        let rim = pow(1.0 - ndv, 2.5) * u_draw.params.z;
        let rim_col = mix(u_frame.sky_color.xyz, u_frame.sun_color.xyz, 0.55) * rim * (0.45 + 0.55 * sh);
        let spec_col = eval_specular(n, view_dir, sun_dir, raw_ndl) * sh;
        lit = albedo * light_bal + spec_col + em + rim_col;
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
    let tex = textureSampleBias(u_tex, u_smp, inp.uv, -0.55);
    return shade_desktop(inp, front_facing, tex);
}

@fragment
fn fs_desktop_alpha(inp: DesktopOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    if (should_dither_occluder(inp.rel_pos, inp.clip_pos.xy)) {
        discard;
    }
    let tex = textureSampleBias(u_tex, u_smp, inp.uv, -0.55);
    let alpha = tex.a * inp.color.a;
    if (u_draw.params.x > 0.0 && alpha < u_draw.params.x) {
        discard;
    }
    return shade_desktop(inp, front_facing, tex);
}

fn tone_grade_handheld(col: vec3<f32>) -> vec3<f32> {
    // Zero-SFU highlight soft-shoulder (pure FMA for Mali-G31 FP16) + painterly saturation.
    let s = max(col, vec3<f32>(0.0)) * 1.08;
    let over = max(s - vec3<f32>(0.76), vec3<f32>(0.0));
    let mapped = s - over * 0.36;
    let lum = dot(mapped, vec3<f32>(0.299, 0.587, 0.114));
    return clamp(mix(vec3<f32>(lum), mapped, 1.08), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn apply_fog_handheld(lit: vec3<f32>, fog: f32) -> vec3<f32> {
    if (u_draw.params.w > 1.5) {
        return mix(lit, vec3<f32>(0.0), fog);
    }
    if (u_draw.params.w > 0.5) {
        return mix(lit, vec3<f32>(1.0), fog);
    }
    return mix(tone_grade_handheld(lit), u_frame.fog_color.xyz, fog);
}

// ---------------------------------------------------------------------------
// Handheld path (Mali-G31 MC1): vertex-evaluated Torchlight stylized lighting
// (hemi + wrap sun + 4 point lights + Blinn-Phong specular + hero rim) split
// into shadowed/lit terms + 1-tap per-pixel directional shadow test + zero-SFU
// FP16 tone grading. Separate opaque output drops `rel_pos` for minimal varyings.
// ---------------------------------------------------------------------------
struct HandheldOpaqueOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv_fog_a: vec4<f32>,
    @location(1) lit_shadow: vec3<f32>,
    @location(2) lit_delta: vec3<f32>,
    @location(3) add_shadow: vec3<f32>,
    @location(4) shadow_uvz_spec: vec4<f32>,
};

struct HandheldAlphaOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv_fog_a: vec4<f32>,
    @location(1) lit_color: vec3<f32>,
    @location(2) add_color: vec3<f32>,
    @location(3) rel_pos: vec3<f32>,
};

@vertex
fn vs_handheld_opaque(inp: VertexIn) -> HandheldOpaqueOut {
    let is_id = u_draw.uv_scroll.w > 0.5;
    let world_p = select(u_draw.model * vec4<f32>(inp.pos, 1.0), vec4<f32>(inp.pos, 1.0), is_id);
    let rel = world_p.xyz - u_frame.cam_pos.xyz;
    let dist = length(rel);
    let col = inp.color * u_draw.tint;
    let em_mod = u_draw.emissive.w > 0.5;

    var lit_shadow: vec3<f32>;
    var lit_delta: vec3<f32>;
    var add_shadow: vec3<f32>;
    var shadow_uvz_spec: vec4<f32>;

    if (u_draw.params.y > 0.5) {
        lit_shadow = col.rgb + select(vec3<f32>(0.0), col.rgb * u_draw.emissive.rgb, em_mod);
        lit_delta = vec3<f32>(0.0);
        add_shadow = select(u_draw.emissive.rgb, vec3<f32>(0.0), em_mod);
        shadow_uvz_spec = vec4<f32>(0.0, 0.0, -1.0, 0.0);
    } else {
        var n: vec3<f32>;
        if (is_id) {
            n = inp.normal;
        } else {
            let m3 = mat3x3<f32>(
                u_draw.model[0].xyz,
                u_draw.model[1].xyz,
                u_draw.model[2].xyz,
            );
            let rn = m3 * inp.normal;
            let len_n = length(rn);
            n = select(vec3<f32>(0.0, 1.0, 0.0), rn / max(len_n, 1e-6), len_n > 1e-6);
        }
        let sun_dir = u_frame.sun_dir.xyz;
        let raw_ndl = max(dot(n, sun_dir), 0.0);
        let ndl = mix(raw_ndl, smoothstep(0.06, 0.62, raw_ndl), 0.38);
        let back_fill = max(-dot(n, sun_dir), 0.0) * 0.16;
        let hemi = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
        let amb = mix(u_frame.ground_color.xyz, u_frame.sky_color.xyz, hemi) * u_frame.ambient_color.xyz;
        let pt_light = eval_point_lights_handheld(n, rel, true);

        let sh_min = 1.0 - u_frame.shadow_params.z;
        let sum_sh = amb + u_frame.sun_color.xyz * (ndl * sh_min + back_fill) + pt_light;
        let sum_hi = amb + u_frame.sun_color.xyz * (ndl + back_fill) + pt_light;
        let bal_sh = sum_sh / (vec3<f32>(1.0) + sum_sh * 0.22);
        let bal_hi = sum_hi / (vec3<f32>(1.0) + sum_hi * 0.22);

        lit_shadow = col.rgb * (bal_sh + select(vec3<f32>(0.0), u_draw.emissive.rgb, em_mod));
        lit_delta = col.rgb * (bal_hi - bal_sh);

        var rim_col = vec3<f32>(0.0);
        var spec_intensity = 0.0;
        if (u_draw.params.z > 0.001 || u_draw.specular.w > 0.5) {
            let view_dir = -rel / max(dist, 0.001);
            if (u_draw.params.z > 0.001) {
                let ndv = clamp(dot(n, view_dir), 0.0, 1.0);
                let rim = pow(1.0 - ndv, 2.5) * u_draw.params.z;
                rim_col = mix(u_frame.sky_color.xyz, u_frame.sun_color.xyz, 0.55) * rim;
                spec_intensity = spec_intensity + rim * 0.45 * u_frame.shadow_params.z;
            }
            if (u_draw.specular.w > 0.5 && raw_ndl > 0.001) {
                let half_v = normalize(sun_dir + view_dir);
                let ndh = max(dot(n, half_v), 0.0);
                let spec_s = pow(ndh, u_draw.specular.w) * smoothstep(0.0, 0.18, raw_ndl);
                let spec_l = dot(u_draw.specular.rgb, vec3<f32>(0.333, 0.334, 0.333));
                spec_intensity = spec_intensity + spec_s * spec_l;
            }
        }
        let rim_sh = rim_col * (0.45 + 0.55 * sh_min);
        add_shadow = rim_sh + select(u_draw.emissive.rgb, vec3<f32>(0.0), em_mod);

        let lclip = u_frame.light_vp * world_p;
        let lc = lclip.xyz / max(lclip.w, 1e-6);
        let suv = shadow_uv_from_ndc(lc.xy);
        let bias = u_frame.shadow_params.y * (1.0 + (1.0 - raw_ndl) * 1.6);
        shadow_uvz_spec = vec4<f32>(suv.x, suv.y, lc.z - bias, spec_intensity);
    }

    let uv = inp.uv + u_draw.uv_scroll.xy;
    let fog = clamp(
        (dist - u_frame.fog_params.x) / max(u_frame.fog_params.y - u_frame.fog_params.x, 1.0),
        0.0,
        1.0,
    );

    var out: HandheldOpaqueOut;
    out.clip_pos = u_frame.view_proj * world_p;
    out.uv_fog_a = vec4<f32>(uv.x, uv.y, fog, col.a);
    out.lit_shadow = lit_shadow;
    out.lit_delta = lit_delta;
    out.add_shadow = add_shadow;
    out.shadow_uvz_spec = shadow_uvz_spec;
    return out;
}

@vertex
fn vs_handheld_alpha(inp: VertexIn) -> HandheldAlphaOut {
    let is_id = u_draw.uv_scroll.w > 0.5;
    let world_p = select(u_draw.model * vec4<f32>(inp.pos, 1.0), vec4<f32>(inp.pos, 1.0), is_id);
    let rel = world_p.xyz - u_frame.cam_pos.xyz;
    let dist = length(rel);
    let col = inp.color * u_draw.tint;
    let em_mod = u_draw.emissive.w > 0.5;

    var lit_color: vec3<f32>;
    var add_color: vec3<f32>;

    if (u_draw.params.y > 0.5) {
        lit_color = col.rgb + select(vec3<f32>(0.0), col.rgb * u_draw.emissive.rgb, em_mod);
        add_color = select(u_draw.emissive.rgb, vec3<f32>(0.0), em_mod);
    } else {
        var n: vec3<f32>;
        if (is_id) {
            n = inp.normal;
        } else {
            let m3 = mat3x3<f32>(
                u_draw.model[0].xyz,
                u_draw.model[1].xyz,
                u_draw.model[2].xyz,
            );
            let rn = m3 * inp.normal;
            let len_n = length(rn);
            n = select(vec3<f32>(0.0, 1.0, 0.0), rn / max(len_n, 1e-6), len_n > 1e-6);
        }
        let sun_dir = u_frame.sun_dir.xyz;
        let raw_ndl = max(dot(n, sun_dir), 0.0);
        let ndl = mix(raw_ndl, smoothstep(0.06, 0.62, raw_ndl), 0.38);
        let back_fill = max(-dot(n, sun_dir), 0.0) * 0.16;
        let hemi = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
        let amb = mix(u_frame.ground_color.xyz, u_frame.sky_color.xyz, hemi) * u_frame.ambient_color.xyz;
        let pt_light = eval_point_lights_handheld(n, rel, false);

        let sum_hi = amb + u_frame.sun_color.xyz * (ndl + back_fill) + pt_light;
        let bal_hi = sum_hi / (vec3<f32>(1.0) + sum_hi * 0.22);
        lit_color = col.rgb * (bal_hi + select(vec3<f32>(0.0), u_draw.emissive.rgb, em_mod));

        var rim_spec = vec3<f32>(0.0);
        if (u_draw.params.z > 0.001 || u_draw.specular.w > 0.5) {
            let view_dir = -rel / max(dist, 0.001);
            if (u_draw.params.z > 0.001) {
                let ndv = clamp(dot(n, view_dir), 0.0, 1.0);
                let rim = pow(1.0 - ndv, 2.5) * u_draw.params.z;
                rim_spec = rim_spec + mix(u_frame.sky_color.xyz, u_frame.sun_color.xyz, 0.55) * rim;
            }
            rim_spec = rim_spec + eval_specular(n, view_dir, sun_dir, raw_ndl);
        }
        add_color = rim_spec + select(u_draw.emissive.rgb, vec3<f32>(0.0), em_mod);
    }

    let uv = inp.uv + u_draw.uv_scroll.xy;
    let fog = clamp(
        (dist - u_frame.fog_params.x) / max(u_frame.fog_params.y - u_frame.fog_params.x, 1.0),
        0.0,
        1.0,
    );

    var out: HandheldAlphaOut;
    out.clip_pos = u_frame.view_proj * world_p;
    out.uv_fog_a = vec4<f32>(uv.x, uv.y, fog, col.a);
    out.lit_color = lit_color;
    out.add_color = add_color;
    out.rel_pos = rel;
    return out;
}

@fragment
fn fs_handheld_opaque(inp: HandheldOpaqueOut) -> @location(0) vec4<f32> {
    let tex = textureSampleBias(u_tex, u_smp, inp.uv_fog_a.xy, -0.55);
    var vis = 1.0;
    if (u_frame.shadow_params.z > 0.001 && inp.shadow_uvz_spec.z > 0.0 && inp.shadow_uvz_spec.z < 0.99) {
        let suv = inp.shadow_uvz_spec.xy;
        if (suv.x > 0.01 && suv.x < 0.99 && suv.y > 0.01 && suv.y < 0.99) {
            let d = unpack_depth16(textureSample(u_shadow_tex, u_shadow_smp, suv));
            vis = select(0.0, 1.0, inp.shadow_uvz_spec.z <= d);
        }
    }
    let lit = tex.rgb * (inp.lit_shadow + inp.lit_delta * vis)
        + inp.add_shadow
        + u_frame.sun_color.xyz * (inp.shadow_uvz_spec.w * vis);
    return vec4<f32>(apply_fog_handheld(lit, inp.uv_fog_a.z), tex.a * inp.uv_fog_a.w);
}

@fragment
fn fs_handheld_alpha(inp: HandheldAlphaOut) -> @location(0) vec4<f32> {
    if (should_dither_occluder(inp.rel_pos, inp.clip_pos.xy)) {
        discard;
    }
    let tex = textureSampleBias(u_tex, u_smp, inp.uv_fog_a.xy, -0.55);
    let alpha = tex.a * inp.uv_fog_a.w;
    if (u_draw.params.x > 0.0 && alpha < u_draw.params.x) {
        discard;
    }
    let lit = tex.rgb * inp.lit_color + inp.add_color;
    return vec4<f32>(apply_fog_handheld(lit, inp.uv_fog_a.z), alpha);
}
