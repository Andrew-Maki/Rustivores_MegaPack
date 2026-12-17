//! Sun, ambient light, distance fog, and the sky dome.
//!
//! Fog is doing double duty here: it sells atmospheric depth, and it hides the
//! far edge of the island so the world does not visibly end.
//!
//! **The sky and the fog are one colour where they meet** (M1, 2026-12-11,
//! Andrew's pick of a cheap gradient over Bevy's physical atmosphere). The
//! dome is the fog colour at the horizon, blending up to `zenith_color`
//! overhead, and both carry the same glow towards the sun — the dome works
//! it out with the fog shader's own formula ([`sky_colour`]). So anything
//! far enough to be fully fogged, the sea at the horizon above all, sits
//! seamlessly against the sky, which was the point of a matched fog. The
//! dome is vertex-coloured and unlit: no shader, a couple of thousand
//! vertices, nothing an integrated GPU will notice.
//!
//! Everything in [`SkyParams`] is applied live, so the dev panel can drive the
//! time of day and the haze without a world rebuild.

use bevy::asset::RenderAssetUsages;
use bevy::camera::Exposure;
use bevy::light::{
    CascadeShadowConfig, CascadeShadowConfigBuilder, GlobalAmbientLight, NotShadowCaster,
    NotShadowReceiver,
};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;
use bevy::render::mesh::{Indices, PrimitiveTopology};
use bevy::transform::TransformSystems;
use serde::{Deserialize, Serialize};

use super::WorldRebuild;
use super::heightfield::{Biome, WORLD_SIZE};

/// How far out the dome is drawn: past the furthest fog and inside the
/// camera's 4 km far plane.
const DOME_RADIUS: f32 = 3_500.0;
/// How large the sun's disc is drawn, in degrees across. The real one is half
/// a degree; this is readable.
const SUN_DISC_DEGREES: f32 = 1.6;

/// Lighting and haze, exposed for the dev panel. Colours are sRGB triples
/// because that is what an egui colour picker edits directly.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkyParams {
    pub sun_illuminance: f32,
    /// Sun elevation and compass bearing in degrees.
    pub sun_elevation: f32,
    pub sun_bearing: f32,
    pub ambient_brightness: f32,
    pub ambient_color: [f32; 3],
    /// The sky straight overhead. At the horizon the sky is `fog_color`.
    pub zenith_color: [f32; 3],
    /// How quickly the sky goes from the horizon's haze to `zenith_color` as
    /// you look up: the blend is elevation to this power, so under 1 the
    /// haze is a thin band and over 1 a wide one.
    pub sky_gradient: f32,
    pub fog_color: [f32; 3],
    /// The glow round the sun, in the fog and the sky alike: its colour, how
    /// strong (0 for none), and how tight (higher is smaller).
    pub sun_glow_color: [f32; 3],
    pub sun_glow: f32,
    pub sun_glow_exponent: f32,
    pub fog_start: f32,
    pub fog_end: f32,
    /// Shadow maps at all. The single biggest renderer cost on integrated
    /// graphics, so the low quality preset turns them off entirely.
    pub shadows_enabled: bool,
    /// Far bound of the shadow cascades in metres. Past this, terrain is lit
    /// but unshadowed.
    pub shadow_distance: f32,
    /// Number of shadow cascades. Each one is a whole extra pass over the
    /// shadow casters, so on a draw-call-bound machine this costs far more
    /// than `shadow_distance` does — measured on the Intel UHD, shortening the
    /// distance from 350 m to 120 m changed nothing at all.
    pub shadow_cascades: usize,
}

impl Default for SkyParams {
    fn default() -> Self {
        Self {
            // Real daylight levels, which only look right alongside the
            // camera's `Exposure::SUNLIGHT`.
            sun_illuminance: 20_000.0,
            // High sun: long raking shadows looked dramatic but left most of
            // the island unreadably dark.
            sun_elevation: 56.0,
            sun_bearing: 125.0,
            // Stands in for skylight, which outdoors is roughly a fifth of full
            // sun. Too low and everything out of direct sunlight goes black.
            ambient_brightness: 5_000.0,
            ambient_color: [0.68, 0.78, 0.95],
            // Deeper than it looks on paper: tonemapping greys it, and at
            // [0.30, 0.50, 0.82] the top of the sky came out slate.
            zenith_color: [0.20, 0.42, 0.82],
            sky_gradient: 0.55,
            fog_color: [0.69, 0.79, 0.90],
            sun_glow_color: [1.0, 0.90, 0.72],
            sun_glow: 0.5,
            sun_glow_exponent: 12.0,
            // Proportional to the island rather than fixed metres. These were
            // once 450 m and 1850 m, tuned by eye on a 2 km island; growing the
            // world to 3 km left the far side of it lost in haze and an aerial
            // view of the whole thing impossible.
            fog_start: WORLD_SIZE * 0.22,
            fog_end: WORLD_SIZE * 0.95,
            shadows_enabled: true,
            shadow_distance: 700.0,
            shadow_cascades: 4,
        }
    }
}

