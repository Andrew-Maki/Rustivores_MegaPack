//! The ground's texture: a detail layer per kind of ground, splat-mapped by
//! the heightfield's own classification.
//!
//! M1's visual debt, picked up 2026-12-11. Andrew chose **procedural**
//! textures, generated here at startup like the creature skins and all the
//! audio: nothing downloaded, nothing to licence-check or credit.
//!
//! Three rules hold it together:
//!
//! - **The heightfield decides what the ground is.** The splat map is
//!   `Heightfield::surface_at_grid` baked into one texel per grid point
//!   (`splat_map`). The shader only reads it, so a texture can never
//!   disagree with the footstep sound, the scent rule or the foliage.
//! - **A layer changes texture, not colour.** Each averages to exactly 1 in
//!   every channel (`normalise_mean`, tested), multiplying the vertex colour
//!   that already carries each surface's albedo and the broad patches. So the
//!   island from the air, the minimap and the dust puffs keep the colours they
//!   were tuned to, and `strength` 0 is the untextured terrain exactly.
//! - **Detail belongs in the foreground.** The layer fades out with distance
//!   (`fade_from` to `fade_to`), and the mip chain takes it to its mean on the
//!   way, so tiling never shows on a far hillside.

use bevy::asset::{RenderAssetUsages, embedded_asset};
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::pbr::{ExtendedMaterial, MaterialExtension, MaterialPlugin};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat, TextureViewDescriptor,
    TextureViewDimension,
};
use bevy::shader::ShaderRef;
use serde::{Deserialize, Serialize};

use crate::util::{hash3, smoothstep, unit};

use super::heightfield::{
    GRID_CELLS, GRID_SPACING, Heightfield, Surface, TerrainParams, WORLD_MIN,
};

/// The terrain's material: standard PBR, plus the ground layers.
pub type GroundMaterial = ExtendedMaterial<StandardMaterial, GroundExtension>;

/// Texels along a layer's edge.
const LAYER_SIZE: u32 = 256;

/// The surfaces, in layer order. A layer per surface, so the splat map holds
/// a surface's index here and the shader picks the layer by it. New surfaces
/// go on the end, so the existing layers keep their indices.
pub const LAYERS: [Surface; 12] = [
    Surface::Seabed,
    Surface::Sand,
    Surface::Grass,
    Surface::Forest,
    Surface::Rock,
    Surface::Alpine,
    Surface::Basalt,
    Surface::Lava,
    Surface::Tundra,
    Surface::Redrock,
    Surface::Hardpan,
    Surface::Wash,
];

pub fn layer_of(surface: Surface) -> u8 {
    LAYERS
        .iter()
        .position(|&it| it == surface)
        .expect("every surface has a layer") as u8
}

/// The tunables. Live: the material is updated when they change.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GroundParams {
    /// 0 is the flat vertex colour the island had before; 1 is the full
    /// detail layer.
    pub strength: f32,
    /// Metres one repeat of a layer covers.
    pub tile_metres: f32,
    /// Full detail out to here...
    pub fade_from: f32,
    /// ...and none past here.
    pub fade_to: f32,
}

impl Default for GroundParams {
    fn default() -> Self {
        Self {
            strength: 1.0,
            tile_metres: 6.0,
            fade_from: 60.0,
            fade_to: 260.0,
        }
    }
}

/// What the shader reads: `ground.wesl`'s `GroundSettings`.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct GroundSettings {
    world_min: f32,
    grid_spacing: f32,
    grid_cells: f32,
    tile_metres: f32,
    strength: f32,
    fade_from: f32,
    fade_to: f32,
    _pad: f32,
}

impl GroundSettings {
    fn from(params: &GroundParams) -> Self {
        Self {
            world_min: WORLD_MIN,
            grid_spacing: GRID_SPACING,
            grid_cells: GRID_CELLS as f32,
            tile_metres: params.tile_metres.max(0.5),
            strength: params.strength.clamp(0.0, 1.0),
            fade_from: params.fade_from.max(0.0),
            fade_to: params.fade_to.max(0.0),
            _pad: 0.0,
        }
    }
}

#[derive(Asset, AsBindGroup, TypePath, Clone, Debug)]
pub struct GroundExtension {
    #[uniform(100)]
    pub settings: GroundSettings,
    #[texture(101, dimension = "2d_array")]
    #[sampler(102)]
    pub layers: Handle<Image>,
    #[texture(103)]
    pub splat: Handle<Image>,
}

