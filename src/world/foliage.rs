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
use super::heightfield::{
    Biome, Heightfield, Surface, TerrainParams, WORLD_MIN, WORLD_SIZE, lattice_noise,
};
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
    /// The glacier island's trees: snow-laden conifers only, in scattered
    /// stands on the tundra. Fraction of candidates inside a stand that
    /// become a tree, in place of `tree_density`.
    pub glacier_tree_density: f32,
    /// Share of the glacier's tundra that lies inside a stand at all.
    pub glacier_stand_cover: f32,
    /// Boulders on the glacier, in place of `rock_density`: erratics the ice
    /// left behind, so more of them and bigger.
    pub glacier_rock_density: f32,
    /// The badlands' oases: fraction of tree candidates on their green that
    /// become a palm. Thicker than the tropical island's: an oasis is a
    /// grove.
    pub oasis_tree_density: f32,
    /// The badlands' open ground: fraction of tree candidates on the hardpan
    /// and in the dry beds that become a cycad, a short thick trunk under a
    /// crown of stiff fronds. Too low to climb; cover for a crouching hunter.
    pub cycad_density: f32,
    /// Fraction of undergrowth candidates on the hardpan and the dry beds
    /// that grow a dusty scrub bush, cover for a crouching hunter.
    pub scrub_density: f32,
    /// Boulders on the badlands, in place of `rock_density`: red rock fallen
    /// off the mesas.
    pub badlands_rock_density: f32,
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
            glacier_tree_density: 0.40,
            glacier_stand_cover: 0.30,
            glacier_rock_density: 0.60,
            oasis_tree_density: 0.62,
            cycad_density: 0.07,
            scrub_density: 0.10,
            badlands_rock_density: 0.50,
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

/// A fern's reach from its crown at unit scale, in metres.
const FERN_REACH: f32 = 1.0;

/// Metres per side of a cell of the cover's spatial index.
const CELL: f32 = 16.0;

/// A coarse grid over points on the island, for asking which of thousands of
/// things lie near a sight line without testing all of them.
#[derive(Default)]
struct Grid {
    /// Indices into the owner's list, per cell, row-major from `WORLD_MIN`.
    cells: Vec<Vec<u32>>,
    side: i32,
}

impl Grid {
    fn build(points: impl Iterator<Item = Vec2>) -> Self {
        let side = (WORLD_SIZE / CELL).ceil() as i32;
        let mut grid = Self {
            cells: vec![Vec::new(); (side * side) as usize],
            side,
        };
        for (i, at) in points.enumerate() {
            let (x, z) = grid.coords(at);
            if x >= 0 && z >= 0 && x < side && z < side {
                grid.cells[(z * side + x) as usize].push(i as u32);
            }
        }
        grid
    }

    fn coords(&self, at: Vec2) -> (i32, i32) {
        let c = (at - Vec2::splat(WORLD_MIN)) / CELL;
        (c.x.floor() as i32, c.y.floor() as i32)
    }

    /// Everything filed in a cell the segment's box touches, widened by one
    /// cell for things whose centre is next door but whose edge reaches over.
    fn near(&self, a: Vec2, b: Vec2) -> impl Iterator<Item = usize> + '_ {
        let (lo_i, lo_j) = self.coords(a.min(b));
        let (hi_i, hi_j) = self.coords(a.max(b));
        let side = self.side;
        let rows = (lo_j - 1).max(0)..=(hi_j + 1).min(side - 1);
        rows.flat_map(move |j| {
            ((lo_i - 1).max(0)..=(hi_i + 1).min(side - 1))
                .flat_map(move |i| self.cells[(j * side + i) as usize].iter())
        })
        .map(|&index| index as usize)
    }
}

