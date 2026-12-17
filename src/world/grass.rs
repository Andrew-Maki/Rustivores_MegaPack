//! Near-field grass, scattered around the camera rather than across the island.
//!
//! Grass is the one layer of detail that only matters within a few metres of
//! the player's eye, and the one that has to be dense to read as anything other
//! than scattered weeds. Those two facts together rule out the approach every
//! other scatter in this crate uses: spawning the whole island up front at a
//! density that looks right close up came to 366,000 entities, of which about
//! two thousand were ever inside the draw distance. The rest sat in the world
//! consuming memory and getting visibility-checked every frame to be told, once
//! again, that they were too far away to draw.
//!
//! So this module keeps a patch of live tufts centred on the camera and moves
//! it as the player walks: cells entering range spawn, cells leaving range
//! despawn. Placement still comes from a hash of the lattice cell, exactly as
//! in `foliage`, so a tuft is in the same place with the same shape every time
//! the player returns to a spot, and the patch is indistinguishable from having
//! scattered the whole island.

use bevy::camera::visibility::VisibilityRange;
use bevy::light::NotShadowCaster;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use std::f32::consts::TAU;

use crate::util::{hash_grid, unit};

use super::foliage::candidate;
use super::heightfield::{Heightfield, Surface, TerrainParams, WORLD_MIN};
use super::plants;

#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GrassParams {
    /// Spacing of the tuft lattice in metres. Far tighter than any other
    /// scatter, which is only affordable because of `draw_distance`.
    pub spacing: f32,
    /// Fraction of lattice cells on suitable ground that grow a tuft.
    pub density: f32,
    /// Radius of the live patch around the camera, in metres. This is the cost
    /// knob: tuft count grows with its square.
    pub draw_distance: f32,
    /// Height of an unscaled tuft in metres.
    pub height: f32,
    /// Steepest ground grass will grow on, as deviation of the normal from up.
    /// Looser than the trees' limit, so hillsides are not bald.
    pub max_steepness: f32,
    /// Turn the whole layer off. The lowest quality preset does this.
    pub enabled: bool,
    /// Share of the glacier's tundra that grows a tuft, against open grass's
    /// 1. Sparse: tussocks poking through frost, not a lawn.
    pub tundra_share: f32,
    /// Tundra tufts are this much of a grass tuft's size.
    pub tundra_scale: f32,
    /// The tundra tuft's colour: dead, frost-bleached straw, sRGB.
    pub tundra_color: [f32; 3],
    /// Share of the badlands' hardpan that grows a dry tuft, in the same
    /// straw as the tundra's. Sparser in the dry beds. The oases' grass is
    /// green and full.
    pub hardpan_share: f32,
}

impl Default for GrassParams {
    fn default() -> Self {
        Self {
            spacing: 1.15,
            density: 0.92,
            draw_distance: 34.0,
            height: 0.3,
            max_steepness: 0.55,
            enabled: true,
            tundra_share: 0.30,
            tundra_scale: 0.75,
            tundra_color: [0.62, 0.57, 0.43],
            hardpan_share: 0.12,
        }
    }
}

#[derive(Component)]
pub struct GrassTuft;

/// The live patch. Keyed by lattice cell so that moving the patch is a set
/// difference rather than a rebuild.
#[derive(Resource, Default)]
pub struct GrassPatch {
    live: HashMap<(i32, i32), Entity>,
    meshes: Vec<Handle<Mesh>>,
    material: Option<Handle<StandardMaterial>>,
    /// The glacier's tussocks: the same meshes, a straw colour.
    tundra_material: Option<Handle<StandardMaterial>>,
    /// Lattice spacing and tuft height the cached meshes and live cells were
    /// built with, so the dev panel can change either and have the patch
    /// rebuild itself.
    built_with: (f32, f32),
    /// Which island build the live cells belong to. A rebuild despawns them
    /// through `WorldEntity`, which would otherwise leave this map full of
    /// stale ids.
    generation: u32,
}

impl GrassPatch {
    pub fn live_count(&self) -> usize {
        self.live.len()
    }
}

/// Bumped by the world builder so the patch knows its entities are gone.
#[derive(Resource, Default)]
pub struct GrassGeneration(pub u32);

pub struct GrassPlugin;

impl Plugin for GrassPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GrassParams>()
            .init_resource::<GrassPatch>()
            .init_resource::<GrassGeneration>()
            .add_systems(Update, update_patch);
    }
}

/// The camera the patch grows around: the island's, never a photograph's.
type PatchCamera<'w, 's> = Option<
    Single<'w, 's, &'static Transform, (With<Camera3d>, Without<crate::photos::PhotoCamera>)>,
>;