#[derive(Component)]
struct Sun;

/// What changes about the light, the sky and the sea from one kind of island
/// to the next. Colours are sRGB, as in [`SkyParams`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BiomeLook {
    pub sun_illuminance: f32,
    pub ambient_brightness: f32,
    pub ambient_color: [f32; 3],
    pub zenith_color: [f32; 3],
    pub sky_gradient: f32,
    pub fog_color: [f32; 3],
    pub sun_glow_color: [f32; 3],
    pub sun_glow: f32,
    /// The fog's start and end as a share of what the quality preset set.
    /// A scale rather than distances, so arriving on a glacier does not undo
    /// a Low preset's short fog.
    pub fog_scale: f32,
    /// The sea, sRGB with alpha.
    pub sea_color: [f32; 4],
}

impl Default for BiomeLook {
    /// The tropical island, exactly as it was before biomes: the sky's own
    /// defaults and the sea `water.rs` always had.
    fn default() -> Self {
        let sky = SkyParams::default();
        Self {
            sun_illuminance: sky.sun_illuminance,
            ambient_brightness: sky.ambient_brightness,
            ambient_color: sky.ambient_color,
            zenith_color: sky.zenith_color,
            sky_gradient: sky.sky_gradient,
            fog_color: sky.fog_color,
            sun_glow_color: sky.sun_glow_color,
            sun_glow: sky.sun_glow,
            fog_scale: 1.0,
            sea_color: [0.09, 0.26, 0.36, 0.86],
        }
    }
}

impl BiomeLook {
    /// The Ice Age island: an overcast, pale sky; snow light — brighter than
    /// the tropics overall, with far more of it coming from the sky, so
    /// shadows go soft and shaded snow still reads white rather than slate
    /// (at the tropical figures the snowfields came out mid-grey); a
    /// whiter sun with less glow round it; a grey-white haze that closes in
    /// sooner — whiteout-ish, still playable — and a cold steel sea.
    pub fn glacier() -> Self {
        Self {
            sun_illuminance: 26_000.0,
            ambient_brightness: 14_000.0,
            ambient_color: [0.86, 0.90, 0.97],
            zenith_color: [0.52, 0.61, 0.74],
            sky_gradient: 0.9,
            fog_color: [0.82, 0.85, 0.89],
            sun_glow_color: [0.96, 0.96, 0.94],
            sun_glow: 0.30,
            fog_scale: 0.62,
            sea_color: [0.11, 0.17, 0.21, 0.92],
        }
    }

    /// The badlands: hard, bright light (Andrew, 2026-12-17). A strong sun
    /// against a low share of sky light, so shadows fall dark and sharp off
    /// every mesa; a deep blue zenith; a warm dust haze, and clearer air
    /// than the tropics, so the canyons read a long way off. The sea, and
    /// so the oases' ponds, a little greener.
    pub fn badlands() -> Self {
        Self {
            sun_illuminance: 30_000.0,
            ambient_brightness: 4_500.0,
            ambient_color: [0.82, 0.78, 0.80],
            zenith_color: [0.14, 0.34, 0.78],
            sky_gradient: 0.65,
            fog_color: [0.84, 0.76, 0.66],
            sun_glow_color: [1.0, 0.88, 0.68],
            sun_glow: 0.55,
            fog_scale: 1.25,
            sea_color: [0.07, 0.30, 0.36, 0.86],
        }
    }

