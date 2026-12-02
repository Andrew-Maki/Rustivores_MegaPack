//! The island heightfield.
//!
//! Generated once into a regular grid, then read by everything else: terrain
//! meshing, player collision, foliage placement, and later the minimap. Keeping
//! one authoritative grid rather than re-evaluating noise per consumer means
//! chunk edges cannot disagree about where the ground is, which is the usual
//! source of seams and of players falling through the world.

use bevy::prelude::*;
use noise::{Fbm, MultiFractal, NoiseFn, Perlin};
use serde::{Deserialize, Serialize};

use crate::util::{hash3, unit};

/// Island extent in metres, square and centred on the origin.
///
/// 3 km. Cost scales with the square of this: grid memory, generation time and
/// foliage count all go up together, so it is not a free knob — which is why it
/// is a decision in DESIGN.md rather than a slider.
pub const WORLD_SIZE: f32 = 3072.0;
/// Distance between grid samples in metres.
pub const GRID_SPACING: f32 = 4.0;
/// Grid cells per side (`WORLD_SIZE / GRID_SPACING`).
pub const GRID_CELLS: usize = 768;
/// Grid samples per side.
pub const GRID_VERTS: usize = GRID_CELLS + 1;
/// World-space coordinate of grid sample 0 on both axes.
pub const WORLD_MIN: f32 = -WORLD_SIZE * 0.5;
/// Water surface altitude.
pub const SEA_LEVEL: f32 = 0.0;

/// Everything that shapes the island. Lives as a resource so the dev panel can
/// drive it with sliders and trigger a regenerate — no source edits, ever.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TerrainParams {
    pub seed: u32,
    /// Peak altitude in metres before the coastal mask is applied.
    pub max_altitude: f32,
    /// Rolling landmass shape.
    pub base_frequency: f64,
    pub base_octaves: usize,
    /// Sharp mountain ridges layered on top of the base shape.
    pub ridge_frequency: f64,
    pub ridge_octaves: usize,
    pub ridge_strength: f32,
    /// High-frequency roughness. Without this the island reads as smooth blobs:
    /// the low-frequency layers alone have no features at human scale.
    pub detail_frequency: f64,
    pub detail_octaves: usize,
    /// Detail amplitude in metres.
    pub detail_amplitude: f32,
    /// Normalised radius (0 = centre, 1 = map edge) where land starts falling
    /// away, and where it has become fully ocean.
    pub coast_inner: f32,
    pub coast_outer: f32,
    /// Metres subtracted everywhere, which is what creates a shoreline rather
    /// than an island whose edges merely approach sea level.
    pub shore_offset: f32,
    /// Extra depth added offshore so the seabed drops away instead of forming
    /// a visible flat shelf.
    pub ocean_depth: f32,
    /// Altitude below which slopes are flattened into walkable beach.
    pub beach_height: f32,
    pub volcano: VolcanoParams,
}

/// An active volcano, cut into the heightfield rather than placed on top of it.
/// Because the cone *is* terrain, collision, foliage exclusion, surface
/// classification and the minimap all understand it without special cases.
///
/// Presence is rolled per seed: a landmark that is on every island stops being
/// a landmark. The Cityscape generator never calls this.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VolcanoParams {
    /// Probability that an island has one at all. 0 never, 1 always.
    pub chance: f32,
    /// Radius of the cone's base in metres.
    pub radius: f32,
    /// Height of the rim above the ground it grew out of.
    pub height: f32,
    /// Crater radius as a fraction of the base radius.
    pub crater_fraction: f32,
    /// How far the crater floor sits below the rim.
    pub crater_depth: f32,
}

impl VolcanoParams {
    /// Whether this seed's island gets a volcano. Derived from the seed rather
    /// than an RNG so that a given seed always produces the same island.
    pub fn rolled_for(&self, seed: u32) -> bool {
        unit(hash3(seed, 0, 0x5A1D_0CA1)) < self.chance
    }
}

impl Default for VolcanoParams {
    fn default() -> Self {
        Self {
            chance: 0.6,
            radius: 190.0,
            height: 95.0,
            crater_fraction: 0.24,
            crater_depth: 30.0,
        }
    }
}

/// Where a volcano actually ended up, in world units.
#[derive(Clone, Copy, Debug)]
pub struct VolcanoSite {
    pub center: Vec2,
    pub radius: f32,
    pub crater_radius: f32,
    /// Altitude of the crater rim.
    pub rim_height: f32,
    /// Altitude of the lava surface in the crater.
    pub crater_floor: f32,
}

