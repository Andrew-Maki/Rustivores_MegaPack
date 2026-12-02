//! The sea.
//!
//! A single translucent plane at sea level, oversized so the horizon is water
//! rather than void. Waves and shoreline foam are a shader job for later; this
//! establishes the silhouette of an island.

use bevy::prelude::*;

use super::heightfield::{SEA_LEVEL, WORLD_SIZE};

pub struct WaterPlugin;

impl Plugin for WaterPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_water);
    }
}

fn spawn_water(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // Far enough out that the plane's own square corner is never visible, even
    // from an aerial vantage with the fog pushed back. It is one quad, so the
    // size costs nothing; the previous 3× was visible as a hard edge against
    // the sky once the island grew and the fog moved out with it.
    let extent = WORLD_SIZE * 12.0;

    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(extent, extent))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgba(0.09, 0.26, 0.36, 0.86),
            perceptual_roughness: 0.14,
            reflectance: 0.42,
            alpha_mode: AlphaMode::Blend,
            ..default()
        })),
        Transform::from_xyz(0.0, SEA_LEVEL, 0.0),
        Name::new("Sea"),
    ));
}
