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

use crate::util::{hash3, smoothstep, unit};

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
    /// Outline of the island.
    pub shape: IslandShape,
    /// Fraction of seeds that come out as a crescent when `shape` is `Auto`.
    pub crescent_chance: f32,
    /// Radius of the crescent's bay, as a fraction of the island's half-width.
    pub bay_radius: f32,
    /// How far the bay's centre sits from the island's, in the same units.
    /// Larger pushes the bay outward and leaves a thicker arm; smaller eats
    /// out the middle and opens the C wider.
    pub bay_offset: f32,
    /// Extra metres of water depth at the centre of the bay, on top of
    /// `ocean_depth`, tapering to nothing at the bay's shore. Keeps the bay
    /// from reading as a shallow puddle the player might expect to wade.
    pub bay_depth: f32,
    /// Strength of the large soft patches of lighter and darker ground baked
    /// into vertex colour. Cheap stand-in for ground textures: it gives the
    /// middle distance something to read, where a single flat colour per
    /// surface type looks like painted plastic. 0 disables it.
    pub ground_variation: f32,
    pub volcano: VolcanoParams,
    /// The lake dug on islands that rolled no volcano.
    pub lake: LakeParams,
    /// Which kind of island this is. Structural, like everything else here:
    /// it changes the classification, the scatter and the landmark, so it
    /// needs a rebuild.
    pub biome: Biome,
    /// How the glacier island classifies its ground. Read only when `biome`
    /// is [`Biome::Glacier`].
    pub glacier: GlacierParams,
    /// The badlands' mesas, canyons and oases. Read only when `biome` is
    /// [`Biome::Badlands`].
    pub badlands: BadlandsParams,
    /// Where the walled compounds go and how much ground each one flattens.
    /// Structural like the volcano: the pads are cut into this grid. The
    /// walls themselves are not terrain, and live in
    /// [`Compounds`](super::compound::Compounds).
    pub compounds: super::compound::CompoundSiting,
}

/// A square of ground levelled for something built on it — a compound.
///
/// Cut into the grid rather than faked by the buildings, the same way the
/// volcano and the lake are, so that terrain meshing, the player's feet,
/// foliage, the splat map, creature placement and the minimap all see one
/// flat yard without any of them knowing what a compound is. What stands on
/// it is somebody else's business ([`super::compound`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pad {
    pub centre: Vec2,
    /// Half the side of the square that is exactly level.
    pub half: f32,
    /// Metres beyond that over which the ground eases back to what it was.
    pub blend: f32,
    /// Altitude of the levelled ground.
    pub level: f32,
}

impl Pad {
    /// Chebyshev distance from the centre: the pad is a square, axis-aligned.
    fn reach(&self, at: Vec2) -> f32 {
        let d = (at - self.centre).abs();
        d.x.max(d.y)
    }

    /// Whether a point is anywhere the pad disturbed the ground: the level
    /// square or its blend.
    pub fn touches(&self, at: Vec2) -> bool {
        self.reach(at) <= self.half + self.blend
    }
}

/// The kind of island: which era's landscape the one generator is dressed as.
///
/// The terrain *shape* is the same generator either way — same seed, same
/// hills. What changes is what the ground is ([`Heightfield::surface_at_grid`]),
/// what grows on it (`foliage.rs`, `grass.rs`), whether a volcano can be
/// raised, and the sky and the sea (`sky.rs`, `water.rs`).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Biome {
    /// The Carnivores / Carnivores 2 islands: beaches, palms, forest, a
    /// volcano on most seeds.
    #[default]
    Tropical,
    /// The Ice Age island: a low snow line, open tundra, shingle shores,
    /// sparse snowy conifers, and never a volcano.
    Glacier,
    /// The second dinosaur island (Andrew, 2026-12-17): arid badlands.
    /// Red-rock mesas and canyons, dry river beds, sparse scrub and cycads,
    /// and one or two green oases round water. The same dinosaurs and
    /// pterosaurs as the tropical island; never a volcano, since the oases
    /// are its landmark.
    Badlands,
}

impl Biome {
    /// In the hub's order: the two dinosaur islands, then the glacier.
    pub const ALL: [Biome; 3] = [Biome::Tropical, Biome::Badlands, Biome::Glacier];

    pub fn name(self) -> &'static str {
        match self {
            Biome::Tropical => "tropical",
            Biome::Glacier => "glacier",
            Biome::Badlands => "badlands",
        }
    }

    /// The biome a command-line or settings name means, case-insensitively.
    pub fn parse(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        Biome::ALL.into_iter().find(|biome| biome.name() == name)
    }

    /// Whether this kind of island can roll a volcano at all. A glacier never
    /// does — it gets the lake instead, so it still has a landmark — and the
    /// badlands have their oases.
    pub fn has_volcanoes(self) -> bool {
        matches!(self, Biome::Tropical)
    }

    /// One of the dinosaur islands: the tropical one and the badlands, which
    /// roll from one pool of species (Andrew, 2026-12-17: "same dinosaurs,
    /// new landscape") and have the pterosaurs overhead.
    pub fn is_mesozoic(self) -> bool {
        matches!(self, Biome::Tropical | Biome::Badlands)
    }
}

/// The glacier island's ground rules.
///
/// The snow line is a **share of the island's land**, not an altitude, for
/// the reason the wind's gale band is (RESUME_TOMORROW.md, "Wind"): a metre
/// figure means a summit on one seed and a hillside on the next, and nothing
/// at all once the peak-altitude slider moves.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlacierParams {
    /// Share of the land, highest first, that lies above the snow line.
    pub snow_land_fraction: f32,
    /// How far the snow line wanders up and down across the island, in
    /// metres either way, so it is a ragged edge rather than a contour.
    pub snow_line_wobble: f32,
    /// Metres the snow line drops on a north-facing slope, and rises on a
    /// south-facing one, per unit of the slope's lean. The sun is in the
    /// south, so the shaded faces hold their snow lower.
    pub north_face_drop: f32,
    /// Steepness (normal's deviation from up) past which ground is bare
    /// rock. A little steeper than the tropical island's cliffs: these
    /// islands are rugged, and at the tropical figure the snow line came out
    /// mostly bare crag. Snow lies on everything short of a real cliff.
    pub rock_steepness: f32,
    /// Share of the lowland lying under drifted snowfields. These are
    /// Alpine, so animals do not spawn on them; keep it modest.
    pub snowfield_cover: f32,
}

impl Default for GlacierParams {
    fn default() -> Self {
        Self {
            snow_land_fraction: 0.45,
            snow_line_wobble: 18.0,
            north_face_drop: 60.0,
            rock_steepness: 0.46,
            snowfield_cover: 0.10,
        }
    }
}

/// The badlands island's shape and ground (Andrew, 2026-12-17: "red-rock
/// canyons and mesas, dry river beds, sparse scrub and cycads", and oases,
/// "one or two per map. about 50-100 hectares in size each").
///
/// The badlands start from the same hills as every island. Those are pressed
/// down into a desert floor, and flat-topped tablelands rise out of it on
/// sheer red walls: mesas, with buttes standing on some of them, and here and
/// there a ramp up instead of a cliff. A network of canyons cuts through the
/// tablelands to the floor, and the dry beds run along them and on across
/// the flats. The oases are calm: rolling ground, a hollow and a pond, no
/// walls and no canyons.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BadlandsParams {
    /// How much of the hills' relief the desert floor keeps, 0 to 1.
    pub floor_relief: f32,
    /// Share of the island under tablelands.
    pub mesa_cover: f32,
    /// How high a mesa stands over the floor, metres.
    pub mesa_height: f32,
    /// How high a butte stands on top of its mesa, metres.
    pub butte_height: f32,
    /// How much less of the island the buttes cover than the mesas, in the
    /// cover noise's units: larger is fewer.
    pub butte_gap: f32,
    /// Share of the tablelands' edges that are ramps rather than walls.
    pub ramp_share: f32,
    /// How wide a canyon is through the tablelands, metres.
    pub canyon_width: f32,
    /// Roughly how wide a dry bed is, metres.
    pub wash_width: f32,
    /// How far apart the river network's courses run, metres.
    pub river_spacing: f32,
    /// Steepness past which the ground is bare red rock. Below the
    /// tropical island's cliffs: this is a country of exposed rock, and
    /// still above what an animal walks on.
    pub rock_steepness: f32,
    /// How many oases an island has, fewest to most, rolled per seed.
    pub oases: [u32; 2],
    /// How big each is, hectares of green, smallest to largest.
    pub oasis_hectares: [f32; 2],
    /// Radius of the pond's basin in the middle of an oasis, metres. The
    /// water is the part of it dug below sea level.
    pub pond_radius: f32,
    /// Depth of the pond's middle below sea level, metres.
    pub pond_depth: f32,
    /// How far an oasis's middle sinks into a hollow, metres.
    pub oasis_hollow: f32,
    /// Share of the herds that make their territory at an oasis, where the
    /// island's life gathers ("patches of flora/fauna around an oasis").
    pub oasis_herds: f32,
    /// Share of the predators that keep their territory at one, waiting at
    /// the water.
    pub oasis_predators: f32,
}