impl MaterialExtension for GroundExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://rustivores/world/ground.wesl".into()
    }
}

/// The detail layers, built once at startup: they do not depend on the island.
#[derive(Resource)]
pub struct GroundLayers(pub Handle<Image>);

pub struct GroundPlugin;

impl Plugin for GroundPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "ground.wesl");
        app.add_plugins(MaterialPlugin::<GroundMaterial>::default())
            .init_resource::<GroundParams>()
            .add_systems(Update, retune.run_if(resource_changed::<GroundParams>));
        let started = std::time::Instant::now();
        let layers = ground_layers();
        let handle = app.world_mut().resource_mut::<Assets<Image>>().add(layers);
        app.insert_resource(GroundLayers(handle));
        info!(
            "Ground: {} detail layers of {LAYER_SIZE}² generated in {:.1?}",
            LAYERS.len(),
            started.elapsed()
        );
    }
}

/// The material for one island: the layers, this island's splat map, and the
/// current settings.
pub fn material(
    images: &mut Assets<Image>,
    layers: &GroundLayers,
    params: &GroundParams,
    field: &Heightfield,
    terrain: &TerrainParams,
) -> GroundMaterial {
    ExtendedMaterial {
        base: StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.92,
            reflectance: 0.06,
            ..default()
        },
        extension: GroundExtension {
            settings: GroundSettings::from(params),
            layers: layers.0.clone(),
            splat: images.add(splat_map(field, terrain)),
        },
    }
}

/// Sliders move the ground.
fn retune(params: Res<GroundParams>, mut materials: ResMut<Assets<GroundMaterial>>) {
    for (_, material) in materials.iter_mut() {
        material.extension.settings = GroundSettings::from(&params);
    }
}

/// The heightfield's surface at every grid point, as a layer index, one byte
/// a texel.
pub fn splat_map(field: &Heightfield, terrain: &TerrainParams) -> Image {
    let side = GRID_CELLS + 1;
    let mut data = Vec::with_capacity(side * side);
    for j in 0..side {
        for i in 0..side {
            data.push(layer_of(field.surface_at_grid(i, j, terrain)));
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: side as u32,
            height: side as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::R8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::nearest();
    image
}

// --- The layers ---

/// Tileable value noise: `(u, v)` in 0..1 repeats, over a lattice `period`
/// cells across. Wrapping the lattice is what makes a layer tile with no seam.
fn tile_noise(u: f32, v: f32, period: u32, salt: u32) -> f32 {
    let (x, y) = (u * period as f32, v * period as f32);
    let (x0, y0) = (x.floor(), y.floor());
    let (tx, ty) = (x - x0, y - y0);
    let (sx, sy) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let corner = |dx: u32, dy: u32| {
        let cx = (x0 as u32 + dx) % period;
        let cy = (y0 as u32 + dy) % period;
        unit(hash3(cx, cy, salt))
    };
    let top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * sx;
    let bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * sx;
    top + (bottom - top) * sy
}

/// Several octaves of [`tile_noise`], each twice as fine and half as strong,
/// in about 0..1.
fn fbm(u: f32, v: f32, period: u32, octaves: u32, salt: u32) -> f32 {
    let (mut sum, mut weight, mut total) = (0.0, 1.0, 0.0);
    for octave in 0..octaves {
        sum += tile_noise(u, v, period << octave, salt.wrapping_add(octave)) * weight;
        total += weight;
        weight *= 0.5;
    }
    sum / total
}

/// Tileable cells: the distance to the nearest and second-nearest of one
/// jittered point per lattice cell, in cells. Pebbles, leaves, cracks.
fn cells(u: f32, v: f32, period: u32, salt: u32) -> (f32, f32, u32) {
    let (x, y) = (u * period as f32, v * period as f32);
    let (cx, cy) = (x.floor() as i32, y.floor() as i32);
    let (mut first, mut second, mut id) = (f32::MAX, f32::MAX, 0);
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (nx, ny) = (cx + dx, cy + dy);
            let wrap = |n: i32| n.rem_euclid(period as i32) as u32;
            let (wx, wy) = (wrap(nx), wrap(ny));
            let point = Vec2::new(
                nx as f32 + unit(hash3(wx, wy, salt)),
                ny as f32 + unit(hash3(wx, wy, salt ^ 0x5bd1)),
            );
            let d = point.distance(Vec2::new(x, y));
            if d < first {
                second = first;
                first = d;
                id = hash3(wx, wy, salt ^ 0x1d);
            } else if d < second {
                second = d;
            }
        }
    }
    (first, second, id)
}

