//! Perception: what the animals know about the hunter.
//!
//! The three senses, to the rules in DESIGN.md under "Perception and
//! behaviour". This module **detects and nothing else** — it fills in a
//! [`Senses`] component per creature and stops there. What an animal *does*
//! about a detection is the behaviour pass, and keeping the two apart is
//! deliberate: a creature that flees is hard to tell from a creature that
//! never noticed, so detection needs to be observable on its own before
//! anything reacts to it.
//!
//! The shape of it:
//!
//! * **The hunter emits.** [`HunterSignals`] is computed once a frame — where
//!   the player is, how far their scent carries on the wind where they are
//!   standing, and how far their footsteps reach given their speed and the
//!   ground. One place, so every observer agrees.
//! * **Each creature receives.** Scent if it is downwind inside the plume,
//!   sound if it is inside the footstep radius, sight if the hunter is inside
//!   its cone and the terrain does not block the line.
//!
//! **Deliberately observer-agnostic.** Nothing here knows that the thing being
//! perceived is the player — it reads a position and two radii. That is what
//! makes creature-on-creature detection (a predator finding prey) and Siege's
//! playable dinosaur (human agents perceiving a creature) the same code with a
//! different emitter, which is the whole argument for building it properly now.
//!
//! What is **not** here yet, and is next: any reaction at all, creature-on-
//! creature perception, and foliage as cover. Sight is blocked by terrain only
//! — see [`line_of_sight_clear`].

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::creatures::{Creature, Species};
use crate::player::Player;
use crate::world::foliage::{Cover, Trees};
use crate::world::heightfield::{Heightfield, Surface, TerrainParams};
use crate::world::wind::{Wind, WindParams, heading_vector};

/// The senses' shared numbers — the ones that are not per-species.
///
/// Every figure here is a first pass invented to be tuned, on Andrew's
/// instruction of 2026-12-03: "slider panel, you make your best guesses for
/// first pass the user can tweak them if they want." The ones that are *not*
/// invented and must not drift are in DESIGN.md: 25-175 m of scent, 30-50 m of
/// footstep noise, silence when moving slowly, and silence in a full gale.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerceptionParams {
    /// Half-angle of the scent plume, in degrees, measured from the wind's
    /// flow direction at the hunter.
    ///
    /// A plume rather than a half-space: standing exactly crosswind of an
    /// animal 20 m away should not be the same as standing directly upwind of
    /// it. Wide enough that "downwind" is a region of the map and not a line
    /// the player has to thread.
    pub plume_half_angle: f32,
    /// Footstep radius on the quietest ground, moving at full speed, in still
    /// air. The bottom of DESIGN.md's 30-50 m band.
    pub footstep_radius_quiet: f32,
    /// Footstep radius on the noisiest ground, same conditions. The top of it.
    pub footstep_radius_loud: f32,
    /// Speed at or below which the player makes **no sound at all**, in m/s.
    ///
    /// Not a smaller radius — nothing. DESIGN.md: "patience has to be
    /// mechanically rewarded, not merely less bad." Set just above the crouch
    /// speed, so crouching is the silent gait and walking is not.
    pub silent_speed: f32,
    /// Speed at which footsteps reach their full radius. The sprint speed, so
    /// the loud end of the band is what sprinting costs.
    pub loud_speed: f32,
    /// Metres between terrain samples when testing a line of sight.
    ///
    /// The heightfield's own grid spacing: sampling finer cannot reveal
    /// anything, because the terrain has no detail between grid points.
    pub sight_step: f32,
    /// How long a creature goes on knowing roughly where the hunter was after
    /// losing all three senses, in seconds.
    ///
    /// After this, `last_known` is cleared and the animal genuinely does not
    /// know. It is the number that decides how hard breaking contact is: too
    /// short and stepping behind a rock erases you, too long and a predator
    /// that smelled you once converges on that spot forever.
    pub memory_seconds: f32,
    /// How far the noise of climbing a tree carries, up or down the trunk, in
    /// still air, before per-species sensitivity.
    ///
    /// A fixed radius rather than a gait: the climb is vertical, so the
    /// hunter's ground speed is zero throughout and the footstep curve would
    /// call it silent. It is anything but — bark scraping and a crown
    /// thrashing overhead. Pitched at a fast walk through brush, Andrew's
    /// "footsteps and rustling" tier, so a climb near an animal that has not
    /// noticed you is a gamble; sitting on the perch afterwards is silent.
    pub climb_noise: f32,
    /// How much of a body around the eye a tree has to cover to hide it, in
    /// metres added to the tree's own width. Andrew, 2026-12-07: "hiding
    /// behind a tree should hide you from an animal." Sight is tested eye to
    /// eye, a single line; this widens a 0.3 m palm trunk enough that
    /// standing squarely behind one hides you, without making a sapling a
    /// wall.
    pub tree_cover_margin: f32,
    /// How far in front of a crouched hunter a fern still hides them, in
    /// metres along the sight line. Andrew, 2026-12-07: ferns hide you "only
    /// when crouched". Inside a fern always counts; this is how close one has
    /// to be to count when the hunter is just behind it.
    pub fern_reach: f32,
}

impl Default for PerceptionParams {
    fn default() -> Self {
        Self {
            plume_half_angle: 40.0,
            footstep_radius_quiet: 30.0,
            footstep_radius_loud: 50.0,
            // The player crouches at 1.6 m/s and walks at 4.2, so this puts
            // the silent gait exactly where the controller already has one.
            silent_speed: 2.0,
            loud_speed: 8.0,
            sight_step: 4.0,
            memory_seconds: 8.0,
            climb_noise: 20.0,
            tree_cover_margin: 0.2,
            fern_reach: 2.0,
        }
    }
}

