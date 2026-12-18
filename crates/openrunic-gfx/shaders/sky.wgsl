struct SkyUniforms {
    sky_top: vec4<f32>,
    sky_horizon: vec4<f32>,
    fog_color: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_sky: SkyUniforms;

struct SkyOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> SkyOut {
    let pos = vec2<f32>(
        select(-1.0, 3.0, vid == 1u),
        select(-1.0, 3.0, vid == 2u),
    );
    var out: SkyOut;
    out.clip_pos = vec4<f32>(pos, 0.9999, 1.0);
    out.uv = pos * 0.5 + vec2<f32>(0.5, 0.5);
    return out;
}

@fragment
fn fs_main(inp: SkyOut) -> @location(0) vec4<f32> {
    let y = clamp(inp.uv.y, 0.0, 1.0);
    let mid = mix(u_sky.fog_color.rgb, u_sky.sky_horizon.rgb, smoothstep(0.0, 0.42, y));
    let col = mix(mid, u_sky.sky_top.rgb, smoothstep(0.35, 1.0, y));
    let edge = length((inp.uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(1.1, 1.0));
    let vig = 1.0 - smoothstep(0.45, 0.98, edge) * 0.35;
    return vec4<f32>(col * vig, 1.0);
}
