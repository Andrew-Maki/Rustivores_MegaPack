//! The sea.
//!
//! A single translucent plane at sea level, oversized so the horizon is water
//! rather than void. Waves and shoreline foam are a shader job for later; this
//! establishes the silhouette of an island.
//!
//! Its colour follows the island on screen: the glacier's is a cold, grey
//! steel ([`BiomeLook::sea_color`]), retinted once when the biome changes.

use bevy::prelude::*;

use super::WorldRebuild;
use super::heightfield::{Biome, SEA_LEVEL, WORLD_SIZE};
use super::sky::{BiomeLook, BiomeLooks, built_biome};

pub struct WaterPlugin;

impl Plugin for WaterPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_water).add_systems(
            Update,
            tint_for_the_island.run_if(resource_changed::<WorldRebuild>),
        );
    }
}

/// The sea plane.
#[derive(Component)]
struct Sea;

fn sea_colour(look: &BiomeLook) -> Color {
    let [r, g, b, a] = look.sea_color;
    Color::srgba(r, g, b, a)
}

fn spawn_water(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    looks: Res<BiomeLooks>,
) {
    // Far enough out that the plane's own square corner is never visible, even
    // from an aerial vantage with the fog pushed back. It is one quad, so the
    // size costs nothing; the previous 3× was visible as a hard edge against
    // the sky once the island grew and the fog moved out with it.
    let extent = WORLD_SIZE * 12.0;

    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(extent, extent))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: sea_colour(looks.of(Biome::Tropical)),
            perceptual_roughness: 0.14,
            reflectance: 0.42,
            alpha_mode: AlphaMode::Blend,
            ..default()
        })),
        Transform::from_xyz(0.0, SEA_LEVEL, 0.0),
        Sea,
        Name::new("Sea"),
    ));
}

/// Retint the sea when the island on screen changes biome. Spawned
/// tropical, so a tropical first build changes nothing.
fn tint_for_the_island(
    rebuild: Res<WorldRebuild>,
    looks: Res<BiomeLooks>,
    sea: Query<&MeshMaterial3d<StandardMaterial>, With<Sea>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut tinted: Local<Option<Biome>>,
) {
    let Some(biome) = built_biome(&rebuild) else {
        return;
    };
    if tinted.unwrap_or(Biome::Tropical) == biome {
        *tinted = Some(biome);
        return;
    }
    for handle in &sea {
        if let Some(mut material) = materials.get_mut(&handle.0) {
            material.base_color = sea_colour(looks.of(biome));
            *tinted = Some(biome);
        }
    }
}