impl Default for TerrainParams {
    fn default() -> Self {
        Self {
            seed: 0xC0FFEE,
            max_altitude: 240.0,
            base_frequency: 0.0016,
            base_octaves: 6,
            ridge_frequency: 0.0026,
            ridge_octaves: 4,
            ridge_strength: 0.52,
            detail_frequency: 0.013,
            detail_octaves: 3,
            detail_amplitude: 4.5,
            coast_inner: 0.52,
            coast_outer: 0.94,
            shore_offset: 26.0,
            ocean_depth: 55.0,
            beach_height: 7.0,
            volcano: VolcanoParams::default(),
        }
    }
}

/// Surface classification, used for ground colour now and for footstep audio,
/// scent propagation and foliage rules later.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Surface {
    Seabed,
    Sand,
    Grass,
    Forest,
    Rock,
    Alpine,
    /// Cooled volcanic rock on and around the cone.
    Basalt,
    /// Molten crater floor.
    Lava,
}

/// The generated island.
#[derive(Resource)]
pub struct Heightfield {
    heights: Vec<f32>,
    volcano: Option<VolcanoSite>,
}

impl Default for Heightfield {
    /// A flat field at sea level. The world builder replaces it during
    /// `Startup`; this exists only so that collision, placement and the HUD can
    /// read a valid grid from the moment the app is built, rather than every
    /// consumer having to handle a missing resource.
    fn default() -> Self {
        Self {
            heights: vec![SEA_LEVEL; GRID_VERTS * GRID_VERTS],
            volcano: None,
        }
    }
}

impl Heightfield {
    pub fn generate(params: &TerrainParams) -> Self {
        let base = Fbm::<Perlin>::new(params.seed)
            .set_octaves(params.base_octaves)
            .set_frequency(params.base_frequency)
            .set_persistence(0.5);
        let ridge = Fbm::<Perlin>::new(params.seed.wrapping_add(7919))
            .set_octaves(params.ridge_octaves)
            .set_frequency(params.ridge_frequency)
            .set_persistence(0.55);
        let detail = Fbm::<Perlin>::new(params.seed.wrapping_add(104_729))
            .set_octaves(params.detail_octaves)
            .set_frequency(params.detail_frequency)
            .set_persistence(0.5);

        let mut heights = vec![0.0; GRID_VERTS * GRID_VERTS];

        for j in 0..GRID_VERTS {
            for i in 0..GRID_VERTS {
                let x = WORLD_MIN + i as f32 * GRID_SPACING;
                let z = WORLD_MIN + j as f32 * GRID_SPACING;

                // Radial mask: 1 inland, 0 past the coast. Without this the
                // noise would run off every edge of the map.
                let radius = Vec2::new(x, z).length() / (WORLD_SIZE * 0.5);
                let land = 1.0 - smoothstep(params.coast_inner, params.coast_outer, radius);

                let b = (base.get([x as f64, z as f64]) as f32 * 0.5 + 0.5).clamp(0.0, 1.0);
                // Ridged noise: fold the signal at zero and sharpen, which turns
                // smooth hills into something with actual peaks and valleys.
                let r = 1.0 - (ridge.get([x as f64, z as f64]) as f32).abs();
                let r = r * r * r;

                let shape = b * 0.72 + r * params.ridge_strength;
                let mut h = shape * params.max_altitude * land - params.shore_offset;
                h -= (1.0 - land) * params.ocean_depth;

                // Roughness at human scale, faded out over water so the seabed
                // stays smooth and the shoreline does not turn to gravel.
                h += detail.get([x as f64, z as f64]) as f32 * params.detail_amplitude * land;

                // Flatten the lowest land into beach so the shoreline is
                // walkable instead of a cliff dropped into the sea.
                if h > SEA_LEVEL && h < params.beach_height {
                    let t = h / params.beach_height;
                    h *= 0.3 + 0.7 * t;
                }

                heights[j * GRID_VERTS + i] = h;
            }
        }

        let mut field = Self {
            heights,
            volcano: None,
        };

        if params.volcano.rolled_for(params.seed) {
            field.volcano = field.raise_volcano(&params.volcano, params.seed);
        }

        field
    }