/// One species' senses.
///
/// Nested in [`CreatureParams`] the way `VolcanoParams` nests in
/// `TerrainParams`, which is the shape it needs to be in when species become
/// data files: this struct is the per-species unit, and today there is one of
/// it because there is one species.
///
/// All four are invented. The Allosaurus is DESIGN.md's "entry-level
/// carnivore", so these are deliberately middling — a Tyrannosaur's are the
/// ones meant to frighten, with "extreme senses, will cross an entire island
/// to reach you", and there is no point setting the entry-level animal's at
/// the top of the scale.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeciesSenses {
    /// How far it can see at all, in metres.
    pub sight_range: f32,
    /// Full width of its vision, in degrees. A predator's eyes face forward,
    /// so this is narrower than a herbivore's will be — the trade the real
    /// animals made, and a useful one here: a carnivore has to be faced
    /// roughly at you to see you, which is what makes flanking work.
    pub sight_cone: f32,
    /// Multiplies the scent range the wind gives the hunter. 1 is the
    /// DESIGN.md figure; above 1 is a better nose.
    pub scent_sensitivity: f32,
    /// Multiplies the hunter's footstep radius.
    pub hearing_sensitivity: f32,
}

impl SpeciesSenses {
    /// A predator's: forward-facing eyes, so a narrow arc, and nothing
    /// exceptional. The Allosaurus is the entry-level carnivore and the
    /// Tyrannosaur is the one with "extreme senses"; there is no point putting
    /// the first animal at the top of the scale.
    pub fn allosaurus() -> Self {
        Self {
            sight_range: 120.0,
            sight_cone: 140.0,
            scent_sensitivity: 1.0,
            hearing_sensitivity: 1.0,
        }
    }

    /// A prey animal's: **eyes on the sides of the head, so a far wider arc**,
    /// and better ears. It sees less far but is much harder to flank, which is
    /// the trade real herbivores make and the one that makes stalking one a
    /// different problem from stalking a carnivore.
    ///
    /// This is where being hunted shows up in the numbers rather than in the
    /// behaviour: a Stegosaurus is not braver than an Allosaurus, it is
    /// harder to approach.
    pub fn stegosaurus() -> Self {
        Self {
            sight_range: 85.0,
            sight_cone: 280.0,
            scent_sensitivity: 1.3,
            hearing_sensitivity: 1.4,
        }
    }

    /// **Tyrannosaurus** — the Allosaurus's senses, further and sharper.
    ///
    /// The apex predator should not be a better *shape* of animal than the
    /// entry-level one, it should be the same shape turned up: the same narrow
    /// forward arc, a nose that is famously enormous, and the range to start
    /// hunting you before you know it is on the island. Being harder to hide
    /// from is the whole of the difference.
    pub fn tyrannosaurus() -> Self {
        Self {
            sight_range: 165.0,
            sight_cone: 150.0,
            scent_sensitivity: 2.1,
            hearing_sensitivity: 1.2,
        }
    }

    /// **Triceratops** — a Stegosaurus's arc with better eyes.
    ///
    /// DESIGN.md calls the ceratopsians "the dangerous ones" among the
    /// herbivores, and that is about what they do when they notice you rather
    /// than about noticing. So the senses are a prey animal's; what makes one
    /// hard is that it is faster and it fights back.
    pub fn triceratops() -> Self {
        Self {
            sight_range: 110.0,
            sight_cone: 260.0,
            scent_sensitivity: 1.2,
            hearing_sensitivity: 1.3,
        }
    }

    /// Good all round, and quick to hear: the raptor that "gives you a hard
    /// time" is harder to creep up on than the Allosaurus.
    pub fn velociraptor() -> Self {
        Self {
            sight_range: 130.0,
            sight_cone: 150.0,
            scent_sensitivity: 1.5,
            hearing_sensitivity: 1.5,
        }
    }

    /// "Impressive senses": a better nose and ears than the Allosaurus.
    pub fn ceratosaurus() -> Self {
        Self {
            sight_range: 140.0,
            sight_cone: 145.0,
            scent_sensitivity: 1.5,
            hearing_sensitivity: 1.3,
        }
    }

    /// "Good speed and senses": between the Allosaurus and the Tyrannosaur.
    pub fn spinosaurus() -> Self {
        Self {
            sight_range: 140.0,
            sight_cone: 150.0,
            scent_sensitivity: 1.6,
            hearing_sensitivity: 1.1,
        }
    }

    /// Big eyes on the sides of a small head held high: sees far and wide.
    pub fn gallimimus() -> Self {
        Self {
            sight_range: 150.0,
            sight_cone: 290.0,
            scent_sensitivity: 1.1,
            hearing_sensitivity: 1.3,
        }
    }

    /// The nose that smells you before you see it.
    pub fn parasaurolophus() -> Self {
        Self {
            sight_range: 110.0,
            sight_cone: 280.0,
            scent_sensitivity: 1.9,
            hearing_sensitivity: 1.5,
        }
    }

    /// Poor eyes; a good nose and ears.
    pub fn ankylosaurus() -> Self {
        Self {
            sight_range: 60.0,
            sight_cone: 260.0,
            scent_sensitivity: 1.5,
            hearing_sensitivity: 1.5,
        }
    }

    /// "Better in the sensory department" than the other small herbivores.
    pub fn pachycephalosaurus() -> Self {
        Self {
            sight_range: 120.0,
            sight_cone: 280.0,
            scent_sensitivity: 1.6,
            hearing_sensitivity: 1.7,
        }
    }

    /// From eleven metres up it sees a long way; it has little else to worry
    /// about.
    pub fn brachiosaurus() -> Self {
        Self {
            sight_range: 170.0,
            sight_cone: 300.0,
            scent_sensitivity: 1.0,
            hearing_sensitivity: 0.9,
        }
    }