/// One texel of a surface's layer, as linear RGB multipliers about 1. The
/// mean is taken out afterwards, so these only have to look right.
fn texel(surface: Surface, u: f32, v: f32) -> [f32; 3] {
    let grey = |k: f32| [k, k, k];
    match surface {
        // Fine grain over long, soft wind ripples.
        Surface::Sand => {
            let grain = tile_noise(u, v, 128, 11) - 0.5;
            let warp = fbm(u, v, 4, 2, 12) * 3.0;
            let ripple = ((v * 24.0 + warp) * std::f32::consts::TAU).sin();
            grey(1.0 + grain * 0.22 + ripple * 0.07)
        }
        // Wet mud and scattered pebbles.
        Surface::Seabed => {
            let mud = fbm(u, v, 8, 4, 21) - 0.5;
            let (near, _, _) = cells(u, v, 24, 22);
            let pebble = (1.0 - near / 0.28).clamp(0.0, 1.0);
            let k = 1.0 + mud * 0.35 + pebble * 0.35;
            [k * (1.0 + pebble * 0.06), k, k * (1.0 - pebble * 0.05)]
        }
        // Blades: noise stretched along one axis, clumps lighter and
        // yellower, the gaps between them darker.
        Surface::Grass => {
            let blades = tile_noise(u, v * 0.125, 160, 31) - 0.5;
            let fine = tile_noise(u, v, 96, 33) - 0.5;
            let clump = fbm(u, v, 6, 3, 32) - 0.5;
            let k = 1.0 + blades * 0.45 + fine * 0.2 + clump * 0.35;
            [k * (1.0 + clump * 0.25), k, k * (1.0 - clump * 0.2)]
        }
        // Leaf litter: two overlapping scales of small leaves, soft-edged,
        // each a slightly different brown or green. The first pass was one
        // scale of 30 cm cells with dark gaps, and read as crazy paving.
        Surface::Forest => {
            let (near, next, id) = cells(u, v, 52, 41);
            let (near_b, next_b, id_b) = cells(u, v, 34, 44);
            let edge = ((next - near) / 0.3).clamp(0.0, 1.0);
            let edge_b = ((next_b - near_b) / 0.3).clamp(0.0, 1.0);
            let leaf = unit(hash3(id, 0, 42)) - 0.5;
            let leaf_b = unit(hash3(id_b, 0, 45)) - 0.5;
            let hue = (leaf + leaf_b) * 0.5;
            let k = 0.8 + (edge + edge_b) * 0.12 + (fbm(u, v, 8, 3, 43) - 0.5) * 0.5;
            [
                k * (1.0 + hue * 0.3),
                k * (1.0 - hue * 0.1),
                k * (1.0 - hue * 0.2),
            ]
        }
        // Weathered stone: broad mottling, fine grit and thin dark cracks.
        // The cracks are drawn through a warped grid, and faintly: straight
        // cell edges at full strength read as hexagonal paving across a whole
        // rock face, which is what the first pass looked like.
        Surface::Rock => {
            let broad = fbm(u, v, 4, 5, 51) - 0.5;
            let grit = tile_noise(u, v, 128, 52) - 0.5;
            let wu = u + (fbm(u, v, 4, 3, 54) - 0.5) * 0.12;
            let wv = v + (fbm(u, v, 4, 3, 55) - 0.5) * 0.12;
            let (near, next, _) = cells(wu.rem_euclid(1.0), wv.rem_euclid(1.0), 5, 53);
            let crack = 1.0 - ((next - near) / 0.035).clamp(0.0, 1.0);
            grey(1.0 + broad * 0.55 + grit * 0.18 - crack * 0.18)
        }
        // Snow: soft, almost flat, the odd stone showing through.
        Surface::Alpine => {
            let drift = fbm(u, v, 4, 3, 61) - 0.5;
            let grain = tile_noise(u, v, 96, 63) - 0.5;
            let stone = (fbm(u, v, 16, 2, 62) - 0.78).max(0.0) * 4.0;
            let k = 1.0 + drift * 0.3 + grain * 0.1 - stone * 0.6;
            [k, k, k * (1.0 + drift * 0.04)]
        }
        // Basalt: dark and pitted, with paler glassy flecks.
        Surface::Basalt => {
            let (near, _, _) = cells(u, v, 40, 71);
            let pit = (1.0 - near / 0.22).clamp(0.0, 1.0);
            let fleck = (tile_noise(u, v, 128, 72) - 0.86).max(0.0) * 6.0;
            grey(1.0 + (fbm(u, v, 6, 4, 73) - 0.5) * 0.5 - pit * 0.45 + fleck)
        }
        // Lava crust: plates and glowing-dark seams between them.
        Surface::Lava => {
            let (near, next, _) = cells(u, v, 8, 81);
            let seam = 1.0 - ((next - near) / 0.1).clamp(0.0, 1.0);
            let k = 1.0 + (fbm(u, v, 8, 3, 82) - 0.5) * 0.4 - seam * 0.4;
            [k * (1.0 + seam * 0.6), k, k * (1.0 - seam * 0.2)]
        }
        // Tundra: flattened dead grass, cushions of darker moss, gravel
        // showing through in patches, and frost lying white in the hollows.
        // The frost is the brightest part by far, so the layer reads as
        // cold ground rather than as a paler lawn.
        Surface::Tundra => {
            let blades = tile_noise(u, v * 0.125, 160, 91) - 0.5;
            let fine = tile_noise(u, v, 96, 92) - 0.5;
            let k = 1.0 + blades * 0.35 + fine * 0.15;
            let mut rgb = [k * 1.05, k, k * 0.88];

            // Moss: soft cells, only some of them, darker and greener.
            let (near, _, id) = cells(u, v, 12, 93);
            let moss =
                (1.0 - near / 0.5).clamp(0.0, 1.0) * smoothstep(0.55, 0.75, unit(hash3(id, 0, 94)));
            let moss_tint = [0.70, 0.80, 0.66];

            // Gravel: small stones, grey, where a broad mask lets them show.
            let (stone, _, stone_id) = cells(u, v, 48, 95);
            let gravel =
                smoothstep(0.5, 0.65, fbm(u, v, 4, 3, 96)) * (1.0 - stone / 0.32).clamp(0.0, 1.0);
            let stone_grey = 0.75 + unit(hash3(stone_id, 0, 97)) * 0.5;

            // Frost: small patches with a fine sparkle at their edges. Kept
            // small and soft — at a 6 m tile, metre-wide white blotches
            // repeated visibly across a hillside like a check pattern.
            let frost = (smoothstep(0.5, 0.64, fbm(u, v, 8, 3, 98)) * 0.8)
                .max(smoothstep(0.82, 0.9, tile_noise(u, v, 64, 99)) * 0.5);
            let frost_white = [1.5, 1.54, 1.62];

            for c in 0..3 {
                rgb[c] *= 1.0 + (moss_tint[c] - 1.0) * moss;
                rgb[c] += (stone_grey - rgb[c]) * gravel;
                rgb[c] += (frost_white[c] - rgb[c]) * frost;
            }
            rgb
        }
        // Sandstone: broad mottling, grit, and the soft curved lines of its
        // bedding, a shade darker and redder in the seams.
        Surface::Redrock => {
            let broad = fbm(u, v, 4, 5, 101) - 0.5;
            let grit = tile_noise(u, v, 128, 102) - 0.5;
            let bend = (fbm(u, v, 4, 3, 104) - 0.5) * 2.0;
            let bedding = ((v * 9.0 + bend) * std::f32::consts::TAU).sin();
            let k = 1.0 + broad * 0.45 + grit * 0.16 + bedding * 0.07;
            [k * (1.0 + bedding * 0.03), k, k * (1.0 - bedding * 0.04)]
        }
        // Baked clay crazed into plates by its cracks, with grit on it and
        // the odd pebble.
        Surface::Hardpan => {
            let wu = u + (fbm(u, v, 4, 3, 111) - 0.5) * 0.08;
            let wv = v + (fbm(u, v, 4, 3, 112) - 0.5) * 0.08;
            let (near, next, id) = cells(wu.rem_euclid(1.0), wv.rem_euclid(1.0), 14, 113);
            let crack = 1.0 - ((next - near) / 0.045).clamp(0.0, 1.0);
            let plate = unit(hash3(id, 0, 114)) - 0.5;
            let grit = tile_noise(u, v, 128, 115) - 0.5;
            let (stone, _, _) = cells(u, v, 40, 116);
            let pebble =
                (1.0 - stone / 0.18).clamp(0.0, 1.0) * smoothstep(0.55, 0.7, fbm(u, v, 4, 3, 117));
            grey(1.0 + plate * 0.12 + grit * 0.18 - crack * 0.32 + pebble * 0.25)
        }
        // A dry bed: sand rippled by the last water, and cobbles strewn
        // where the current dropped them.
        Surface::Wash => {
            let grain = tile_noise(u, v, 128, 121) - 0.5;
            let warp = fbm(u, v, 4, 2, 122) * 3.0;
            let ripple = ((u * 20.0 + warp) * std::f32::consts::TAU).sin();
            let (near, _, id) = cells(u, v, 22, 123);
            let cobble =
                (1.0 - near / 0.3).clamp(0.0, 1.0) * smoothstep(0.45, 0.6, fbm(u, v, 4, 3, 124));
            let shade = 0.8 + unit(hash3(id, 0, 125)) * 0.5;
            let k = 1.0 + grain * 0.2 + ripple * 0.06;
            let k = k + (shade - k) * cobble;
            grey(k)
        }
    }
}