    /// Copy this look into the sky, rescaling the fog from `from`'s share of
    /// the preset to this one's. Everything else in `SkyParams` — the sun's
    /// position, shadows — belongs to the player and the presets and is left
    /// alone.
    pub fn dress(&self, from: &BiomeLook, sky: &mut SkyParams) {
        sky.sun_illuminance = self.sun_illuminance;
        sky.ambient_brightness = self.ambient_brightness;
        sky.ambient_color = self.ambient_color;
        sky.zenith_color = self.zenith_color;
        sky.sky_gradient = self.sky_gradient;
        sky.fog_color = self.fog_color;
        sky.sun_glow_color = self.sun_glow_color;
        sky.sun_glow = self.sun_glow;
        let scale = self.fog_scale / from.fog_scale.max(0.01);
        sky.fog_start *= scale;
        sky.fog_end *= scale;
    }
}

/// The look of each kind of island. A resource so every figure is tunable;
/// applied once when the island on screen changes biome, never per frame, so
/// it does not fight the dev panel's sky sliders.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BiomeLooks {
    pub tropical: BiomeLook,
    pub glacier: BiomeLook,
    pub badlands: BiomeLook,
}

impl Default for BiomeLooks {
    fn default() -> Self {
        Self {
            tropical: BiomeLook::default(),
            glacier: BiomeLook::glacier(),
            badlands: BiomeLook::badlands(),
        }
    }
}

impl BiomeLooks {
    pub fn of(&self, biome: Biome) -> &BiomeLook {
        match biome {
            Biome::Tropical => &self.tropical,
            Biome::Glacier => &self.glacier,
            Biome::Badlands => &self.badlands,
        }
    }
}

/// The biome of the island actually on screen — what the last build was made
/// from, not the live parameter, so flipping the panel's selector without
/// regenerating does not repaint the sky over the old island.
pub fn built_biome(rebuild: &WorldRebuild) -> Option<Biome> {
    rebuild.built_from.as_ref().map(|built| built.terrain.biome)
}

/// When the island on screen changes biome, dress the sky for it. On the
/// first build a tropical island leaves the sky exactly as loaded — saved
/// settings and presets win — and a glacier dresses it from the tropical
/// look it started in.
fn dress_for_the_island(
    rebuild: Res<WorldRebuild>,
    looks: Res<BiomeLooks>,
    mut sky: ResMut<SkyParams>,
    mut dressed: Local<Option<Biome>>,
) {
    let Some(biome) = built_biome(&rebuild) else {
        return;
    };
    let was = dressed.unwrap_or(Biome::Tropical);
    *dressed = Some(biome);
    if was == biome {
        return;
    }
    looks.of(biome).dress(looks.of(was), &mut sky);
    info!("Sky: dressed for the {} island", biome.name());
}

/// The sky: a sphere round the camera, coloured per vertex.
#[derive(Component)]
struct SkyDome;

/// The sun's disc, on the dome.
#[derive(Component)]
struct SunDisc;

pub struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SkyParams>()
            .init_resource::<BiomeLooks>()
            .add_systems(Startup, spawn_sun)
            .add_systems(
                Update,
                (
                    attach_fog_to_new_cameras,
                    dress_for_the_island.run_if(resource_changed::<WorldRebuild>),
                    apply_sky.run_if(resource_changed::<SkyParams>),
                )
                    .chain(),
            )
            .add_systems(
                PostUpdate,
                dome_follows_the_camera.before(TransformSystems::Propagate),
            );
    }
}

fn spawn_sun(
    mut commands: Commands,
    params: Res<SkyParams>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: params.shadows_enabled,
            ..default()
        },
        cascades(&params),
        Transform::IDENTITY,
        Sun,
        Name::new("Sun"),
    ));

    // The dome and the disc of the sun on it. Unlit, unfogged — it *is* the
    // fog's colour at the horizon — and out of the shadow passes entirely.
    let sky = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        unlit: true,
        fog_enabled: false,
        ..default()
    });
    let disc = materials.add(StandardMaterial {
        base_color: Color::srgb(1.0, 0.97, 0.88),
        unlit: true,
        fog_enabled: false,
        ..default()
    });
    let radius = DOME_RADIUS * 0.97 * (SUN_DISC_DEGREES * 0.5).to_radians().tan();
    commands
        .spawn((
            Mesh3d(meshes.add(dome_mesh(&params, 1.0))),
            MeshMaterial3d(sky),
            Transform::IDENTITY,
            Visibility::default(),
            NotShadowCaster,
            NotShadowReceiver,
            SkyDome,
            Name::new("Sky dome"),
        ))
        .with_child((
            Mesh3d(meshes.add(Sphere::new(radius).mesh().uv(16, 8))),
            MeshMaterial3d(disc),
            Transform::from_translation(sun_direction(&params) * DOME_RADIUS * 0.97),
            NotShadowCaster,
            NotShadowReceiver,
            SunDisc,
        ));

    // Values themselves are left to `apply_sky`, which runs on the first frame
    // because `resource_changed` reports a freshly inserted resource as changed
    // — one code path for the initial setup and every later slider tweak.
}