    /// The sharpest all-round senses of any plant-eater: the reason the
    /// Chasmosaurus sits at the hard end of DESIGN.md's herbivore ordering.
    /// Not the best at any one thing — the Gallimimus sees further, the
    /// Parasaurolophus smells better — but nothing is easier to come at.
    pub fn chasmosaurus() -> Self {
        Self {
            sight_range: 135.0,
            sight_cone: 290.0,
            scent_sensitivity: 1.8,
            hearing_sensitivity: 1.7,
        }
    }
}

impl Default for SpeciesSenses {
    fn default() -> Self {
        Self::allosaurus()
    }
}

/// What the hunter is giving away this frame.
///
/// Computed once and read by every observer, rather than each creature
/// re-deriving it. That is not only cheaper, it is the only way the HUD's
/// exposure readout and the animals can be guaranteed to agree — and a readout
/// that disagrees with the simulation is worse than no readout.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct HunterSignals {
    /// False until the player entity exists, which is one frame after the
    /// world is built.
    pub present: bool,
    /// Eye position, which is both the scent source and what a sight line is
    /// drawn to.
    pub eye: Vec3,
    /// Where the hunter's feet are: the eye less its height. What they are
    /// standing on — a roof, a catwalk — is read from here, and a bite is
    /// measured to the body between this and the eye.
    pub feet: Vec3,
    /// Ground speed in m/s, measured from movement rather than from the
    /// controller's parameters, so it is right while sliding down a slope or
    /// being repositioned.
    pub speed: f32,
    /// Wind speed where the hunter is standing.
    pub wind_speed: f32,
    /// How far their scent carries, before per-species sensitivity.
    pub scent_range: f32,
    /// How far their footsteps carry, before per-species sensitivity. Zero
    /// when moving slowly, and zero in a full gale.
    pub noise_radius: f32,
    /// Perched up a tree, where nothing can bite. Animals still see and smell
    /// the hunter up there — a tree hides nobody — but what they can *do*
    /// about it changes: wait below, or shake.
    pub treed: bool,
    /// The foot of that tree, when `treed`.
    pub tree_base: Vec2,
    /// The tree the hunter is in — on the trunk or perched — which hides them
    /// from nothing. Andrew, 2026-12-07: up a tree, a carnivore can see you.
    pub in_tree: Option<Entity>,
    /// Crouched on the ground — which is what lets the ferns hide them.
    pub crouched: bool,
    /// Previous frame's position, for the speed measurement.
    last_eye: Vec3,
}

impl HunterSignals {
    /// A hunter standing at a position, emitting nothing.
    ///
    /// Exists because building one by hand otherwise means setting `last_eye`,
    /// which is bookkeeping for the speed measurement rather than state anyone
    /// outside this module should be choosing. Used by the behaviour tests,
    /// which need a hunter in a known place without a player entity to put
    /// there.
    #[allow(dead_code)]
    pub fn standing_at(eye: Vec3) -> Self {
        Self {
            present: true,
            eye,
            // A standing hunter's: the default eye height.
            feet: eye - Vec3::Y * 1.75,
            last_eye: eye,
            ..Self::default()
        }
    }
}

/// What one creature currently knows about the hunter.
///
/// Three independent booleans rather than one "alerted" flag, because the
/// rules distinguish them: a wounded animal fights only while it can **see or
/// smell** the hunter, and hearing alone is what makes it investigate. Keeping
/// them separate is what lets behaviour read the rule straight out of
/// DESIGN.md instead of re-deriving it.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Senses {
    pub smells: bool,
    pub hears: bool,
    pub sees: bool,
    /// Where the hunter was when last detected by any sense.
    pub last_known: Option<Vec3>,
    /// Seconds since the last detection, or `None` if there has never been
    /// one. Zero while a detection is current.
    pub since_detection: Option<f32>,
}

impl Senses {
    /// Any sense at all.
    pub fn detects(&self) -> bool {
        self.smells || self.hears || self.sees
    }

    /// Enough to act on the hunter's position with confidence.
    ///
    /// DESIGN.md's wounded-animal rule, verbatim: it fights "depending if they
    /// can see or smell you". Hearing is excluded on purpose — a rustle gives
    /// a direction to investigate, not a target.
    ///
    /// Unused until the behaviour pass reads it; it lives here, tested, because
    /// it is the rule and not a convenience, and the place to state a rule is
    /// beside the data it reads.
    #[allow(dead_code)]
    pub fn can_place_hunter(&self) -> bool {
        self.smells || self.sees
    }
}

/// Measuring the hunter and sensing them, as a set, so anything that needs to
/// read this frame's detections — `--perception-test`, and behaviour next — can
/// order against it rather than against the individual systems.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Sensing;

pub struct PerceptionPlugin;

impl Plugin for PerceptionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PerceptionParams>()
            .init_resource::<HunterSignals>()
            // Chained: every creature must sense the same frame's signals, or
            // half the herd reacts to where the hunter was.
            .add_systems(
                Update,
                (measure_hunter, sense_hunter).chain().in_set(Sensing),
            );
    }
}

