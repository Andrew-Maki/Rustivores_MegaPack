//! Rustivores MegaPack — entry point.
//!
//! Milestone 0: prove the window, renderer and 3D pipeline come up on this
//! machine before any game systems exist. Everything here is placeholder and
//! will be replaced by the island scene in milestone 1.

use bevy::prelude::*;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Rustivores MegaPack".into(),
                resolution: (1600u32, 900u32).into(),
                ..default()
            }),
            ..default()
        }))
        .insert_resource(ClearColor(Color::srgb(0.45, 0.62, 0.78)))
        .add_systems(Startup, setup)
        .run();
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 4.0, 10.0).looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::Y),
    ));

    commands.spawn((
        DirectionalLight {
            illuminance: 10_000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(6.0, 10.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    // Stand-in for terrain.
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(40.0, 40.0))),
        MeshMaterial3d(materials.add(Color::srgb(0.29, 0.42, 0.24))),
    ));

    // Stand-in for something worth hunting.
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(1.2, 2.0, 2.8))),
        MeshMaterial3d(materials.add(Color::srgb(0.55, 0.42, 0.26))),
        Transform::from_xyz(0.0, 1.0, 0.0),
    ));
}