/// Unit vector towards the sun.
pub fn sun_direction(params: &SkyParams) -> Vec3 {
    let elevation = params.sun_elevation.to_radians();
    let bearing = params.sun_bearing.to_radians();
    Vec3::new(
        elevation.cos() * bearing.sin(),
        elevation.sin(),
        elevation.cos() * bearing.cos(),
    )
}

/// The sky's colour looking along `dir`, linear: the fog colour at and below
/// the horizon, `zenith_color` overhead, plus the sun's glow — the very sum
/// Bevy's fog shader makes for fully fogged ground in the same direction,
/// so the two agree where they meet. `glow_scale` is the fog's: the sun's
/// illuminance times the camera's exposure, which the dome has to undo.
pub fn sky_colour(params: &SkyParams, dir: Vec3) -> LinearRgba {
    let fog = srgb(params.fog_color).to_linear();
    let zenith = srgb(params.zenith_color).to_linear();
    let up = dir.y.max(0.0).powf(params.sky_gradient.max(0.05));
    let glow = srgb(params.sun_glow_color).to_linear();
    let toward = dir.dot(sun_direction(params)).max(0.0);
    let sun = params.sun_glow.max(0.0) * toward.powf(params.sun_glow_exponent.max(1.0));
    LinearRgba::rgb(
        fog.red + (zenith.red - fog.red) * up + glow.red * sun,
        fog.green + (zenith.green - fog.green) * up + glow.green * sun,
        fog.blue + (zenith.blue - fog.blue) * up + glow.blue * sun,
    )
}

