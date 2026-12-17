//! World generation and presentation: the island itself, its sea, its sky and
//! the things scattered across it.
//!
//! Generation is a single system, [`build_world`], registered both in `Startup`
//! and in `Update` behind a request flag. Everything it needs is produced in
//! dependency order inside one system body — heightfield, then drop zone, then
//! meshes, scatter and lava — so nothing has to wait for a command flush to see
//! the island, and the dev panel can rebuild the whole world mid-frame without
//! the ordering hazards that split-across-schedules generation had.

pub mod compound;
pub mod foliage;
pub mod grass;
pub mod ground;
pub mod heightfield;
pub mod plants;
pub mod sky;
pub mod terrain;
pub mod volcano;
pub mod water;
pub mod wind;

use std::time::{Duration, Instant};

use bevy::prelude::*;

use foliage::FoliageParams;
use heightfield::{Heightfield, TerrainParams};
use terrain::DropZone;
use volcano::{LavaHazard, LavaParams};

/// Marker for every entity the world builder owns.
///
/// A rebuild despawns all of them and starts again, so anything derived from
/// the heightfield must carry this or it will linger as a ghost of the previous
/// island — floating trees over a reshaped valley, lava with no volcano.
#[derive(Component)]
pub struct WorldEntity;

/// The parameters the island currently on screen was generated from.
///
/// Compared against the live values to decide whether a regenerate would
/// actually change anything, which is what lets the dev panel distinguish
/// "needs a rebuild" from "already applied".
#[derive(Clone, PartialEq)]
pub struct BuiltFrom {
    pub terrain: TerrainParams,
    pub foliage: FoliageParams,
    /// Only the lava values baked into geometry. Glow and scroll speed are
    /// applied live every frame, so including them here would report the world
    /// as stale every time the glow slider moved.
    pub lava_shape: (f32, usize, f32),
}

impl BuiltFrom {
    pub fn capture(terrain: &TerrainParams, foliage: &FoliageParams, lava: &LavaParams) -> Self {
        Self {
            terrain: terrain.clone(),
            foliage: foliage.clone(),
            lava_shape: (lava.flow_width, lava.flow_steps, lava.flow_step_length),
        }
    }
}

/// What the last build produced, for the dev panel's readout.
#[derive(Clone, Copy, Default)]
pub struct WorldStats {
    pub chunks: usize,
    pub palms: usize,
    pub conifers: usize,
    pub ferns: usize,
    pub boulders: usize,
    pub has_volcano: bool,
    pub has_lake: bool,
}

/// Rebuild control. The dev panel writes `requested`; the builder clears it.
#[derive(Resource, Default)]
pub struct WorldRebuild {
    /// Rebuild the island on the next frame.
    pub requested: bool,
    /// Move the player to the drop zone. Set after a rebuild, because the
    /// ground they were standing on no longer exists.
    pub reposition_player: bool,
    pub built_from: Option<BuiltFrom>,
    pub last_build: Duration,
    pub stats: WorldStats,
}

/// The island build, as a set, so that anything which must happen first —
/// notably applying saved settings and quality presets — can order against it.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct WorldBuild;

pub struct WorldPlugin;

impl Plugin for WorldPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            terrain::TerrainPlugin,
            ground::GroundPlugin,
            sky::SkyPlugin,
            water::WaterPlugin,
            foliage::FoliagePlugin,
            grass::GrassPlugin,
            volcano::VolcanoPlugin,
            wind::WindPlugin,
            compound::CompoundPlugin,
        ))
        .init_resource::<WorldRebuild>()
        // Both are real resources from the start, rather than inserted once
        // generation finishes, so consumers never need `Option<Res<..>>` and a
        // rebuild can replace their contents in place.
        .init_resource::<Heightfield>()
        .init_resource::<DropZone>()
        .add_systems(Startup, build_world.in_set(WorldBuild))
        .add_systems(
            Update,
            build_world.in_set(WorldBuild).run_if(rebuild_requested),
        );
    }
}

/// What the ground's material is built from: the shared detail layers, and
/// somewhere to put this island's splat map and material.
#[derive(bevy::ecs::system::SystemParam)]
pub struct GroundBuild<'w> {
    images: ResMut<'w, Assets<Image>>,
    materials: ResMut<'w, Assets<ground::GroundMaterial>>,
    layers: Res<'w, ground::GroundLayers>,
    params: Res<'w, ground::GroundParams>,
}