    /// Pick a site and push a cone up out of the existing terrain.
    ///
    /// Additive rather than absolute, so the volcano inherits the surrounding
    /// landscape's shape instead of looking stamped on.
    fn raise_volcano(&mut self, params: &VolcanoParams, seed: u32) -> Option<VolcanoSite> {
        let center = self.find_volcano_site(params, seed)?;
        let ground = self.height_at(center.x, center.y);

        let crater_radius = params.radius * params.crater_fraction;
        let rim_fraction = params.crater_fraction;

        // Only touch the grid within the cone's footprint.
        let min = ((center - Vec2::splat(params.radius) - Vec2::splat(WORLD_MIN)) / GRID_SPACING)
            .floor()
            .max(Vec2::ZERO);
        let max = ((center + Vec2::splat(params.radius) - Vec2::splat(WORLD_MIN)) / GRID_SPACING)
            .ceil()
            .min(Vec2::splat((GRID_VERTS - 1) as f32));

        for j in (min.y as usize)..=(max.y as usize) {
            for i in (min.x as usize)..=(max.x as usize) {
                let x = WORLD_MIN + i as f32 * GRID_SPACING;
                let z = WORLD_MIN + j as f32 * GRID_SPACING;
                let d = Vec2::new(x, z).distance(center) / params.radius;

                if d >= 1.0 {
                    continue;
                }

                let add = if d < rim_fraction {
                    // Inside the rim: a bowl, deepest at the centre.
                    let t = d / rim_fraction;
                    params.height - params.crater_depth * (1.0 - t * t)
                } else {
                    // Outside: concave flanks falling to nothing at the base.
                    let t = (1.0 - d) / (1.0 - rim_fraction);
                    params.height * t.powf(1.5)
                };

                self.heights[j * GRID_VERTS + i] += add;
            }
        }

        Some(VolcanoSite {
            center,
            radius: params.radius,
            crater_radius,
            rim_height: ground + params.height,
            crater_floor: ground + params.height - params.crater_depth,
        })
    }

    /// Hunt for a site and keep the best one found.
    ///
    /// Scored rather than filtered on hard thresholds: every island reseeds, so
    /// any fixed set of requirements either rejects every candidate on some
    /// seeds or accepts terrible ones on others. The only hard requirement is
    /// that the cone's whole base sits on dry land.
    fn find_volcano_site(&self, params: &VolcanoParams, seed: u32) -> Option<Vec2> {
        let max_radius = WORLD_SIZE * 0.5 - params.radius - 60.0;
        // Fractions of the island rather than fixed metres: hard-coded distances
        // were tuned for a 2 km world and silently searched only the inner half
        // of a 3 km one, which parked the volcano among the central peaks
        // instead of giving it open ground.
        let near = WORLD_SIZE * 0.09;
        let span = WORLD_SIZE * 0.33;

        let mut best: Option<(f32, Vec2)> = None;

        for attempt in 0..512u32 {
            let angle = unit(hash3(seed, attempt, 0x1707_0001)) * std::f32::consts::TAU;
            let distance = near + unit(hash3(seed, attempt, 0x1707_0002)) * span;
            if distance > max_radius {
                continue;
            }

            let center = Vec2::new(angle.cos(), angle.sin()) * distance;
            let ground = self.height_at(center.x, center.y);
            if ground < 6.0 {
                continue;
            }

            // Sample the ring the base will sit on, and the ring beyond it.
            let mut dry = true;
            let mut surrounding = 0.0;
            for s in 0..12 {
                let a = s as f32 / 12.0 * std::f32::consts::TAU;
                let direction = Vec2::new(a.cos(), a.sin());

                let base = center + direction * params.radius * 0.85;
                if self.height_at(base.x, base.y) <= 2.0 {
                    dry = false;
                    break;
                }

                let beyond = center + direction * params.radius * 1.35;
                surrounding += self.height_at(beyond.x, beyond.y);
            }
            if !dry {
                continue;
            }
            surrounding /= 12.0;

            // Prefer open ground that the cone will tower over, penalise
            // steep sites where it would end up half-buried, and nudge away
            // from high ground so it does not disappear among the peaks.
            let prominence = params.height - (surrounding - ground).max(0.0);
            let steepness = 1.0 - self.normal_at(center.x, center.y).y;
            let score = prominence - steepness * 220.0 - (ground - 30.0).abs() * 0.5;

            if best.is_none_or(|(b, _)| score > b) {
                best = Some((score, center));
            }
        }

        best.map(|(_, center)| center)
    }

