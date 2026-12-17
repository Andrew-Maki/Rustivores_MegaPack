//! Ambient life in the air: flying reptiles over the dinosaur islands, birds
//! over the glacier. Andrew's pick for after M6, 2026-12-17 ("Ambient life").
//!
//! The source games had ambient flyers — Dimorphodon and Pteranodon over the
//! islands — that did nothing but fly. These do two things more, and both are
//! information for the hunter rather than new rules for the island:
//!
//! * **They flush.** A flock the hunter walks under, or that a gunshot's
//!   report reaches, climbs away from it. Birds going up off a hillside are a
//!   sign that something is there, and on a survival hunt every shot is seen
//!   as well as heard.
//! * **Scavengers circle a fresh kill.** Ravens on the glacier come to a kill
//!   that is minutes old and circle low over it. A carcass is "a place the
//!   player can learn" (DESIGN.md), and ravens over one show where it is from
//!   a long way off, and so where its predator will be.
//!
//! They are ambient. Nothing on the island perceives them, the minimap does
//! not show them, and a round passes through them. They are not
//! [`Creature`](crate::creatures::Creature)s, so no system that reads the
//! animals sees them.
//!
//! **Flight** ([`flight`]) is a flock circling a patch of sky, its anchor,
//! for a minute or two, then picking another within its range of home, where
//! its kind likes to be: Pteranodon over the coast, eagles over the high
//! ground. Each member follows the circle by a vector field (straight at it
//! from far outside, round it once on it). It turns no faster than its wings
//! allow, banks into the turn as much as the turn needs, and holds its height
//! above the highest ground on the way it is going, round the turn it is in.

use bevy::prelude::*;

use crate::world::heightfield::{Biome, TerrainParams};

pub mod flight;
pub mod mesh;
pub mod panel;
mod selftest;

pub use flight::{Carrion, Flock, FlockMode, Flocks, circle_floor};

/// What kind of wing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wing {
    /// A pterosaur's: skin stretched from one long finger back to the leg,
    /// coming to a point at the tip, with no gaps in it.
    Membrane,
    /// A bird's: a broad arm, and a hand ending in `fingers` separate flight
    /// feathers. The slotted tip is what an eagle is known by at a distance.
    Feathered { fingers: u32 },
}

/// Where a kind of flyer likes to be: what an anchor it circles has to be
/// over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Haunt {
    /// Over the shore and the shallows: a fish-eater's beat.
    Coast,
    /// Over the island's high ground, riding what rises off it.
    Heights,
    /// Low over the land, below the high ground: the forest and the slopes.
    Lowland,
    /// Anywhere over the land.
    Anywhere,
}

impl Haunt {
    pub const ALL: [Haunt; 4] = [
        Haunt::Coast,
        Haunt::Heights,
        Haunt::Lowland,
        Haunt::Anywhere,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Haunt::Coast => "the coast",
            Haunt::Heights => "the high ground",
            Haunt::Lowland => "the lowland",
            Haunt::Anywhere => "anywhere over land",
        }
    }
}

/// Which call a flyer makes: one synthesised sound each
/// ([`crate::audio::synth::flyer_call`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    /// A hoarse, low rasp. Nobody knows what a Pteranodon sounded like, so it
    /// is a guess that fits the size.
    Pteranodon,
    /// High, quick chittering.
    Dimorphodon,
    /// The raven's deep, rolling croak, two or three at a time.
    Raven,
    /// A golden eagle's thin, high yelps.
    Eagle,
}

impl Call {
    pub const ALL: [Call; 4] = [
        Call::Pteranodon,
        Call::Dimorphodon,
        Call::Raven,
        Call::Eagle,
    ];

    /// Its place in [`Call::ALL`], which is the order the sounds are made in.
    pub fn index(self) -> usize {
        self as usize
    }
}

/// A flyer's colours, sRGB, painted per vertex: the body above and below,
/// the wings above and below, the head, the beak, and a crest or a tail vane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plumage {
    pub back: [f32; 3],
    pub belly: [f32; 3],
    pub wing_top: [f32; 3],
    pub wing_under: [f32; 3],
    pub head: [f32; 3],
    pub beak: [f32; 3],
    pub crest: [f32; 3],
}