fn rebuild_requested(rebuild: Res<WorldRebuild>) -> bool {
    rebuild.requested
}

#[allow(clippy::too_many_arguments)]
fn build_world(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut field: ResMut<Heightfield>,
    mut drop_zone: ResMut<DropZone>,
    mut hazard: ResMut<LavaHazard>,
    mut rebuild: ResMut<WorldRebuild>,
    mut grass_generation: ResMut<grass::GrassGeneration>,
    mut creature_generation: ResMut<crate::creatures::CreatureGeneration>,
    mut trees: ResMut<foliage::Trees>,
    mut cover: ResMut<foliage::Cover>,
    terrain_params: Res<TerrainParams>,
    foliage_params: Res<FoliageParams>,
    lava_params: Res<LavaParams>,
    mut ground: GroundBuild,
    previous: Query<Entity, With<WorldEntity>>,
) {
    let started = Instant::now();
    // True only on the Update path: `Startup` runs the same system with the
    // flag clear, and the player has not spawned yet there anyway.
    let regenerating = rebuild.requested;
    rebuild.requested = false;

    let mut cleared = 0usize;
    for entity in &previous {
        commands.entity(entity).despawn();
        cleared += 1;
    }

    // The grass patch tracks its tufts by lattice cell, and the loop above just
    // despawned all of them. Tell it so, or it will hold stale ids and leave
    // bald patches where the player has already been.
    grass_generation.0 = grass_generation.0.wrapping_add(1);
    // Same for the herd: its roots carried WorldEntity, so they are gone.
    creature_generation.0 = creature_generation.0.wrapping_add(1);

    *field = Heightfield::generate(&terrain_params);
    drop_zone.0 = field.find_drop_zone();
    // The compounds' pads, cut before anything is meshed or scattered so all
    // of it sees level yards. After the drop zone, which they keep away from,
    // and with the lava parameters, because the flow they must not stand in
    // is traced from them.
    compound::cut_compounds(&mut field, &terrain_params, &lava_params, drop_zone.0);

    let ground_material = ground::material(
        &mut ground.images,
        &ground.layers,
        &ground.params,
        &field,
        &terrain_params,
    );
    let chunks = terrain::spawn_chunks(
        &mut commands,
        &mut meshes,
        ground.materials.add(ground_material),
        &field,
        &terrain_params,
    );
    let scatter = foliage::scatter(
        &mut commands,
        &mut meshes,
        &mut materials,
        &field,
        &terrain_params,
        &foliage_params,
        drop_zone.0,
        &mut trees.spots,
        &mut cover,
    );
    trees.index();
    cover.index();
    *hazard = volcano::spawn_lava(
        &mut commands,
        &mut meshes,
        &mut materials,
        &field,
        &lava_params,
    );

    rebuild.stats = WorldStats {
        chunks,
        palms: scatter.palms,
        conifers: scatter.conifers,
        ferns: scatter.ferns,
        boulders: scatter.boulders,
        has_volcano: field.volcano().is_some(),
        has_lake: field.lake().is_some(),
    };
    rebuild.last_build = started.elapsed();
    rebuild.built_from = Some(BuiltFrom::capture(
        &terrain_params,
        &foliage_params,
        &lava_params,
    ));
    rebuild.reposition_player = regenerating;

    info!(
        "Island built in {:.2?}: {chunks} chunks, {} palms, {} conifers, {} ferns, \
         {} cycads, {} scrub, {} boulders, {}{}",
        rebuild.last_build,
        scatter.palms,
        scatter.conifers,
        scatter.ferns,
        scatter.cycads,
        scatter.scrub,
        scatter.boulders,
        if rebuild.stats.has_volcano {
            "volcano".to_string()
        } else if let Some(lake) = field.lake() {
            format!("lake {:.0} m across", lake.radius * 2.0)
        } else if !field.oases().is_empty() {
            let sizes: Vec<String> = field
                .oases()
                .iter()
                .map(|it| format!("{:.0} ha", it.hectares()))
                .collect();
            format!("{} oases of {}", field.oases().len(), sizes.join(" and "))
        } else {
            "no landmark".to_string()
        },
        if regenerating {
            format!(" (rebuild, cleared {cleared} entities)")
        } else {
            String::new()
        }
    );
}