impl Default for BadlandsParams {
    fn default() -> Self {
        Self {
            floor_relief: 0.35,
            mesa_cover: 0.42,
            mesa_height: 45.0,
            butte_height: 30.0,
            butte_gap: 0.10,
            ramp_share: 0.25,
            canyon_width: 55.0,
            wash_width: 20.0,
            river_spacing: 900.0,
            rock_steepness: 0.30,
            oases: [1, 2],
            oasis_hectares: [50.0, 100.0],
            pond_radius: 200.0,
            pond_depth: 6.0,
            oasis_hollow: 10.0,
            oasis_herds: 0.65,
            oasis_predators: 0.30,
        }
    }
}

/// An oasis on the badlands: green ground round a pond, where the island's
/// life gathers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oasis {
    pub center: Vec2,
    /// Radius of the green, metres, before its ragged edge.
    pub radius: f32,
    /// Radius of the pond's basin, metres. The water is the middle of it.
    pub pond: f32,
}

impl Oasis {
    /// Its size, as Andrew gave it: hectares of green.
    pub fn hectares(&self) -> f32 {
        std::f32::consts::PI * self.radius * self.radius / 10_000.0
    }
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

impl TerrainParams {
    /// Whether this island is a crescent, honouring an explicit choice and
    /// otherwise rolling from the seed, as volcanoes do.
    pub fn is_crescent(&self) -> bool {
        match self.shape {
            IslandShape::Round => false,
            IslandShape::Crescent => true,
            IslandShape::Auto => unit(hash3(self.seed, 0, 0x0C5E_5CE7)) < self.crescent_chance,
        }
    }