/// What a flyer's meshes are built from. Every number here is baked into the
/// meshes, so a change to one respawns the flocks.
#[derive(Clone, Debug, PartialEq)]
pub struct FlyerBody {
    /// Tip to tip, metres.
    pub wingspan: f32,
    /// The body, tail end to the base of the neck.
    pub body_length: f32,
    pub body_radius: f32,
    pub neck_length: f32,
    /// The skull, from the neck to where the beak starts.
    pub head_length: f32,
    pub head_radius: f32,
    pub beak_length: f32,
    /// How far the beak bends down from straight ahead, radians: none for a
    /// Pteranodon's dagger, the most for an eagle's hook.
    pub beak_droop: f32,
    /// A crest swept back off the skull (Pteranodon); 0 for none.
    pub crest_length: f32,
    /// A pterosaur's tail, or a bird's fan.
    pub tail_length: f32,
    pub wing: Wing,
    /// The wing's depth where it meets the body, as a share of one wing's
    /// span: a Pteranodon's long narrow wing against a raven's broad one.
    pub chord: f32,
    pub plumage: Plumage,
}

/// One kind of flyer: its body, where it lives, how many fly together, how
/// it flies, what flushes it, and its call. Everything but `body`, `island`,
/// `flocks` and `flock` is read live.
#[derive(Clone, Debug, PartialEq)]
pub struct FlyerSpecies {
    pub name: String,
    /// The kind of island it flies over. A pterosaur's `Tropical` means both
    /// dinosaur islands ([`flies_over`]).
    pub island: Biome,
    pub body: FlyerBody,
    /// How many flocks an island has.
    pub flocks: u32,
    /// How many fly in each, fewest to most.
    pub flock: [u32; 2],
    /// Cruising speed through the air, m/s.
    pub airspeed: f32,
    /// The tightest circle it can turn, metres.
    pub turn_radius: f32,
    /// Wingbeats a second.
    pub flap_rate: f32,
    /// How far the wings swing each beat, radians.
    pub flap_swing: f32,
    /// Share of level flight spent flapping: low for a soarer, high for a
    /// bird that rows its way about.
    pub flaps: f32,
    /// The wings' upward angle while gliding, radians: an eagle's shallow V.
    pub dihedral: f32,
    /// Height it circles at above the ground under its circle, metres.
    pub height: [f32; 2],
    /// Radius of the circles it flies, metres.
    pub circle: [f32; 2],
    pub haunt: Haunt,
    /// How far from home a flock's next circle can be, metres.
    pub roam: f32,
    /// How close the hunter can come before it flushes, metres; half that
    /// crouched.
    pub flush_distance: f32,
    /// Comes to circle over a fresh kill.
    pub scavenger: bool,
    pub call: Call,
    /// Average seconds between a flock's calls.
    pub call_interval: f32,
    /// How far a call carries, metres.
    pub call_distance: f32,
}

impl FlyerSpecies {
    /// **Pteranodon**: the great crested pterosaur of the source games'
    /// skies, over six metres across the wings, with a toothless dagger of a
    /// beak and a crest swept back behind it. A fish-eater, so it soars over
    /// the coast in wide, high circles and hardly ever beats its wings.
    pub fn pteranodon() -> Self {
        Self {
            name: "Pteranodon".into(),
            island: Biome::Tropical,
            body: FlyerBody {
                wingspan: 6.2,
                body_length: 0.75,
                body_radius: 0.15,
                neck_length: 0.4,
                head_length: 0.38,
                head_radius: 0.09,
                beak_length: 0.8,
                beak_droop: 0.0,
                crest_length: 0.65,
                tail_length: 0.1,
                wing: Wing::Membrane,
                chord: 0.2,
                plumage: Plumage {
                    back: [0.86, 0.86, 0.83],
                    belly: [0.94, 0.94, 0.92],
                    wing_top: [0.32, 0.28, 0.25],
                    wing_under: [0.70, 0.62, 0.52],
                    head: [0.90, 0.90, 0.87],
                    beak: [0.88, 0.80, 0.52],
                    crest: [0.78, 0.26, 0.12],
                },
            },
            flocks: 3,
            flock: [1, 3],
            airspeed: 11.0,
            turn_radius: 22.0,
            flap_rate: 1.0,
            flap_swing: 0.5,
            flaps: 0.12,
            dihedral: 0.03,
            height: [30.0, 75.0],
            circle: [60.0, 130.0],
            haunt: Haunt::Coast,
            roam: 700.0,
            flush_distance: 45.0,
            scavenger: false,
            call: Call::Pteranodon,
            call_interval: 28.0,
            call_distance: 260.0,
        }
    }