/// Every tree on the island, rebuilt with it, plus a coarse grid over them.
///
/// The list is enough for the player looking for the nearest tree once, when
/// they press the climb key. Sight is the other thing: every animal, every
/// frame, asking whether any of ten thousand trees stands between it and the
/// hunter — which is what the grid is for.
#[derive(Resource, Default)]
pub struct Trees {
    pub spots: Vec<TreeSpot>,
    grid: Grid,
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
        self.grid = Grid::build(self.spots.iter().map(|tree| tree.base.xz()));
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
        self.hiding(from, to, margin, except).is_some()
    }

    /// The tree that [`hides`](Self::hides) the line, if one does — for a
    /// self-test to say *which* tree was in the way.
    pub fn hiding(
        &self,
        from: Vec3,
        to: Vec3,
        margin: f32,
        except: Option<Entity>,
    ) -> Option<&TreeSpot> {
        self.grid
            .near(from.xz(), to.xz())
            .map(|index| &self.spots[index])
            .find(|tree| {
                Some(tree.entity) != except
                    && blocks(from, to, tree.base, margin, |up| tree.radius_at(up))
            })
    }

    /// How far along the line from `from` to `to`, as a share of it, it
    /// first runs into a trunk or a conifer's skirts — what the
    /// rangefinder's laser stops on. `None` if it reaches `to` clear.
    pub fn first_along(&self, from: Vec3, to: Vec3) -> Option<f32> {
        first_along(&self.grid, from, to, |index| {
            let tree = &self.spots[index];
            crossing(from, to, tree.base, |up| tree.radius_at(up))
        })
    }
}

/// The first of the things filed in `grid` the line from `from` to `to`
/// runs into, by `cross` — each a share of the line — searching the line a
/// short stretch at a time, so a long line asks a few cells along it rather
/// than every cell of the box round it.
fn first_along(
    grid: &Grid,
    from: Vec3,
    to: Vec3,
    cross: impl Fn(usize) -> Option<f32>,
) -> Option<f32> {
    let stretch = CELL * 2.0;
    let pieces = (from.xz().distance(to.xz()) / stretch).ceil().max(1.0) as usize;
    let mut found: Option<f32> = None;
    for piece in 0..pieces {
        let a = from.lerp(to, piece as f32 / pieces as f32);
        let b = from.lerp(to, (piece + 1) as f32 / pieces as f32);
        let here = grid
            .near(a.xz(), b.xz())
            .filter_map(&cross)
            .reduce(f32::min);
        found = match (found, here) {
            (Some(was), Some(now)) => Some(was.min(now)),
            (was, now) => was.or(now),
        };
        // One more stretch after the first find: something filed a cell on
        // can cross the line sooner than what was found here.
        if found.is_some_and(|at| at * pieces as f32 <= piece as f32) {
            break;
        }
    }
    found
}

/// Where the line from `from` to `to` goes into something standing at
/// `base`, `radius_at(up)` wide at each height above it, as a share of the
/// line — near enough: it is judged at the line's closest approach to the
/// thing's axis and backed off by the half-chord there. `None` if it misses.
fn crossing(
    from: Vec3,
    to: Vec3,
    base: Vec3,
    radius_at: impl Fn(f32) -> Option<f32>,
) -> Option<f32> {
    let (a, span) = (from.xz(), to.xz() - from.xz());
    let length_sq = span.length_squared();
    if length_sq < 1e-4 {
        return None;
    }
    let centre = base.xz();
    let t = (centre - a).dot(span) / length_sq;
    if !(0.0..=1.0).contains(&t) {
        return None;
    }
    let up = from.y + (to.y - from.y) * t - base.y;
    let radius = radius_at(up)?;
    let miss = (a + span * t).distance(centre);
    if miss >= radius {
        return None;
    }
    let half_chord = (radius * radius - miss * miss).sqrt();
    Some((t - half_chord / length_sq.sqrt()).max(0.0))
}

/// Whether something standing at `base`, `radius_at(up)` wide at each height
/// above it, lies across the line from `from` to `to`, strictly between them.
fn blocks(
    from: Vec3,
    to: Vec3,
    base: Vec3,
    margin: f32,
    radius_at: impl Fn(f32) -> Option<f32>,
) -> bool {
    let (a, span) = (from.xz(), to.xz() - from.xz());
    let length_sq = span.length_squared();
    if length_sq < 1e-4 {
        return false;
    }
    let centre = base.xz();
    let t = (centre - a).dot(span) / length_sq;
    // Strictly between, so a thing right at an eye is judged by which side of
    // it the eye is on.
    if t <= 0.0 || t >= 1.0 {
        return false;
    }
    let up = from.y + (to.y - from.y) * t - base.y;
    radius_at(up).is_some_and(|radius| (a + span * t).distance(centre) < radius + margin)
}

/// A boulder: an ellipsoid, as drawn — an icosphere scaled `size` across,
/// `0.72 size` tall and centred `0.35 size` up, so most of it is above ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rock {
    /// The ground under its centre.
    pub base: Vec3,
    pub size: f32,
}

