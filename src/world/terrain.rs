//! Terrain meshing.
//!
//! The heightfield grid is cut into square chunks, each built at four levels of
//! detail up front and swapped by distance at runtime. Building all four
//! variants once costs a few megabytes and removes any need to re-mesh while
//! the player moves, which is the expensive, stutter-prone part of streaming
//! terrain.

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::mesh::{Indices, PrimitiveTopology};
use serde::{Deserialize, Serialize};

use crate::util::{hash_grid, unit};

use super::WorldEntity;
use super::heightfield::{
    GRID_CELLS, GRID_SPACING, Heightfield, Surface, TerrainParams, WORLD_MIN,
};

/// Grid cells per chunk edge. At 4 m spacing this is a 128 m chunk.
const CHUNK_CELLS: usize = 32;
/// Chunks per world edge. Derived, not written down: a mismatch with the grid
/// would silently leave a strip of the island unmeshed.
const CHUNKS_PER_SIDE: usize = GRID_CELLS / CHUNK_CELLS;

/// Vertex stride per LOD. Must divide `CHUNK_CELLS`.
const LOD_STRIDES: [usize; 4] = [1, 2, 4, 8];

/// Rendering knobs for the terrain, as opposed to its shape.
///
/// A `Resource` because these are the main performance levers, and the quality
/// presets drive them: all four LOD meshes are built up front, so changing the
/// distances is applied live with no re-meshing.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TerrainRenderParams {
    /// Distance in metres at which each LOD takes over. Deliberately generous
    /// by default: differing LODs leave hairline cracks at chunk borders, so
    /// detail is only dropped once those cracks are far enough away to be
    /// sub-pixel. Pulling them in is cheap performance at the cost of
    /// visible seams in the middle distance.
    pub lod_distances: [f32; 3],
}

impl Default for TerrainRenderParams {
    fn default() -> Self {
        Self {
            lod_distances: [320.0, 640.0, 1100.0],
        }
    }
}

/// Where the player arrives. Computed with the heightfield so that both the
/// player and the foliage scatter agree on it — the scatter needs it to keep a
/// clearing, which is why it is a resource rather than player-local.
#[derive(Resource, Clone, Copy, Default)]
pub struct DropZone(pub Vec3);

#[derive(Component)]
pub struct TerrainChunk {
    center: Vec3,
    lods: [Handle<Mesh>; 4],
    current: usize,
}

pub struct TerrainPlugin;

impl Plugin for TerrainPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TerrainParams>()
            .init_resource::<TerrainRenderParams>()
            .add_systems(Update, update_chunk_lod);
    }
}

/// Mesh the heightfield and spawn the chunks. Called by the world builder, not
/// registered as a system, so a rebuild can run it mid-frame against a
/// heightfield that has only just been generated.
pub(super) fn spawn_chunks(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    field: &Heightfield,
    params: &TerrainParams,
) -> usize {
    // One shared material for all chunks, tinted per-vertex. Sharing the handle
    // is what lets Bevy batch the chunk draws.
    let material = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 0.92,
        reflectance: 0.06,
        ..default()
    });

    for cj in 0..CHUNKS_PER_SIDE {
        for ci in 0..CHUNKS_PER_SIDE {
            let lods =
                LOD_STRIDES.map(|stride| meshes.add(build_chunk_mesh(field, params, ci, cj, stride)));

            let half = CHUNK_CELLS as f32 * GRID_SPACING * 0.5;
            let center_x = WORLD_MIN + ci as f32 * CHUNK_CELLS as f32 * GRID_SPACING + half;
            let center_z = WORLD_MIN + cj as f32 * CHUNK_CELLS as f32 * GRID_SPACING + half;

            commands.spawn((
                Mesh3d(lods[0].clone()),
                MeshMaterial3d(material.clone()),
                TerrainChunk {
                    center: Vec3::new(center_x, field.height_at(center_x, center_z), center_z),
                    lods,
                    current: 0,
                },
                WorldEntity,
                Name::new(format!("Terrain chunk {ci},{cj}")),
            ));
        }
    }

    CHUNKS_PER_SIDE * CHUNKS_PER_SIDE
}