    /// **Dimorphodon**: the small pterosaur with the outsized head, a metre
    /// and a half across the wings, with a long tail ending in a vane. It
    /// flies low over the forest and the slopes in small, quick flocks,
    /// flapping more than it glides.
    pub fn dimorphodon() -> Self {
        Self {
            name: "Dimorphodon".into(),
            island: Biome::Tropical,
            body: FlyerBody {
                wingspan: 1.45,
                body_length: 0.24,
                body_radius: 0.06,
                neck_length: 0.09,
                head_length: 0.2,
                head_radius: 0.06,
                beak_length: 0.07,
                beak_droop: 0.05,
                crest_length: 0.0,
                tail_length: 0.5,
                wing: Wing::Membrane,
                chord: 0.33,
                plumage: Plumage {
                    back: [0.26, 0.27, 0.17],
                    belly: [0.58, 0.52, 0.38],
                    wing_top: [0.24, 0.21, 0.16],
                    wing_under: [0.55, 0.45, 0.32],
                    head: [0.95, 0.66, 0.16],
                    beak: [0.92, 0.78, 0.22],
                    crest: [0.82, 0.22, 0.10],
                },
            },
            flocks: 3,
            flock: [3, 5],
            airspeed: 8.5,
            turn_radius: 5.0,
            flap_rate: 3.2,
            flap_swing: 0.7,
            flaps: 0.6,
            dihedral: 0.05,
            height: [10.0, 28.0],
            circle: [18.0, 40.0],
            haunt: Haunt::Lowland,
            roam: 400.0,
            flush_distance: 30.0,
            scavenger: false,
            call: Call::Dimorphodon,
            call_interval: 14.0,
            call_distance: 120.0,
        }
    }

    /// **Raven**: in place of the source game's Archaeopteryx, which is
    /// Jurassic, by the period-correct swaps of 2026-12-11. Black, broad
    /// winged, and **a scavenger**: ravens follow the wolves and come to
    /// what they kill. So on the glacier a kill is marked by ravens circling
    /// low over it, and their croaking.
    pub fn raven() -> Self {
        Self {
            name: "Raven".into(),
            island: Biome::Glacier,
            body: FlyerBody {
                wingspan: 1.3,
                body_length: 0.3,
                body_radius: 0.07,
                neck_length: 0.05,
                head_length: 0.1,
                head_radius: 0.05,
                beak_length: 0.07,
                beak_droop: 0.12,
                crest_length: 0.0,
                tail_length: 0.24,
                wing: Wing::Feathered { fingers: 5 },
                chord: 0.42,
                plumage: Plumage {
                    back: [0.07, 0.07, 0.09],
                    belly: [0.09, 0.09, 0.11],
                    wing_top: [0.06, 0.06, 0.08],
                    wing_under: [0.13, 0.13, 0.15],
                    head: [0.07, 0.07, 0.09],
                    beak: [0.05, 0.05, 0.05],
                    crest: [0.07, 0.07, 0.09],
                },
            },
            flocks: 4,
            flock: [2, 4],
            airspeed: 9.5,
            turn_radius: 6.0,
            flap_rate: 3.0,
            flap_swing: 0.6,
            flaps: 0.55,
            dihedral: 0.05,
            height: [15.0, 45.0],
            circle: [20.0, 45.0],
            haunt: Haunt::Anywhere,
            roam: 600.0,
            flush_distance: 40.0,
            scavenger: true,
            call: Call::Raven,
            call_interval: 9.0,
            call_distance: 220.0,
        }
    }

    /// **Golden eagle**: the other swap for the Archaeopteryx. It soars high
    /// over the glacier's peaks with its wings in a shallow V and the
    /// feathers at the tips spread like fingers, and is warier than anything
    /// else in the air.
    pub fn golden_eagle() -> Self {
        Self {
            name: "Golden eagle".into(),
            island: Biome::Glacier,
            body: FlyerBody {
                wingspan: 2.1,
                body_length: 0.48,
                body_radius: 0.1,
                neck_length: 0.07,
                head_length: 0.13,
                head_radius: 0.06,
                beak_length: 0.06,
                beak_droop: 0.35,
                crest_length: 0.0,
                tail_length: 0.32,
                wing: Wing::Feathered { fingers: 6 },
                chord: 0.44,
                plumage: Plumage {
                    back: [0.27, 0.18, 0.10],
                    belly: [0.22, 0.15, 0.09],
                    wing_top: [0.28, 0.19, 0.11],
                    wing_under: [0.20, 0.14, 0.09],
                    head: [0.66, 0.48, 0.22],
                    beak: [0.86, 0.74, 0.24],
                    crest: [0.27, 0.18, 0.10],
                },
            },
            flocks: 2,
            flock: [1, 2],
            airspeed: 12.5,
            turn_radius: 14.0,
            flap_rate: 2.0,
            flap_swing: 0.4,
            flaps: 0.08,
            dihedral: 0.14,
            height: [50.0, 130.0],
            circle: [50.0, 120.0],
            haunt: Haunt::Heights,
            roam: 900.0,
            flush_distance: 70.0,
            scavenger: false,
            call: Call::Eagle,
            call_interval: 45.0,
            call_distance: 320.0,
        }
    }

