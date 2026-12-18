struct ShadowUniforms {
    view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> u_shadow: ShadowUniforms;

struct ShadowIn {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};

struct ShadowOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_main(inp: ShadowIn) -> ShadowOut {
    var out: ShadowOut;
    out.clip_pos = u_shadow.view_proj * vec4<f32>(inp.pos, 1.0);
    out.uv = inp.uv;
    out.color = inp.color;
    return out;
}

@fragment
fn fs_main(inp: ShadowOut) -> @location(0) vec4<f32> {
    let d = length(inp.uv * 2.0 - vec2<f32>(1.0, 1.0));
    let falloff = (1.0 - smoothstep(0.18, 1.0, d));
    return vec4<f32>(inp.color.rgb, inp.color.a * falloff * falloff);
}
