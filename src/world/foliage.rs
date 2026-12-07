//! Vegetation and rock scatter.
//!
//! Placement is derived from a hash of the candidate's grid coordinate rather
//! than a random sequence, so the same seed always produces the same forest and
//! any region can be recomputed later without replaying an RNG.
//!
//! A handful of mesh variants per plant type are generated once and shared by
//! every instance. Sharing handles is what lets Bevy batch thousands of plants
//! into a few draw calls; the variants stop that batching from looking like a
//! copy-paste job.

use bevy::camera::visibility::VisibilityRange;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use std::f32::consts::TAU;

use crate::util::{hash_grid, unit};

use super::WorldEntity;
use super::heightfield::{Heightfield, Surface, TerrainParams, WORLD_MIN, WORLD_SIZE};
use super::plants;

#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FoliageParams {
    /// Spacing of candidate positions in metres; smaller means denser.
    pub tree_spacing: f32,
    /// Fraction of candidates on valid ground that become trees.
    pub tree_density: f32,
    pub fern_spacing: f32,
    pub fern_density: f32,
    pub rock_spacing: f32,
    pub rock_density: f32,
    /// Treeline, as a fraction of peak altitude.
    pub treeline_fraction: f32,
    /// Above this altitude conifers replace palms.
    pub palm_max_altitude: f32,
    /// Steepest ground a tree will grow on, as deviation of the normal from up.
    pub max_tree_steepness: f32,
    /// Radius kept clear of plants around the drop zone, so the player never
    /// arrives inside a tree.
    pub clearing_radius: f32,
    /// Distance past which undergrowth stops being drawn. Ferns are dense and
    /// individually small, so drawing them to the horizon is wasted work.
    pub undergrowth_draw_distance: f32,
}

impl Default for FoliageParams {
    fn default() -> Self {
        Self {
            tree_spacing: 14.0,
            tree_density: 0.46,
            fern_spacing: 9.0,
            fern_density: 0.70,
            rock_spacing: 34.0,
            rock_density: 0.28,
            treeline_fraction: 0.60,
            palm_max_altitude: 62.0,
            max_tree_steepness: 0.38,
            clearing_radius: 11.0,
            undergrowth_draw_distance: 150.0,
        }
    }
}

#[derive(Component)]
pub struct Foliage;

/// A tree a hunter can climb. On the trunk entity; a palm's crown is its child,
/// so swaying the trunk sways the whole tree.
///
/// Andrew, 2026-12-03: "a hunter can climb a tree to escape, but large dinos
/// can shake the tree and make you fall out." This is what gives twenty
/// thousand trees a mechanical job — before it they were scenery that blocked
/// nothing.
#[derive(Component, Clone, Copy)]
pub struct Tree {
    /// The rotation it was planted with, so a shake can sway about it and
    /// put it back.
    pub planted: Quat,
}

/// What kind of tree, because they hide a hunter differently: a palm is a
/// bare trunk with a crown far overhead, a conifer is a skirt of foliage from
/// head height up with nothing below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeKind {
    Palm,
    Conifer,
}

/// One climbable tree, as the player and the creatures need to know it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeSpot {
    /// Where the trunk meets the ground.
    pub base: Vec3,
    /// Top of the tree above `base`.
    pub height: f32,
    pub entity: Entity,
    pub kind: TreeKind,
    /// The palm's trunk, or the conifer's lowest skirt, at its widest.
    pub radius: f32,
}

impl TreeSpot {
    /// How wide the tree is `up` metres above its base, or `None` where there
    /// is nothing to hide behind. Read off the meshes in `plants.rs`: a palm
    /// trunk tapers 0.30 to 0.18 of its base; a conifer is a trunk below its
    /// lowest skirt and foliage narrowing to a point above it.
    pub fn radius_at(&self, up: f32) -> Option<f32> {
        if up < 0.0 || up > self.height {
            return None;
        }
        let f = up / self.height.max(0.01);
        Some(match self.kind {
            TreeKind::Palm => self.radius * (1.0 - 0.4 * f),
            TreeKind::Conifer if f >= CONIFER_SKIRT => {
                self.radius * (1.0 - (f - CONIFER_SKIRT) / (1.0 - CONIFER_SKIRT))
            }
            TreeKind::Conifer => self.radius * plants::CONIFER_TRUNK,
        })
    }
}

/// Where a conifer's lowest skirt hangs, as a share of its height — the
/// mesh's first layer at 0.22, drooping a little. Below it, only the trunk.
const CONIFER_SKIRT: f32 = 0.18;