    /// Every kind of flyer, for every kind of island, in the order the dev
    /// panel offers them.
    pub fn all() -> Vec<FlyerSpecies> {
        vec![
            Self::pteranodon(),
            Self::dimorphodon(),
            Self::raven(),
            Self::golden_eagle(),
        ]
    }
}

/// The flyers and the rules they share. Not saved with the settings, like
/// the island's roster.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct FlyerParams {
    pub enabled: bool,
    pub species: Vec<FlyerSpecies>,
    /// Metres a flyer keeps above the highest ground under it and on the way
    /// it is going (round the turn it is in, twelve seconds on), whatever
    /// height its circle asks for.
    pub clearance: f32,
    /// Seconds a flushed flock keeps flying away before it settles to circle
    /// again, somewhere else.
    pub flushed_seconds: f32,
    /// How far off a scavenger notices a fresh kill, metres.
    pub carrion_range: f32,
    /// How long a kill is worth circling, seconds after it died.
    pub carrion_seconds: f32,
    /// How low scavengers circle over one, metres above the ground.
    pub carrion_height: f32,
    /// How tight their circle is, metres.
    pub carrion_radius: f32,
    /// Seconds a flock circles one patch of sky before it moves on, shortest
    /// to longest.
    pub circling_seconds: [f32; 2],
}

impl Default for FlyerParams {
    fn default() -> Self {
        Self {
            enabled: true,
            species: FlyerSpecies::all(),
            clearance: 6.0,
            flushed_seconds: 18.0,
            carrion_range: 700.0,
            carrion_seconds: 600.0,
            carrion_height: 16.0,
            carrion_radius: 22.0,
            circling_seconds: [40.0, 110.0],
        }
    }
}

/// What the flocks on the island were built from: change any of it and they
/// are built again.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    enabled: bool,
    island: (u32, Biome),
    kinds: Vec<(String, Biome, FlyerBody, u32, [u32; 2])>,
}

impl FlyerParams {
    /// The part of these that is baked into the flyers on this island.
    pub fn layout(&self, terrain: &TerrainParams) -> Layout {
        Layout {
            enabled: self.enabled,
            island: (terrain.seed, terrain.biome),
            kinds: self
                .species
                .iter()
                .map(|it| {
                    (
                        it.name.clone(),
                        it.island,
                        it.body.clone(),
                        it.flocks,
                        it.flock,
                    )
                })
                .collect(),
        }
    }
}

/// Which side a wing is on: `Left` grows along the body's +X.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WingSide {
    Left,
    Right,
}

impl WingSide {
    pub fn sign(self) -> f32 {
        match self {
            WingSide::Left => 1.0,
            WingSide::Right => -1.0,
        }
    }
}

/// Which part of a flyer a jointed mesh is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlyerLimb {
    Head,
    Tail,
    /// From the shoulder to the wrist.
    InnerWing(WingSide),
    /// From the wrist to the tip, hanging off the inner wing.
    OuterWing(WingSide),
}

/// One flyer: what it is, which flock it flies with, and how it is moving.
/// On the root entity, which carries the body's mesh.
#[derive(Component, Clone, Debug)]
pub struct Flyer {
    /// Its kind: an index into [`FlyerParams::species`].
    pub kind: usize,
    /// Its flock: an index into [`Flocks::list`].
    pub flock: usize,
    pub velocity: Vec3,
    /// Where it is in a wingbeat, 0 to 1.
    pub phase: f32,
    /// How hard it is flapping, 0 gliding to 1, eased.
    pub flapping: f32,
    /// Its own share of the flock's circle radius, so a flock spreads out
    /// round a circle rather than flying it in file.
    pub reach: f32,
    /// Its own height over the flock's, metres.
    pub lift: f32,
    /// How fast it is turning, radians a second, eased: what it banks by.
    pub turning: f32,
    pub salt: u32,
}

/// On every mesh of a flyer, root and parts alike: what the thermal scope
/// lights.
#[derive(Component)]
pub struct FlyerPart;

/// A jointed part of a flyer, posed every frame from its flyer's wingbeat.
#[derive(Component)]
pub struct FlyerJoint {
    pub limb: FlyerLimb,
    pub rest: Quat,
}

/// The flyer a part belongs to.
#[derive(Component)]
pub struct FlyerOf(pub Entity);