/// Work out what the hunter is emitting.
#[expect(
    clippy::too_many_arguments,
    reason = "what the hunter gives away is a product of the player, the wind \
              where they stand, the ground under them and the sense \
              thresholds; a struct would only move the list somewhere less \
              obvious"
)]
fn measure_hunter(
    time: Res<Time>,
    mut signals: ResMut<HunterSignals>,
    perception: Res<PerceptionParams>,
    player_params: Res<crate::player::PlayerParams>,
    wind: Res<WindParams>,
    field: Res<Heightfield>,
    terrain: Res<TerrainParams>,
    climb: Res<crate::player::Climb>,
    session: Res<crate::session::Session>,
    perks: Res<crate::perks::ActivePerks>,
    gear: Res<crate::gear::GearParams>,
    player: Option<Single<(&Transform, &Player)>>,
) {
    // A hunt that is over has no hunter in it: dead, or beamed up. Every
    // animal forgets them at once, which is also what stops a predator
    // chewing on the summary screen.
    let Some(player) = player.filter(|_| !session.over()) else {
        signals.present = false;
        return;
    };
    let (transform, hunter) = *player;
    let eye = transform.translation;

    // Measured from movement, not from PlayerParams: the controller's walk
    // speed is what it would do if unobstructed, and what matters here is what
    // it actually did. Horizontal only — falling is not a gait.
    let dt = time.delta_secs().max(f32::EPSILON);
    let travelled = (eye.xz() - signals.last_eye.xz()).length();
    let mut speed = if signals.present { travelled / dt } else { 0.0 };

    // **A teleport is not a gait.** Anything faster than a sprint did not come
    // from legs, so it makes no sound: the dev camera views and the
    // self-tests place the player directly, and the measurement read
    // 2226 m/s, which made the hunter audible across the entire island and
    // disturbed the very animal `--view-creature` exists to look at. Noclip
    // flying is the same case and should also be silent.
    if speed > player_params.sprint_speed * 1.5 {
        speed = 0.0;
    }

    let wind_speed = wind.speed_at(&field, eye.x, eye.z);
    let surface = field.surface_at_world(eye.x, eye.z, &terrain);

    *signals = HunterSignals {
        present: true,
        eye,
        feet: eye - Vec3::Y * hunter.eye_height,
        speed,
        wind_speed,
        // The two perks that touch what the hunter gives away, and the scent
        // mask, are applied here and nowhere else, so every reader — the
        // animals, the HUD, the map — sees the same figures (`crate::perks`,
        // `crate::gear`).
        scent_range: hunter_scent_range(
            &wind,
            wind_speed,
            &perks,
            crate::gear::mask_scale(&gear, &session),
        ),
        noise_radius: noise_radius(
            &perception,
            &wind,
            speed,
            surface.noisiness(),
            wind_speed,
            climb.on_the_trunk(),
            perks.footsteps,
        ),
        treed: climb.perched(),
        tree_base: climb.tree().map_or(Vec2::ZERO, |tree| tree.base.xz()),
        in_tree: climb.tree().map(|tree| tree.entity),
        crouched: hunter.gait == crate::player::Gait::Crouching
            && climb.state == crate::player::climb::ClimbState::Ground
            && !hunter.noclip,
        last_eye: eye,
    };
}

/// How far the hunter's footsteps carry.
///
/// Three multiplied factors, and two of them can zero it outright, which is
/// the whole character of the rule:
///
/// * **speed** — nothing at or below `silent_speed`, full at `loud_speed`;
/// * **ground** — scales across DESIGN.md's 30-50 m band by surface;
/// * **wind** — nothing at all in a full gale.
///
/// So the two ways to move silently are to move slowly, anywhere, or to move
/// fast on exposed high ground. Which is the trade the island is built on.
///
/// **Speed is squared, and that is the shape of Andrew's four tiers** (he gave
/// them on 2026-12-03): "crouch/crawl silent. walk, mostly quiet. fast walk
/// footsteps and rustling, run/sprint oh they can hear you if the sound reaches
/// them." A linear ramp put walking at 37% of the radius — 18 m through forest,
/// which is not "mostly quiet" by any reading. Squared puts it at 13%, so the
/// four tiers come out as four distinguishable bands rather than an even slope:
///
/// | Gait | m/s | Radius through forest |
/// | --- | --- | --- |
/// | crouch / crawl | 1.6 | **nothing** |
/// | walk | 4.2 | ~7 m |
/// | fast walk | 6.0 | ~22 m |
/// | run / sprint | 8.0 | 50 m |
///
/// The curve matters more than the exact numbers: the cost of hurrying should
/// be felt as a decision, and on a linear ramp every speed is a little worse
/// than the last, which is not a decision. Squared, walking is near enough to
/// free that patience is genuinely rewarded, and breaking into a run roughly
/// trebles what you give away.
fn footstep_radius(
    perception: &PerceptionParams,
    wind: &WindParams,
    speed: f32,
    noisiness: f32,
    wind_speed: f32,
) -> f32 {
    let span = (perception.loud_speed - perception.silent_speed).max(0.001);
    let effort = ((speed - perception.silent_speed) / span).clamp(0.0, 1.0);
    if effort <= 0.0 {
        return 0.0;
    }

    let ground = perception.footstep_radius_quiet
        + (perception.footstep_radius_loud - perception.footstep_radius_quiet)
            * noisiness.clamp(0.0, 1.0);

    ground * effort * effort * (1.0 - wind.noise_masking(wind_speed))
}

/// How far downwind the hunter's scent carries, before per-species
/// sensitivity: the wind's figure, shortened by the "slower scent spread"
/// perk once it is held, and by `mask` — the scent mask's share while it
/// lasts ([`crate::gear::mask_scale`]), 1 otherwise.
pub fn hunter_scent_range(
    wind: &WindParams,
    wind_speed: f32,
    perks: &crate::perks::ActivePerks,
    mask: f32,
) -> f32 {
    wind.scent_range(wind_speed) * perks.scent * mask.clamp(0.0, 1.0)
}

/// Everything the hunter is giving away by sound: footsteps, or the climb
/// when on a trunk, whichever carries further. The wind covers both alike —
/// a gale in the crown is louder than anyone climbing it.
///
/// `footstep_scale` is the "quieter footsteps" perk (1 without it). It
/// quietens the feet and not the climb: scrabbling up a trunk is not a
/// footstep.
pub fn noise_radius(
    perception: &PerceptionParams,
    wind: &WindParams,
    speed: f32,
    noisiness: f32,
    wind_speed: f32,
    climbing: bool,
    footstep_scale: f32,
) -> f32 {
    let footsteps =
        footstep_radius(perception, wind, speed, noisiness, wind_speed) * footstep_scale;
    if !climbing {
        return footsteps;
    }
    let climb = perception.climb_noise.max(0.0) * (1.0 - wind.noise_masking(wind_speed));
    footsteps.max(climb)
}