    /// Centre of the bay bitten out of a crescent, in world metres, or `None`
    /// for a round island. The bearing comes from the seed, so crescent
    /// islands do not all open the same way.
    pub fn bay_centre(&self) -> Option<Vec2> {
        if !self.is_crescent() {
            return None;
        }

        let bearing = unit(hash3(self.seed, 1, 0x0C5E_5CE7)) * std::f32::consts::TAU;
        Some(Vec2::from_angle(bearing) * (WORLD_SIZE * 0.5 * self.bay_offset))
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

/// A lake, placed on islands that rolled no volcano so that every island has
/// one feature worth walking towards.
///
/// There is no lake water mesh and no lake material. The basin is simply dug
/// below sea level, so the sea plane that already spans twelve world widths
/// fills it, surface classification already calls the floor seabed and keeps
/// foliage out of it, and drop-zone finding already refuses to put the player
/// below the waterline. A lake above sea level would have needed its own
/// water surface, its own shoreline rule and its own foliage exclusion; this
/// needed none of the three.
#[derive(Clone, Copy, Debug)]
pub struct LakeSite {
    pub center: Vec2,
    pub radius: f32,
    /// Altitude of the lake's surface, which is sea level by construction.
    pub surface: f32,
}

/// Shape of the lake dug on volcano-free islands.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LakeParams {
    /// Radius of the basin in metres, measured to where it stops disturbing
    /// the terrain at all.
    pub radius: f32,
    /// Depth of the water at the centre, below sea level.
    pub depth: f32,
}

impl Default for LakeParams {
    fn default() -> Self {
        Self {
            radius: 230.0,
            depth: 24.0,
        }
    }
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
            ground_variation: 0.3,
            shape: IslandShape::Auto,
            crescent_chance: 0.25,
            bay_radius: 0.30,
            bay_offset: 0.46,
            bay_depth: 38.0,
            volcano: VolcanoParams::default(),
            lake: LakeParams::default(),
            biome: Biome::Tropical,
            glacier: GlacierParams::default(),
            badlands: BadlandsParams::default(),
            compounds: super::compound::CompoundSiting::default(),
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
    /// The glacier island's open lowland: frozen dead grass, moss and gravel
    /// under patchy frost. What Grass and Forest are on the tropical island —
    /// the ground animals live on — and never produced there.
    Tundra,
    /// The badlands' cliffs and steep ground: banded red sandstone.
    Redrock,
    /// The badlands' open ground, where its animals live: sun-baked clay and
    /// grit, cracked, ochre.
    Hardpan,
    /// A dry river bed through the badlands: pale sand, gravel and cobbles.
    Wash,
}

/// How the island's outline is formed.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum IslandShape {
    /// Rolled from the seed, so a run of seeds gives a mix of outlines.
    #[default]
    Auto,
    /// A single disc.
    Round,
    /// A C: one bay bitten out of the disc, leaving an arm of land between the
    /// bay's shore and the outer coast. Because elevation scales with the land
    /// mask, and the mask is the distance to whichever shore is nearer, the
    /// high ground runs along the middle of that arm automatically.
    Crescent,
}

/// Width of one bucket of [`Heightfield::land_altitudes`], in metres.
const ALTITUDE_BUCKET_M: f32 = 2.0;
/// Number of altitude buckets, covering 0 m to 1 km of land. The peak-altitude
/// slider stops at 600 m, so nothing reaches the top of this.
const ALTITUDE_BUCKETS: usize = 512;

/// The generated island.
#[derive(Resource)]
pub struct Heightfield {
    heights: Vec<f32>,
    /// Metres from each sample to the nearest water, as a second grid the same
    /// shape as `heights`. See [`Heightfield::coast_distance_at`].
    coast_distance: Vec<f32>,
    /// How much of the island's land sits at each altitude, in 2 m buckets.
    /// See [`Heightfield::top_land_altitude`].
    land_altitudes: Box<[u32; ALTITUDE_BUCKETS]>,
    /// The glacier island's snow line before its wobble: the altitude the
    /// top `GlacierParams::snow_land_fraction` of the land lies above.
    /// Resolved once at generation, because classification runs per grid
    /// point and the histogram walk is not something to do 590,000 times.
    snow_line: f32,
    volcano: Option<VolcanoSite>,
    lake: Option<LakeSite>,
    /// The badlands' oases. Empty on any other island.
    oases: Vec<Oasis>,
    /// How much of a dry river bed each grid point is, 0 to 1, on the
    /// badlands. Empty on any other island.
    wash: Vec<f32>,
    /// Ground levelled for the compounds. Empty out of [`Heightfield::generate`];
    /// cut afterwards by [`super::compound::cut_compounds`], which has to see
    /// the lava flow before it can choose where they go.
    pads: Vec<Pad>,
}

impl Default for Heightfield {
    /// A flat field at sea level. The world builder replaces it during
    /// `Startup`; this exists only so that collision, placement and the HUD can
    /// read a valid grid from the moment the app is built, rather than every
    /// consumer having to handle a missing resource.
    fn default() -> Self {
        Self {
            heights: vec![SEA_LEVEL; GRID_VERTS * GRID_VERTS],
            // All of it is at sea level, so all of it is water, so nowhere is
            // any distance from the coast, and there is no land to have an
            // altitude distribution.
            coast_distance: vec![0.0; GRID_VERTS * GRID_VERTS],
            land_altitudes: Box::new([0; ALTITUDE_BUCKETS]),
            snow_line: SEA_LEVEL,
            volcano: None,
            lake: None,
            oases: Vec::new(),
            wash: Vec::new(),
            pads: Vec::new(),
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

        // Computed once: the mask below runs for every one of ~590,000
        // vertices.
        let bay = params.bay_centre();
        let half = WORLD_SIZE * 0.5;
        // Give the bay the same shoreline width as the outer coast, so both
        // shores of a crescent read as the same kind of beach.
        let bay_outer = params.bay_radius + (params.coast_outer - params.coast_inner);

        for j in 0..GRID_VERTS {
            for i in 0..GRID_VERTS {
                let x = WORLD_MIN + i as f32 * GRID_SPACING;
                let z = WORLD_MIN + j as f32 * GRID_SPACING;

                // Radial mask: 1 inland, 0 past the coast. Without this the
                // noise would run off every edge of the map.
                let radius = Vec2::new(x, z).length() / half;
                let mut land = 1.0 - smoothstep(params.coast_inner, params.coast_outer, radius);

                // A crescent takes the lesser of the outer coast's mask and
                // the bay's, which makes `land` a rough distance to whichever
                // shore is nearer. Since height scales with `land`, the high
                // ground then runs along the middle of the arm, between the
                // two shores, with no separate ridge to place.
                let mut bay_depth = 0.0;
                if let Some(bay) = bay {
                    let d = Vec2::new(x, z).distance(bay) / half;
                    let bay_land = smoothstep(params.bay_radius, bay_outer, d);
                    land = land.min(bay_land);
                    // Deepest in the middle of the bay, nothing at its shore,
                    // so the bite out of the cookie is open water rather than
                    // a shallow puddle the player would expect to wade across.
                    bay_depth = (1.0 - bay_land) * params.bay_depth;
                }

                let b = (base.get([x as f64, z as f64]) as f32 * 0.5 + 0.5).clamp(0.0, 1.0);
                // Ridged noise: fold the signal at zero and sharpen, which turns
                // smooth hills into something with actual peaks and valleys.
                let r = 1.0 - (ridge.get([x as f64, z as f64]) as f32).abs();
                let r = r * r * r;

                let shape = b * 0.72 + r * params.ridge_strength;
                let mut h = shape * params.max_altitude * land - params.shore_offset;
                h -= (1.0 - land) * params.ocean_depth;
                h -= bay_depth;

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
            coast_distance: Vec::new(),
            land_altitudes: Box::new([0; ALTITUDE_BUCKETS]),
            snow_line: SEA_LEVEL,
            volcano: None,
            lake: None,
            oases: Vec::new(),
            wash: Vec::new(),
            pads: Vec::new(),
        };

        // The badlands are cut from the same hills: their oases sited on the
        // hills as they are, then mesas and canyons cut round them, then the
        // ponds dug. Every other island's ground is left exactly as it was.
        if params.biome == Biome::Badlands {
            field.oases = field.find_oases(&params.badlands, params.seed);
            field.shape_badlands(params);
            field.dig_ponds(&params.badlands);
        }

        // One landmark per island, and never both: a volcano is the better
        // feature, so the lake is what the other islands get instead of
        // nothing. The volcano can still fail to find a site it fits on, in
        // which case the island falls back to a lake rather than ending up
        // featureless. A glacier never rolls one at all, and the badlands'
        // landmark is their oases.
        if params.biome.has_volcanoes() && params.volcano.rolled_for(params.seed) {
            field.volcano = field.raise_volcano(&params.volcano, params.seed);
        }
        if field.volcano.is_none() && field.oases.is_empty() {
            field.lake = field.sink_lake(&params.lake, params.seed);
        }

        // Last, because the lake is dug below sea level and therefore *is*
        // coast: its shore has to show up in this field as water, which it only
        // does once the basin has been carved. Same for the altitude
        // distribution — the volcano's cone is some of the island's highest
        // ground and the lake removes some of its lowest.
        field.measure(params);

        field
    }

    /// The grids derived from the heights: distance to water, the altitude
    /// histogram and the snow line read off it. Run once the heights are
    /// final — at the end of [`generate`](Self::generate), and again after
    /// pads are cut, so nothing downstream reads a measurement of ground that
    /// has since been levelled.
    fn measure(&mut self, params: &TerrainParams) {
        self.coast_distance = self.measure_coast_distance();
        self.land_altitudes = self.measure_land_altitudes();
        self.snow_line = self.top_land_altitude(params.glacier.snow_land_fraction);
    }

    /// Level the ground for something to be built on, easing back to the
    /// terrain around it, and remember that it was done.
    ///
    /// Lerps towards the level rather than subtracting, as the lake does, so
    /// the square is exactly flat whatever was there and the blend leaves the
    /// ground beyond it untouched. Exactly flat matters: the walls stand on
    /// it, and the grid samples inside the square all being the same height
    /// is what makes the bilinear surface between them flat too.
    ///
    /// The derived grids are stale after this until
    /// [`finish_pads`](Self::finish_pads) is called, once for all of them.
    pub fn cut_pad(&mut self, pad: Pad) {
        let outer = pad.half + pad.blend;
        let min = ((pad.centre - Vec2::splat(outer) - Vec2::splat(WORLD_MIN)) / GRID_SPACING)
            .floor()
            .max(Vec2::ZERO);
        let max = ((pad.centre + Vec2::splat(outer) - Vec2::splat(WORLD_MIN)) / GRID_SPACING)
            .ceil()
            .min(Vec2::splat((GRID_VERTS - 1) as f32));

        for j in (min.y as usize)..=(max.y as usize) {
            for i in (min.x as usize)..=(max.x as usize) {
                let at = Vec2::new(
                    WORLD_MIN + i as f32 * GRID_SPACING,
                    WORLD_MIN + j as f32 * GRID_SPACING,
                );
                let reach = pad.reach(at);
                if reach > outer {
                    continue;
                }
                // 1 on the square, easing to 0 at the edge of the blend.
                let w = 1.0 - smoothstep(pad.half, outer, reach);
                let h = &mut self.heights[j * GRID_VERTS + i];
                *h = *h * (1.0 - w) + pad.level * w;
            }
        }
        self.pads.push(pad);
    }

    /// Re-measure once every pad is cut. See [`cut_pad`](Self::cut_pad).
    pub fn finish_pads(&mut self, params: &TerrainParams) {
        self.measure(params);
    }

    /// The levelled pads, in the order they were cut.
    pub fn pads(&self) -> &[Pad] {
        &self.pads
    }

    /// Whether a point is on ground a pad levelled — the square or its blend.
    /// Foliage, creature placement and the drop zone keep off it.
    pub fn on_pad(&self, at: Vec2) -> bool {
        self.pads.iter().any(|pad| pad.touches(at))
    }

    /// [`on_pad`](Self::on_pad) with two grid cells to spare: the reach of a
    /// bilinear height and a central-difference normal. Anything this says
    /// no to reads exactly the ground it read before the pads were cut.
    fn near_a_pad(&self, at: Vec2) -> bool {
        self.pads
            .iter()
            .any(|pad| pad.reach(at) <= pad.half + pad.blend + GRID_SPACING * 2.0)
    }

    /// Metres from every sample to the nearest water, by a two-pass chamfer
    /// distance transform over the whole grid.
    ///
    /// Wanted per sample rather than searched at runtime because the wind field
    /// reads it every frame at the player, creature steering will read it per
    /// animal, and beach foliage and spawn rules want it too — and a radial
    /// search for the nearest shoreline is not something to do 25 times a frame.
    /// One pass over 590,000 samples at build time instead.
    ///
    /// Chamfer rather than an exact Euclidean transform: two sweeps, no queue,
    /// and the worst case is a couple of percent long on diagonals. The wind
    /// thresholds it feeds are set by eye in hundreds of metres, so that error
    /// is far below anything that could be noticed.
    ///
    /// Note what counts as water: anything at or below sea level. So a crescent's
    /// bay and the lake on a volcano-free island both read as coast, which is
    /// intended — the mechanic is exposure to open water, and standing on a lake
    /// shore should feel like standing on a shore.
    fn measure_coast_distance(&self) -> Vec<f32> {
        /// Cost of a straight step between neighbouring samples, in cells.
        const ORTHOGONAL: f32 = 1.0;
        /// Cost of a diagonal step. The pair is what makes this a chamfer
        /// transform rather than a crude city-block one.
        const DIAGONAL: f32 = std::f32::consts::SQRT_2;

        // Larger than any possible path across the grid, so the first sweep can
        // only improve on it.
        let unreached = (GRID_VERTS * 4) as f32;
        let mut distance: Vec<f32> = self
            .heights
            .iter()
            .map(|&h| if h <= SEA_LEVEL { 0.0 } else { unreached })
            .collect();

        // Forward sweep: every sample takes the best of itself and its already
        // settled neighbours above and to the left.
        for j in 0..GRID_VERTS {
            for i in 0..GRID_VERTS {
                let index = j * GRID_VERTS + i;
                if distance[index] <= 0.0 {
                    continue;
                }

                let mut best = distance[index];
                if i > 0 {
                    best = best.min(distance[index - 1] + ORTHOGONAL);
                }
                if j > 0 {
                    best = best.min(distance[index - GRID_VERTS] + ORTHOGONAL);
                    if i > 0 {
                        best = best.min(distance[index - GRID_VERTS - 1] + DIAGONAL);
                    }
                    if i + 1 < GRID_VERTS {
                        best = best.min(distance[index - GRID_VERTS + 1] + DIAGONAL);
                    }
                }
                distance[index] = best;
            }
        }

        // Backward sweep, the mirror of the first. Both are needed: alone, the
        // forward sweep only ever sees water that lies up and to the left, so a
        // west-facing beach would come out as deep inland.
        for j in (0..GRID_VERTS).rev() {
            for i in (0..GRID_VERTS).rev() {
                let index = j * GRID_VERTS + i;
                if distance[index] <= 0.0 {
                    continue;
                }

                let mut best = distance[index];
                if i + 1 < GRID_VERTS {
                    best = best.min(distance[index + 1] + ORTHOGONAL);
                }
                if j + 1 < GRID_VERTS {
                    best = best.min(distance[index + GRID_VERTS] + ORTHOGONAL);
                    if i + 1 < GRID_VERTS {
                        best = best.min(distance[index + GRID_VERTS + 1] + DIAGONAL);
                    }
                    if i > 0 {
                        best = best.min(distance[index + GRID_VERTS - 1] + DIAGONAL);
                    }
                }
                distance[index] = best;
            }
        }

        // Cells to metres. The sweeps work in cells so the two step costs stay
        // exact integers and a root of two. Capped at the world size for the
        // degenerate case of a grid with no water in it at all, which would
        // otherwise report the `unreached` sentinel as a real distance.
        for d in &mut distance {
            *d = (*d * GRID_SPACING).min(WORLD_SIZE);
        }
        distance
    }

    /// Count how much of the island's land sits at each altitude.
    ///
    /// Exists so that "high ground" can be expressed as a share of the island
    /// rather than as a number of metres. The wind field needs to know what
    /// counts as a mountain *on this island*, and a fixed altitude cannot
    /// answer that: 150 m is a summit on one seed and a hillside on the next,
    /// and it stops meaning anything at all the moment the peak-altitude slider
    /// moves. "The highest 15% of the land" means the same thing on every
    /// island, at every setting, which is exactly the property the scale-
    /// dependent constants this project has already been bitten by all lacked.
    fn measure_land_altitudes(&self) -> Box<[u32; ALTITUDE_BUCKETS]> {
        let mut buckets = Box::new([0u32; ALTITUDE_BUCKETS]);

        for &h in &self.heights {
            if h <= SEA_LEVEL {
                continue;
            }
            let bucket = (h / ALTITUDE_BUCKET_M) as usize;
            buckets[bucket.min(ALTITUDE_BUCKETS - 1)] += 1;
        }

        buckets
    }

    /// The altitude that the highest `fraction` of the island's land lies above.
    ///
    /// `top_land_altitude(0.15)` is the height of the top 15% of the island by
    /// land area — the line above which, by definition, a seventh of the
    /// walkable island sits. Returns 0 for a fraction of 1 and the summit for a
    /// fraction of 0, and 0 for an island with no land at all.
    ///
    /// Resolution is the 2 m bucket width, which is finer than any decision
    /// read off it.
    pub fn top_land_altitude(&self, fraction: f32) -> f32 {
        let land: u32 = self.land_altitudes.iter().sum();
        if land == 0 {
            return SEA_LEVEL;
        }

        let wanted = (land as f32 * fraction.clamp(0.0, 1.0)) as u32;
        let mut above = 0u32;

        // Down from the summit, accumulating land area until enough of the
        // island is above the line.
        for (bucket, &count) in self.land_altitudes.iter().enumerate().rev() {
            above += count;
            if above >= wanted {
                return bucket as f32 * ALTITUDE_BUCKET_M;
            }
        }

        SEA_LEVEL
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

    /// Dig a basin below sea level, which the sea plane then fills.
    ///
    /// Lerps the terrain towards a target depth profile rather than subtracting
    /// from it, so the centre is guaranteed to end up underwater whatever the
    /// ground was doing beforehand, while the rim is left completely untouched
    /// and the shore comes out smooth. Subtracting a fixed depth instead would
    /// leave a dry hollow where the ground happened to be high, and punch a
    /// hole through to the seabed where it was already low.
    fn sink_lake(&mut self, params: &LakeParams, seed: u32) -> Option<LakeSite> {
        let center = self.find_lake_site(params, seed)?;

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

                // 0 at the rim, 1 at the centre, smooth at both ends.
                let t = 1.0 - d;
                let w = t * t * (3.0 - 2.0 * t);
                let target = SEA_LEVEL - params.depth * w;

                let h = &mut self.heights[j * GRID_VERTS + i];
                *h = *h * (1.0 - w) + target * w;
            }
        }

        Some(LakeSite {
            center,
            radius: params.radius,
            surface: SEA_LEVEL,
        })
    }

    /// Find a hollow to flood.
    ///
    /// Wants low, flat, enclosed ground. The first version of this scored "rim
    /// much higher than the middle", reasoning that a deep bowl was the most
    /// lake-like site — which selected mountainsides, and the carve then dug a
    /// 140 m pit with a pond at the bottom of it. What makes a lake read as a
    /// lake is a *low* rim: gentle shores, beaches, and the far bank visible
    /// across the water rather than a wall of hillside.
    ///
    /// Placement is deliberately not fussy beyond that. Low flat ground on
    /// these islands is usually coastal, so lakes tend to land near the shore
    /// and sometimes read as a lagoon or a cove rather than an inland lake.
    /// That is a recorded decision, not an accident: a cove is fine. An
    /// earlier version demanded a wide ring of land all the way round to force
    /// them inland, which worked — every seed still found a site — but bought
    /// nothing the player would notice in exchange for a siting rule that
    /// could start rejecting seeds the moment the terrain parameters moved.
    ///
    /// Scored rather than filtered, for the same reason the volcano's search
    /// is: the only hard requirement is that the ring just outside the basin
    /// stays above the waterline, so the lake has a shore of its own.
    fn find_lake_site(&self, params: &LakeParams, seed: u32) -> Option<Vec2> {
        let max_radius = WORLD_SIZE * 0.5 - params.radius - 60.0;
        let near = WORLD_SIZE * 0.05;
        let span = WORLD_SIZE * 0.35;
        /// Altitude the surrounding land ideally sits at: high enough to hold
        /// the water in, low enough that the shore is a beach and not a cliff.
        const IDEAL_RIM: f32 = 22.0;

        let mut best: Option<(f32, Vec2)> = None;

        for attempt in 0..512u32 {
            let angle = unit(hash3(seed, attempt, 0x1a4e_0001)) * std::f32::consts::TAU;
            let distance = near + unit(hash3(seed, attempt, 0x1a4e_0002)) * span;
            if distance > max_radius {
                continue;
            }

            let center = Vec2::new(angle.cos(), angle.sin()) * distance;

            let mut enclosed = true;
            let mut rim_total = 0.0;
            let mut rim_min = f32::MAX;
            let mut rim_max = f32::MIN;
            for s in 0..16 {
                let a = s as f32 / 16.0 * std::f32::consts::TAU;
                let direction = Vec2::new(a.cos(), a.sin());
                let rim = center + direction * params.radius * 1.08;
                let h = self.height_at(rim.x, rim.y);
                if h < 8.0 {
                    enclosed = false;
                    break;
                }
                rim_total += h;
                rim_min = rim_min.min(h);
                rim_max = rim_max.max(h);
            }
            if !enclosed {
                continue;
            }

            // Close to the ideal altitude, and as even as possible all the way
            // round so one side is not a cliff face.
            let score = -(rim_total / 16.0 - IDEAL_RIM).abs() - (rim_max - rim_min) * 0.6;

            if best.is_none_or(|(b, _)| score > b) {
                best = Some((score, center));
            }
        }

        best.map(|(_, center)| center)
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

    /// Where the badlands' oases go: one or two, each its own size of 50 to
    /// 100 hectares, sited on the hills before the mesas are cut. Each wants
    /// low ground in a hollow, as much of its green on land as can be, and a
    /// pond whose shore is dry ground all round (a pond, not a cove), and
    /// keeps clear of the others. Scored, as the lake's site is, so a seed
    /// always finds the best it has.
    fn find_oases(&self, params: &BadlandsParams, seed: u32) -> Vec<Oasis> {
        use std::f32::consts::{PI, TAU};
        let [few, many] = params.oases;
        let many = many.max(few);
        let span = (many - few + 1) as f32;
        let count = few + ((unit(hash3(seed, 0, 0x0A51_0001)) * span) as u32).min(many - few);
        let ring = |center: Vec2, radius: f32, samples: usize| -> Vec<f32> {
            (0..samples)
                .map(|s| center + Vec2::from_angle(s as f32 / samples as f32 * TAU) * radius)
                .map(|at| self.height_at(at.x, at.y))
                .collect()
        };
        let mut oases: Vec<Oasis> = Vec::new();
        for k in 0..count {
            let [small, large] = params.oasis_hectares;
            let hectares = small + (large - small).max(0.0) * unit(hash3(seed, k, 0x0A51_0002));
            let radius = (hectares.max(1.0) * 10_000.0 / PI).sqrt();
            let mut best: Option<(f32, Vec2)> = None;
            for attempt in 0..384u32 {
                let salt = attempt * 7 + k;
                let angle = unit(hash3(seed, salt, 0x0A51_0003)) * TAU;
                let distance = unit(hash3(seed, salt, 0x0A51_0004)).sqrt() * WORLD_SIZE * 0.32;
                let center = Vec2::from_angle(angle) * distance;
                let middle = self.height_at(center.x, center.y);
                if !(8.0..90.0).contains(&middle)
                    || oases
                        .iter()
                        .any(|it| it.center.distance(center) < it.radius + radius + 120.0)
                    || ring(center, params.pond_radius * 1.1, 12)
                        .iter()
                        .any(|h| *h < 6.0)
                {
                    continue;
                }
                let rim = ring(center, radius * 0.85, 16);
                let land = rim.iter().filter(|h| **h > 2.0).count() as f32 / rim.len() as f32;
                let mean = rim.iter().sum::<f32>() / rim.len() as f32;
                let high = rim.iter().copied().fold(f32::MIN, f32::max);
                let low = rim.iter().copied().fold(f32::MAX, f32::min);
                let score = land * 60.0 + (mean - middle).clamp(-20.0, 30.0) - (high - low) * 0.25;
                if best.is_none_or(|(b, _)| score > b) {
                    best = Some((score, center));
                }
            }
            if let Some((_, center)) = best {
                oases.push(Oasis {
                    center,
                    radius,
                    pond: params.pond_radius,
                });
            }
        }
        oases
    }

    /// Cut the badlands. The hills are pressed down into a desert floor, and
    /// tablelands rise from it where the cover noise says: a mesa on a sheer
    /// red wall, a butte standing on the highest of them, and where the ramp
    /// noise says, a slope up instead of a wall, so the tops are not all
    /// islands. A network of canyons cuts through the tablelands to the
    /// floor, and a shallow dry bed runs down the middle of each and on
    /// across the flats. Calm in the oases. Records how much of a bed each
    /// grid point is, for the classification.
    fn shape_badlands(&mut self, params: &TerrainParams) {
        let badlands = &params.badlands;
        let cover = Fbm::<Perlin>::new(params.seed.wrapping_add(0xBAD1))
            .set_octaves(3)
            .set_frequency(1.0 / 650.0)
            .set_persistence(0.45);
        let ramps = Fbm::<Perlin>::new(params.seed.wrapping_add(0xBAD3))
            .set_octaves(2)
            .set_frequency(1.0 / 400.0);
        let spacing = badlands.river_spacing.max(50.0);
        let river = Fbm::<Perlin>::new(params.seed.wrapping_add(0xBAD2))
            .set_octaves(2)
            .set_frequency(1.0 / spacing as f64)
            .set_persistence(0.35);
        // Widths in the river noise's own units: it changes about one unit
        // across a course's spacing.
        let wash = badlands.wash_width / spacing;
        let canyon = badlands.canyon_width / spacing;
        let mesa_edge = 1.0 - badlands.mesa_cover;
        let butte_edge = mesa_edge + badlands.butte_gap;
        self.wash = vec![0.0; GRID_VERTS * GRID_VERTS];
        for j in 0..GRID_VERTS {
            for i in 0..GRID_VERTS {
                let index = j * GRID_VERTS + i;
                let h = self.heights[index];
                if h <= SEA_LEVEL {
                    continue;
                }
                let x = WORLD_MIN + i as f32 * GRID_SPACING;
                let z = WORLD_MIN + j as f32 * GRID_SPACING;
                let at = Vec2::new(x, z);
                // 0 in an oasis's middle, 1 outside it.
                let calm = self
                    .oases
                    .iter()
                    .map(|it| {
                        smoothstep(it.radius * 0.55, it.radius * 1.15, it.center.distance(at))
                    })
                    .fold(1.0, f32::min);

                let floor = if h > 6.0 {
                    6.0 + (h - 6.0) * badlands.floor_relief
                } else {
                    h
                };
                let c = cover.get([x as f64, z as f64]) as f32 * 0.5 + 0.5;
                let ramp = smoothstep(
                    1.0 - badlands.ramp_share - 0.05,
                    1.0 - badlands.ramp_share + 0.05,
                    ramps.get([x as f64, z as f64]) as f32 * 0.5 + 0.5,
                );
                // A wall is the cover's edge drawn sharp; a ramp is it drawn
                // soft.
                let edge = 0.012 + 0.09 * ramp;
                let tiers = smoothstep(mesa_edge - edge, mesa_edge + edge, c)
                    * badlands.mesa_height
                    + smoothstep(butte_edge - edge, butte_edge + edge, c) * badlands.butte_height;

                let r = (river.get([x as f64, z as f64]) as f32).abs();
                let gorge = 1.0 - smoothstep(canyon * 0.45, canyon, r);
                let channel = 1.0 - smoothstep(0.0, wash, r);
                let raised = tiers * smoothstep(4.0, 16.0, h) * calm * (1.0 - gorge);
                let shaped = floor + raised - 2.5 * channel * calm;
                // A dry bed stays dry: never cut below a couple of metres
                // where the ground was above it.
                self.heights[index] = shaped.max(floor.min(2.0));
                self.wash[index] = channel * calm;
            }
        }
    }

    /// Sink each oasis into a gentle hollow and dig its pond below sea
    /// level, which the sea plane then fills, as it fills the lake.
    fn dig_ponds(&mut self, params: &BadlandsParams) {
        for oasis in self.oases.clone() {
            let reach = oasis.radius.max(oasis.pond);
            let min = ((oasis.center - Vec2::splat(reach) - Vec2::splat(WORLD_MIN)) / GRID_SPACING)
                .floor()
                .max(Vec2::ZERO);
            let max = ((oasis.center + Vec2::splat(reach) - Vec2::splat(WORLD_MIN)) / GRID_SPACING)
                .ceil()
                .min(Vec2::splat((GRID_VERTS - 1) as f32));
            for j in (min.y as usize)..=(max.y as usize) {
                for i in (min.x as usize)..=(max.x as usize) {
                    let x = WORLD_MIN + i as f32 * GRID_SPACING;
                    let z = WORLD_MIN + j as f32 * GRID_SPACING;
                    let distance = Vec2::new(x, z).distance(oasis.center);
                    let h = &mut self.heights[j * GRID_VERTS + i];
                    let hollow = 1.0 - (distance / oasis.radius).min(1.0);
                    let hollow = hollow * hollow * (3.0 - 2.0 * hollow);
                    *h = (*h - params.oasis_hollow * hollow).max(h.min(1.5));
                    let pond = 1.0 - (distance / oasis.pond).min(1.0);
                    let w = pond * pond * (3.0 - 2.0 * pond);
                    let target = SEA_LEVEL - params.pond_depth * w;
                    *h = *h * (1.0 - w) + target * w;
                }
            }
        }
    }

    /// The badlands' oases.
    pub fn oases(&self) -> &[Oasis] {
        &self.oases
    }

    /// How far into an oasis's green a point is: 1 well inside, 0 outside,
    /// with a ragged edge, so the green does not end at a drawn circle.
    pub fn oasis_green(&self, at: Vec2) -> f32 {
        self.oases
            .iter()
            .map(|it| {
                let wobble = (lattice_noise(at.x, at.y, 90.0, 0x0A51_0005) - 0.5) * 0.35
                    + (lattice_noise(at.x, at.y, 30.0, 0x0A51_0006) - 0.5) * 0.12;
                let edge = it.radius * (1.0 + wobble);
                1.0 - smoothstep(edge * 0.9, edge * 1.02, it.center.distance(at))
            })
            .fold(0.0, f32::max)
    }

    /// How much of a dry river bed a grid sample is, 0 to 1.
    pub fn wash_at_grid(&self, i: usize, j: usize) -> f32 {
        let i = i.min(GRID_VERTS - 1);
        let j = j.min(GRID_VERTS - 1);
        self.wash.get(j * GRID_VERTS + i).copied().unwrap_or(0.0)
    }

    pub fn volcano(&self) -> Option<&VolcanoSite> {
        self.volcano.as_ref()
    }

    pub fn lake(&self) -> Option<&LakeSite> {
        self.lake.as_ref()
    }

    /// Whether a point lies in the lake's basin rather than the sea.
    ///
    /// The one answer to "lake or sea", because the two are both water at
    /// `SEA_LEVEL` and differ only in what they mean: DESIGN.md, a lake does
    /// not save you — a predator follows you in — and the sea might, at a
    /// 1-in-5 risk of something worse. The sea's roll and the predators'
    /// steering both ask here. An oasis's pond is a lake by this rule too.
    pub fn in_lake(&self, at: Vec2) -> bool {
        self.lake
            .as_ref()
            .is_some_and(|lake| lake.center.distance(at) <= lake.radius)
            || self
                .oases
                .iter()
                .any(|it| it.center.distance(at) <= it.pond)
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

    /// Metres to the nearest water at a grid sample, clamped at the borders.
    #[inline]
    pub fn coast_distance_at_grid(&self, i: usize, j: usize) -> f32 {
        let i = i.min(GRID_VERTS - 1);
        let j = j.min(GRID_VERTS - 1);
        self.coast_distance[j * GRID_VERTS + i]
    }

    /// Metres to the nearest water at a world position, bilinearly interpolated.
    ///
    /// Zero in the sea, in a lake and in a crescent's bay; it rises walking
    /// inland and peaks in the middle of the widest part of the island. Together
    /// with altitude this is what the wind field is read from, so the shoreline
    /// and the sheltered interior are consequences of the island's shape rather
    /// than zones anyone placed.
    pub fn coast_distance_at(&self, x: f32, z: f32) -> f32 {
        let gx = ((x - WORLD_MIN) / GRID_SPACING).clamp(0.0, (GRID_VERTS - 1) as f32);
        let gz = ((z - WORLD_MIN) / GRID_SPACING).clamp(0.0, (GRID_VERTS - 1) as f32);

        let i = gx.floor() as usize;
        let j = gz.floor() as usize;
        let fx = gx - i as f32;
        let fz = gz - j as f32;

        let d00 = self.coast_distance_at_grid(i, j);
        let d10 = self.coast_distance_at_grid(i + 1, j);
        let d01 = self.coast_distance_at_grid(i, j + 1);
        let d11 = self.coast_distance_at_grid(i + 1, j + 1);

        let top = d00 + (d10 - d00) * fx;
        let bottom = d01 + (d11 - d01) * fx;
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
        let i = ((x - WORLD_MIN) / GRID_SPACING)
            .round()
            .clamp(0.0, (GRID_VERTS - 1) as f32) as usize;
        let j = ((z - WORLD_MIN) / GRID_SPACING)
            .round()
            .clamp(0.0, (GRID_VERTS - 1) as f32) as usize;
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

        match params.biome {
            Biome::Glacier => return self.glacier_surface(i, j, h, steepness, params),
            Biome::Badlands => return self.badlands_surface(i, j, h, steepness, params),
            Biome::Tropical => {}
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

    /// The glacier island's ground. Same terrain, colder rules:
    ///
    /// - **The shore is shingle**, so the beach band is `Rock`: grey stones
    ///   rather than sand, loud and hard underfoot. A quiet beach approach is
    ///   a tropical luxury.
    /// - **Only real cliffs are bare rock**; snow lies on everything gentler.
    /// - **The snow line is low**, a share of the land rather than an
    ///   altitude, wandering with a broad noise and dropping on north faces.
    ///   Everything above it is `Alpine`.
    /// - **Lowland snowfields** drift into a few flat patches below it, so
    ///   the tundra is not a clean band under a white cap.
    /// - **Everything else is `Tundra`.** No Grass, no Forest: the sparse
    ///   conifers stand on tundra (`foliage.rs`), not on a forest floor of
    ///   their own.
    fn glacier_surface(
        &self,
        i: usize,
        j: usize,
        h: f32,
        steepness: f32,
        params: &TerrainParams,
    ) -> Surface {
        let glacier = &params.glacier;
        if h <= SEA_LEVEL {
            return Surface::Seabed;
        }
        if h < params.beach_height * 0.8 || steepness > glacier.rock_steepness {
            return Surface::Rock;
        }

        let x = WORLD_MIN + i as f32 * GRID_SPACING;
        let z = WORLD_MIN + j as f32 * GRID_SPACING;
        // Two scales of wander plus a per-sample jitter: a ragged snow edge,
        // not a contour line drawn round the island.
        let wander = (lattice_noise(x, z, 260.0, 0x5_0E01) - 0.5) * 1.4
            + (lattice_noise(x, z, 70.0, 0x5_0E02) - 0.5) * 0.6;
        let jitter = (unit(hash3(i as u32, j as u32, 0x5_0E03)) - 0.5) * 4.0;
        // +Z is north, and a normal leaning north is a north-facing slope.
        let north = self.normal_at_grid(i, j).z;
        let line = self.snow_line + wander * 2.0 * glacier.snow_line_wobble
            - north * glacier.north_face_drop
            + jitter;
        if h > line {
            return Surface::Alpine;
        }

        // Drifts lie on gentle ground, not on slopes the wind scours.
        let drift = lattice_noise(x, z, 190.0, 0x5_0E04)
            + (unit(hash3(i as u32, j as u32, 0x5_0E05)) - 0.5) * 0.04;
        if steepness < 0.2 && drift > 1.0 - glacier.snowfield_cover * 2.2 {
            return Surface::Alpine;
        }

        Surface::Tundra
    }

    /// The badlands' ground, a hard country's rules:
    ///
    /// - **Water is seabed**, and the coast is sand.
    /// - **An oasis is green**: inside its ragged edge the ground is Grass,
    ///   and Forest on the flats near the water, so the tropical island's
    ///   palms, ferns and grass grow there by the tropical island's own
    ///   rules. Its pond has a narrow strand of sand.
    /// - **Anything steeper than `rock_steepness` is Redrock**: every mesa's
    ///   riser and every canyon wall.
    /// - **The dry beds are Wash.**
    /// - **Everything else is Hardpan**, the open ground the animals walk.
    fn badlands_surface(
        &self,
        i: usize,
        j: usize,
        h: f32,
        steepness: f32,
        params: &TerrainParams,
    ) -> Surface {
        if h <= SEA_LEVEL {
            return Surface::Seabed;
        }
        let at = Vec2::new(
            WORLD_MIN + i as f32 * GRID_SPACING,
            WORLD_MIN + j as f32 * GRID_SPACING,
        );
        if self.oasis_green(at) > 0.5 {
            let near_water = self
                .oases
                .iter()
                .any(|it| it.center.distance(at) < it.radius * 0.6);
            return if h < 1.2 {
                Surface::Sand
            } else if steepness > params.badlands.rock_steepness {
                Surface::Redrock
            } else if steepness < 0.12 && near_water {
                Surface::Forest
            } else {
                Surface::Grass
            };
        }
        if h < params.beach_height * 0.8 {
            Surface::Sand
        } else if steepness > params.badlands.rock_steepness {
            Surface::Redrock
        } else if self.wash_at_grid(i, j) > 0.5 {
            Surface::Wash
        } else {
            Surface::Hardpan
        }
    }

    /// The mission drop zone: gentle, dry ground reasonably near the island's
    /// centre. Searched outwards in widening rings rather than hardcoded, so a
    /// reseeded island never drops the player into the sea or onto a cliff.
    /// Doubles as the extraction point once missions exist.
    ///
    /// Never on a compound's pad. The compounds are sited *after* this, away
    /// from where it landed, and since every point off the pads is exactly
    /// the ground it was before they were cut, skipping them means asking
    /// again afterwards gives the same answer.
    pub fn find_drop_zone(&self) -> Vec3 {
        for ring in 0..60 {
            let radius = ring as f32 * 16.0;
            let samples = (8 + ring * 4).min(96);

            for s in 0..samples {
                let angle = s as f32 / samples as f32 * std::f32::consts::TAU;
                let x = radius * angle.cos();
                let z = radius * angle.sin();
                let y = self.height_at(x, z);

                if (6.0..70.0).contains(&y)
                    && 1.0 - self.normal_at(x, z).y < 0.14
                    && !self.near_a_pad(Vec2::new(x, z))
                {
                    return Vec3::new(x, y, z);
                }
            }
        }

        // Degenerate island; drop in at the centre and let the player cope.
        Vec3::new(0.0, self.height_at(0.0, 0.0), 0.0)
    }

    /// Classify the nearest grid sample to a world position.
    pub fn surface_at_world(&self, x: f32, z: f32, params: &TerrainParams) -> Surface {
        let i = ((x - WORLD_MIN) / GRID_SPACING)
            .round()
            .clamp(0.0, (GRID_VERTS - 1) as f32) as usize;
        let j = ((z - WORLD_MIN) / GRID_SPACING)
            .round()
            .clamp(0.0, (GRID_VERTS - 1) as f32) as usize;
        self.surface_at_grid(i, j, params)
    }

    /// Whether a world position is land a creature or player can stand on.
    /// Unused until M2 places animals; kept here as part of the query surface.
    #[allow(dead_code)]
    pub fn is_land(&self, x: f32, z: f32) -> bool {
        self.height_at(x, z) > SEA_LEVEL
    }
}

/// Smooth value noise over the world, in 0..1: a hashed lattice `cell`
/// metres across, smoothstep-interpolated so there are no visible creases.
///
/// For broad, cheap, deterministic patches — the glacier's snow line
/// wandering, its drifts, the stands its conifers grow in. A pure function of
/// position, so every consumer that asks about the same spot gets the same
/// answer, and nothing has to be stored.
pub fn lattice_noise(x: f32, z: f32, cell: f32, salt: u32) -> f32 {
    let fx = (x - WORLD_MIN) / cell.max(1.0);
    let fz = (z - WORLD_MIN) / cell.max(1.0);
    let (x0, z0) = (fx.floor(), fz.floor());
    let (tx, tz) = (fx - x0, fz - z0);
    let sx = tx * tx * (3.0 - 2.0 * tx);
    let sz = tz * tz * (3.0 - 2.0 * tz);
    let corner = |di: i32, dj: i32| {
        unit(hash3(
            (x0 as i32 + di) as u32,
            (z0 as i32 + dj) as u32,
            salt,
        ))
    };
    let top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * sx;
    let bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * sx;
    top + (bottom - top) * sz
}

impl Surface {
    /// How much noise the player makes crossing this ground, 0 silent to 1
    /// loudest.
    ///
    /// DESIGN.md: "surface matters as well as speed, which is why the
    /// heightfield already classifies ground into eight surface types" — this
    /// is that promise being kept. The figures are invented and meant to be
    /// tuned; what matters is the ordering, which is the part a player will
    /// feel. Forest undergrowth is the worst ground to hurry across and dry
    /// sand is the best, so a beach approach is quiet and a shortcut through
    /// the trees is not.
    pub fn noisiness(self) -> f32 {
        match self {
            // Wading. Splashing is nearly as bad as brush, and it is the
            // reason crossing a lake is not a free flank.
            Surface::Seabed => 0.85,
            Surface::Sand => 0.25,
            Surface::Grass => 0.55,
            // Ferns and fallen branches: the loudest ground there is, and the
            // ground the player most wants to cut through.
            Surface::Forest => 1.0,
            Surface::Rock => 0.70,
            Surface::Alpine => 0.45,
            // Loose scree off the cone.
            Surface::Basalt => 0.80,
            // Standing in it is fatal in ~1.5 s, so this figure never matters.
            Surface::Lava => 1.0,
            // Frozen tussock and a crust of frost over gravel: it crunches.
            // Louder than tropical grass, quieter than the shingle shore.
            Surface::Tundra => 0.60,
            // Loose grit and flakes off the sandstone: as loud as any rock.
            Surface::Redrock => 0.70,
            // Baked crust and grit: quieter than rock, louder than grass.
            Surface::Hardpan => 0.50,
            // Gravel and cobbles in the dry bed: they clatter.
            Surface::Wash => 0.65,
        }
    }

    /// The ground's colour, carried by the vertex colour. Since 2026-12-11
    /// a procedural detail layer per surface (`ground.rs`) multiplies it,
    /// averaging to 1, so this is still the colour the island reads as.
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
            // Pale straw-grey: dead grass and moss under frost. Well below
            // the snow, so the snow line reads from across the island.
            Surface::Tundra => LinearRgba::rgb(0.31, 0.30, 0.24),
            // Red sandstone, the colour of the badlands from across the
            // island.
            Surface::Redrock => LinearRgba::rgb(0.46, 0.17, 0.08),
            // Ochre clay, paler and yellower than the rock it weathered from.
            Surface::Hardpan => LinearRgba::rgb(0.52, 0.32, 0.17),
            // Pale sand and gravel: the dry beds show as light threads.
            Surface::Wash => LinearRgba::rgb(0.62, 0.50, 0.36),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The crescent roll has the same job as the volcano roll, and the same
    /// failure mode: a roll that ignored the seed would make every island the
    /// same shape.
    #[test]
    fn crescent_chance_is_honoured_across_seeds() {
        const SEEDS: u32 = 4096;

        for (chance, tolerance) in [(0.0, 0.0), (0.25, 0.03), (1.0, 0.0)] {
            let hits = (0..SEEDS)
                .filter(|&seed| {
                    TerrainParams {
                        seed: seed.wrapping_mul(2_654_435_761),
                        crescent_chance: chance,
                        ..TerrainParams::default()
                    }
                    .is_crescent()
                })
                .count();
            let rate = hits as f32 / SEEDS as f32;

            assert!(
                (rate - chance).abs() <= tolerance,
                "chance {chance} produced {rate} over {SEEDS} seeds",
            );
        }
    }

    /// The whole point of the crescent is a C: water in the bay, and the high
    /// ground out on the arm rather than in the middle of the island. Asserting
    /// the geometry rather than the mask, because the mask is the easy part and
    /// the elevation falling out of it is the part that could silently stop
    /// working.
    #[test]
    fn crescent_has_a_flooded_bay_and_high_ground_on_the_arm() {
        let params = TerrainParams {
            shape: IslandShape::Crescent,
            ..TerrainParams::default()
        };
        let field = Heightfield::generate(&params);
        let bay = params.bay_centre().expect("a crescent has a bay");

        assert!(
            field.height_at(bay.x, bay.y) < SEA_LEVEL,
            "the bay should be under water, found {} m",
            field.height_at(bay.x, bay.y),
        );

        // And deeper than the plain ocean floor, or `bay_depth` is doing
        // nothing and the bite reads as a puddle.
        let open_sea =
            Vec2::from_angle(bay.to_angle() + std::f32::consts::PI) * (WORLD_SIZE * 0.49);
        assert!(
            field.height_at(bay.x, bay.y) < field.height_at(open_sea.x, open_sea.y),
            "bay floor {} m should sit below the open seabed {} m",
            field.height_at(bay.x, bay.y),
            field.height_at(open_sea.x, open_sea.y),
        );

        // Walk the ring at the bay's own radius, away from the bay, and find the
        // highest ground on it. That is the arm of the C.
        let arm_radius = bay.length();
        let bay_bearing = bay.to_angle();
        let highest_on_arm = (0..180)
            .map(|step| {
                // Only the half of the ring opposite the bay.
                let offset = std::f32::consts::PI * (0.5 + step as f32 / 180.0);
                let p = Vec2::from_angle(bay_bearing + offset) * arm_radius;
                field.height_at(p.x, p.y)
            })
            .fold(f32::MIN, f32::max);

        assert!(
            highest_on_arm > params.beach_height,
            "the arm should carry real elevation, found {highest_on_arm} m",
        );
    }

    /// The whole point of the lake is that no island ends up with nothing to
    /// walk towards, and that is exactly the kind of guarantee that would
    /// break quietly: a siting rule that rejects every candidate produces a
    /// featureless island rather than an error. Every tightening of
    /// `find_lake_site` should be run past this.
    #[test]
    fn every_island_gets_either_a_volcano_or_a_lake() {
        for seed in 0..64u32 {
            let params = TerrainParams {
                seed,
                ..TerrainParams::default()
            };
            let field = Heightfield::generate(&params);

            assert!(
                field.volcano().is_some() || field.lake().is_some(),
                "seed {seed} has no landmark at all",
            );
            assert!(
                !(field.volcano().is_some() && field.lake().is_some()),
                "seed {seed} has both a volcano and a lake",
            );
        }
    }

    /// A basin that does not reach below sea level holds no water, because the
    /// lake is rendered by the sea plane rather than by anything of its own.
    /// Dug too deep or sited badly and it breaches the coast instead.
    #[test]
    fn a_lake_holds_water_and_keeps_its_shore() {
        // A seed that rolls no volcano, so it gets a lake.
        let params = TerrainParams {
            seed: 2,
            ..TerrainParams::default()
        };
        let field = Heightfield::generate(&params);
        let lake = *field
            .lake()
            .expect("seed 2 rolls no volcano, so it has a lake");

        assert!(
            field.height_at(lake.center.x, lake.center.y) < lake.surface,
            "the middle of the lake should be under water, found {} m",
            field.height_at(lake.center.x, lake.center.y),
        );

        // Dry land the whole way round, or it is an inlet rather than a lake.
        for step in 0..32 {
            let a = step as f32 / 32.0 * std::f32::consts::TAU;
            let rim = lake.center + Vec2::from_angle(a) * lake.radius * 1.08;
            let h = field.height_at(rim.x, rim.y);
            assert!(
                h > lake.surface,
                "the lake's rim should be dry all the way round, found {h} m at {a:.2} rad",
            );
        }
    }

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

    /// The wind field — and therefore scent, and therefore most of the hunt —
    /// is read off this. A distance transform that silently came out as all
    /// zeros, or saturated everywhere, would leave the whole island playing as
    /// one zone with nothing visibly broken.
    #[test]
    fn coast_distance_is_zero_in_the_water_and_rises_inland() {
        let params = TerrainParams::default();
        let field = Heightfield::generate(&params);

        // Open sea, well outside the coast, in all four directions.
        for bearing in 0..4 {
            let angle = bearing as f32 / 4.0 * std::f32::consts::TAU;
            let offshore = Vec2::from_angle(angle) * (WORLD_SIZE * 0.49);
            assert_eq!(
                field.coast_distance_at(offshore.x, offshore.y),
                0.0,
                "open sea at {offshore:?} is not water",
            );
        }

        // Somewhere inland is a long way from water, and the deepest land on
        // the island is further from water than the average bit of land.
        let mut deepest = 0.0f32;
        let mut land_samples = 0.0f32;
        let mut land_total = 0.0f32;
        for j in (0..GRID_VERTS).step_by(4) {
            for i in (0..GRID_VERTS).step_by(4) {
                if field.at(i, j) <= SEA_LEVEL {
                    continue;
                }
                let d = field.coast_distance_at_grid(i, j);
                deepest = deepest.max(d);
                land_total += d;
                land_samples += 1.0;
            }
        }

        assert!(land_samples > 0.0, "the default island has no land");
        assert!(
            deepest > 200.0,
            "nowhere on a 3 km island is more than {deepest:.0} m from water",
        );
        assert!(
            deepest < WORLD_SIZE,
            "the distance transform saturated at {deepest:.0} m, so some land \
             never reached any water",
        );
        let mean = land_total / land_samples;
        assert!(
            mean > 20.0 && mean < deepest,
            "mean distance inland of {mean:.0} m is not between the shore and \
             the deepest point ({deepest:.0} m)",
        );
    }

    /// Both sweeps of the distance transform have to run, and a shoreline has
    /// to read as a shoreline from whichever side the land happens to lie — the
    /// forward sweep alone only ever sees water up and to the left, which would
    /// make every west-facing beach report as deep inland.
    #[test]
    fn every_shore_reads_as_a_shore_whichever_way_it_faces() {
        let field = Heightfield::generate(&TerrainParams::default());

        // Walk in from the map edge along each of eight bearings until the
        // ground is dry, and check that the first dry sample is close to water.
        for step in 0..8 {
            let angle = step as f32 / 8.0 * std::f32::consts::TAU;
            let direction = Vec2::from_angle(angle);

            let mut found = None;
            for metres in (0..((WORLD_SIZE * 0.5) as usize)).rev().step_by(4) {
                let p = direction * metres as f32;
                if field.height_at(p.x, p.y) > SEA_LEVEL {
                    found = Some(p);
                    break;
                }
            }

            let Some(shore) = found else {
                continue;
            };
            let distance = field.coast_distance_at(shore.x, shore.y);
            assert!(
                distance < 30.0,
                "the shore at {shore:?}, facing {:.0}°, reports {distance:.0} m from water",
                angle.to_degrees(),
            );
        }
    }

    /// The grid constants have to agree with the world size, or the last strip
    /// of the island is generated but never meshed.
    #[test]
    fn grid_matches_world_size() {
        assert_eq!(GRID_CELLS as f32 * GRID_SPACING, WORLD_SIZE);
    }

    /// Share of each surface over the island's land, sampled every other
    /// grid point.
    fn land_shares(field: &Heightfield, params: &TerrainParams) -> Vec<(Surface, f32)> {
        let mut counts: Vec<(Surface, u32)> = Vec::new();
        let mut land = 0u32;
        for j in (0..GRID_VERTS).step_by(2) {
            for i in (0..GRID_VERTS).step_by(2) {
                if field.at(i, j) <= SEA_LEVEL {
                    continue;
                }
                land += 1;
                let surface = field.surface_at_grid(i, j, params);
                match counts.iter_mut().find(|(it, _)| *it == surface) {
                    Some((_, n)) => *n += 1,
                    None => counts.push((surface, 1)),
                }
            }
        }
        counts
            .into_iter()
            .map(|(surface, n)| (surface, n as f32 / land.max(1) as f32))
            .collect()
    }

    fn share_of(shares: &[(Surface, f32)], surface: Surface) -> f32 {
        shares
            .iter()
            .find(|(it, _)| *it == surface)
            .map_or(0.0, |(_, share)| *share)
    }

    /// Andrew, 2026-12-11: "Start the glacier island too." It has to be the
    /// same generator dressed cold: no volcano even where the seed would
    /// roll one, a low snow line, open tundra for the animals to live on,
    /// and none of the tropical island's ground.
    #[test]
    fn a_glacier_island_is_snow_rock_and_tundra() {
        // 0xC0FFEE, 9 and 15 roll volcanoes on the tropical island; 2 does not.
        for seed in [0xC0FFEE, 9, 15, 2] {
            let tropical = TerrainParams {
                seed,
                ..TerrainParams::default()
            };
            let glacier = TerrainParams {
                biome: Biome::Glacier,
                ..tropical.clone()
            };
            let warm = Heightfield::generate(&tropical);
            let cold = Heightfield::generate(&glacier);

            assert!(cold.volcano().is_none(), "seed {seed}: a glacier volcano");
            assert!(cold.lake().is_some(), "seed {seed}: no lake to replace it");

            let warm_shares = land_shares(&warm, &tropical);
            let cold_shares = land_shares(&cold, &glacier);
            let tundra = share_of(&cold_shares, Surface::Tundra);
            let alpine = share_of(&cold_shares, Surface::Alpine);
            let warm_alpine = share_of(&warm_shares, Surface::Alpine);
            assert!(
                tundra > 0.20,
                "seed {seed}: only {tundra:.2} of the glacier is tundra ({cold_shares:?})",
            );
            assert!(
                alpine > 0.25 && alpine > warm_alpine * 2.5,
                "seed {seed}: glacier snow {alpine:.2} against tropical {warm_alpine:.2}",
            );
            for warm_only in [
                Surface::Sand,
                Surface::Grass,
                Surface::Forest,
                Surface::Basalt,
                Surface::Lava,
            ] {
                assert_eq!(
                    share_of(&cold_shares, warm_only),
                    0.0,
                    "seed {seed}: {warm_only:?} on the glacier",
                );
            }
        }
    }

    /// A glacier does not roll a volcano even when it is told it always
    /// should: the chance slider belongs to the tropical island.
    #[test]
    fn a_glacier_never_has_a_volcano() {
        for seed in 0..16u32 {
            let params = TerrainParams {
                seed,
                biome: Biome::Glacier,
                volcano: VolcanoParams {
                    chance: 1.0,
                    ..VolcanoParams::default()
                },
                ..TerrainParams::default()
            };
            let field = Heightfield::generate(&params);
            assert!(field.volcano().is_none(), "seed {seed}");
            assert!(field.lake().is_some(), "seed {seed} has no landmark");
        }
    }

    /// The badlands, as Andrew gave them on 2026-12-17, over several seeds:
    /// - one or two oases of 50 to 100 hectares, each a pond of water that
    ///   is a lake by [`Heightfield::in_lake`], with green round it of
    ///   about the oases' size;
    /// - red rock, hardpan and dry beds over the rest, hardpan the commonest
    ///   ground of all;
    /// - tablelands standing well over the desert floor;
    /// - never a volcano or a lake, even told to always have a volcano.
    #[test]
    fn the_badlands_have_mesas_dry_beds_and_their_oases() {
        for seed in [1u32, 2, 3, 7, 11] {
            let params = TerrainParams {
                seed,
                biome: Biome::Badlands,
                volcano: VolcanoParams {
                    chance: 1.0,
                    ..VolcanoParams::default()
                },
                ..TerrainParams::default()
            };
            let field = Heightfield::generate(&params);
            assert!(field.volcano().is_none(), "seed {seed}: a volcano");
            assert!(field.lake().is_none(), "seed {seed}: a lake as well");
            let oases = field.oases();
            assert!(
                (1..=2).contains(&oases.len()),
                "seed {seed}: {} oases",
                oases.len()
            );
            for oasis in oases {
                let hectares = oasis.hectares();
                assert!(
                    (50.0..=100.0).contains(&hectares),
                    "seed {seed}: an oasis of {hectares:.0} ha"
                );
                assert!(
                    field.height_at(oasis.center.x, oasis.center.y) < SEA_LEVEL,
                    "seed {seed}: the pond is dry"
                );
                assert!(
                    field.in_lake(oasis.center),
                    "seed {seed}: the pond is not a lake"
                );
            }

            let mut counts = [0usize; super::super::ground::LAYERS.len()];
            let (mut floor, mut tops) = (Vec::new(), 0usize);
            for j in 0..GRID_VERTS {
                for i in 0..GRID_VERTS {
                    let surface = field.surface_at_grid(i, j, &params);
                    counts[super::super::ground::layer_of(surface) as usize] += 1;
                    if surface == Surface::Hardpan {
                        floor.push(field.at(i, j));
                    }
                    if field.at(i, j) > 60.0 {
                        tops += 1;
                    }
                }
            }
            let count = |surface: Surface| counts[super::super::ground::layer_of(surface) as usize];
            let cell = GRID_SPACING * GRID_SPACING / 10_000.0;
            let green = (count(Surface::Grass) + count(Surface::Forest)) as f32 * cell;
            let nominal: f32 = oases.iter().map(Oasis::hectares).sum();
            assert!(
                green > nominal * 0.5 && green < nominal * 1.6,
                "seed {seed}: {green:.0} ha of green for {nominal:.0} ha of oasis"
            );
            let land_total: usize = super::super::ground::LAYERS
                .iter()
                .filter(|it| **it != Surface::Seabed)
                .map(|it| count(*it))
                .sum();
            println!(
                "seed {seed}: land {land_total}, hardpan {}, red rock {}, wash {}, green {green:.0} ha \
                 for {nominal:.0}, sand {}, tops {tops}",
                count(Surface::Hardpan),
                count(Surface::Redrock),
                count(Surface::Wash),
                count(Surface::Sand),
            );
            for surface in [Surface::Redrock, Surface::Wash] {
                assert!(
                    count(surface) * 200 > land_total,
                    "seed {seed}: hardly any {surface:?}"
                );
            }
            for surface in [
                Surface::Tundra,
                Surface::Alpine,
                Surface::Rock,
                Surface::Basalt,
            ] {
                assert_eq!(
                    count(surface),
                    0,
                    "seed {seed}: {surface:?} on the badlands"
                );
            }
            let land = |surface: &Surface| !matches!(surface, Surface::Seabed);
            let commonest = super::super::ground::LAYERS
                .iter()
                .filter(|it| land(it))
                .max_by_key(|it| count(**it))
                .copied();
            assert_eq!(commonest, Some(Surface::Hardpan), "seed {seed}");
            floor.sort_by(f32::total_cmp);
            let median = floor[floor.len() / 2];
            assert!(
                tops > 5000,
                "seed {seed}: no tablelands standing over {median:.0} m"
            );
        }
    }

    /// The rules the tropical island was classified by before biomes
    /// existed, restated here so a change to the glacier's branch cannot
    /// leak into it unnoticed.
    fn tropical_as_it_was(
        field: &Heightfield,
        i: usize,
        j: usize,
        params: &TerrainParams,
    ) -> Surface {
        let h = field.at(i, j);
        let steepness = 1.0 - field.normal_at_grid(i, j).y;
        if let Some(v) = field.volcano() {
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

    /// Adding a biome changed nothing about the tropical island: the same
    /// seed classifies exactly as it did, it has no tundra, and the glacier
    /// is the very same terrain underneath (on a seed with no volcano to
    /// tell them apart).
    #[test]
    fn the_tropical_island_is_unchanged() {
        for seed in [0xC0FFEE, 2, 9] {
            let params = TerrainParams {
                seed,
                ..TerrainParams::default()
            };
            let field = Heightfield::generate(&params);
            for j in (0..GRID_VERTS).step_by(3) {
                for i in (0..GRID_VERTS).step_by(3) {
                    let surface = field.surface_at_grid(i, j, &params);
                    assert_ne!(surface, Surface::Tundra, "seed {seed}: tundra at {i},{j}");
                    assert_eq!(
                        surface,
                        tropical_as_it_was(&field, i, j, &params),
                        "seed {seed} at {i},{j}"
                    );
                }
            }
        }

        let tropical = TerrainParams {
            seed: 2,
            ..TerrainParams::default()
        };
        let glacier = TerrainParams {
            biome: Biome::Glacier,
            ..tropical.clone()
        };
        let (warm, cold) = (
            Heightfield::generate(&tropical),
            Heightfield::generate(&glacier),
        );
        assert!(
            warm.volcano().is_none(),
            "seed 2 was chosen for having none"
        );
        for j in (0..GRID_VERTS).step_by(16) {
            for i in (0..GRID_VERTS).step_by(16) {
                assert_eq!(warm.at(i, j), cold.at(i, j), "terrain differs at {i},{j}");
            }
        }
    }

    #[test]
    fn biome_names_round_trip() {
        for biome in Biome::ALL {
            assert_eq!(Biome::parse(biome.name()), Some(biome));
        }
        assert_eq!(Biome::parse("Glacier"), Some(Biome::Glacier));
        assert_eq!(Biome::parse("desert"), None);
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