/// Build one chunk at one stride. Positions are world-space so the entity needs
/// no transform and its culling bounds come out tight automatically.
fn build_chunk_mesh(
    field: &Heightfield,
    params: &TerrainParams,
    ci: usize,
    cj: usize,
    stride: usize,
) -> Mesh {
    let quads = CHUNK_CELLS / stride;
    let verts_per_side = quads + 1;
    let base_i = ci * CHUNK_CELLS;
    let base_j = cj * CHUNK_CELLS;

    let count = verts_per_side * verts_per_side;
    let mut positions = Vec::with_capacity(count);
    let mut normals = Vec::with_capacity(count);
    let mut colors = Vec::with_capacity(count);
    let mut uvs = Vec::with_capacity(count);

    for vj in 0..verts_per_side {
        for vi in 0..verts_per_side {
            let gi = base_i + vi * stride;
            let gj = base_j + vj * stride;

            let x = WORLD_MIN + gi as f32 * GRID_SPACING;
            let z = WORLD_MIN + gj as f32 * GRID_SPACING;
            let y = field.at(gi, gj);

            positions.push([x, y, z]);
            normals.push(field.normal_at_grid(gi, gj).to_array());

            // Mottle each vertex slightly. A single flat colour per surface
            // type reads as plastic over large areas; this breaks it up for the
            // cost of one hash, and survives until splat-mapped PBR textures
            // replace vertex colour entirely.
            let albedo = field.surface_at_grid(gi, gj, params).albedo();
            let tint = 0.87 + 0.26 * unit(hash_grid(gi as i32, gj as i32, 0x9137));
            colors.push([
                albedo.red * tint,
                albedo.green * tint,
                albedo.blue * tint,
                1.0,
            ]);

            // World-space UVs tiling every 8 m, ready for splat-mapped PBR
            // textures later without re-meshing.
            uvs.push([x / 8.0, z / 8.0]);
        }
    }

    let mut indices = Vec::with_capacity(quads * quads * 6);
    for qj in 0..quads {
        for qi in 0..quads {
            let tl = (qj * verts_per_side + qi) as u32;
            let tr = tl + 1;
            let bl = tl + verts_per_side as u32;
            let br = bl + 1;
            indices.extend_from_slice(&[tl, bl, tr, tr, bl, br]);
        }
    }

    // RENDER_WORLD only: nothing CPU-side queries these meshes, because
    // collision and placement sample the heightfield directly instead.
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_indices(Indices::U32(indices))
}

fn update_chunk_lod(
    params: Res<TerrainRenderParams>,
    camera: Single<&Transform, With<Camera3d>>,
    mut chunks: Query<(&mut TerrainChunk, &mut Mesh3d)>,
) {
    let eye = camera.translation;

    for (mut chunk, mut mesh) in &mut chunks {
        let distance = eye.xz().distance(chunk.center.xz());
        let wanted = params
            .lod_distances
            .iter()
            .position(|&limit| distance < limit)
            .unwrap_or(LOD_STRIDES.len() - 1);

        if wanted != chunk.current {
            chunk.current = wanted;
            mesh.0 = chunk.lods[wanted].clone();
        }
    }
}

/// Ignored vertex colours would silently produce a white island, so expose the
/// surface palette for the HUD/debug readout to confirm it is live.
pub fn surface_name(surface: Surface) -> &'static str {
    match surface {
        Surface::Seabed => "seabed",
        Surface::Sand => "sand",
        Surface::Grass => "grass",
        Surface::Forest => "forest",
        Surface::Rock => "rock",
        Surface::Alpine => "alpine",
        Surface::Basalt => "basalt",
        Surface::Lava => "lava",
    }
}
