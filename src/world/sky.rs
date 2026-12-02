//! Sun, ambient light and distance fog.
//!
//! Fog is doing double duty here: it sells atmospheric depth, and it hides the
//! far edge of the island so the world does not visibly end.
//!
//! Everything in [`SkyParams`] is applied live, so the dev panel can drive the
//! time of day and the haze without a world rebuild.

use bevy::light::{CascadeShadowConfig, CascadeShadowConfigBuilder, GlobalAmbientLight};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::heightfield::WORLD_SIZE;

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
    pub sky_color: [f32; 3],
    pub fog_color: [f32; 3],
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
            sky_color: [0.58, 0.72, 0.86],
            fog_color: [0.69, 0.79, 0.90],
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

pub struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SkyParams>()
            .add_systems(Startup, spawn_sun)
            .add_systems(
                Update,
                (
                    attach_fog_to_new_cameras,
                    apply_sky.run_if(resource_changed::<SkyParams>),
                )
                    .chain(),
            );
    }
}

fn spawn_sun(mut commands: Commands, params: Res<SkyParams>) {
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

    // Values themselves are left to `apply_sky`, which runs on the first frame
    // because `resource_changed` reports a freshly inserted resource as changed
    // — one code path for the initial setup and every later slider tweak.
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

fn apply_sky(
    params: Res<SkyParams>,
    mut clear: ResMut<ClearColor>,
    mut ambient: ResMut<GlobalAmbientLight>,
    sun: SunQuery,
    mut fogs: Query<&mut DistanceFog>,
) {
    clear.0 = srgb(params.sky_color);
    ambient.color = srgb(params.ambient_color);
    ambient.brightness = params.ambient_brightness;

    if let Some(sun) = sun {
        let (mut light, mut transform, mut config) = sun.into_inner();
        light.illuminance = params.sun_illuminance;
        light.shadow_maps_enabled = params.shadows_enabled;

        let elevation = params.sun_elevation.to_radians();
        let bearing = params.sun_bearing.to_radians();
        let direction = Vec3::new(
            elevation.cos() * bearing.sin(),
            elevation.sin(),
            elevation.cos() * bearing.cos(),
        );
        *transform =
            Transform::from_translation(direction * 100.0).looking_at(Vec3::ZERO, Vec3::Y);
        *config = cascades(&params);
    }

    for mut fog in &mut fogs {
        fog.color = srgb(params.fog_color);
        fog.falloff = FogFalloff::Linear {
            start: params.fog_start,
            end: params.fog_end,
        };
    }
}

/// The camera belongs to the player, which is spawned separately, so fog is
/// attached reactively rather than at camera construction.
fn attach_fog_to_new_cameras(
    mut commands: Commands,
    params: Res<SkyParams>,
    cameras: Query<Entity, (With<Camera3d>, Without<DistanceFog>)>,
) {
    for camera in &cameras {
        commands.entity(camera).insert(DistanceFog {
            color: srgb(params.fog_color),
            falloff: FogFalloff::Linear {
                start: params.fog_start,
                end: params.fog_end,
            },
            ..default()
        });
    }
}

fn srgb([r, g, b]: [f32; 3]) -> Color {
    Color::srgb(r, g, b)
}