#[expect(
    clippy::too_many_arguments,
    reason = "a scatter needs the terrain it scatters onto, its own parameters, \
              and asset storage; bundling them into a struct would only move \
              the argument list somewhere less obvious"
)]
fn update_patch(
    mut commands: Commands,
    mut patch: ResMut<GrassPatch>,
    params: Res<GrassParams>,
    terrain: Res<TerrainParams>,
    field: Res<Heightfield>,
    generation: Res<GrassGeneration>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    camera: PatchCamera,
) {
    let Some(camera) = camera else {
        return;
    };

    // A rebuild despawned every tuft along with the rest of the world, so drop
    // the stale ids rather than trying to despawn them again.
    if patch.generation != generation.0 {
        patch.generation = generation.0;
        patch.live.clear();
    }

    // Spacing and height are baked into the meshes and the cell keys, so a
    // change to either invalidates the whole patch.
    if patch.built_with != (params.spacing, params.height) {
        for (_, entity) in patch.live.drain() {
            commands.entity(entity).despawn();
        }
        patch.meshes.clear();
        patch.built_with = (params.spacing, params.height);
    }

    if !params.enabled {
        if !patch.live.is_empty() {
            for (_, entity) in patch.live.drain() {
                commands.entity(entity).despawn();
            }
        }
        return;
    }

    if patch.meshes.is_empty() {
        // Six variants: at this scale the eye reads the overall density rather
        // than the individual tuft, and each extra variant is another mesh that
        // cannot be batched with its neighbours.
        patch.meshes = (0..6)
            .map(|i| {
                meshes.add(plants::grass_tuft(
                    5,
                    params.height,
                    params.height * 0.14,
                    0x9a_0000 + i,
                ))
            })
            .collect();
    }
    let material = patch
        .material
        .get_or_insert_with(|| {
            // Lighter and yellower than the ferns, and than the ground it
            // stands on, so the foreground gains contrast instead of more dark
            // green on dark green.
            materials.add(StandardMaterial {
                base_color: Color::srgb(0.33, 0.44, 0.18),
                perceptual_roughness: 0.75,
                double_sided: true,
                cull_mode: None,
                ..default()
            })
        })
        .clone();
    let tundra_colour = Color::srgb(
        params.tundra_color[0],
        params.tundra_color[1],
        params.tundra_color[2],
    );
    let tundra_material = patch
        .tundra_material
        .get_or_insert_with(|| {
            materials.add(StandardMaterial {
                base_color: tundra_colour,
                perceptual_roughness: 0.85,
                double_sided: true,
                cull_mode: None,
                ..default()
            })
        })
        .clone();
    // Live, so the colour can be tuned without regrowing the patch.
    if params.is_changed()
        && let Some(mut material) = materials.get_mut(&tundra_material)
    {
        material.base_color = tundra_colour;
    }

    let eye = camera.translation.xz();
    let radius = params.draw_distance;
    // Hysteresis: cells are kept until they are well outside the spawn radius,
    // so walking back and forth across a boundary does not thrash the patch.
    let keep = radius * 1.12;

    patch.live.retain(|&(i, j), &mut entity| {
        let centre = Vec2::new(
            WORLD_MIN + i as f32 * params.spacing,
            WORLD_MIN + j as f32 * params.spacing,
        );
        if centre.distance(eye) <= keep {
            true
        } else {
            commands.entity(entity).despawn();
            false
        }
    });

    let cell_of = |v: f32| ((v - WORLD_MIN) / params.spacing).floor() as i32;
    let span = (radius / params.spacing).ceil() as i32;
    let (ci, cj) = (cell_of(eye.x), cell_of(eye.y));

    let meshes_cached = patch.meshes.clone();
    let mut spawned = Vec::new();

    for j in (cj - span)..=(cj + span) {
        for i in (ci - span)..=(ci + span) {
            if patch.live.contains_key(&(i, j)) {
                continue;
            }

            let centre = Vec2::new(
                WORLD_MIN + i as f32 * params.spacing,
                WORLD_MIN + j as f32 * params.spacing,
            );
            if centre.distance(eye) > radius {
                continue;
            }

            if unit(hash_grid(i, j, 0x6a55_0004)) > params.density {
                continue;
            }

            let Some((x, z, y)) = candidate(&field, i, j, params.spacing, 0x3b3b) else {
                continue;
            };

            if y < 1.2 {
                continue;
            }
            if 1.0 - field.normal_at(x, z).y > params.max_steepness {
                continue;
            }

            // Thickest on open grass, thinner under the canopy where ferns
            // already cover the ground, absent on sand, rock and lava. On the
            // glacier, a scatter of short straw tussocks over the tundra; on
            // the badlands, fewer still over the hardpan and the dry beds.
            let (thinning, tundra) = match field.surface_at_world(x, z, &terrain) {
                Surface::Grass => (1.0, false),
                Surface::Forest => (0.75, false),
                Surface::Tundra => (params.tundra_share, true),
                Surface::Hardpan => (params.hardpan_share, true),
                Surface::Wash => (params.hardpan_share * 0.4, true),
                _ => continue,
            };
            if unit(hash_grid(i, j, 0x4c4c)) > thinning {
                continue;
            }
            let size = if tundra { params.tundra_scale } else { 1.0 };

            let entity = commands
                .spawn((
                    Mesh3d(
                        meshes_cached[(hash_grid(i, j, 0x5d5d) as usize) % meshes_cached.len()]
                            .clone(),
                    ),
                    MeshMaterial3d(if tundra {
                        tundra_material.clone()
                    } else {
                        material.clone()
                    }),
                    Transform {
                        translation: Vec3::new(x, y, z),
                        rotation: Quat::from_rotation_y(unit(hash_grid(i, j, 0x6e6e)) * TAU),
                        scale: Vec3::splat((0.7 + unit(hash_grid(i, j, 0x7f7f)) * 0.8) * size),
                    },
                    // Fade out over the last quarter of the range, so there is
                    // no ring of popping tufts following the player around.
                    VisibilityRange {
                        start_margin: 0.0..0.0,
                        end_margin: (radius * 0.75)..radius,
                        use_aabb: false,
                    },
                    NotShadowCaster,
                    GrassTuft,
                    super::WorldEntity,
                ))
                .id();

            spawned.push(((i, j), entity));
        }
    }

    patch.live.extend(spawned);
}