    pub fn volcano(&self) -> Option<&VolcanoSite> {
        self.volcano.as_ref()
    }

    /// Height at a grid sample, clamped at the borders.
    #[inline]
    pub fn at(&self, i: usize, j: usize) -> f32 {
        let i = i.min(GRID_VERTS - 1);
        let j = j.min(GRID_VERTS - 1);
        self.heights[j * GRID_VERTS + i]
    }

    /// Bilinearly interpolated height at a world position. This is what the
    /// player stands on, so it must agree with the rendered mesh exactly —
    /// hence sampling the same grid the mesh is built from.
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        let gx = ((x - WORLD_MIN) / GRID_SPACING).clamp(0.0, (GRID_VERTS - 1) as f32);
        let gz = ((z - WORLD_MIN) / GRID_SPACING).clamp(0.0, (GRID_VERTS - 1) as f32);

        let i = gx.floor() as usize;
        let j = gz.floor() as usize;
        let fx = gx - i as f32;
        let fz = gz - j as f32;

        let h00 = self.at(i, j);
        let h10 = self.at(i + 1, j);
        let h01 = self.at(i, j + 1);
        let h11 = self.at(i + 1, j + 1);

        let top = h00 + (h10 - h00) * fx;
        let bottom = h01 + (h11 - h01) * fx;
        top + (bottom - top) * fz
    }

    /// Surface normal from central differences on the grid. Computed from the
    /// shared grid rather than per-chunk face normals, so lighting is
    /// continuous across chunk boundaries.
    pub fn normal_at_grid(&self, i: usize, j: usize) -> Vec3 {
        let left = self.at(i.saturating_sub(1), j);
        let right = self.at(i + 1, j);
        let down = self.at(i, j.saturating_sub(1));
        let up = self.at(i, j + 1);
        // Span is 2 cells except at the borders, where saturating_sub collapses
        // it to 1. The resulting slight normal error affects only the outermost
        // ring of ocean floor.
        Vec3::new(left - right, 2.0 * GRID_SPACING, down - up).normalize()
    }

    pub fn normal_at(&self, x: f32, z: f32) -> Vec3 {
        let i = ((x - WORLD_MIN) / GRID_SPACING).round().clamp(0.0, (GRID_VERTS - 1) as f32) as usize;
        let j = ((z - WORLD_MIN) / GRID_SPACING).round().clamp(0.0, (GRID_VERTS - 1) as f32) as usize;
        self.normal_at_grid(i, j)
    }

    /// Classify a grid sample. `slope` is the normal's deviation from vertical.
    pub fn surface_at_grid(&self, i: usize, j: usize, params: &TerrainParams) -> Surface {
        let h = self.at(i, j);
        let steepness = 1.0 - self.normal_at_grid(i, j).y;

        // The volcano overrides normal classification: nothing grows on fresh
        // basalt. Thresholds are jittered per-sample so the transition is a
        // ragged lava field rather than a drawn circle.
        if let Some(v) = &self.volcano {
            let x = WORLD_MIN + i as f32 * GRID_SPACING;
            let z = WORLD_MIN + j as f32 * GRID_SPACING;
            let d = Vec2::new(x, z).distance(v.center);
            let jitter = (unit(hash3(i as u32, j as u32, 0x1a7a)) - 0.5) * v.radius * 0.07;

            if d < v.crater_radius * 0.95 + jitter {
                return Surface::Lava;
            }
            if d < v.radius * 0.78 + jitter {
                return Surface::Basalt;
            }
        }

        if h <= SEA_LEVEL {
            Surface::Seabed
        } else if h < params.beach_height * 0.8 {
            Surface::Sand
        } else if steepness > 0.42 {
            Surface::Rock
        } else if h > params.max_altitude * 0.62 {
            Surface::Alpine
        } else if steepness < 0.12 && h < params.max_altitude * 0.3 {
            Surface::Forest
        } else {
            Surface::Grass
        }
    }

    /// The mission drop zone: gentle, dry ground reasonably near the island's
    /// centre. Searched outwards in widening rings rather than hardcoded, so a
    /// reseeded island never drops the player into the sea or onto a cliff.
    /// Doubles as the extraction point once missions exist.
    pub fn find_drop_zone(&self) -> Vec3 {
        for ring in 0..60 {
            let radius = ring as f32 * 16.0;
            let samples = (8 + ring * 4).min(96);

            for s in 0..samples {
                let angle = s as f32 / samples as f32 * std::f32::consts::TAU;
                let x = radius * angle.cos();
                let z = radius * angle.sin();
                let y = self.height_at(x, z);

                if (6.0..70.0).contains(&y) && 1.0 - self.normal_at(x, z).y < 0.14 {
                    return Vec3::new(x, y, z);
                }
            }
        }

        // Degenerate island; drop in at the centre and let the player cope.
        Vec3::new(0.0, self.height_at(0.0, 0.0), 0.0)
    }

    /// Classify the nearest grid sample to a world position.
    pub fn surface_at_world(&self, x: f32, z: f32, params: &TerrainParams) -> Surface {
        let i = ((x - WORLD_MIN) / GRID_SPACING).round().clamp(0.0, (GRID_VERTS - 1) as f32) as usize;
        let j = ((z - WORLD_MIN) / GRID_SPACING).round().clamp(0.0, (GRID_VERTS - 1) as f32) as usize;
        self.surface_at_grid(i, j, params)
    }

    /// Whether a world position is land a creature or player can stand on.
    /// Unused until M2 places animals; kept here as part of the query surface.
    #[allow(dead_code)]
    pub fn is_land(&self, x: f32, z: f32) -> bool {
        self.height_at(x, z) > SEA_LEVEL
    }
}