impl Rock {
    /// How wide it is `up` metres above `base`. The horizontal radius is the
    /// smaller of the two it was scaled by, so cover is never promised where
    /// a rotated rock might not give it.
    pub fn radius_at(&self, up: f32) -> Option<f32> {
        let along = (up - 0.35 * self.size) / (0.72 * self.size);
        (along.abs() < 1.0).then(|| self.size * (1.0 - along * along).sqrt())
    }
}

/// A fern, as far as hiding in it goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fern {
    pub base: Vec3,
    /// How far its fronds reach out, measured off the drawn mesh.
    pub radius: f32,
}

/// The cover that is not a tree: boulders, which hide anyone behind them as
/// drawn, and ferns, which hide only a crouched hunter.
#[derive(Resource, Default)]
pub struct Cover {
    pub rocks: Vec<Rock>,
    pub ferns: Vec<Fern>,
    rock_grid: Grid,
    fern_grid: Grid,
}

impl Cover {
    /// Cover made of these, indexed and ready to ask.
    #[cfg(test)]
    pub fn of(rocks: Vec<Rock>, ferns: Vec<Fern>) -> Self {
        let mut cover = Self {
            rocks,
            ferns,
            ..default()
        };
        cover.index();
        cover
    }

    /// Rebuild both grids. Called once the scatter is done.
    pub fn index(&mut self) {
        self.rock_grid = Grid::build(self.rocks.iter().map(|rock| rock.base.xz()));
        self.fern_grid = Grid::build(self.ferns.iter().map(|fern| fern.base.xz()));
    }

    /// Whether a boulder lies across the line between two eyes.
    pub fn rock_hides(&self, from: Vec3, to: Vec3, margin: f32) -> bool {
        self.rock_grid.near(from.xz(), to.xz()).any(|index| {
            let rock = &self.rocks[index];
            blocks(from, to, rock.base, margin, |up| rock.radius_at(up))
        })
    }

    /// How far along the line, as a share of it, it first runs into a
    /// boulder: [`Trees::first_along`] for the rocks.
    pub fn first_rock_along(&self, from: Vec3, to: Vec3) -> Option<f32> {
        first_along(&self.rock_grid, from, to, |index| {
            let rock = &self.rocks[index];
            crossing(from, to, rock.base, |up| rock.radius_at(up))
        })
    }

    /// Whether a crouched hunter at `hunter`, seen from `watcher`, is in the
    /// ferns: inside one, or with one on the line within `reach` metres in
    /// front of them. Andrew, 2026-12-07: "hide you only when crouched" — so
    /// it is a rule, not a height test. The drawn ferns stand 0.5–1.4 m and a
    /// crouched eye is at 1.05 m, so geometry would hide the hunter in some
    /// ferns and not others for no reason the player could see.
    pub fn in_the_ferns(&self, watcher: Vec3, hunter: Vec3, reach: f32) -> bool {
        let (a, b) = (watcher.xz(), hunter.xz());
        let span = b - a;
        let length = span.length();
        if length < 1e-3 {
            return false;
        }
        let towards = span / length;
        // Only the last `reach` metres of the line matter, so only that end's
        // cells are searched.
        let near_end = b - towards * reach.min(length);
        self.fern_grid.near(near_end, b).any(|index| {
            let fern = &self.ferns[index];
            let centre = fern.base.xz();
            if centre.distance(b) <= fern.radius {
                return true;
            }
            // How far in front of the hunter, along the line, and how far off
            // it.
            let ahead = (b - centre).dot(towards);
            ahead > 0.0 && ahead <= reach && (b - towards * ahead).distance(centre) <= fern.radius
        })
    }
}