/// Fill in every creature's [`Senses`].
#[expect(
    clippy::too_many_arguments,
    reason = "sensing reads the hunter, the thresholds, the wind, and the four \
              things that block a line of sight: ground, trees, other cover \
              and the compounds' walls"
)]
fn sense_hunter(
    time: Res<Time>,
    signals: Res<HunterSignals>,
    perception: Res<PerceptionParams>,
    wind: Res<Wind>,
    field: Res<Heightfield>,
    trees: Res<Trees>,
    cover: Res<Cover>,
    compounds: Res<crate::world::compound::Compounds>,
    mut creatures: Query<(&Transform, &Creature, &Species, &mut Senses)>,
) {
    let dt = time.delta_secs();
    let flow = wind.flow();
    let plume_cosine = perception.plume_half_angle.to_radians().cos();

    for (transform, creature, species, mut sensed) in &mut creatures {
        // Per animal, because a carnivore and a plant-eater are supposed to
        // sense differently: forward-facing eyes and a long nose against
        // near-panoramic vision and better ears.
        let senses = &species.senses;
        let cone_cosine = (senses.sight_cone * 0.5).to_radians().cos();
        // The animal.s eye, as a height above the ground it stands on. Its
        // root transform already sits `leg_length` up, so only the neck is
        // added.
        let eye_above_root = species.eye_height() - species.leg_length;

        if !signals.present {
            *sensed = Senses::default();
            continue;
        }

        let position = transform.translation.xz();
        let to_hunter = signals.eye.xz() - position;
        let distance = to_hunter.length();
        // Standing inside the animal: every sense trivially true, and the
        // normalise below would be a divide by zero.
        let bearing = to_hunter.normalize_or_zero();

        let smells = scent_reaches(
            signals.eye.xz(),
            position,
            flow,
            plume_cosine,
            signals.scent_range * senses.scent_sensitivity,
        );

        // Hearing. A radius and nothing else: a sound tells you something is
        // out there, not where it is facing or whether a hill is in the way.
        let hears = signals.noise_radius > 0.0
            && distance <= signals.noise_radius * senses.hearing_sensitivity;

        // Sight. In range, inside the cone of its facing, and with neither
        // terrain nor cover in the way — cover last, as the dearest test.
        let facing = heading_vector(creature.heading);
        let animal_eye = transform.translation + Vec3::Y * eye_above_root;
        let sees = distance <= senses.sight_range
            && (bearing == Vec2::ZERO || bearing.dot(facing) >= cone_cosine)
            && line_of_sight_clear(&field, animal_eye, signals.eye, perception.sight_step)
            && !compounds.sight_blocked(animal_eye, signals.eye)
            && !cover_hides(&trees, &cover, &perception, animal_eye, &signals);

        sensed.smells = smells;
        sensed.hears = hears;
        sensed.sees = sees;

        if sensed.detects() {
            sensed.last_known = Some(signals.eye);
            sensed.since_detection = Some(0.0);
        } else if let Some(since) = &mut sensed.since_detection {
            *since += dt;
            // Forget where they were. Without this an animal that smelled the
            // hunter once walks to that spot for the rest of the session —
            // `last_known` is the only thing behaviour has to search towards,
            // so a stale one is indistinguishable from a fresh one and the
            // island slowly fills with predators converging on a place the
            // player left ten minutes ago.
            if *since > perception.memory_seconds {
                sensed.last_known = None;
            }
        }
    }
}

/// Whether something on the island hides the hunter from an eye: a tree or a
/// boulder in the way as drawn, or — crouched only — the ferns.
///
/// Terrain is [`line_of_sight_clear`], tested first because it is cheaper.
pub fn cover_hides(
    trees: &Trees,
    cover: &Cover,
    perception: &PerceptionParams,
    watcher: Vec3,
    signals: &HunterSignals,
) -> bool {
    let margin = perception.tree_cover_margin;
    (signals.crouched && cover.in_the_ferns(watcher, signals.eye, perception.fern_reach))
        || cover.rock_hides(watcher, signals.eye, margin)
        || trees.hides(watcher, signals.eye, margin, signals.in_tree)
}

/// Whether an animal is downwind of the hunter, and close enough to smell them.
///
/// **The vector runs hunter to animal**, because scent leaves the hunter and
/// travels along the wind. Getting that backwards makes the animals smell
/// everything *upwind* of them, which inverts the central mechanic of the
/// islands — the safe approach becomes the one that announces you — while
/// every animal still behaves plausibly and nothing on screen looks wrong.
///
/// It is a pure function for exactly that reason. The first version of this
/// lived inline in [`sense_hunter`] with the subtraction the other way round,
/// and a unit test that asserted the correct geometry **passed anyway**,
/// because it did the arithmetic itself instead of calling the code. It took
/// `--perception-test`, standing a hunter either side of a real animal, to
/// find it. Now there is one implementation and the test calls it.
pub fn scent_reaches(
    hunter: Vec2,
    animal: Vec2,
    flow: Vec2,
    plume_cosine: f32,
    range: f32,
) -> bool {
    let to_animal = animal - hunter;
    if to_animal.length() > range {
        return false;
    }

    // Standing on the animal is inside any plume.
    let bearing = to_animal.normalize_or_zero();
    bearing == Vec2::ZERO || bearing.dot(flow) >= plume_cosine
}

