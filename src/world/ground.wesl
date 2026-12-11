// The ground: Bevy's standard PBR fragment, with the base colour multiplied
// by a detail texture for whatever surface is under each pixel.
//
// The surface comes from the splat map, which is the heightfield's own
// classification baked into one texel per grid point — so this shader never
// decides what the ground is, it only reads what `heightfield.rs` decided.
// The four grid points round a pixel are blended bilinearly, the same way the
// vertex colours either side of a border already were.
//
// A detail layer averages to 1, stored as half (0.5 = unchanged), so the
// colour of the island from a distance — the vertex colour — is unchanged,
// and with `strength` at 0 this is exactly the untextured terrain.

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::alpha_discard,
    mesh_view_bindings::view,
};

@if(PREPASS_PIPELINE)
import bevy_pbr::{
    prepass::io::{VertexOutput, FragmentOutput},
    deferred::functions::deferred_output,
};
@else
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

struct GroundSettings {
    world_min: f32,
    grid_spacing: f32,
    grid_cells: f32,
    tile_metres: f32,
    strength: f32,
    // Detail belongs in the foreground: full strength out to `fade_from`,
    // gone by `fade_to`, so the tiling never shows on a far hillside.
    fade_from: f32,
    fade_to: f32,
    _pad: f32,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> ground: GroundSettings;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var layers: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var layers_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var splat: texture_2d<f32>;

// Which layer the grid point `cell` is, off the splat map.
fn layer_at(cell: vec2<i32>) -> i32 {
    let last = i32(ground.grid_cells);
    let at = clamp(cell, vec2<i32>(0), vec2<i32>(last));
    return i32(round(textureLoad(splat, at, 0).r * 255.0));
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        pbr_input.material.base_color
    );

    let xz = in.world_position.xz;
    let grid = (xz - vec2<f32>(ground.world_min)) / ground.grid_spacing;
    let cell = vec2<i32>(floor(grid));
    let along = fract(grid);
    let uv = xz / ground.tile_metres;

    // Four samples, always: a sample inside a branch would lose its
    // derivatives and so its mip level.
    let a = textureSample(layers, layers_sampler, uv, layer_at(cell)).rgb;
    let b = textureSample(layers, layers_sampler, uv, layer_at(cell + vec2<i32>(1, 0))).rgb;
    let c = textureSample(layers, layers_sampler, uv, layer_at(cell + vec2<i32>(0, 1))).rgb;
    let d = textureSample(layers, layers_sampler, uv, layer_at(cell + vec2<i32>(1, 1))).rgb;
    let detail = mix(mix(a, b, along.x), mix(c, d, along.x), along.y) * 2.0;

    let distance = length(in.world_position.xyz - view.world_position);
    let near = 1.0 - smoothstep(ground.fade_from, max(ground.fade_to, ground.fade_from + 1.0), distance);
    let tint = mix(vec3<f32>(1.0), detail, ground.strength * near);
    pbr_input.material.base_color = vec4<f32>(
        pbr_input.material.base_color.rgb * tint,
        pbr_input.material.base_color.a
    );

@if(PREPASS_PIPELINE)
    let out = deferred_output(in, pbr_input);
@if(!PREPASS_PIPELINE)
    var out: FragmentOutput;
@if(!PREPASS_PIPELINE)
    out.color = apply_pbr_lighting(pbr_input);
@if(!PREPASS_PIPELINE)
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);

    return out;
}