/// The dome as a mesh, `radius` scaled by [`DOME_RADIUS`], wound to be seen
/// from inside and coloured by [`sky_colour`]. Fine enough that the sun's
/// glow is a smooth disc rather than a polygon.
fn dome_mesh(params: &SkyParams, radius: f32) -> Mesh {
    const AROUND: usize = 64;
    const UP: usize = 32;
    let mut positions = Vec::new();
    let mut colors = Vec::new();
    for ring in 0..=UP {
        let polar = std::f32::consts::PI * ring as f32 / UP as f32;
        for step in 0..=AROUND {
            let around = std::f32::consts::TAU * step as f32 / AROUND as f32;
            let dir = Vec3::new(
                polar.sin() * around.cos(),
                polar.cos(),
                polar.sin() * around.sin(),
            );
            positions.push((dir * DOME_RADIUS * radius).to_array());
            colors.push(sky_colour(params, dir).to_f32_array());
        }
    }
    let mut indices = Vec::new();
    let row = (AROUND + 1) as u32;
    for ring in 0..UP as u32 {
        for step in 0..AROUND as u32 {
            let a = ring * row + step;
            let (b, c, d) = (a + 1, a + row, a + row + 1);
            // Inward-facing: the camera is inside. Seen from there, a → c → b
            // is anticlockwise, which is Bevy's front face; the first pass had
            // it the other way and the whole dome was culled.
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    let normals = positions
        .iter()
        .map(|p| (-Vec3::from_array(*p).normalize()).to_array())
        .collect::<Vec<_>>();
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(indices))
}

/// The camera the sky is centred on, and the dome itself.
type SkyCamera<'w, 's> = Option<
    Single<
        'w,
        's,
        &'static Transform,
        (
            With<Camera3d>,
            Without<SkyDome>,
            Without<crate::photos::PhotoCamera>,
        ),
    >,
>;
type Dome<'w, 's> = Option<Single<'w, 's, &'static mut Transform, With<SkyDome>>>;

/// The sky is infinitely far: it moves with the camera, never past it.
fn dome_follows_the_camera(camera: SkyCamera, dome: Dome) {
    if let (Some(camera), Some(mut dome)) = (camera, dome) {
        dome.translation = camera.translation;
    }
}

/// Cascades tuned for terrain: crisp shadows close in, coverage out to the
/// middle distance. Beyond that fog takes over anyway.
fn cascades(params: &SkyParams) -> CascadeShadowConfig {
    CascadeShadowConfigBuilder {
        num_cascades: params.shadow_cascades.max(1),
        first_cascade_far_bound: 40.0,
        maximum_distance: params.shadow_distance,
        ..default()
    }
    .build()
}

/// The sun's mutable state, as `apply_sky` needs it. `Option` because the sun
/// is spawned in `Startup` and this runs in `Update`.
type SunQuery<'w, 's> = Option<
    Single<
        'w,
        's,
        (
            &'static mut DirectionalLight,
            &'static mut Transform,
            &'static mut CascadeShadowConfig,
        ),
        With<Sun>,
    >,
>;

/// The dome and the sun's disc on it.
type DomeQuery<'w, 's> = Option<Single<'w, 's, &'static mut Mesh3d, With<SkyDome>>>;
type DiscQuery<'w, 's> =
    Option<Single<'w, 's, &'static mut Transform, (With<SunDisc>, Without<Sun>)>>;

#[expect(
    clippy::too_many_arguments,
    reason = "one change to the sky moves the light, the ambient, the fog on \
              every camera, and the dome with the sun on it"
)]
fn apply_sky(
    params: Res<SkyParams>,
    mut clear: ResMut<ClearColor>,
    mut ambient: ResMut<GlobalAmbientLight>,
    sun: SunQuery,
    mut fogs: Query<(&mut DistanceFog, Option<&Exposure>)>,
    mut meshes: ResMut<Assets<Mesh>>,
    dome: DomeQuery,
    disc: DiscQuery,
) {
    // Never seen now the dome is there, but the colour it would be is the
    // horizon's.
    clear.0 = srgb(params.fog_color);
    ambient.color = srgb(params.ambient_color);
    ambient.brightness = params.ambient_brightness;

    let toward_sun = sun_direction(&params);
    if let Some(sun) = sun {
        let (mut light, mut transform, mut config) = sun.into_inner();
        light.illuminance = params.sun_illuminance;
        light.shadow_maps_enabled = params.shadows_enabled;
        *transform =
            Transform::from_translation(toward_sun * 100.0).looking_at(Vec3::ZERO, Vec3::Y);
        *config = cascades(&params);
    }
    if let Some(mut dome) = dome {
        dome.0 = meshes.add(dome_mesh(&params, 1.0));
    }
    if let Some(mut disc) = disc {
        disc.translation = toward_sun * DOME_RADIUS * 0.97;
    }

    for (mut fog, exposure) in &mut fogs {
        fog.color = srgb(params.fog_color);
        fog.falloff = FogFalloff::Linear {
            start: params.fog_start,
            end: params.fog_end,
        };
        let exposure = exposure.copied().unwrap_or_default().exposure();
        (fog.directional_light_color, fog.directional_light_exponent) = fog_glow(&params, exposure);
    }
}

/// The fog's glow towards the sun, set so it adds what [`sky_colour`] adds.
/// Bevy's fog scales the glow by the sun's illuminance and the camera's
/// exposure; the colour's alpha divides that back out.
pub fn fog_glow(params: &SkyParams, exposure: f32) -> (Color, f32) {
    let scale = (params.sun_illuminance * exposure).max(1e-6);
    let [r, g, b] = params.sun_glow_color;
    (
        Color::srgba(r, g, b, (params.sun_glow.max(0.0) / scale).min(1.0)),
        params.sun_glow_exponent.max(1.0),
    )
}