/// Metres per side of a cell of the trees' spatial index.
const CELL: f32 = 16.0;

/// Every tree on the island, rebuilt with it, plus a coarse grid over them.
///
/// The list is enough for the player looking for the nearest tree once, when
/// they press the climb key. Sight is the other thing: every animal, every
/// frame, asking whether any of ten thousand trees stands between it and the
/// hunter — which is what the grid is for.
#[derive(Resource, Default)]
pub struct Trees {
    pub spots: Vec<TreeSpot>,
    /// Indices into `spots` per cell, row-major from `WORLD_MIN`.
    grid: Vec<Vec<u32>>,
    cells: i32,
}

impl Trees {
    /// The nearest tree within `reach` of `at` that is tall enough to perch
    /// in at `perch` metres.
    pub fn climbable_near(&self, at: Vec2, reach: f32, min_height: f32) -> Option<TreeSpot> {
        self.spots
            .iter()
            .filter(|tree| tree.height >= min_height)
            .map(|tree| (tree.base.xz().distance(at), tree))
            .filter(|(distance, _)| *distance <= reach)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, tree)| *tree)
    }

    /// Rebuild the grid from `spots`. Called once the scatter is done.
    pub fn index(&mut self) {
        self.cells = (WORLD_SIZE / CELL).ceil() as i32;
        self.grid = vec![Vec::new(); (self.cells * self.cells) as usize];
        for (i, tree) in self.spots.iter().enumerate() {
            if let Some(cell) = self.cell_of(tree.base.xz()) {
                self.grid[cell].push(i as u32);
            }
        }
    }

    fn cell_coords(&self, at: Vec2) -> (i32, i32) {
        let c = (at - Vec2::splat(WORLD_MIN)) / CELL;
        (c.x.floor() as i32, c.y.floor() as i32)
    }

    fn cell_of(&self, at: Vec2) -> Option<usize> {
        let (i, j) = self.cell_coords(at);
        (i >= 0 && j >= 0 && i < self.cells && j < self.cells)
            .then(|| (j * self.cells + i) as usize)
    }

    /// Whether a tree stands between two eyes and hides one from the other.
    ///
    /// A tree blocks the line if it passes within the tree's width — plus
    /// `margin`, for the body around the eye — at the height the line is at
    /// as it passes. Only trees **between** the two ends count: one the
    /// hunter is leaning on from the near side hides nothing, one they are
    /// standing behind hides them. `except` is the tree the hunter is in,
    /// which never hides them — DESIGN.md: up a tree, they can see you.
    pub fn hides(&self, from: Vec3, to: Vec3, margin: f32, except: Option<Entity>) -> bool {
        if self.grid.is_empty() {
            return false;
        }
        let (a, b) = (from.xz(), to.xz());
        let span = b - a;
        let length_sq = span.length_squared();
        if length_sq < 1e-4 {
            return false;
        }
        // Every cell the segment's box touches, widened by one for trees
        // whose base is in the next cell but whose skirt reaches over.
        let (lo_i, lo_j) = self.cell_coords(a.min(b));
        let (hi_i, hi_j) = self.cell_coords(a.max(b));
        for j in (lo_j - 1).max(0)..=(hi_j + 1).min(self.cells - 1) {
            for i in (lo_i - 1).max(0)..=(hi_i + 1).min(self.cells - 1) {
                for &index in &self.grid[(j * self.cells + i) as usize] {
                    let tree = &self.spots[index as usize];
                    if Some(tree.entity) == except {
                        continue;
                    }
                    let centre = tree.base.xz();
                    let t = (centre - a).dot(span) / length_sq;
                    // Strictly between, with a little room at each end so a
                    // tree right at an eye is judged by which side it is on.
                    if t <= 0.0 || t >= 1.0 {
                        continue;
                    }
                    let closest = a + span * t;
                    let up = from.y + (to.y - from.y) * t - tree.base.y;
                    let Some(radius) = tree.radius_at(up) else {
                        continue;
                    };
                    if closest.distance(centre) < radius + margin {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// What a scatter pass produced, for the dev panel's readout.
#[derive(Clone, Copy, Default)]
pub struct ScatterStats {
    pub palms: usize,
    pub conifers: usize,
    pub ferns: usize,
    pub boulders: usize,
}

/// A palm is two entities: trunk and crown. The crown has to be seated on top
/// of a trunk that leans, so each variant records where its top ended up.
struct PalmVariant {
    trunk: Handle<Mesh>,
    crown: Handle<Mesh>,
    top: Vec3,
}

pub struct FoliagePlugin;

impl Plugin for FoliagePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FoliageParams>()
            .init_resource::<Trees>();
    }
}

/// Conifer variants, height and radius. Named because the height is also how
/// tall the tree is to climb.
const CONIFER_SIZES: [(f32, f32); 3] = [(11.0, 2.5), (14.0, 3.0), (17.0, 3.4)];

/// Scatter vegetation over a freshly generated heightfield. Called by the world
/// builder rather than registered as a system, so a rebuild gets a forest that
/// matches the terrain it was placed on in the same frame.
#[allow(clippy::too_many_arguments)]
pub(super) fn scatter(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    field: &Heightfield,
    terrain: &TerrainParams,
    params: &FoliageParams,
    drop_zone: Vec3,
    trees: &mut Vec<TreeSpot>,
) -> ScatterStats {
    trees.clear();
    // --- Mesh variants ---
    let palms: Vec<PalmVariant> = [7.5_f32, 9.5, 11.5, 13.5]
        .iter()
        .enumerate()
        .map(|(i, &height)| {
            let lean_dir = Vec2::from_angle(i as f32 * 1.7) * 0.9;
            PalmVariant {
                trunk: meshes.add(plants::palm_trunk(height, 0.30, 0.18, lean_dir)),
                crown: meshes.add(plants::palm_crown(11, 3.7, 0.46, 1.6, 0x50_0000 + i as u32)),
                top: plants::palm_top_offset(height, lean_dir),
            }
        })
        .collect();

    let conifers: Vec<Handle<Mesh>> = CONIFER_SIZES
        .iter()
        .map(|&(h, r)| meshes.add(plants::conifer(h, r, 3)))
        .collect();

    let ferns: Vec<Handle<Mesh>> = (0..4)
        .map(|i| meshes.add(plants::fern(6, 1.3, 0.27, 0x7e_0000 + i)))
        .collect();

    let boulder_mesh = meshes.add(Sphere::new(1.0).mesh().ico(1).unwrap());

    // --- Materials ---
    let bark = materials.add(StandardMaterial {
        base_color: Color::srgb(0.34, 0.27, 0.20),
        perceptual_roughness: 0.95,
        ..default()
    });
    // Fronds are thin ribbons, so they must light and show from both sides.
    let frond = materials.add(StandardMaterial {
        base_color: Color::srgb(0.21, 0.38, 0.16),
        perceptual_roughness: 0.80,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let needles = materials.add(StandardMaterial {
        // White: the conifer mesh paints its own needles and bark.
        base_color: Color::WHITE,
        perceptual_roughness: 0.85,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let fern_green = materials.add(StandardMaterial {
        base_color: Color::srgb(0.17, 0.35, 0.14),
        perceptual_roughness: 0.78,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let stone = materials.add(StandardMaterial {
        base_color: Color::srgb(0.38, 0.36, 0.34),
        perceptual_roughness: 0.80,
        ..default()
    });

    let treeline = terrain.max_altitude * params.treeline_fraction;
    let clearing = drop_zone.xz();
    let mut stats = ScatterStats::default();

    // --- Trees ---
    let steps = (WORLD_SIZE / params.tree_spacing) as i32;
    for j in 0..steps {
        for i in 0..steps {
            if unit(hash_grid(i, j, 0x7a11_0001)) > params.tree_density {
                continue;
            }

            // Jitter off the lattice, or the forest reads as an orchard.
            let Some((x, z, y)) = candidate(field, i, j, params.tree_spacing, 0x1111) else {
                continue;
            };

            if y < 2.0 || y > treeline {
                continue;
            }
            if 1.0 - field.normal_at(x, z).y > params.max_tree_steepness {
                continue;
            }
            if matches!(
                field.surface_at_world(x, z, terrain),
                Surface::Rock | Surface::Seabed | Surface::Alpine | Surface::Basalt | Surface::Lava
            ) {
                continue;
            }
            if Vec2::new(x, z).distance(clearing) < params.clearing_radius {
                continue;
            }

            let pick = hash_grid(i, j, 0x3333);
            let yaw = Quat::from_rotation_y(unit(hash_grid(i, j, 0x4444)) * TAU);
            let scale = 0.82 + unit(hash_grid(i, j, 0x5555)) * 0.46;
            let ground = Vec3::new(x, y, z);

            // Palms on the warm lowlands, conifers above; the altitude of the
            // transition is fuzzed so the boundary is not a visible contour.
            let blend = (unit(hash_grid(i, j, 0x6161)) - 0.5) * 22.0;
            if y < params.palm_max_altitude + blend {
                let variant = &palms[(pick as usize) % palms.len()];

                // The crown is a child of the trunk, sitting at the trunk's
                // top in the trunk's own frame — which is what the old
                // world-space placement worked out by hand — so a shake moves
                // both as one tree.
                let trunk = commands
                    .spawn((
                        Mesh3d(variant.trunk.clone()),
                        MeshMaterial3d(bark.clone()),
                        Transform {
                            translation: ground,
                            rotation: yaw,
                            scale: Vec3::splat(scale),
                        },
                        Tree { planted: yaw },
                        Foliage,
                        WorldEntity,
                    ))
                    .with_child((
                        Mesh3d(variant.crown.clone()),
                        MeshMaterial3d(frond.clone()),
                        Transform::from_translation(variant.top),
                        Foliage,
                    ))
                    .id();
                trees.push(TreeSpot {
                    base: ground,
                    height: variant.top.y * scale,
                    entity: trunk,
                    kind: TreeKind::Palm,
                    radius: 0.30 * scale,
                });
                stats.palms += 1;
            } else {
                let variant = (pick as usize) % conifers.len();
                let trunk = commands
                    .spawn((
                        Mesh3d(conifers[variant].clone()),
                        MeshMaterial3d(needles.clone()),
                        Transform {
                            translation: ground,
                            rotation: yaw,
                            scale: Vec3::splat(scale),
                        },
                        Tree { planted: yaw },
                        Foliage,
                        WorldEntity,
                    ))
                    .id();
                trees.push(TreeSpot {
                    base: ground,
                    height: CONIFER_SIZES[variant].0 * scale,
                    entity: trunk,
                    kind: TreeKind::Conifer,
                    radius: CONIFER_SIZES[variant].1 * scale,
                });
                stats.conifers += 1;
            }
        }
    }

    // --- Fern undergrowth ---
    // Concentrated in the humid, sheltered ground the Forest classification
    // already identifies: flat, low and away from rock.
    let steps = (WORLD_SIZE / params.fern_spacing) as i32;
    for j in 0..steps {
        for i in 0..steps {
            if unit(hash_grid(i, j, 0x5e24_0003)) > params.fern_density {
                continue;
            }

            let Some((x, z, y)) = candidate(field, i, j, params.fern_spacing, 0xa1a1) else {
                continue;
            };

            if y < 1.5 || y > treeline {
                continue;
            }
            if 1.0 - field.normal_at(x, z).y > 0.45 {
                continue;
            }

            // Thick in forest, sparse on open grass, absent elsewhere.
            let thinning = match field.surface_at_world(x, z, terrain) {
                Surface::Forest => 1.0,
                Surface::Grass => 0.55,
                _ => continue,
            };
            if unit(hash_grid(i, j, 0xb2b2)) > thinning {
                continue;
            }
            if Vec2::new(x, z).distance(clearing) < params.clearing_radius * 0.5 {
                continue;
            }

            commands.spawn((
                Mesh3d(ferns[(hash_grid(i, j, 0xc3c3) as usize) % ferns.len()].clone()),
                MeshMaterial3d(fern_green.clone()),
                Transform {
                    translation: Vec3::new(x, y, z),
                    rotation: Quat::from_rotation_y(unit(hash_grid(i, j, 0xd4d4)) * TAU),
                    scale: Vec3::splat(0.85 + unit(hash_grid(i, j, 0xe5e5)) * 0.95),
                },
                VisibilityRange::abrupt(0.0, params.undergrowth_draw_distance),
                // Undergrowth does not cast shadows: there are more ferns than
                // everything else combined, and every shadow cascade is another
                // pass over every caster. Measured, this does *not* move the
                // frame rate on the Intel UHD — shadows cost the same there
                // with 13,000 casters removed, so the bottleneck is fragment-
                // side shadow sampling rather than caster draw calls. Kept
                // because it is 13,000 fewer draws for no visual loss (fern
                // shadows are small, soft and underneath them), and the draw
                // budget will matter once creatures arrive.
                NotShadowCaster,
                Foliage,
                WorldEntity,
            ));
            stats.ferns += 1;
        }
    }

    // --- Boulders ---
    let steps = (WORLD_SIZE / params.rock_spacing) as i32;
    for j in 0..steps {
        for i in 0..steps {
            if unit(hash_grid(i, j, 0x5a11_0002)) > params.rock_density {
                continue;
            }

            let Some((x, z, y)) = candidate(field, i, j, params.rock_spacing, 0x6666) else {
                continue;
            };
            if y < 1.0 {
                continue;
            }

            let size = 0.6 + unit(hash_grid(i, j, 0x8888)) * 2.6;
            commands.spawn((
                Mesh3d(boulder_mesh.clone()),
                MeshMaterial3d(stone.clone()),
                Transform {
                    translation: Vec3::new(x, y + size * 0.35, z),
                    rotation: Quat::from_rotation_y(unit(hash_grid(i, j, 0x9999)) * TAU),
                    scale: Vec3::new(size, size * 0.72, size * 1.15),
                },
                Foliage,
                WorldEntity,
            ));
            stats.boulders += 1;
        }
    }

    stats
}

/// Jitter a lattice candidate off its grid position and look up its ground
/// height. Returns `None` for anything outside the world bounds.
pub(super) fn candidate(
    field: &Heightfield,
    i: i32,
    j: i32,
    spacing: f32,
    salt: u32,
) -> Option<(f32, f32, f32)> {
    let jx = (unit(hash_grid(i, j, salt)) - 0.5) * spacing;
    let jz = (unit(hash_grid(i, j, salt ^ 0x9e37)) - 0.5) * spacing;
    let x = WORLD_MIN + i as f32 * spacing + jx;
    let z = WORLD_MIN + j as f32 * spacing + jz;

    let limit = WORLD_SIZE * 0.5;
    if x.abs() >= limit || z.abs() >= limit {
        return None;
    }

    Some((x, z, field.height_at(x, z)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn island_of(kind: TreeKind, radius: f32, height: f32) -> Trees {
        let mut trees = Trees {
            spots: vec![TreeSpot {
                base: Vec3::new(100.0, 10.0, 50.0),
                height,
                entity: Entity::PLACEHOLDER,
                kind,
                radius,
            }],
            ..default()
        };
        trees.index();
        trees
    }

    /// Andrew, 2026-12-07: "hiding behind a tree should hide you from an
    /// animal." Standing behind a palm hides the hunter; leaning on it from
    /// the animal's side does not; and the tree the hunter has climbed hides
    /// them from nothing.
    #[test]
    fn a_trunk_hides_whoever_stands_behind_it() {
        let trees = island_of(TreeKind::Palm, 0.3, 10.0);
        let animal = Vec3::new(70.0, 13.0, 50.0);
        let behind = Vec3::new(100.6, 11.7, 50.1);
        let in_front = Vec3::new(99.4, 11.7, 50.1);
        let beside = Vec3::new(100.0, 11.7, 53.0);

        assert!(
            trees.hides(animal, behind, 0.2, None),
            "behind the trunk and still seen"
        );
        assert!(
            !trees.hides(animal, in_front, 0.2, None),
            "hidden by a trunk at your back"
        );
        assert!(
            !trees.hides(animal, beside, 0.2, None),
            "hidden by a trunk 3 m to one side"
        );

        let perched = Vec3::new(100.6, 16.0, 50.0);
        assert!(
            !trees.hides(animal, perched, 0.2, Some(Entity::PLACEHOLDER)),
            "up a tree, a carnivore can see you — the tree you are in is no cover",
        );
    }

    /// A conifer hides you behind its trunk, and from head height up with its
    /// foliage — but not under the skirt beside the trunk, where the mesh
    /// draws nothing. Cover has to be what the player can see is cover.
    #[test]
    fn a_conifer_hides_with_its_trunk_and_foliage_and_not_beside_them() {
        let trees = island_of(TreeKind::Conifer, 3.0, 12.0);
        let hunter = Vec3::new(130.0, 11.7, 50.0);
        // Lines passing the trunk 1 m off the ground: straight through it,
        // and 1.5 m to one side of it, under the skirt.
        let through_trunk = Vec3::new(70.0, 10.3, 50.0);
        let beside_trunk = Vec3::new(70.0, 10.3, 53.0);
        // And one passing it 5 m up, through the foliage.
        let high = Vec3::new(70.0, 18.3, 50.0);
        assert!(
            trees.hides(through_trunk, hunter, 0.2, None),
            "seen through a trunk"
        );
        assert!(
            !trees.hides(beside_trunk, hunter, 0.2, None),
            "hidden by empty air under a skirt"
        );
        assert!(
            trees.hides(high, hunter, 0.2, None),
            "seen straight through a conifer's foliage"
        );
    }
}
