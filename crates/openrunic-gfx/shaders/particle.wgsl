struct ParticleUniforms {
    view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> u_part: ParticleUniforms;
@group(1) @binding(0) var u_tex: texture_2d<f32>;
@group(1) @binding(1) var u_smp: sampler;

struct ParticleIn {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};

struct ParticleOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_main(inp: ParticleIn) -> ParticleOut {
    var out: ParticleOut;
    out.clip_pos = u_part.view_proj * vec4<f32>(inp.pos, 1.0);
    out.uv = inp.uv;
    out.color = inp.color;
    return out;
}

@fragment
fn fs_main(inp: ParticleOut) -> @location(0) vec4<f32> {
    let tex = textureSample(u_tex, u_smp, inp.uv);
    return tex * inp.color;
}