/// A flock called: the audio plays it where it was, if the hunter is in
/// earshot.
#[derive(Message, Clone, Copy, Debug)]
pub struct FlyerCalled {
    pub at: Vec3,
    pub call: Call,
    /// How far this call carries, metres.
    pub distance: f32,
}

/// Whether a kind whose island is `home` flies over an island of `biome`:
/// its own, and for the pterosaurs either dinosaur island, as the dinosaurs
/// under them are the same on both (Andrew, 2026-12-17).
pub fn flies_over(home: Biome, biome: Biome) -> bool {
    home == biome || (home.is_mesozoic() && biome.is_mesozoic())
}

/// Keeping the flocks, steering them, flying them and beating their wings,
/// as a set.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Flying;

pub struct FlyersPlugin;

impl Plugin for FlyersPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FlyerParams>()
            .init_resource::<Flocks>()
            .init_resource::<Carrion>()
            .add_message::<FlyerCalled>()
            .add_systems(
                Update,
                (
                    flight::maintain_flyers,
                    flight::note_the_dead,
                    flight::steer_the_flocks,
                    flight::fly,
                    flight::beat_the_wings,
                )
                    .chain()
                    .in_set(Flying)
                    .after(crate::creatures::Deciding),
            );
        selftest::register(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The four kinds hold to what they are meant to be: pterosaurs on the
    /// dinosaur islands and birds on the glacier, each island with something
    /// in its air and a scavenger on the glacier; the Pteranodon the largest
    /// by far; every body longer across the wings than nose to tail; and the
    /// numbers a flight needs all present and in order.
    #[test]
    fn every_flyer_is_a_flyer_of_its_island() {
        let all = FlyerSpecies::all();
        let mut names: Vec<&str> = all.iter().map(|it| it.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all.len(), "two flyers share a name");
        for biome in Biome::ALL {
            assert!(
                all.iter()
                    .any(|it| flies_over(it.island, biome) && it.flocks > 0),
                "nothing flies over the {} island",
                biome.name()
            );
        }
        for flyer in &all {
            let name = &flyer.name;
            let body = &flyer.body;
            match flyer.island {
                Biome::Tropical | Biome::Badlands => {
                    assert_eq!(body.wing, Wing::Membrane, "{name}")
                }
                Biome::Glacier => {
                    assert!(matches!(body.wing, Wing::Feathered { .. }), "{name}")
                }
            }
            let long = body.body_length
                + body.neck_length
                + body.head_length
                + body.beak_length
                + body.tail_length;
            assert!(body.wingspan > long, "{name} is longer than it is wide");
            assert!(flyer.airspeed > 3.0 && flyer.turn_radius > 0.0, "{name}");
            assert!(flyer.height[0] > 0.0 && flyer.height[0] <= flyer.height[1]);
            assert!(
                flyer.circle[0] > flyer.turn_radius,
                "{name} cannot fly its circle"
            );
            assert!(flyer.circle[0] <= flyer.circle[1], "{name}");
            assert!(
                flyer.flock[0] >= 1 && flyer.flock[0] <= flyer.flock[1],
                "{name}"
            );
            assert!((0.0..=1.0).contains(&flyer.flaps), "{name}");
            assert!((0.05..=0.6).contains(&body.chord), "{name}");
        }
        assert!(
            all.iter()
                .any(|it| it.island == Biome::Glacier && it.scavenger),
            "nothing on the glacier comes to a kill"
        );
        let biggest = all
            .iter()
            .max_by(|a, b| a.body.wingspan.total_cmp(&b.body.wingspan))
            .expect("flyers");
        assert_eq!(biggest.name, "Pteranodon");
    }

    /// A change to anything baked into a flyer rebuilds the flocks, and a
    /// change to how they fly does not.
    #[test]
    fn only_a_baked_change_rebuilds_the_flocks() {
        let terrain = TerrainParams::default();
        let params = FlyerParams::default();
        let before = params.layout(&terrain);
        let mut live = params.clone();
        live.species[0].airspeed += 3.0;
        live.species[0].flush_distance = 1.0;
        live.carrion_range = 10.0;
        assert_eq!(live.layout(&terrain), before);
        let mut baked = params.clone();
        baked.species[0].body.wingspan += 1.0;
        assert_ne!(baked.layout(&terrain), before);
        let mut more = params;
        more.species[2].flocks += 1;
        assert_ne!(more.layout(&terrain), before);
        let other = TerrainParams {
            seed: terrain.seed + 1,
            ..terrain
        };
        assert_ne!(FlyerParams::default().layout(&other), before);
    }
}