impl Surface {
    /// Placeholder albedo until CC0 PBR texture sets are splat-mapped in.
    /// Vertex colour alone already reads as terrain, and it keeps M1 free of
    /// any asset dependency.
    pub fn albedo(self) -> LinearRgba {
        match self {
            Surface::Seabed => LinearRgba::rgb(0.21, 0.19, 0.14),
            Surface::Sand => LinearRgba::rgb(0.70, 0.62, 0.43),
            Surface::Grass => LinearRgba::rgb(0.27, 0.38, 0.18),
            Surface::Forest => LinearRgba::rgb(0.17, 0.28, 0.13),
            Surface::Rock => LinearRgba::rgb(0.34, 0.32, 0.30),
            Surface::Alpine => LinearRgba::rgb(0.78, 0.80, 0.82),
            Surface::Basalt => LinearRgba::rgb(0.085, 0.075, 0.072),
            // Dark crust; the glow comes from the emissive lava meshes sitting
            // just above this.
            Surface::Lava => LinearRgba::rgb(0.21, 0.055, 0.025),
        }
    }
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A volcano roll that ignored the seed, or clustered, would quietly make
    /// every island look the same — and four consecutive seeds all rolling one
    /// is not enough evidence by eye.
    #[test]
    fn volcano_chance_is_honoured_across_seeds() {
        const SEEDS: u32 = 4096;

        for (chance, tolerance) in [(0.0, 0.0), (0.25, 0.03), (0.6, 0.03), (1.0, 0.0)] {
            let params = VolcanoParams {
                chance,
                ..VolcanoParams::default()
            };
            let hits = (0..SEEDS)
                .filter(|&seed| params.rolled_for(seed.wrapping_mul(2_654_435_761)))
                .count();
            let rate = hits as f32 / SEEDS as f32;

            assert!(
                (rate - chance).abs() <= tolerance,
                "chance {chance} produced {rate} over {SEEDS} seeds",
            );
        }
    }

    /// The grid constants have to agree with the world size, or the last strip
    /// of the island is generated but never meshed.
    #[test]
    fn grid_matches_world_size() {
        assert_eq!(GRID_CELLS as f32 * GRID_SPACING, WORLD_SIZE);
    }

    /// Drop zones must be on dry, walkable land — the player spawns there with
    /// no chance to react.
    #[test]
    fn drop_zone_is_on_land() {
        for seed in [0xC0FFEE, 1, 7919, 0x5EED, 123_456] {
            let params = TerrainParams {
                seed,
                ..TerrainParams::default()
            };
            let field = Heightfield::generate(&params);
            let spot = field.find_drop_zone();

            assert!(
                spot.y > SEA_LEVEL,
                "seed {seed} dropped the player at {spot:?}, which is under water",
            );
            assert!(
                (field.height_at(spot.x, spot.z) - spot.y).abs() < 0.5,
                "seed {seed} dropped the player off the ground surface",
            );
        }
    }
}
