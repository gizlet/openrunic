struct ShadowFrame {
    light_vp: mat4x4<f32>,
};

struct WorldDraw {
    model: mat4x4<f32>,
    // (alpha_ref, unlit, rim_strength, fog_mode)
    params: vec4<f32>,
    tint: vec4<f32>,
    emissive: vec4<f32>,
    // (u_off, v_off, occlude_dither_strength, is_identity_model)
    uv_scroll: vec4<f32>,
    specular: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_frame: ShadowFrame;
@group(0) @binding(1) var<uniform> u_draw: WorldDraw;

@group(1) @binding(0) var u_tex: texture_2d<f32>;
@group(1) @binding(1) var u_smp: sampler;

struct ShadowIn {
    @location(0) pos: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct ShadowOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) depth: f32,
};

@vertex
fn vs_shadow(inp: ShadowIn) -> ShadowOut {
    let is_id = u_draw.uv_scroll.w > 0.5;
    let world_p = select(u_draw.model * vec4<f32>(inp.pos, 1.0), vec4<f32>(inp.pos, 1.0), is_id);
    let clip = u_frame.light_vp * world_p;
    var out: ShadowOut;
    out.clip_pos = clip;
    out.uv = inp.uv + u_draw.uv_scroll.xy;
    out.depth = clip.z / max(clip.w, 1e-6);
    return out;
}

fn pack_depth16(d: f32) -> vec4<f32> {
    let v = clamp(d, 0.0, 0.99998) * 255.0;
    let hi = floor(v);
    let lo = v - hi;
    return vec4<f32>(hi * (1.0 / 255.0), lo, 0.0, 1.0);
}

@fragment
fn fs_shadow_opaque(inp: ShadowOut) -> @location(0) vec4<f32> {
    return pack_depth16(inp.depth);
}

@fragment
fn fs_shadow_alpha(inp: ShadowOut) -> @location(0) vec4<f32> {
    let tex = textureSample(u_tex, u_smp, inp.uv);
    if (u_draw.params.x > 0.0 && tex.a * u_draw.tint.a < u_draw.params.x) {
        discard;
    }
    return pack_depth16(inp.depth);
}