/// Whether terrain leaves a clear line between two points.
///
/// Marches the segment at `step` metres and asks the heightfield whether the
/// ground is above the line. That is the whole of it, and it is exact to the
/// limit of what the terrain can represent: sampling finer than the grid
/// spacing cannot find a hill that is not in the grid.
///
/// **Terrain only** — trees, boulders and ferns are [`cover_hides`], tested
/// after this because this is the cheaper of the two.
pub fn line_of_sight_clear(field: &Heightfield, from: Vec3, to: Vec3, step: f32) -> bool {
    let span = to.xz() - from.xz();
    let distance = span.length();
    if distance < step {
        return true;
    }

    let samples = (distance / step.max(0.5)).ceil() as usize;
    for sample in 1..samples {
        let along = sample as f32 / samples as f32;
        let point = from.xz() + span * along;
        let line = from.y + (to.y - from.y) * along;

        // Half a metre of tolerance, so the ground immediately under either
        // end does not block the line it starts from. Without it a creature
        // standing on any slope at all blinds itself.
        if field.height_at(point.x, point.y) > line + 0.5 {
            return false;
        }
    }

    true
}

/// The footstep radius at a given speed, on a given surface, in a given wind.
///
/// The dev panel's way of showing the four gait tiers as metres rather than as
/// sliders to be multiplied in your head. Tuning the curve means looking at
/// what the four gaits come out as, not at the exponent.
pub fn footsteps_at(
    perception: &PerceptionParams,
    wind: &WindParams,
    speed: f32,
    surface: Surface,
    wind_speed: f32,
) -> f32 {
    footstep_radius(perception, wind, speed, surface.noisiness(), wind_speed)
}

/// A summary of the herd's awareness, for the dev panel.
///
/// DESIGN.md asks for detections to be observable, and the reason is worth
/// restating: an animal reacting to something 175 m away and out of sight is
/// indistinguishable from a bug. Counting them is the cheap half of that; the
/// panel's wind map draws them individually.
#[derive(Clone, Copy, Default, Debug)]
pub struct Awareness {
    pub total: usize,
    pub smelling: usize,
    pub hearing: usize,
    pub seeing: usize,
}