/// Cameras that have no fog yet, and what exposure they shoot at.
type Unfogged<'w, 's> =
    Query<'w, 's, (Entity, Option<&'static Exposure>), (With<Camera3d>, Without<DistanceFog>)>;

/// The camera belongs to the player, which is spawned separately, so fog is
/// attached reactively rather than at camera construction.
fn attach_fog_to_new_cameras(mut commands: Commands, params: Res<SkyParams>, cameras: Unfogged) {
    for (camera, exposure) in &cameras {
        let (directional_light_color, directional_light_exponent) =
            fog_glow(&params, exposure.copied().unwrap_or_default().exposure());
        commands.entity(camera).insert(DistanceFog {
            color: srgb(params.fog_color),
            directional_light_color,
            directional_light_exponent,
            falloff: FogFalloff::Linear {
                start: params.fog_start,
                end: params.fog_end,
            },
        });
    }
}

fn srgb([r, g, b]: [f32; 3]) -> Color {
    Color::srgb(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sky at the horizon is the fog, exactly, so the fully fogged sea
    /// at the edge of the world meets it without a line — away from the sun
    /// and towards it, where both add the same glow.
    #[test]
    fn the_sky_meets_the_fog_at_the_horizon() {
        let params = SkyParams::default();
        let fog = srgb(params.fog_color).to_linear();
        let away = (-sun_direction(&params) * Vec3::new(1.0, 0.0, 1.0)).normalize();
        let at = sky_colour(&params, away);
        assert!((at.red - fog.red).abs() < 1e-4 && (at.blue - fog.blue).abs() < 1e-4);

        // Towards the sun: the fog's glow, through Bevy's formula
        // (base + illuminance × exposure × colour × alpha × alignment^k),
        // equals the sky's. With a low sun, so there is a glow at the
        // horizon to match — a high one's barely reaches it.
        let params = SkyParams {
            sun_elevation: 8.0,
            ..params
        };
        let exposure = Exposure::SUNLIGHT.exposure();
        let (colour, k) = fog_glow(&params, exposure);
        let flat = (sun_direction(&params) * Vec3::new(1.0, 0.0, 1.0)).normalize();
        let alignment = flat.dot(sun_direction(&params)).max(0.0).powf(k);
        let glow = colour.to_linear();
        let fogged =
            fog.green + params.sun_illuminance * exposure * glow.green * glow.alpha * alignment;
        let sky = sky_colour(&params, flat).green;
        assert!(
            (fogged - sky).abs() < 1e-3,
            "fog {fogged} against sky {sky}"
        );
        assert!(sky > fog.green + 0.01, "and there is a glow to match");
    }

    /// Arriving on a glacier and leaving again puts the sky back as it was,
    /// fog distances included — so whatever the quality preset set survives
    /// the round trip — and the glacier's own sky is paler and closer.
    #[test]
    fn a_glacier_dresses_the_sky_and_undresses_it() {
        let looks = BiomeLooks::default();
        let before = SkyParams {
            // A Low preset's fog, to show the scale is relative to it.
            fog_start: 300.0,
            fog_end: 1200.0,
            ..SkyParams::default()
        };
        let mut sky = before.clone();
        looks
            .of(Biome::Glacier)
            .dress(looks.of(Biome::Tropical), &mut sky);
        assert!(sky.fog_end < before.fog_end && sky.fog_start < before.fog_start);
        let grey = |c: [f32; 3]| c[2] - c[0];
        assert!(
            grey(sky.zenith_color) < grey(before.zenith_color),
            "the glacier sky is greyer overhead"
        );
        assert!(
            sky.ambient_brightness / sky.sun_illuminance
                > before.ambient_brightness / before.sun_illuminance,
            "more of the glacier's light comes from the sky"
        );
        assert_eq!(sky.sun_elevation, before.sun_elevation);
        assert_eq!(sky.shadows_enabled, before.shadows_enabled);

        looks
            .of(Biome::Tropical)
            .dress(looks.of(Biome::Glacier), &mut sky);
        assert!((sky.fog_start - before.fog_start).abs() < 0.01);
        assert!((sky.fog_end - before.fog_end).abs() < 0.01);
        assert_eq!(
            SkyParams {
                fog_start: before.fog_start,
                fog_end: before.fog_end,
                ..sky
            },
            before
        );
    }

    /// Overhead is the zenith colour, and it is a deeper blue than the
    /// horizon's haze — a gradient, not the flat colour the sky used to be.
    #[test]
    fn the_sky_deepens_overhead() {
        let params = SkyParams {
            sun_glow: 0.0,
            ..SkyParams::default()
        };
        let top = sky_colour(&params, Vec3::Y);
        let zenith = srgb(params.zenith_color).to_linear();
        assert!((top.blue - zenith.blue).abs() < 1e-4);
        let horizon = sky_colour(&params, Vec3::X);
        assert!(top.red < horizon.red && top.green < horizon.green);
        let halfway = sky_colour(&params, Vec3::new(1.0, 1.0, 0.0).normalize());
        assert!(halfway.red < horizon.red && halfway.red > top.red);
    }
}
