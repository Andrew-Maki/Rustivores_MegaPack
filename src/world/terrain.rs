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

/// Metres a skirt hangs below the deepest gap it has to cover. A skirt
/// exactly as deep as the gap would leave the gap's last pixel to rounding.
const SKIRT_MARGIN: f32 = 0.25;

/// Rendering knobs for the terrain, as opposed to its shape.
///
/// A `Resource` because these are the main performance levers, and the quality
/// presets drive them: all four LOD meshes are built up front, so changing the
/// distances is applied live with no re-meshing.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TerrainRenderParams {
    /// Distance in metres at which each LOD takes over. Generous by default
    /// because differing LODs used to leave hairline cracks at chunk borders.
    /// Since 2026-12-11 every chunk hangs a skirt deep enough to close them
    /// (`skirt_depth`, tested), so pulling these in now costs detail only,
    /// not seams.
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
    material: Handle<super::ground::GroundMaterial>,
    field: &Heightfield,
    params: &TerrainParams,
) -> usize {
    // One shared material for all chunks, tinted per-vertex and textured
    // per surface (`ground.rs`). Sharing the handle is what lets Bevy batch
    // the chunk draws.
    for cj in 0..CHUNKS_PER_SIDE {
        for ci in 0..CHUNKS_PER_SIDE {
            let skirt = skirt_depth(field, ci, cj);
            let lods = LOD_STRIDES
                .map(|stride| meshes.add(build_chunk_mesh(field, params, ci, cj, stride, skirt)));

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

/// Build one chunk at one stride, with a skirt `skirt` metres deep round its
/// edge. Positions are world-space so the entity needs no transform and its
/// culling bounds come out tight automatically.
fn build_chunk_mesh(
    field: &Heightfield,
    params: &TerrainParams,
    ci: usize,
    cj: usize,
    stride: usize,
    skirt: f32,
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
            // Per-vertex mottle alone is invisible past a few metres, because
            // it varies faster than the 4 m grid can show. This second, much
            // coarser octave is what the middle distance actually reads: broad
            // soft patches of lighter and darker ground, roughly 100 m across.
            let patch = 1.0 + params.ground_variation * (patch_tint(gi, gj) - 0.5);
            colors.push([
                albedo.red * tint * patch,
                albedo.green * tint * patch,
                albedo.blue * tint * patch,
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

    // The skirt: a strip hanging straight down from each edge, lit and
    // coloured as the ground it hangs from. Where a neighbour is drawn at a
    // different LOD the two edges disagree and the sky showed through
    // between them; now the gap is filled with something the colour of the
    // ground. Both windings, because which face is seen through a crack
    // depends on which side of it the camera is.
    let last = quads;
    let edges: [Vec<usize>; 4] = [
        (0..=last).collect(),
        (0..=last).map(|vi| last * verts_per_side + vi).collect(),
        (0..=last).map(|vj| vj * verts_per_side).collect(),
        (0..=last).map(|vj| vj * verts_per_side + last).collect(),
    ];
    for edge in edges {
        let hung = positions.len() as u32;
        for &top in &edge {
            let [x, y, z] = positions[top];
            positions.push([x, y - skirt, z]);
            normals.push(normals[top]);
            colors.push(colors[top]);
            uvs.push(uvs[top]);
        }
        for k in 0..edge.len() - 1 {
            let (a, b) = (edge[k] as u32, edge[k + 1] as u32);
            let (a_low, b_low) = (hung + k as u32, hung + k as u32 + 1);
            indices.extend_from_slice(&[a, a_low, b, b, a_low, b_low]);
            indices.extend_from_slice(&[a, b, a_low, b, b_low, a_low]);
        }
    }

    // RENDER_WORLD only: nothing CPU-side queries these meshes, because
    // collision and placement sample the heightfield directly instead.
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_indices(Indices::U32(indices))
}

/// How deep a chunk's skirt must hang: the widest a crack along any of its
/// edges can open, between any two LODs, plus a margin. Every LOD shares the
/// chunk's corners and samples its edges at a coarser stride, so along an
/// edge each LOD is a straight-line interpolation of the true heights at its
/// own stride — and the crack between two of them is the difference between
/// those two lines. Measured, not guessed: a flat beach needs centimetres, a
/// cliff edge several metres, and one depth for all would either leave the
/// cliff cracked or hang a needless wall under every beach.
fn skirt_depth(field: &Heightfield, ci: usize, cj: usize) -> f32 {
    let (base_i, base_j) = (ci * CHUNK_CELLS, cj * CHUNK_CELLS);
    // Height along an edge, `t` cells from its start, as drawn at `stride`.
    let drawn = |at: &dyn Fn(usize) -> f32, t: usize, stride: usize| {
        let before = t / stride * stride;
        let after = (before + stride).min(CHUNK_CELLS);
        if after == before {
            return at(before);
        }
        let share = (t - before) as f32 / (after - before) as f32;
        at(before) + (at(after) - at(before)) * share
    };
    let edges: [&dyn Fn(usize) -> f32; 4] = [
        &|t| field.at(base_i + t, base_j),
        &|t| field.at(base_i + t, base_j + CHUNK_CELLS),
        &|t| field.at(base_i, base_j + t),
        &|t| field.at(base_i + CHUNK_CELLS, base_j + t),
    ];
    let mut widest = 0.0f32;
    for at in edges {
        for t in 0..=CHUNK_CELLS {
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            for stride in LOD_STRIDES {
                let y = drawn(at, t, stride);
                low = low.min(y);
                high = high.max(y);
            }
            widest = widest.max(high - low);
        }
    }
    widest + SKIRT_MARGIN
}

/// Smooth low-frequency value noise over the terrain grid, in 0..1.
///
/// Hashes a lattice 25 cells (100 m) across and smoothstep-interpolates
/// between the corners. Deliberately not the `noise` crate's Perlin: this runs
/// once per vertex per chunk per LOD at build time, and four hashes and a
/// couple of lerps are enough for soft blotches of colour. Being a pure
/// function of the grid coordinate, it also matches across chunk boundaries
/// and across LOD levels for free.
fn patch_tint(gi: usize, gj: usize) -> f32 {
    const CELLS: f32 = 25.0;

    let fx = gi as f32 / CELLS;
    let fz = gj as f32 / CELLS;
    let (x0, z0) = (fx.floor(), fz.floor());
    let (tx, tz) = (fx - x0, fz - z0);

    // Smoothstep, so the patches have no visible lattice creases.
    let sx = tx * tx * (3.0 - 2.0 * tx);
    let sz = tz * tz * (3.0 - 2.0 * tz);

    let corner = |di: i32, dj: i32| unit(hash_grid(x0 as i32 + di, z0 as i32 + dj, 0x51ed_2b07));

    let top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * sx;
    let bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * sx;
    top + (bottom - top) * sz
}

fn update_chunk_lod(
    params: Res<TerrainRenderParams>,
    camera: Single<&Transform, (With<Camera3d>, Without<crate::photos::PhotoCamera>)>,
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
        Surface::Tundra => "tundra",
        Surface::Redrock => "red rock",
        Surface::Hardpan => "hardpan",
        Surface::Wash => "dry wash",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::render::mesh::VertexAttributeValues;

    /// The drawn height of a chunk mesh's edge, read off the mesh itself:
    /// the ground vertices lying on the line `across == at`, as (along, y),
    /// in order. `x_line` picks a line of constant x, otherwise of constant z.
    fn edge_of(mesh: &Mesh, stride: usize, x_line: bool, at: f32) -> Vec<(f32, f32)> {
        let Some(VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("a chunk has positions");
        };
        let ground = (CHUNK_CELLS / stride + 1).pow(2);
        let mut edge: Vec<(f32, f32)> = positions[..ground]
            .iter()
            .filter(|[x, _, z]| ((if x_line { *x } else { *z }) - at).abs() < 1e-3)
            .map(|[x, y, z]| (if x_line { *z } else { *x }, *y))
            .collect();
        edge.sort_by(|a, b| a.0.total_cmp(&b.0));
        edge
    }

    fn height_on(edge: &[(f32, f32)], along: f32) -> f32 {
        let after = edge
            .iter()
            .position(|(it, _)| *it >= along - 1e-3)
            .expect("on the edge");
        if after == 0 || (edge[after].0 - along).abs() < 1e-3 {
            return edge[after].1;
        }
        let (a, b) = (edge[after - 1], edge[after]);
        a.1 + (b.1 - a.1) * (along - a.0) / (b.0 - a.0)
    }

    /// Two neighbouring chunks drawn at any two LODs leave a crack along
    /// their shared edge wherever the coarse one cuts a corner, and the sky
    /// showed through it. Whichever side is higher there must hang a skirt
    /// at least that far down. Read off the real meshes, across a row and a
    /// column of chunks through the middle of the real island — cliffs,
    /// beaches and all — at every pair of LODs.
    #[test]
    fn a_skirt_closes_every_crack_between_lods() {
        let params = TerrainParams::default();
        let field = Heightfield::generate(&params);
        let mid = CHUNKS_PER_SIDE / 2;
        let chunk = CHUNK_CELLS as f32 * GRID_SPACING;
        let mut widest = 0.0f32;
        for (x_line, pairs) in [
            (
                true,
                (0..CHUNKS_PER_SIDE - 1)
                    .map(|c| ((c, mid), (c + 1, mid)))
                    .collect::<Vec<_>>(),
            ),
            (
                false,
                (0..CHUNKS_PER_SIDE - 1)
                    .map(|c| ((mid, c), (mid, c + 1)))
                    .collect(),
            ),
        ] {
            for ((ai, aj), (bi, bj)) in pairs {
                let line = WORLD_MIN + if x_line { bi } else { bj } as f32 * chunk;
                let (skirt_a, skirt_b) = (skirt_depth(&field, ai, aj), skirt_depth(&field, bi, bj));
                for sa in LOD_STRIDES {
                    for sb in LOD_STRIDES {
                        let a = build_chunk_mesh(&field, &params, ai, aj, sa, skirt_a);
                        let b = build_chunk_mesh(&field, &params, bi, bj, sb, skirt_b);
                        let (edge_a, edge_b) =
                            (edge_of(&a, sa, x_line, line), edge_of(&b, sb, x_line, line));
                        for &(along, _) in edge_a.iter().chain(&edge_b) {
                            let (ya, yb) = (height_on(&edge_a, along), height_on(&edge_b, along));
                            let (gap, skirt) = if ya > yb {
                                (ya - yb, skirt_a)
                            } else {
                                (yb - ya, skirt_b)
                            };
                            widest = widest.max(gap);
                            assert!(
                                gap <= skirt,
                                "a {gap:.2} m crack at {along:.0} on the line at {line:.0}, \
                                 strides {sa} and {sb}, against a {skirt:.2} m skirt",
                            );
                        }
                    }
                }
            }
        }
        // And there were cracks to close: a flat island would pass this
        // without a skirt at all.
        assert!(widest > 0.5, "the widest crack was only {widest:.2} m");
    }
}