impl Awareness {
    pub fn tally<'a>(senses: impl Iterator<Item = &'a Senses>) -> Self {
        let mut tally = Self::default();
        for sense in senses {
            tally.total += 1;
            tally.smelling += usize::from(sense.smells);
            tally.hearing += usize::from(sense.hears);
            tally.seeing += usize::from(sense.sees);
        }
        tally
    }

    pub fn aware(&self) -> usize {
        // Not a sum: one animal with all three senses is one animal.
        self.smelling.max(self.hearing).max(self.seeing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::PlayerParams;
    use crate::world::heightfield::{SEA_LEVEL, Surface};

    /// The silent gait has to be one the controller actually has: faster than
    /// a crouch and slower than a walk. If the controller's speeds move, this
    /// is the relationship that quietly breaks.
    fn crouch_is_the_silent_gait(perception: &PerceptionParams, player: &PlayerParams) -> bool {
        player.crouch_speed < perception.silent_speed && perception.silent_speed < player.walk_speed
    }

    fn params() -> (PerceptionParams, WindParams, SpeciesSenses) {
        (
            PerceptionParams::default(),
            WindParams::default(),
            SpeciesSenses::default(),
        )
    }

    /// The silent gait has to be a gait the controller actually has, or
    /// "moving slowly makes no sound" is a rule the player cannot use.
    #[test]
    fn crouching_is_silent_and_walking_is_not() {
        let (perception, wind, _) = params();
        let player = PlayerParams::default();

        assert!(
            crouch_is_the_silent_gait(&perception, &player),
            "crouch {} / silent {} / walk {} are in the wrong order",
            player.crouch_speed,
            perception.silent_speed,
            player.walk_speed,
        );

        let noisy_ground = Surface::Forest.noisiness();
        let crouching = footstep_radius(
            &perception,
            &wind,
            player.crouch_speed,
            noisy_ground,
            wind.inland_speed,
        );
        assert_eq!(
            crouching, 0.0,
            "crouching through forest should be silent, carried {crouching} m",
        );

        let walking = footstep_radius(
            &perception,
            &wind,
            player.walk_speed,
            noisy_ground,
            wind.inland_speed,
        );
        assert!(
            walking > 0.0,
            "walking should make some noise, carried {walking} m",
        );
    }

    /// Andrew's four gaits, 2026-12-03: "crouch/crawl silent. walk, mostly
    /// quiet. fast walk footsteps and rustling, run/sprint oh they can hear
    /// you if the sound reaches them."
    ///
    /// Four distinguishable bands rather than an even slope, which is what the
    /// squared speed term is for. Asserted as *relationships* rather than as
    /// exact metres, because the metres are sliders and the ordering is the
    /// mechanic: a change that made walking as loud as a fast walk would have
    /// quietly removed a tier while every number still looked plausible.
    ///
    /// All four are gaits the controller actually offers, since 2026-12-03:
    /// `Ctrl` crouches, tapping `Shift` toggles the hurry and holding it runs.
    /// A tier the player cannot select would be a rule they cannot use.
    #[test]
    fn the_four_gaits_are_four_distinguishable_tiers() {
        let (perception, wind, _) = params();
        let player = PlayerParams::default();
        // The loudest ground, so every tier is at its most audible.
        let through_brush = |speed: f32| {
            footstep_radius(
                &perception,
                &wind,
                speed,
                Surface::Forest.noisiness(),
                wind.inland_speed,
            )
        };

        let crouch = through_brush(player.crouch_speed);
        let walk = through_brush(player.walk_speed);
        let fast_walk = through_brush(player.fast_walk_speed);
        let sprint = through_brush(player.sprint_speed);

        assert_eq!(crouch, 0.0, "crouch and crawl are silent, got {crouch} m");
        assert!(
            walk > 0.0 && walk < perception.footstep_radius_loud * 0.25,
            "a walk should be mostly quiet — under a quarter of the full radius, got {walk:.1} m",
        );
        assert!(
            fast_walk > walk * 2.0,
            "a fast walk should be clearly louder than a walk: {walk:.1} m then {fast_walk:.1} m",
        );
        assert!(
            sprint > fast_walk * 1.8,
            "a sprint should be clearly louder again: {fast_walk:.1} m then {sprint:.1} m",
        );
        assert!(
            (sprint - perception.footstep_radius_loud).abs() < 0.01,
            "a sprint through brush is the full radius, got {sprint:.1} m",
        );
    }

    /// **Climbing makes noise; the perch does not.** The climb is vertical, so
    /// ground speed reads zero all the way up and footsteps alone would call
    /// it silent — which is how it shipped on 2026-12-04. A gale still covers
    /// it, the same as it covers footsteps.
    #[test]
    fn climbing_a_tree_is_heard_and_sitting_in_one_is_not() {
        let (perception, wind, _) = params();
        let still = wind.inland_speed;
        let forest = Surface::Forest.noisiness();

        let climbing = noise_radius(&perception, &wind, 0.0, forest, still, true, 1.0);
        let perched = noise_radius(&perception, &wind, 0.0, forest, still, false, 1.0);
        assert!(
            climbing > 10.0,
            "a climb should carry like a fast walk, got {climbing:.1} m"
        );
        assert_eq!(perched, 0.0, "sitting on the perch should be silent");

        let player = PlayerParams::default();
        let walk = footstep_radius(&perception, &wind, player.walk_speed, forest, still);
        let sprint = footstep_radius(&perception, &wind, player.sprint_speed, forest, still);
        assert!(
            climbing > walk && climbing < sprint,
            "a climb should be louder than a walk ({walk:.1} m) and quieter than a sprint \
             ({sprint:.1} m), got {climbing:.1} m",
        );

        let in_a_gale = noise_radius(
            &perception,
            &wind,
            0.0,
            forest,
            wind.mountain_speed,
            true,
            1.0,
        );
        assert_eq!(
            in_a_gale, 0.0,
            "a gale should cover a climb, left {in_a_gale} m"
        );
    }

    /// Andrew, 2026-12-07: ferns hide you **only when crouched**, and a
    /// boulder hides whoever is behind it as drawn — so crouching behind a
    /// waist-high rock hides you, and standing up shows your head over it.
    #[test]
    fn ferns_hide_a_crouched_hunter_and_boulders_hide_what_is_behind_them() {
        use crate::world::foliage::{Fern, Rock};
        let (perception, ..) = params();
        let player = PlayerParams::default();
        let ground = 10.0;
        let watcher = Vec3::new(0.0, ground + 3.5, 0.0);
        let hunter_at = |x: f32, crouched: bool| HunterSignals {
            crouched,
            ..HunterSignals::standing_at(Vec3::new(
                x,
                ground
                    + if crouched {
                        player.crouch_eye_height
                    } else {
                        player.stand_eye_height
                    },
                0.0,
            ))
        };

        let ferns = Cover::of(
            Vec::new(),
            vec![Fern {
                base: Vec3::new(30.0, ground, 0.0),
                radius: 1.0,
            }],
        );
        let trees = Trees::default();
        let hidden = |cover: &Cover, signals: &HunterSignals| {
            cover_hides(&trees, cover, &perception, watcher, signals)
        };
        assert!(
            hidden(&ferns, &hunter_at(30.3, true)),
            "crouched in a fern and still seen"
        );
        assert!(
            hidden(&ferns, &hunter_at(31.5, true)),
            "crouched just behind a fern and seen"
        );
        assert!(
            !hidden(&ferns, &hunter_at(30.3, false)),
            "standing in a fern should be seen"
        );
        assert!(
            !hidden(&ferns, &hunter_at(36.0, true)),
            "a fern 6 m in front is no cover"
        );

        // A rock 1.07 × 1.2 ≈ 1.3 m tall: above a crouched eye at 1.05 m,
        // below a standing one at 1.75 m.
        let rocks = Cover::of(
            vec![Rock {
                base: Vec3::new(30.0, ground, 0.0),
                size: 1.2,
            }],
            Vec::new(),
        );
        assert!(
            hidden(&rocks, &hunter_at(31.2, true)),
            "crouched behind a rock and seen"
        );
        assert!(
            !hidden(&rocks, &hunter_at(31.2, false)),
            "a standing head should show over it"
        );
        assert!(
            !hidden(&rocks, &hunter_at(28.8, true)),
            "hidden by a rock at your back"
        );
    }

    /// DESIGN.md's 30-50 m band, at the top of the speed range and in still
    /// air. These are Andrew's numbers and the band is the mechanic.
    #[test]
    fn sprinting_in_still_air_lands_in_the_specified_band() {
        let (perception, wind, _) = params();

        let quietest = footstep_radius(
            &perception,
            &wind,
            perception.loud_speed,
            Surface::Sand.noisiness(),
            wind.inland_speed,
        );
        let loudest = footstep_radius(
            &perception,
            &wind,
            perception.loud_speed,
            Surface::Forest.noisiness(),
            wind.inland_speed,
        );

        assert!(
            (30.0..=50.0).contains(&quietest) && (30.0..=50.0).contains(&loudest),
            "sprinting should carry 30-50 m; sand gave {quietest:.1} and forest {loudest:.1}",
        );
        assert!(
            loudest > quietest + 5.0,
            "the ground should matter: sand {quietest:.1} m vs forest {loudest:.1} m",
        );
    }

    /// **Silent in a gale.** Andrew's rule of 2026-12-03, and the one most
    /// likely to be quietly undone by a later change to the masking curve: a
    /// linear ramp that stopped at 0.9 would leave a 5 m whisper that nothing
    /// in the design asks for, and no screenshot or log would show it.
    #[test]
    fn a_full_gale_silences_the_hunter_completely() {
        let (perception, wind, _) = params();

        let sprinting_through_brush = footstep_radius(
            &perception,
            &wind,
            perception.loud_speed,
            Surface::Forest.noisiness(),
            wind.mountain_speed,
        );
        assert_eq!(
            sprinting_through_brush, 0.0,
            "a full gale should cover the hunter completely, left {sprinting_through_brush} m",
        );

        // And the sheltered interior is where it is worst, which is the other
        // half of the trade.
        let sheltered = footstep_radius(
            &perception,
            &wind,
            perception.loud_speed,
            Surface::Forest.noisiness(),
            wind.inland_speed,
        );
        assert!(
            sheltered >= perception.footstep_radius_loud - 0.01,
            "still air should give the full radius, gave {sheltered:.1} m",
        );
    }

    /// Scent goes **downwind**, and the whole stalking mechanic is the wrong
    /// way round if this is inverted. Nothing on screen would show it: the
    /// animals would react, just to the wrong half of the island.
    #[test]
    fn only_animals_downwind_of_the_hunter_smell_them() {
        let wind = Wind { from_bearing: 0.0 };
        // A northerly blows towards the south, and south is -Z.
        let flow = wind.flow();
        assert!(flow.y < -0.99);

        let (perception, _, _) = params();
        let plume_cosine = perception.plume_half_angle.to_radians().cos();
        let hunter = Vec2::ZERO;
        let range = 50.0;
        // Calls the real function instead of redoing its arithmetic. The
        // version of this test that redid the arithmetic passed against an
        // implementation that had the subtraction the wrong way round, which is
        // the entire reason `scent_reaches` is a function at all.
        let smelled = |animal: Vec2| scent_reaches(hunter, animal, flow, plume_cosine, range);

        assert!(
            smelled(Vec2::new(0.0, -20.0)),
            "an animal 20 m downwind must smell the hunter",
        );
        assert!(
            !smelled(Vec2::new(0.0, 20.0)),
            "an animal 20 m upwind must not",
        );
        assert!(
            !smelled(Vec2::new(20.0, 0.0)),
            "crosswind is outside a 40 degree plume",
        );

        // The plume's edges, walked round from the flow direction.
        let rotate = |v: Vec2, degrees: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            Vec2::new(v.x * cos - v.y * sin, v.x * sin + v.y * cos)
        };
        for (offset, expected) in [
            (0.0, true),
            (perception.plume_half_angle - 5.0, true),
            (perception.plume_half_angle + 5.0, false),
            (-(perception.plume_half_angle - 5.0), true),
            (-(perception.plume_half_angle + 5.0), false),
        ] {
            assert_eq!(
                smelled(rotate(flow, offset) * 20.0),
                expected,
                "{offset:.0} degrees off the wind at 20 m should be {expected}",
            );
        }

        // Range still applies, however perfectly downwind.
        assert!(
            !smelled(flow * (range + 10.0)),
            "beyond range is beyond range",
        );
        // And standing on the animal is inside any plume.
        assert!(smelled(hunter));
    }

    /// A hill between two points blocks the line, and being above the hill
    /// clears it. Tested against a real volcano rather than a synthetic
    /// profile, because the thing worth checking is that this agrees with the
    /// terrain the player can actually see.
    #[test]
    fn terrain_blocks_a_line_of_sight_and_altitude_restores_it() {
        let terrain = TerrainParams {
            // A seed that rolls a volcano, so there is a known 95 m cone.
            seed: 0xC0FFEE,
            ..TerrainParams::default()
        };
        let field = Heightfield::generate(&terrain);
        let volcano = *field.volcano().expect("this seed rolls a volcano");

        // Opposite flanks of the cone, just outside its base.
        let offset = Vec2::new(volcano.radius * 1.25, 0.0);
        let west = volcano.center - offset;
        let east = volcano.center + offset;

        let ground = |p: Vec2, eye: f32| Vec3::new(p.x, field.height_at(p.x, p.y) + eye, p.y);
        let step = PerceptionParams::default().sight_step;

        assert!(
            !line_of_sight_clear(&field, ground(west, 1.75), ground(east, 1.75), step),
            "the volcano should block a sight line straight across it",
        );

        // From far enough above the rim, the same two positions see each other.
        let rim = volcano.rim_height;
        assert!(
            line_of_sight_clear(
                &field,
                Vec3::new(west.x, rim + 200.0, west.y),
                Vec3::new(east.x, rim + 200.0, east.y),
                step,
            ),
            "well above the rim the line should be clear",
        );

        // And a short line to oneself is always clear, which is the guard that
        // stops a creature standing on a slope from blinding itself.
        let here = ground(west, 1.75);
        assert!(line_of_sight_clear(&field, here, here, step));
    }

    /// Flat water is the simplest possible case and a useful canary: if the
    /// tolerance or the sampling is wrong, even this fails.
    #[test]
    fn a_clear_line_over_level_ground_is_clear() {
        let field = Heightfield::default();
        let step = PerceptionParams::default().sight_step;

        assert!(line_of_sight_clear(
            &field,
            Vec3::new(0.0, SEA_LEVEL + 2.0, 0.0),
            Vec3::new(150.0, SEA_LEVEL + 2.0, 0.0),
            step,
        ));
    }

    /// One animal with all three senses is one aware animal, not three.
    #[test]
    fn awareness_counts_animals_and_not_senses() {
        let everything = Senses {
            smells: true,
            hears: true,
            sees: true,
            ..Senses::default()
        };
        let nothing = Senses::default();
        let listening = Senses {
            hears: true,
            ..Senses::default()
        };

        let tally = Awareness::tally([&everything, &nothing, &listening].into_iter());
        assert_eq!(tally.total, 3);
        assert_eq!(tally.smelling, 1);
        assert_eq!(tally.hearing, 2);
        assert_eq!(tally.seeing, 1);
        assert_eq!(tally.aware(), 2, "two of the three noticed something");

        // The wounded-animal rule reads see-or-smell and must ignore hearing.
        assert!(everything.can_place_hunter());
        assert!(!listening.can_place_hunter());
        assert!(listening.detects());
    }
}
