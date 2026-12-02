//! Sun, ambient light and distance fog.
//!
//! Fog is doing double duty here: it sells atmospheric depth, and it hides the
//! far edge of the island so the world does not visibly end.

use bevy::light::{CascadeShadowConfigBuilder, GlobalAmbientLight};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;

/// Lighting and haze, exposed for the dev panel.
#[derive(Resource, Clone, Debug)]
pub struct SkyParams {
    pub sun_illuminance: f32,
    /// Sun elevation and compass bearing in degrees.
    pub sun_elevation: f32,
    pub sun_bearing: f32,
    pub ambient_brightness: f32,
    pub fog_start: f32,
    pub fog_end: f32,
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
            fog_start: 450.0,
            fog_end: 1850.0,
        }
    }
}

#[derive(Component)]
struct Sun;

pub struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SkyParams>()
            .add_systems(Startup, spawn_sky)
            .add_systems(Update, attach_fog_to_new_cameras);
    }
}

fn spawn_sky(
    mut commands: Commands,
    mut ambient: ResMut<GlobalAmbientLight>,
    params: Res<SkyParams>,
) {
    commands.insert_resource(ClearColor(Color::srgb(0.58, 0.72, 0.86)));

    ambient.color = Color::srgb(0.68, 0.78, 0.95);
    ambient.brightness = params.ambient_brightness;

    let elevation = params.sun_elevation.to_radians();
    let bearing = params.sun_bearing.to_radians();
    let direction = Vec3::new(
        elevation.cos() * bearing.sin(),
        elevation.sin(),
        elevation.cos() * bearing.cos(),
    );

    commands.spawn((
        DirectionalLight {
            illuminance: params.sun_illuminance,
            shadow_maps_enabled: true,
            ..default()
        },
        // Cascades tuned for terrain: crisp shadows close in, coverage out to
        // the middle distance. Beyond that fog takes over anyway.
        CascadeShadowConfigBuilder {
            num_cascades: 4,
            first_cascade_far_bound: 40.0,
            maximum_distance: 700.0,
            ..default()
        }
        .build(),
        Transform::from_translation(direction * 100.0).looking_at(Vec3::ZERO, Vec3::Y),
        Sun,
        Name::new("Sun"),
    ));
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
            color: Color::srgb(0.69, 0.79, 0.90),
            falloff: FogFalloff::Linear {
                start: params.fog_start,
                end: params.fog_end,
            },
            ..default()
        });
    }
}