/// What a scatter pass produced, for the dev panel's readout.
#[derive(Clone, Copy, Default)]
pub struct ScatterStats {
    pub palms: usize,
    pub conifers: usize,
    pub ferns: usize,
    pub boulders: usize,
    /// The badlands' cycads and scrub, which are cover but not trees.
    pub cycads: usize,
    pub scrub: usize,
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
            .init_resource::<Trees>()
            .init_resource::<Cover>();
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
    cover: &mut Cover,
) -> ScatterStats {
    trees.clear();
    cover.rocks.clear();
    cover.ferns.clear();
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

    let glacier = terrain.biome == Biome::Glacier;
    let badlands = terrain.biome == Biome::Badlands;
    // The badlands' cycads: a palm's crown of shorter, stiffer fronds on a
    // stump of a trunk.
    let cycads: Vec<PalmVariant> = [1.1_f32, 1.6, 2.2]
        .iter()
        .enumerate()
        .map(|(i, &height)| {
            let lean_dir = Vec2::from_angle(i as f32 * 2.3) * 0.25;
            PalmVariant {
                trunk: meshes.add(plants::palm_trunk(height, 0.36, 0.28, lean_dir)),
                crown: meshes.add(plants::palm_crown(15, 1.7, 0.28, 0.7, 0xC1_CAD0 + i as u32)),
                top: plants::palm_top_offset(height, lean_dir),
            }
        })
        .collect();
    let conifers: Vec<Handle<Mesh>> = CONIFER_SIZES
        .iter()
        .map(|&(h, r)| {
            meshes.add(if glacier {
                plants::snowy_conifer(h, r, 3)
            } else {
                plants::conifer(h, r, 3)
            })
        })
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
        // The glacier's erratics are paler, frost-rimed granite; the
        // badlands' are the red sandstone of the mesas they fell from.
        base_color: if glacier {
            Color::srgb(0.47, 0.47, 0.48)
        } else if badlands {
            Color::srgb(0.55, 0.29, 0.18)
        } else {
            Color::srgb(0.38, 0.36, 0.34)
        },
        perceptual_roughness: 0.80,
        ..default()
    });
    let cycad_bark = materials.add(StandardMaterial {
        base_color: Color::srgb(0.30, 0.25, 0.19),
        perceptual_roughness: 0.95,
        ..default()
    });
    let cycad_frond = materials.add(StandardMaterial {
        base_color: Color::srgb(0.15, 0.29, 0.12),
        perceptual_roughness: 0.6,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let scrub = materials.add(StandardMaterial {
        base_color: Color::srgb(0.40, 0.43, 0.31),
        perceptual_roughness: 0.9,
        double_sided: true,
        cull_mode: None,
        ..default()
    });

    let treeline = terrain.max_altitude * params.treeline_fraction;
    let clearing = drop_zone.xz();
    let mut stats = ScatterStats::default();
    let tree_density = if glacier {
        params.glacier_tree_density
    } else if badlands {
        params.oasis_tree_density.max(params.cycad_density)
    } else {
        params.tree_density
    };

    // --- Trees ---
    let steps = (WORLD_SIZE / params.tree_spacing) as i32;
    for j in 0..steps {
        for i in 0..steps {
            let roll = unit(hash_grid(i, j, 0x7a11_0001));
            if roll > tree_density {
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
            let surface = field.surface_at_world(x, z, terrain);
            if glacier {
                // Only on tundra, and only inside a stand: a few dark clumps
                // across open ground, not a forest.
                if surface != Surface::Tundra
                    || lattice_noise(x, z, 150.0, 0x57a4_d001) < 1.0 - params.glacier_stand_cover
                {
                    continue;
                }
            } else if badlands {
                // Palms in the oases, a cycad here and there on the open
                // ground, nothing on the rock.
                match surface {
                    Surface::Grass | Surface::Forest if roll <= params.oasis_tree_density => {}
                    Surface::Hardpan | Surface::Wash if roll <= params.cycad_density => {
                        if Vec2::new(x, z).distance(clearing) < params.clearing_radius {
                            continue;
                        }
                        let variant = &cycads[(hash_grid(i, j, 0x3333) as usize) % cycads.len()];
                        let yaw = Quat::from_rotation_y(unit(hash_grid(i, j, 0x4444)) * TAU);
                        let scale = 0.8 + unit(hash_grid(i, j, 0x5555)) * 0.5;
                        let ground = Vec3::new(x, y, z);
                        commands
                            .spawn((
                                Mesh3d(variant.trunk.clone()),
                                MeshMaterial3d(cycad_bark.clone()),
                                Transform {
                                    translation: ground,
                                    rotation: yaw,
                                    scale: Vec3::splat(scale),
                                },
                                Foliage,
                                WorldEntity,
                            ))
                            .with_child((
                                Mesh3d(variant.crown.clone()),
                                MeshMaterial3d(cycad_frond.clone()),
                                Transform::from_translation(variant.top),
                                Foliage,
                            ));
                        // A crouching hunter hides in one as in a fern.
                        cover.ferns.push(Fern {
                            base: ground,
                            radius: 1.4 * scale,
                        });
                        stats.cycads += 1;
                        continue;
                    }
                    _ => continue,
                }
            } else if matches!(
                surface,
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
            // A glacier has no warm lowland, and an oasis is all palms.
            let blend = (unit(hash_grid(i, j, 0x6161)) - 0.5) * 22.0;
            if !glacier && (badlands || y < params.palm_max_altitude + blend) {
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

            // Thick in forest, sparse on open grass, absent elsewhere — which
            // includes the glacier's tundra: no ferns on an ice-age island.
            // The badlands' open ground grows the odd dusty scrub bush.
            let surface = field.surface_at_world(x, z, terrain);
            if badlands && matches!(surface, Surface::Hardpan | Surface::Wash) {
                if unit(hash_grid(i, j, 0xb2b2))
                    > params.scrub_density / params.fern_density.max(0.01)
                    || Vec2::new(x, z).distance(clearing) < params.clearing_radius * 0.5
                {
                    continue;
                }
                let size = 0.5 + unit(hash_grid(i, j, 0xe5e5)) * 0.45;
                commands.spawn((
                    Mesh3d(ferns[(hash_grid(i, j, 0xc3c3) as usize) % ferns.len()].clone()),
                    MeshMaterial3d(scrub.clone()),
                    Transform {
                        translation: Vec3::new(x, y, z),
                        rotation: Quat::from_rotation_y(unit(hash_grid(i, j, 0xd4d4)) * TAU),
                        scale: Vec3::new(size, size * 0.8, size),
                    },
                    VisibilityRange::abrupt(0.0, params.undergrowth_draw_distance),
                    NotShadowCaster,
                    Foliage,
                    WorldEntity,
                ));
                cover.ferns.push(Fern {
                    base: Vec3::new(x, y, z),
                    radius: FERN_REACH * size,
                });
                stats.scrub += 1;
                continue;
            }
            let thinning = match surface {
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

            let fern_scale = 0.85 + unit(hash_grid(i, j, 0xe5e5)) * 0.95;
            commands.spawn((
                Mesh3d(ferns[(hash_grid(i, j, 0xc3c3) as usize) % ferns.len()].clone()),
                MeshMaterial3d(fern_green.clone()),
                Transform {
                    translation: Vec3::new(x, y, z),
                    rotation: Quat::from_rotation_y(unit(hash_grid(i, j, 0xd4d4)) * TAU),
                    scale: Vec3::splat(fern_scale),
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
            cover.ferns.push(Fern {
                base: Vec3::new(x, y, z),
                // The fronds are 1.3 m at a 20–50° rise, drooping at the tip:
                // about a metre out from the crown at unit scale.
                radius: FERN_REACH * fern_scale,
            });
            stats.ferns += 1;
        }
    }

    // --- Boulders ---
    let rock_density = if glacier {
        params.glacier_rock_density
    } else if badlands {
        params.badlands_rock_density
    } else {
        params.rock_density
    };
    // Erratics run larger than the tropical island's boulders, and the
    // badlands' fallen blocks nearly as large.
    let rock_spread = if glacier {
        3.6
    } else if badlands {
        3.0
    } else {
        2.6
    };
    let steps = (WORLD_SIZE / params.rock_spacing) as i32;
    for j in 0..steps {
        for i in 0..steps {
            if unit(hash_grid(i, j, 0x5a11_0002)) > rock_density {
                continue;
            }

            let Some((x, z, y)) = candidate(field, i, j, params.rock_spacing, 0x6666) else {
                continue;
            };
            if y < 1.0 {
                continue;
            }

            let size = 0.6 + unit(hash_grid(i, j, 0x8888)) * rock_spread;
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
            cover.rocks.push(Rock {
                base: Vec3::new(x, y, z),
                size,
            });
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
    // Nothing grows on a compound's pad: no trees through the walls or the
    // roof, and a cleared field round the stockade, which is what one is.
    // Asked here because every scatter — trees, ferns, boulders and the
    // grass that follows the camera — draws its candidates from this.
    if field.on_pad(Vec2::new(x, z)) {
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