/// One layer, `LAYER_SIZE` square.
fn layer(surface: Surface) -> Vec<[f32; 3]> {
    let mut texels = Vec::with_capacity((LAYER_SIZE * LAYER_SIZE) as usize);
    for y in 0..LAYER_SIZE {
        for x in 0..LAYER_SIZE {
            let (u, v) = (
                (x as f32 + 0.5) / LAYER_SIZE as f32,
                (y as f32 + 0.5) / LAYER_SIZE as f32,
            );
            texels.push(texel(surface, u, v));
        }
    }
    normalise_mean(&mut texels);
    texels
}

/// Scale each channel so its mean is exactly 1, then keep it inside what the
/// texture can hold (0 to 2), and once more, since the clamp can move it.
fn normalise_mean(texels: &mut [[f32; 3]]) {
    for _ in 0..2 {
        for channel in 0..3 {
            let mean = texels.iter().map(|t| t[channel]).sum::<f32>() / texels.len().max(1) as f32;
            for texel in texels.iter_mut() {
                texel[channel] = (texel[channel] / mean.max(1e-3)).clamp(0.0, 2.0);
            }
        }
    }
}

/// Every layer, each with its mip chain, as one array texture. Mips by hand
/// for the same reason as the creature skin: a tiling detail without them
/// shimmers into moiré a few metres off.
pub fn ground_layers() -> Image {
    let mut data: Vec<u8> = Vec::new();
    let mut levels = 0;
    for surface in LAYERS {
        let mut level = layer(surface);
        let mut size = LAYER_SIZE;
        levels = 0;
        loop {
            for texel in &level {
                // Stored halved — 0.5 is "unchanged" — so 0 to 2 fits a byte.
                data.extend(texel.map(|v| (v * 0.5 * 255.0).round().clamp(0.0, 255.0) as u8));
                data.push(255);
            }
            levels += 1;
            if size == 1 {
                break;
            }
            let half = size / 2;
            let mut next = Vec::with_capacity((half * half) as usize);
            for y in 0..half {
                for x in 0..half {
                    let at = |dx: u32, dy: u32| level[((y * 2 + dy) * size + x * 2 + dx) as usize];
                    let mut sum = [0.0; 3];
                    for texel in [at(0, 0), at(1, 0), at(0, 1), at(1, 1)] {
                        for k in 0..3 {
                            sum[k] += texel[k] * 0.25;
                        }
                    }
                    next.push(sum);
                }
            }
            level = next;
            size = half;
        }
    }

    let mut image = Image::new_uninit(
        Extent3d {
            width: LAYER_SIZE,
            height: LAYER_SIZE,
            depth_or_array_layers: LAYERS.len() as u32,
        },
        TextureDimension::D2,
        // Linear: multipliers, not colours — the creature skin's lesson.
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = levels;
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    let mut sampler = ImageSamplerDescriptor::linear();
    sampler.set_address_mode(ImageAddressMode::Repeat);
    // The ground is seen at a grazing angle more than anything else in the
    // game; without this it blurs a few metres out.
    sampler.anisotropy_clamp = 8;
    image.sampler = ImageSampler::Descriptor(sampler);
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A layer changes the ground's texture and never its colour: every
    /// channel of every layer averages to 1, so the island seen from a
    /// distance — and the minimap, and the dust a miss kicks up, both tuned
    /// against the albedo — look as they did.
    #[test]
    fn a_layer_adds_texture_not_colour() {
        for surface in LAYERS {
            let texels = layer(surface);
            for channel in 0..3 {
                let mean = texels.iter().map(|t| t[channel]).sum::<f32>() / texels.len() as f32;
                assert!(
                    (mean - 1.0).abs() < 0.02,
                    "{surface:?} channel {channel}: {mean}"
                );
            }
            // And there is texture to see: not a flat layer.
            let spread =
                texels.iter().map(|t| (t[1] - 1.0).abs()).sum::<f32>() / texels.len() as f32;
            assert!(spread > 0.03, "{surface:?} is nearly flat: {spread}");
        }
    }

    /// A layer tiles: its left edge continues its right edge and its top its
    /// bottom, no harder a step than anywhere inside it.
    #[test]
    fn a_layer_tiles_without_a_seam() {
        let side = LAYER_SIZE as usize;
        for surface in LAYERS {
            let texels = layer(surface);
            let at = |x: usize, y: usize| texels[y * side + x][1];
            let inside = (0..side)
                .flat_map(|y| (0..side - 1).map(move |x| (x, y)))
                .map(|(x, y)| (at(x + 1, y) - at(x, y)).abs())
                .sum::<f32>()
                / (side * (side - 1)) as f32;
            let seam = (0..side)
                .map(|y| (at(0, y) - at(side - 1, y)).abs())
                .sum::<f32>()
                / side as f32;
            assert!(
                seam < inside * 2.5 + 0.01,
                "{surface:?}: seam {seam} against {inside}"
            );
            let seam = (0..side)
                .map(|x| (at(x, 0) - at(x, side - 1)).abs())
                .sum::<f32>()
                / side as f32;
            assert!(
                seam < inside * 2.5 + 0.01,
                "{surface:?}: seam {seam} against {inside}"
            );
        }
    }

    /// The splat map is the heightfield's classification and nothing else:
    /// at the drop zone and out at sea it says what the heightfield says.
    #[test]
    fn the_splat_map_is_the_heightfields_word() {
        let terrain = TerrainParams::default();
        let field = Heightfield::generate(&terrain);
        let image = splat_map(&field, &terrain);
        let data = image.data.as_ref().expect("a splat map has data");
        let side = GRID_CELLS + 1;
        for (i, j) in [(3, 3), (side / 2, side / 2), (side - 4, 10)] {
            assert_eq!(
                data[j * side + i],
                layer_of(field.surface_at_grid(i, j, &terrain)),
                "at {i},{j}"
            );
        }
        assert_eq!(data.len(), side * side);
        for surface in LAYERS {
            assert_eq!(LAYERS[layer_of(surface) as usize], surface);
        }
    }

    /// The glacier's ground is textured as tundra, rock and snow: its splat
    /// map uses the Tundra layer, and none of the tropical island's.
    #[test]
    fn the_glacier_splat_map_is_tundra_rock_and_snow() {
        let terrain = TerrainParams {
            biome: super::super::heightfield::Biome::Glacier,
            ..TerrainParams::default()
        };
        let field = Heightfield::generate(&terrain);
        let image = splat_map(&field, &terrain);
        let data = image.data.as_ref().expect("a splat map has data");
        let used = |surface: Surface| data.contains(&layer_of(surface));
        for surface in [Surface::Tundra, Surface::Rock, Surface::Alpine] {
            assert!(used(surface), "no {surface:?} on the glacier");
        }
        for surface in [
            Surface::Sand,
            Surface::Grass,
            Surface::Forest,
            Surface::Lava,
        ] {
            assert!(!used(surface), "{surface:?} on the glacier");
        }
    }

    /// The array is what the shader expects: every layer, every mip.
    #[test]
    fn the_layers_are_one_array_with_mips() {
        let image = ground_layers();
        let levels = image.texture_descriptor.mip_level_count;
        assert_eq!(levels, LAYER_SIZE.ilog2() + 1);
        let per_layer: u32 = (0..levels)
            .map(|level| (LAYER_SIZE >> level).pow(2) * 4)
            .sum();
        assert_eq!(
            image.data.as_ref().map(Vec::len),
            Some((per_layer * LAYERS.len() as u32) as usize)
        );
    }
}
