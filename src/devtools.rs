//! Development tooling.
//!
//! `F12` saves a timestamped screenshot. The command-line flags exist so visual
//! changes can be verified without a human watching the window:
//!
//! ```sh
//! cargo run -- --shot                 # capture, then exit
//! cargo run -- --shot --view-volcano   # aerial vantage over the volcano
//! cargo run -- --shot --view-lake      # from the shore of a volcano-free island's lake
//! cargo run -- --shot --view-creature  # stand off a creature and look at it
//! cargo run -- --bare                 # no vegetation, to inspect geometry
//! cargo run -- --creatures 25         # a full map's worth, for the frame budget
//! cargo run -- --shot --dev-panel      # with the tuning panel open
//! cargo run -- --regen-test            # regenerate the island repeatedly
//! cargo run -- --aerial                # look at the whole island from above
//! cargo run -- --lava-test             # verify that lava kills
//! cargo run -- --seed 2                # pin a specific island
//! cargo run -- --wind 225              # pin the wind, which is otherwise rolled
//! cargo run -- --benchmark             # measure frame times, then exit
//! cargo run -- --benchmark --igpu      # ... on the integrated GPU
//! ```
//!
//! `--shot` exits once the file is on disk. An automated check that waits for a
//! window to be closed by hand is not automated.

use bevy::prelude::*;
use bevy::render::renderer::RenderAdapterInfo;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::window::{Monitor, OnMonitor, PrimaryMonitor};

use std::time::{SystemTime, UNIX_EPOCH};

use crate::creatures::behaviour::{
    Act, Activity, Attack, Behaviour, BehaviourParams, Scatter, Temperament,
};
use crate::creatures::{Creature, CreatureParams, Health, Population, Species};
use crate::perception::{PerceptionParams, Senses};
use crate::player::{Player, PlayerParams, PlayerVitals};
use crate::world::WorldRebuild;
use crate::world::foliage::FoliageParams;
use crate::world::grass::GrassParams;
use crate::world::heightfield::{Heightfield, SEA_LEVEL, TerrainParams, WORLD_SIZE};
use crate::world::sky::SkyParams;
use crate::world::wind::{Wind, heading_vector};

const SHOT_DIR: &str = "userdata/screenshots";
/// Delay before the automatic capture. Long enough for terrain to mesh, assets
/// to upload, the camera to settle — and every pipeline to compile, which is
/// asynchronous: anything whose shader is not ready is simply not drawn. At
/// 2.5 s, once the sky dome added two pipelines to the queue, the shot came
/// out with no trees in it and nothing in the log to say so.
const AUTO_SHOT_DELAY: f32 = 4.0;
/// Grace period between asking for a screenshot and quitting. The capture is
/// asynchronous — exiting immediately truncates the file.
const SHOT_WRITE_GRACE: f32 = 1.5;

#[derive(Resource, Default)]
struct AutoShot {
    requested_at: Option<f32>,
}

#[derive(Resource)]
struct FrameVolcano {
    done: bool,
}

#[derive(Resource)]
struct FrameLake {
    done: bool,
}

#[derive(Resource)]
struct FrameCreature {
    /// The animal being watched, once one has been chosen.
    ///
    /// Held as an entity and re-read every frame rather than latched once as a
    /// position, because the camera was being aimed at a place the animal had
    /// left. Two things move it: the island finishes building and the herd is
    /// respawned wholesale, and the animal simply walks. The symptom was a
    /// Stegosaurus "15 m away" that rendered as a speck a hundred metres off,
    /// which reads as a broken camera and is a stale target.
    subject: Option<Entity>,
    /// Which species to look at, lower-cased, or empty for whichever animal
    /// stands on the flattest ground.
    ///
    /// Needed from the moment two species shared an island: the flattest-ground
    /// rule has no idea what it is picking, and fourteen Stegosaurus against
    /// four Allosaurus means it mostly picks a Stegosaurus — so checking a
    /// change to the carnivore meant re-rolling seeds until one turned up.
    wanted: String,
}

#[derive(Resource)]
struct FrameIsland {
    done: bool,
}

/// Drives `--regen-test`: a handful of fresh islands, one screenshot each, to
/// exercise the rebuild path (clearing the old world, regenerating mid-frame,
/// and putting the player back on solid ground) without a human clicking.
#[derive(Resource)]
struct RegenTest {
    remaining: usize,
    next_at: f32,
    shot_pending: bool,
}

/// Drives `--lava-test`: stand the player in the crater and let the hazard
/// kill them. The one way to verify a gameplay rule that cannot be clicked
/// from a screenshot script.
#[derive(Resource)]
struct LavaTest {
    placed: bool,
}

/// Drives `--perception-test`: stand the player in four positions around one
/// animal and report what it senses in each.
///
/// Perception is the worst kind of mechanic to verify by eye. A screenshot
/// shows an animal and a hunter and tells you nothing about whether the animal
/// knows; and the first run of it looked perfectly correct while detecting
/// nothing at all, because `--view-creature` deliberately stands side-on —
/// outside the sight cone — and the hunter was standing still, which is
/// silent. Four placements with a stated expectation each is the only honest
/// check, and it is the same answer `--lava-test` is to lethal lava.
#[derive(Resource)]
struct PerceptionTest {
    /// Which of the placements is being held.
    phase: usize,
    /// When the current placement began.
    started: f32,
    /// Whether every placement so far produced what it should.
    all_passed: bool,
    /// The animal under test, fixed on the first frame so that every placement
    /// is judged against the same one.
    target: Option<Entity>,
    /// The tree both tree placements use, chosen by the first.
    tree: Option<crate::world::foliage::TreeSpot>,
    /// The heading to turn the animal to next frame, facing that tree.
    turn: Option<f32>,
    /// Where the animal is held for the whole test. Turned to face a tree it
    /// walked to it, and by the control placement the hunter's stand was on
    /// top of it, "0.1 m off" and outside its cone (2026-12-17); turned
    /// toward the hunter it walks at them. The placements only mean what they
    /// say from where it stood.
    pinned: Option<Vec3>,
}

/// One placement, and what the animal ought to make of it.
struct PerceptionCase {
    what: &'static str,
    /// Where to put the hunter, relative to the animal.
    placement: PerceptionPlacement,
    /// Metres from the animal.
    distance: f32,
    /// `None` where the placement says nothing about that sense.
    ///
    /// The scent placements deliberately leave sight unstated and the sight
    /// placements leave scent unstated, because each pair controls one axis and
    /// leaves the other to wherever the animal happens to be facing or standing.
    /// The first version asserted all four and failed a correct run: standing
    /// upwind at 18 m, the animal could also *see* the hunter, which the
    /// placement never claimed anything about.
    expect_smell: Option<bool>,
    expect_see: Option<bool>,
}

enum PerceptionPlacement {
    /// Upwind of the animal, so the animal is downwind of the hunter and
    /// should smell them. Named for where the *animal* ends up, which is the
    /// direction that matters.
    AnimalDownwind,
    /// The reverse: the animal is upwind and should smell nothing.
    AnimalUpwind,
    /// Dead ahead of the animal's facing.
    InFront,
    /// Directly behind it.
    Behind,
    /// Standing behind the nearest tree in the animal's view — Andrew,
    /// 2026-12-07, "hiding behind a tree should hide you".
    BehindTree,
    /// The same tree, on the animal's side of it: the control, so that a
    /// tree which hid the hunter from every side would fail.
    BesideTree,
}

/// The six placements.
///
/// Each isolates one rule, and each is a rule that would fail silently. The
/// scent pair catches a flipped wind direction — which would invert the whole
/// stalking mechanic while looking entirely normal — the sight pair catches
/// a cone measured from the wrong axis, the mistake that had six Allosaurus
/// walking sideways in the previous pass, and the tree pair catches cover that
/// is not cover, or cover from every side.
const PERCEPTION_CASES: [PerceptionCase; 6] = [
    PerceptionCase {
        what: "animal downwind of the hunter, 18 m",
        placement: PerceptionPlacement::AnimalDownwind,
        distance: 18.0,
        expect_smell: Some(true),
        expect_see: None,
    },
    PerceptionCase {
        what: "animal upwind of the hunter, 18 m",
        placement: PerceptionPlacement::AnimalUpwind,
        distance: 18.0,
        expect_smell: Some(false),
        expect_see: None,
    },
    PerceptionCase {
        what: "hunter dead ahead of the animal, 30 m",
        placement: PerceptionPlacement::InFront,
        distance: 30.0,
        expect_smell: None,
        expect_see: Some(true),
    },
    PerceptionCase {
        what: "hunter directly behind the animal, 30 m",
        placement: PerceptionPlacement::Behind,
        distance: 30.0,
        expect_smell: None,
        expect_see: Some(false),
    },
    PerceptionCase {
        what: "hunter behind a tree in the animal's view",
        placement: PerceptionPlacement::BehindTree,
        distance: 0.0,
        expect_smell: None,
        expect_see: Some(false),
    },
    PerceptionCase {
        what: "hunter on the animal's side of the same tree",
        placement: PerceptionPlacement::BesideTree,
        distance: 0.0,
        expect_smell: None,
        expect_see: Some(true),
    },
];

/// The animals `--perception-test` reads.
type PerceivingAnimals<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Transform,
        &'static Creature,
        &'static Senses,
        &'static Species,
    ),
>;

/// How long each placement is held before it is judged. Long enough for the
/// hunter to be teleported, the senses to run, and any residual movement speed
/// from the teleport itself to decay.
const PERCEPTION_PHASE_SECONDS: f32 = 1.2;

/// Drives `--behaviour-test`: show the hunter to one animal and report what it
/// decides to do, for a predator and then for the same animal as prey.
///
/// The same argument as `--perception-test`, one layer up. A screenshot shows
/// an animal walking; it does not show whether it is walking *because* it
/// smelled you, and the difference between stalking and wandering is a few
/// degrees of heading until it arrives. The states are named precisely so they
/// can be asserted, and the temperament is flipped mid-run because the two
/// halves of every behaviour rule — predators close, prey leaves — are the
/// inversion the islands turn on and there is only one species to test both
/// with.
#[derive(Resource)]
struct BehaviourTest {
    phase: usize,
    started: f32,
    all_passed: bool,
    target: Option<Entity>,
}

/// One situation, and what the animal ought to decide.
struct BehaviourCase {
    what: &'static str,
    temperament: Temperament,
    /// Metres from the animal to put the hunter, dead ahead of its facing so
    /// that it can see them. `None` leaves the hunter far away and undetected.
    hunter_ahead: Option<f32>,
    expect: Act,
}

const BEHAVIOUR_CASES: [BehaviourCase; 4] = [
    BehaviourCase {
        what: "predator, hunter nowhere near",
        temperament: Temperament::Dangerous,
        hunter_ahead: None,
        expect: Act::Idle,
    },
    BehaviourCase {
        what: "predator, hunter in plain sight",
        temperament: Temperament::Dangerous,
        hunter_ahead: Some(40.0),
        expect: Act::Stalk,
    },
    BehaviourCase {
        what: "prey, hunter nowhere near",
        temperament: Temperament::Benign,
        hunter_ahead: None,
        expect: Act::Idle,
    },
    BehaviourCase {
        what: "prey, hunter in plain sight",
        temperament: Temperament::Benign,
        hunter_ahead: Some(30.0),
        expect: Act::Flee,
    },
];

/// Long enough for the decision to settle and for the animal to have visibly
/// moved, which is what makes the reported distance worth printing.
const BEHAVIOUR_PHASE_SECONDS: f32 = 2.0;

/// Drives `--attack-test`: stand in front of a predator and do not move.
///
/// The sequence an attack is supposed to run — stalk, warn, charge, bite,
/// repeat until dead — happens over several seconds and cannot be seen in a
/// screenshot or inferred from a single frame. This stands the hunter where
/// the animal can see them, holds them there, and logs each state change and
/// each bite with the health left, which is the only way to check that the
/// warning actually precedes the charge and that the damage scale kills when
/// it should.
///
/// It is also the one check that the player can die at all.
#[derive(Resource)]
struct AttackTest {
    /// What the animal was doing last frame, so only changes are logged.
    was: Option<Act>,
    /// Health last frame, for spotting a bite.
    health: f32,
    /// Whether the hunter has been put in place yet.
    placed: bool,
    started: f32,
}

/// How long to stand there before giving up. Generous: the animal has to
/// notice, close, warn and bite twice.
const ATTACK_TEST_SECONDS: f32 = 25.0;

/// Drives `--predation-test`: put prey near predators and watch what happens.
///
/// On a real island this is rare — 25 animals over 3 km, a predator noticing
/// prey at 120 m, closing, and catching it unaware. A nineteen-second
/// benchmark saw no kills at all, which is the correct *ecology* and a useless
/// *test*. So this moves the herd together and reports the loop: hunt, kill,
/// carcass, feed, carcass finished, move on.
///
/// It exists because that loop is the most valuable thing in the simulation —
/// a carcass is a place the player can learn — and it is entirely invisible
/// unless something forces an encounter.
#[derive(Resource)]
struct PredationTest {
    gathered: bool,
    started: f32,
    /// Seconds of progress already reported.
    reported: f32,
    kills: usize,
    /// Population last frame, for spotting a kill.
    alive: usize,
    /// Highest number of animals seen eating at once, which is the other half
    /// of what this checks: grazing has to actually happen.
    most_eating: usize,
    /// Highest number of animals seen scattering from an attack at once. The
    /// half of the scatter rule `--scatter-test` stages rather than checks:
    /// that a *real* pounce or kill raises the alarm at all.
    most_scattered: usize,
}

/// Long enough for a predator to cross sixty metres, catch something and work
/// through a few meals.
const PREDATION_TEST_SECONDS: f32 = 70.0;

/// `--clash-test`: carnivores against each other.
///
/// The rules it exists for are Andrew's, 2026-12-03, and none of them can be
/// seen on an ordinary island because they need two carnivores in the same
/// place at the same time — which on a 3 km map with four predators on it is
/// rare enough to be untestable by waiting. So this gathers them.
///
/// Three things, and the third is the one worth the flag:
///
/// 1. Two of the same species **fight** — attritional, both losing health.
/// 2. The loser **breaks off at half health**, rather than fighting to a
///    corpse.
/// 3. A smaller carnivore **runs from a bigger one** instead of fighting it,
///    which is the pecking order and the thing that makes an island legible:
///    when you see Allosaurus running, something worse is coming.
#[derive(Resource)]
struct ClashTest {
    gathered: bool,
    started: f32,
    reported: f32,
    /// Lowest health fraction seen on any animal. Proof that a fight did
    /// damage at all, which is the first thing to break.
    lowest: f32,
    /// Whether anything was ever seen fleeing while below the retreat
    /// threshold. The break-off rule.
    saw_a_retreat: bool,
    /// Whether the smaller species was ever seen fleeing. The pecking order.
    saw_the_pecking_order: bool,
}

/// Long enough for two animals twenty metres apart to close, trade several
/// bites at a two-and-a-half-second cooldown, and for the loser to get clear.
const CLASH_TEST_SECONDS: f32 = 60.0;

/// `--scatter-test`: an attack in the middle of a herd, and the regroup after.
///
/// Andrew's rule, 2026-12-03: herbivores "scatter up to 500 m on an actual
/// attack, and regroup slowly once the danger has gone." Nothing about that
/// can be seen in a screenshot, and on a real island it is rare enough —
/// one kill, somewhere, every few minutes — that waiting for one is not a
/// test. So this gathers the herbivores, stages an [`Attack`] in the middle
/// of them, and follows every animal through the cycle: run, wait, drift
/// home.
///
/// **Herbivores only, and the attack is staged rather than made.** A predator
/// on the island would hunt the scattered animals and every one it chased
/// would be fleeing for a reason the test cannot tell apart from the scatter.
/// That the real attacks raise the alarm is checked by `--predation-test`
/// instead, which now reports how many animals an attack scattered.
///
/// The wait is shortened, because 45 s of standing still proves nothing that
/// 8 s does not; the distances are the real ones, because the 500 m is the
/// thing Andrew specified and the terrain is what might stop an animal
/// getting it.
#[derive(Resource, Default)]
struct ScatterTest {
    gathered: bool,
    attacked: bool,
    started: f32,
    reported: f32,
    site: Vec2,
    tracks: Vec<ScatterTrack>,
}

/// One animal's progress through the cycle.
struct ScatterTrack {
    entity: Entity,
    name: String,
    /// Inside the alarm radius when the attack happened, so it should run.
    within: bool,
    ran: bool,
    /// The distance this individual was rolled to run to.
    rolled: f32,
    furthest: f32,
    waited: bool,
    /// Distance from home when it started back, and the closest since.
    regroup_from: Option<f32>,
    closest_home: f32,
    regrouping_for: f32,
    home_again: bool,
    /// The last frame of its run, kept so that the moment it stops can be
    /// reported with *why*: distance reached, time cap, or boxed in.
    last_run: Option<Scatter>,
    /// Stopped by the time cap while still short — running on the spot. The
    /// one failure the cap hides, and the one `--scatter-test` first found.
    ran_out_the_clock: bool,
}

/// The wait, for this test only. See [`ScatterTest`].
const SCATTER_TEST_SETTLE: f32 = 8.0;
/// How long to watch an animal walking home before calling the regroup
/// proven. At a Stegosaurus's 0.9 m/s, stopping to graze, that is ten to
/// twenty metres — enough to see the direction is right.
const SCATTER_TEST_REGROUP_SECONDS: f32 = 30.0;
/// Give up after this, whatever has happened.
const SCATTER_TEST_SECONDS: f32 = 200.0;

/// `--climb-test`: the hunter up a tree, against each kind of predator.
///
/// Andrew's rule, 2026-12-03: "a hunter can climb a tree to escape, but large
/// dinos can shake the tree and make you fall out." Two halves, run in turn on
/// one tree:
///
/// 1. **An Allosaurus** comes to the trunk, cannot reach the perch, waits,
///    gives up and walks away — the tree as an escape. Then Andrew's rule of
///    2026-12-07: the hunter shifts on the trunk while it is still in
///    earshot, it **hears and comes back**, waits again, gives up again — and
///    this time, with the hunter keeping still, it gets away for good.
/// 2. **A Tyrannosaurus** comes to the trunk and shakes it; the tree sways
///    before the hunter falls — the tree as a trap, with a telegraph.
///
/// The wait is cut to ten seconds for the test, because what is being checked
/// is that the animal gives up at all. The wind is pinned from the east, the
/// side the Allosaurus walks off to, so its leaving is decided by what it
/// hears and not by where the session's wind happened to blow the scent.
#[derive(Resource, Default)]
struct ClimbTest {
    /// 0 setting up, 1 the Allosaurus, 2 the Tyrannosaurus.
    phase: u8,
    started: f32,
    reported: f32,
    tree: Option<crate::world::foliage::TreeSpot>,
    health_at_start: f32,
    saw_besieged: bool,
    saw_give_up: bool,
    /// The hunter made a noise on the trunk while it was walking away.
    made_noise: bool,
    /// And it came back for it.
    came_back: bool,
    /// Then gave up a second time.
    gave_up_again: bool,
    saw_shaking: bool,
    saw_sway: bool,
    passed_first: bool,
}

const CLIMB_TEST_GIVE_UP: f32 = 10.0;
/// Per half. The first is longer: it waits out the tree twice.
const CLIMB_TEST_SECONDS: f32 = 60.0;
const CLIMB_TEST_FIRST_SECONDS: f32 = 150.0;

/// `--lake-test`: DESIGN.md's "a lake does not save you, the ocean might",
/// against one Allosaurus.
///
/// 1. **The lake.** The hunter swimming a little way out, the Allosaurus on
///    the shore facing them. It must go into the water after them — swimming,
///    not walking the bed — and bite.
/// 2. **The sea.** The same, off the coast. It must come down to the shore
///    and not one step further, and never bite.
///
/// On a volcano-free island, seed 2 unless `--seed` says otherwise. The
/// sea's 1-in-5 roll is switched off, because what is being judged is the
/// predator and a Mosasaurus would end the test on a coin toss.
#[derive(Resource, Default)]
struct LakeTest {
    /// 0 setting up the lake, 1 the lake, 2 the sea, 3 done.
    phase: u8,
    started: f32,
    reported: f32,
    /// Where the hunter is held for the current half.
    hold: Vec2,
    health_at_start: f32,
    /// Lake half: whether it was seen swimming, and photographed doing so.
    saw_swimming: bool,
    photographed: bool,
    passed_lake: bool,
    /// Sea half: how close it came, and the deepest water it stood in.
    closest: f32,
    deepest: f32,
}

/// Per half.
const LAKE_TEST_SECONDS: f32 = 60.0;
/// How far the sea half runs: long enough to come to the shore and pace it.
const SEA_TEST_SECONDS: f32 = 30.0;

/// `--shoot-test`: every weapon rule, in turn, through the same [`Fire`]
/// message a mouse click writes.
///
/// 1. **Semi-auto** into a Stegosaurus until it drops: one round per hit,
///    and every shot pulls the Allosaurus 30 m in and pushes a Triceratops
///    away.
/// 2. **Double rifle** into a second Stegosaurus: three rounds a hit, so two.
/// 3. **A head shot** on a third: one, whatever the size.
/// 4. **Tranquiliser** into a Triceratops: it runs, the second dart lands,
///    and four seconds later it is down and captured.
/// 5. **The first body**, left by the player, smelled by the Allosaurus put
///    downwind of it — which makes it its carcass.
///
/// Aimed by the test rather than by the camera, at the animal's current
/// position each shot, because a wounded Stegosaurus does not stand still.
#[derive(Resource, Default)]
struct ShootTest {
    phase: u8,
    started: f32,
    next_shot: f32,
    shots: u32,
    anchor: Vec3,
    target: Option<Entity>,
    allosaurus: Option<Entity>,
    bystander: Option<Entity>,
    stegosaurs: Vec<Entity>,
    dart_target: Option<Entity>,
    gunshots: u32,
    first_body: Option<Vec2>,
    allosaurus_from: f32,
    bystander_from: f32,
    fled_after_first_dart: bool,
    /// The target's position last frame, for leading it.
    target_was: Option<Vec3>,
    /// When the last shot was fired: the gunfire rule is judged once its
    /// report has had time to reach everything in earshot.
    last_shot: f32,
    failures: Vec<String>,
}

const SHOOT_TEST_PHASE_SECONDS: f32 = 20.0;

/// `--track-test`: DESIGN.md's "a badly placed shot produces a wounded animal
/// that runs and must be tracked", with Andrew's 2026-12-07 answer to how —
/// a blood trail on the ground.
///
/// 1. **A round into the tail** of a Stegosaurus facing away: the bad shot.
///    It takes half a round, runs 60–120 m, and bleeds.
/// 2. **The trail**: a splash where it was hit, then drops every couple of
///    metres along where it ran, ending near where it is. Photographed from
///    the hit site, looking down the trail, to `track.png`.
/// 3. **A round into the body** of the same animal: a full round.
/// 4. **A mortal wound**: Andrew, 2026-12-07, "animals will bleed to death if
///    wounded more than 75% of life". Brought to 30% and shot again, it
///    runs and bleeds out — over 45 s for the test, two minutes in play.
/// 5. **A hungry predator on the trail**: "predators might follow blood trail
///    if they haven't fed in the past 30 minutes". An Allosaurus, unfed,
///    downwind of where the mortal shot landed, follows the blood to the body.
#[derive(Resource, Default)]
struct TrackTest {
    phase: u8,
    started: f32,
    target: Option<Entity>,
    allosaurus: Option<Entity>,
    hit_site: Vec2,
    health_before: f32,
    /// Where the Stegosaurus was last seen standing — where it fell.
    last_at: Vec2,
    saw_trail: bool,
    failures: Vec<String>,
}

/// Seconds the animal is given to run before the trail is judged.
const TRACK_TEST_RUN_SECONDS: f32 = 14.0;
/// A mortal wound kills in this long, for the test.
pub(crate) const TRACK_TEST_BLEED_OUT: f32 = 45.0;
/// The phase every exit goes through.
const TRACK_TEST_DONE: u8 = 20;

/// The animal `--track-test` wounds, and everything it reads off it.
type TrackAnimals<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut Transform,
        &'static mut Creature,
        &'static mut Behaviour,
        &'static Species,
        &'static mut Health,
        Option<&'static crate::tracking::Bleeding>,
        &'static Senses,
    ),
    Without<Player>,
>;

/// The drops on the ground.
type TrackDrops<'w, 's> = Query<
    'w,
    's,
    &'static Transform,
    (
        With<crate::tracking::BloodDrop>,
        Without<Creature>,
        Without<Player>,
    ),
>;

/// The puffs in the air — the blood off the tail shot.
type TrackPuffs<'w, 's> = Query<
    'w,
    's,
    (&'static GlobalTransform, &'static crate::impact::Puff),
    (Without<Creature>, Without<Player>),
>;

/// Wound a Stegosaurus badly, follow its trail, then hit it properly.
#[expect(
    clippy::too_many_arguments,
    reason = "the test aims, fires, reads the wound and the trail it leaves, \
              and moves the camera to photograph it"
)]
fn track_test(
    mut commands: Commands,
    time: Res<Time>,
    field: Res<Heightfield>,
    mut hunt: ResMut<crate::weapons::Hunt>,
    weapon_params: Res<crate::weapons::WeaponParams>,
    mut state: ResMut<TrackTest>,
    mut fire: MessageWriter<crate::weapons::Fire>,
    mut exit: MessageWriter<AppExit>,
    mut animals: TrackAnimals,
    drops: TrackDrops,
    wind: Res<Wind>,
    player: Single<(&mut Transform, &mut Player), Without<Creature>>,
    puffs: TrackPuffs,
    heard: Res<crate::audio::Heard>,
    drop_zone: Res<crate::world::terrain::DropZone>,
) {
    use crate::weapons::{HuntType, Region, Rifle, aim_point};

    let now = time.elapsed_secs();
    if now < 2.0 {
        return;
    }
    let (mut hunter, mut hunter_state) = player.into_inner();
    let elapsed = now - state.started;
    let fail = |state: &mut TrackTest, what: String| {
        warn!("--track-test: FAIL — {what}");
        state.failures.push(what);
    };

    match state.phase {
        0 => {
            // The Allosaurus waits well away, fed and minding its own
            // business, until phase 5 wants it. The hunter stands 12 m north
            // of the drop zone: the obelisk is 5 m east of it, squarely
            // between the hunter and the animal in `hit.png` otherwise.
            let north = drop_zone.0.xz() + Vec2::new(0.0, 12.0);
            hunter.translation.x = north.x;
            hunter.translation.z = north.y;
            let ground = field.height_at(hunter.translation.x, hunter.translation.z);
            hunter.translation.y = ground + 1.75;
            hunter_state.noclip = false;
            let anchor = hunter.translation.xz();
            for (entity, mut at, _, mut behaviour, species, ..) in animals.iter_mut() {
                if species.name != "Allosaurus" {
                    continue;
                }
                let spot = anchor + Vec2::new(-700.0, 0.0);
                at.translation = Vec3::new(
                    spot.x,
                    field.height_at(spot.x, spot.y) + species.leg_length,
                    spot.y,
                );
                behaviour.home = spot;
                behaviour.ignoring_hunter_for = 1e6;
                behaviour.since_fed = 0.0;
                state.allosaurus = Some(entity);
            }
            // On open ground near the drop zone, the animal 40 m east of the
            // hunter, facing east — away, so the hunter is in its blind arc and
            // it runs rather than turns on them.
            let Some((entity, mut at, mut creature, mut behaviour, species, health, ..)) = animals
                .iter_mut()
                .find(|(.., species, _, _, _)| species.name == "Stegosaurus")
            else {
                return;
            };
            let spot = anchor + Vec2::new(40.0, 0.0);
            at.translation = Vec3::new(
                spot.x,
                field.height_at(spot.x, spot.y) + species.leg_length,
                spot.y,
            );
            creature.heading = 90.0f32.to_radians();
            behaviour.home = spot;
            behaviour.errand = None;
            hunt.kind = HuntType::Survival;
            hunt.rifle = Rifle::SemiAuto;
            state.target = Some(entity);
            state.health_before = health.current;
            state.phase = 1;
            state.started = now;
            info!("--track-test: 1 — a round into the tail of a Stegosaurus 40 m off, facing away");
        }
        1 => {
            // Fire once it is settled, facing away, and not looking at the
            // hunter — it may have turned while the world settled, and one
            // that sees the shooter comes for them rather than running.
            let Some(target) = state.target else { return };
            let Ok((_, at, mut creature, mut behaviour, _, _, _, senses)) = animals.get_mut(target)
            else {
                return;
            };
            creature.heading = 90.0f32.to_radians();
            behaviour.errand = None;
            if elapsed < 0.5 || senses.sees {
                if elapsed > 10.0 {
                    fail(
                        &mut state,
                        "the animal would not stop looking at the hunter".into(),
                    );
                    state.phase = TRACK_TEST_DONE;
                }
                return;
            }
            // The middle of the tail, well clear of the rump.
            let point = aim_point(
                Region::Tail,
                at.translation,
                creature.heading,
                creature.pitch,
                &Species::stegosaurus(),
            );
            // Looking where it is aimed, so `hit.png` shows the hit.
            hunter.look_at(point, Vec3::Y);
            fire.write(crate::weapons::Fire {
                from: hunter.translation,
                dir: (point - hunter.translation).normalize_or_zero(),
            });
            state.hit_site = at.translation.xz();
            state.phase = 2;
            state.started = now;
        }
        2 => {
            if elapsed < 0.3 {
                return;
            }
            let Some(target) = state.target else { return };
            let Ok((_, _, _, behaviour, _, health, bleeding, _)) = animals.get(target) else {
                fail(&mut state, "the animal is gone after a tail shot".into());
                state.phase = TRACK_TEST_DONE;
                return;
            };
            let took = state.health_before - health.current;
            // Andrew, 2026-12-15: the tail is a minor wound, 5-10% of its life.
            let (least, most) = (
                health.max * weapon_params.minor_wound_min,
                health.max * weapon_params.minor_wound_max,
            );
            let run = behaviour
                .errand
                .filter(|it| it.act == Act::Flee)
                .map(|it| it.to.distance(state.hit_site));
            let pass = took >= least - 1.0
                && took <= most + 1.0
                && (health.minor - took).abs() < 1.0
                && run.is_some_and(|it| it >= 55.0)
                && bleeding.is_some();
            info!(
                "--track-test: 1 — {} — took {took:.0} (wanted {least:.0} to {most:.0}, a minor \
                 wound), runs {} m, bleeding: {}",
                if pass { "PASS" } else { "FAIL" },
                run.map_or("nowhere".into(), |it| format!("{it:.0}")),
                bleeding.is_some(),
            );
            if !pass {
                fail(&mut state, "the tail shot".into());
            }
            // Seen and heard: a puff of blood where it went in, and the hit
            // sent back to the hunter. Photographed while it hangs.
            let blood = puffs
                .iter()
                .filter(|(at, puff)| {
                    puff.kick == crate::impact::Kick::Blood
                        && at.translation().xz().distance(state.hit_site) < 10.0
                })
                .count();
            let pass = blood == 1 && heard.hits == 1;
            info!(
                "--track-test: 1 — {} — {blood} puff of blood at the hit, {} hit heard",
                if pass { "PASS" } else { "FAIL" },
                heard.hits,
            );
            if !pass {
                fail(&mut state, "the hit's puff and thump".into());
            }
            std::fs::create_dir_all(SHOT_DIR).ok();
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(format!("{SHOT_DIR}/hit.png")));
            info!("--track-test: the hit photographed to {SHOT_DIR}/hit.png");
            state.health_before = health.current;
            state.phase = 3;
            state.started = now;
        }
        3 => {
            if elapsed < TRACK_TEST_RUN_SECONDS {
                return;
            }
            let Some(target) = state.target else { return };
            let Ok((_, at, ..)) = animals.get(target) else {
                return;
            };
            let now_at = at.translation.xz();
            let ran = now_at.distance(state.hit_site);
            let at_site = drops
                .iter()
                .filter(|it| it.translation.xz().distance(state.hit_site) < 3.0)
                .count();
            let furthest = drops
                .iter()
                .map(|it| it.translation.xz().distance(state.hit_site))
                .fold(0.0, f32::max);
            let nearest_to_it = drops
                .iter()
                .map(|it| it.translation.xz().distance(now_at))
                .fold(f32::MAX, f32::min);
            let total = drops.iter().count();
            let wanted = (ran / weapon_params.blood_spacing * 0.6) as usize;
            let pass = at_site >= 4
                && total >= wanted + at_site
                && nearest_to_it <= weapon_params.blood_spacing * 2.0
                && furthest >= ran * 0.8;
            info!(
                "--track-test: 2 — {} — it ran {ran:.0} m; {total} drops, {at_site} where it was \
                 hit, the furthest {furthest:.0} m out, the last {nearest_to_it:.1} m from it",
                if pass { "PASS" } else { "FAIL" },
            );
            if !pass {
                fail(&mut state, "the blood trail".into());
            }
            // Stand at the hit site and look down the trail at the animal.
            let site = state.hit_site;
            let eye = Vec3::new(site.x, field.height_at(site.x, site.y) + 2.2, site.y);
            hunter_state.noclip = true;
            hunter.translation = eye;
            let look = site + (now_at - site).normalize_or(Vec2::X) * 14.0;
            hunter.look_at(
                Vec3::new(look.x, field.height_at(look.x, look.y), look.y),
                Vec3::Y,
            );
            state.phase = 4;
            state.started = now;
        }
        4 => {
            if elapsed < 1.0 {
                return;
            }
            std::fs::create_dir_all(SHOT_DIR).ok();
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(format!("{SHOT_DIR}/track.png")));
            info!("--track-test: the trail photographed to {SHOT_DIR}/track.png");
            state.phase = 5;
            state.started = now;
        }
        5 => {
            if elapsed < SHOT_WRITE_GRACE {
                return;
            }
            // Now a proper shot, from beside it, into the body.
            let Some(target) = state.target else { return };
            let Ok((_, at, creature, _, species, ..)) = animals.get(target) else {
                return;
            };
            let body = aim_point(
                Region::Body,
                at.translation,
                creature.heading,
                creature.pitch,
                species,
            );
            let side = body + Vec3::new(0.0, 0.0, 30.0);
            hunter.translation = Vec3::new(side.x, field.height_at(side.x, side.z) + 1.75, side.z);
            hunter_state.noclip = false;
            fire.write(crate::weapons::Fire {
                from: hunter.translation,
                dir: (body - hunter.translation).normalize_or_zero(),
            });
            state.phase = 6;
            state.started = now;
        }
        6 => {
            if elapsed < 0.3 {
                return;
            }
            let took = state
                .target
                .and_then(|it| animals.get(it).ok())
                .map_or(f32::NAN, |(.., health, _, _)| {
                    state.health_before - health.current
                });
            let wanted = crate::creatures::LETHAL_ROUND;
            let pass = (took - wanted).abs() < 1.0;
            info!(
                "--track-test: 3 — {} — a body shot took {took:.0} (wanted {wanted:.0}, a round)",
                if pass { "PASS" } else { "FAIL" },
            );
            if !pass {
                fail(&mut state, "the body shot".into());
            }
            state.phase = 7;
            state.started = now;
            info!("--track-test: 4 — brought to 30% and shot again: a mortal wound");
        }
        7 => {
            if elapsed < 0.5 {
                return;
            }
            let Some(target) = state.target else { return };
            let Ok((_, at, mut creature, mut behaviour, _, mut health, ..)) =
                animals.get_mut(target)
            else {
                return;
            };
            health.current = health.max * 0.3;
            state.health_before = health.current;
            // From behind and to one side, so it runs rather than comes — out
            // of its sight, 35 degrees off its tail, which clears the tail for
            // a round into the body — and lays a trail long enough that the
            // body is out of smelling range of its start.
            creature.heading = 90.0f32.to_radians();
            behaviour.errand = None;
            let body = aim_point(
                Region::Body,
                at.translation,
                creature.heading,
                creature.pitch,
                &Species::stegosaurus(),
            );
            let (sin, cos) = 35.0f32.to_radians().sin_cos();
            let behind = body + Vec3::new(-cos, 0.0, sin) * 30.0;
            hunter.translation = Vec3::new(
                behind.x,
                field.height_at(behind.x, behind.z) + 1.75,
                behind.z,
            );
            fire.write(crate::weapons::Fire {
                from: hunter.translation,
                dir: (body - hunter.translation).normalize_or_zero(),
            });
            state.hit_site = at.translation.xz();
            state.phase = 8;
            state.started = now;
        }
        8 => {
            let alive = state.target.and_then(|it| animals.get(it).ok());
            if let Some((_, at, .., bleeding, _)) = &alive {
                state.last_at = at.translation.xz();
                if elapsed < TRACK_TEST_BLEED_OUT + 8.0 {
                    // Still on its feet, and bleeding out — or it would not
                    // be dying.
                    if elapsed > 1.0 && bleeding.is_none_or(|it| it.drain <= 0.0) {
                        fail(&mut state, "a wound past 75% is not mortal".into());
                        state.phase = TRACK_TEST_DONE;
                    }
                    return;
                }
            }
            let fell = alive.is_none();
            info!(
                "--track-test: 4 — {} — bled to death: {fell}, after {elapsed:.0} s (wanted about \
                 {TRACK_TEST_BLEED_OUT:.0}), {:.0} m from where it was hit",
                if fell { "PASS" } else { "FAIL" },
                state.last_at.distance(state.hit_site),
            );
            if !fell {
                fail(&mut state, "a mortal wound did not kill".into());
                state.phase = TRACK_TEST_DONE;
                return;
            }
            // A hungry Allosaurus, 20 m downwind of where the mortal shot
            // landed, and the hunter out of the way overhead.
            let Some(allosaurus) = state.allosaurus else {
                fail(&mut state, "no Allosaurus".into());
                state.phase = TRACK_TEST_DONE;
                return;
            };
            if let Ok((_, mut at, _, mut behaviour, species, ..)) = animals.get_mut(allosaurus) {
                let spot = state.hit_site + wind.flow() * 20.0;
                at.translation = Vec3::new(
                    spot.x,
                    field.height_at(spot.x, spot.y) + species.leg_length,
                    spot.y,
                );
                behaviour.home = spot;
                behaviour.errand = None;
                behaviour.carcass = None;
                behaviour.since_fed = 1e5;
            }
            hunter_state.noclip = true;
            hunter.translation += Vec3::new(0.0, 200.0, 300.0);
            state.phase = 9;
            state.started = now;
            info!("--track-test: 5 — an unfed Allosaurus 20 m downwind of the mortal shot");
        }
        9 => {
            let Some((_, at, _, behaviour, ..)) =
                state.allosaurus.and_then(|it| animals.get(it).ok())
            else {
                return;
            };
            state.saw_trail |= behaviour.act == Act::Trail;
            let to_body = at.translation.xz().distance(state.last_at);
            // Walked there: the carcass rule may finish the job once it is
            // close, but only the trail can have brought it close.
            let found = to_body < 14.0;
            if !found && elapsed < 120.0 {
                return;
            }
            let start = (state.hit_site + wind.flow() * 20.0).distance(state.last_at);
            let pass = state.saw_trail && found;
            info!(
                "--track-test: 5 — {} — followed the blood: {}, reached the body: {found} \
                 ({to_body:.0} m off it after {elapsed:.0} s, from {start:.0} m)",
                if pass { "PASS" } else { "FAIL" },
                state.saw_trail,
            );
            if !pass {
                fail(&mut state, "the predator on the trail".into());
            }
            state.phase = TRACK_TEST_DONE;
        }
        _ => {
            if state.failures.is_empty() {
                info!(
                    "--track-test: PASS — a bad shot runs and bleeds, and the trail leads to it."
                );
            } else {
                warn!("--track-test: FAIL — {}", state.failures.join(", "));
            }
            exit.write(verdict(state.failures.is_empty()));
        }
    }
}

/// `--miss-test`: a miss leaves a mark. A rifle round into open ground near
/// and far kicks up a puff of dirt where it struck, one into the sea throws
/// up a splash, and all of them are gone a couple of seconds later. Each is
/// photographed — `miss.png`, `miss_far.png`, `splash.png` — because whether
/// a puff can be *seen* is the only thing it is for, and no log can say that.
/// The gun in hand is in every one of them, and a last photograph,
/// `reload.png`, catches it lowered for a reload.
#[derive(Resource, Default)]
struct MissTest {
    /// Which of [`MISS_SHOTS`] is in the air, or `MISS_SHOTS.len()` once
    /// every one has been judged.
    shot: usize,
    step: u8,
    started: f32,
    aimed: Vec3,
    failures: Vec<String>,
}

/// The shots: a name for the photograph, and how far off to aim at the
/// ground (none: into the sea).
const MISS_SHOTS: [(&str, Option<f32>); 3] = [
    ("miss", Some(60.0)),
    ("miss_far", Some(250.0)),
    ("splash", None),
];

/// The puffs on screen.
type MissPuffs<'w, 's> =
    Query<'w, 's, (&'static GlobalTransform, &'static crate::impact::Puff), Without<Player>>;

/// Where the hunter's line of sight from `eye`, looking a little down along
/// some bearing, meets open ground nearest `distance` off — visible by
/// construction. The island is ridged enough that a point simply 60 m away
/// is as often a cliff face or behind a crest as it is ground in view.
fn ground_in_view(field: &Heightfield, eye: Vec3, distance: f32) -> Option<Vec3> {
    (0..48)
        .flat_map(|i| [0.5f32, 1.0, 2.0, 3.0, 6.0, 10.0].map(|down| (i as f32 * 7.5, down)))
        .filter_map(|(bearing, down)| {
            let flat = crate::world::wind::compass_heading(bearing);
            let (sin, cos) = (-down).to_radians().sin_cos();
            let dir = Vec3::new(flat.x * cos, sin, flat.y * cos);
            let reach = distance * 2.0;
            let stop = crate::weapons::terrain_stops(field, eye, dir, reach);
            let point = eye + dir * stop;
            (stop < reach && point.y > SEA_LEVEL + 1.0).then_some((point, stop))
        })
        .min_by(|a, b| (a.1 - distance).abs().total_cmp(&(b.1 - distance).abs()))
        .map(|(point, _)| point)
}

#[expect(
    clippy::too_many_arguments,
    reason = "the test places the hunter, fires, reads the puffs and photographs them"
)]
fn miss_test(
    mut commands: Commands,
    time: Res<Time>,
    field: Res<Heightfield>,
    drop_zone: Res<crate::world::terrain::DropZone>,
    weapon_params: Res<crate::weapons::WeaponParams>,
    mut state: ResMut<MissTest>,
    mut fire: MessageWriter<crate::weapons::Fire>,
    mut exit: MessageWriter<AppExit>,
    puffs: MissPuffs,
    player: Single<(&mut Transform, &mut Player)>,
    mut armoury: ResMut<crate::weapons::Armoury>,
    hunt: Res<crate::weapons::Hunt>,
    heard: Res<crate::audio::Heard>,
) {
    let now = time.elapsed_secs();
    if now < 3.0 {
        return;
    }
    let (mut hunter, mut hunter_state) = player.into_inner();
    let elapsed = now - state.started;

    if state.shot >= MISS_SHOTS.len() {
        // While they clear: back on foot, reloading, so the gun lowered
        // for a reload is photographed too — `reload.png`.
        if state.step == 0 {
            let here = drop_zone.0.xz();
            hunter_state.noclip = false;
            hunter.translation = Vec3::new(here.x, field.height_at(here.x, here.y) + 1.75, here.y);
            armoury.reloading_for = weapon_params.gun(hunt.weapon()).reload_seconds;
            state.step = 1;
            state.started = now;
            return;
        }
        if state.step == 1 {
            if elapsed >= 0.8 {
                commands
                    .spawn(Screenshot::primary_window())
                    .observe(save_to_disk(format!("{SHOT_DIR}/reload.png")));
                info!("--miss-test: the reload photographed to {SHOT_DIR}/reload.png");
                state.step = 2;
            }
            return;
        }
        // And gone again, every one.
        if state.step == 2 {
            if elapsed < weapon_params.puff_seconds + 1.0 {
                return;
            }
            let left = puffs.iter().count();
            info!(
                "--miss-test: {} — {left} puffs left after {elapsed:.1} s",
                if left == 0 { "PASS" } else { "FAIL" },
            );
            if left > 0 {
                state.failures.push("puffs that never cleared".into());
            }
            // The reload was heard, every part of it, by the time it is all
            // but done — and nothing was heard being hit, with nothing there.
            let cues = crate::audio::reload_cues(hunt.weapon());
            let reload = weapon_params.gun(hunt.weapon()).reload_seconds;
            let wanted = cues
                .iter()
                .filter(|(at, _)| *at * reload <= elapsed)
                .count() as u32;
            let pass = heard.reload_cues == wanted && wanted > 0 && heard.hits == 0;
            info!(
                "--miss-test: {} — the reload sounded {} of {} parts by {elapsed:.1} s ({wanted} \
                 due); {} hits heard",
                if pass { "PASS" } else { "FAIL" },
                heard.reload_cues,
                cues.len(),
                heard.hits,
            );
            if !pass {
                state.failures.push("the reload's sounds".into());
            }
            if state.failures.is_empty() {
                info!("--miss-test: PASS — a miss shows where it landed.");
            } else {
                warn!("--miss-test: FAIL — {}", state.failures.join(", "));
            }
            state.step = 3;
            exit.write(verdict(state.failures.is_empty()));
        }
        return;
    }
    let (name, distance) = MISS_SHOTS[state.shot];
    let next = |state: &mut MissTest| {
        state.shot += 1;
        state.step = 0;
        state.started = now;
    };

    match state.step {
        // Stand and fire.
        0 => {
            let (eye, point) = match distance {
                // On foot at the drop zone.
                Some(distance) => {
                    let here = drop_zone.0.xz();
                    let eye = Vec3::new(here.x, field.height_at(here.x, here.y) + 1.75, here.y);
                    let Some(point) = ground_in_view(&field, eye, distance) else {
                        state
                            .failures
                            .push(format!("no open ground in sight {distance:.0} m off"));
                        next(&mut state);
                        return;
                    };
                    hunter_state.noclip = false;
                    (eye, point)
                }
                // Hovering above the sea, well off the island.
                None => {
                    let corner = crate::world::heightfield::WORLD_MIN + 60.0;
                    hunter_state.noclip = true;
                    (
                        Vec3::new(corner, SEA_LEVEL + 6.0, corner),
                        Vec3::new(corner + 35.0, SEA_LEVEL, corner + 35.0),
                    )
                }
            };
            hunter.translation = eye;
            hunter.look_at(point, Vec3::Y);
            fire.write(crate::weapons::Fire {
                from: eye,
                dir: (point - eye).normalize_or_zero(),
            });
            state.aimed = point;
            state.step = 1;
            state.started = now;
            info!(
                "--miss-test: {name} — a rifle round into the {} {:.0} m off",
                if distance.is_some() { "ground" } else { "sea" },
                point.distance(eye),
            );
        }
        // Wait for the puff, judge it, and photograph it near its fullest.
        1 => {
            let splash = distance.is_none();
            let Some((off, puff)) = puffs
                .iter()
                .map(|(at, puff)| (at.translation().distance(state.aimed), puff))
                .min_by(|a, b| a.0.total_cmp(&b.0))
            else {
                if elapsed > 3.0 {
                    state.failures.push(format!("no puff for {name}"));
                    next(&mut state);
                }
                return;
            };
            if puff.age < 0.4 {
                return;
            }
            // The flight steps half a metre at a time; at a grazing angle
            // that is a couple of metres along the ground.
            let splashed = puff.kick == crate::impact::Kick::Splash;
            let pass = off < 4.0 && splashed == splash;
            info!(
                "--miss-test: {name} — {} — a {} {off:.1} m from where it was aimed",
                if pass { "PASS" } else { "FAIL" },
                if splashed { "splash" } else { "puff of dirt" },
            );
            if !pass {
                state.failures.push(name.into());
            }
            std::fs::create_dir_all(SHOT_DIR).ok();
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(format!("{SHOT_DIR}/{name}.png")));
            info!("--miss-test: photographed to {SHOT_DIR}/{name}.png");
            state.step = 2;
            state.started = now;
        }
        _ => {
            if elapsed >= SHOT_WRITE_GRACE {
                next(&mut state);
            }
        }
    }
}

/// `--bow-test`: Andrew's bow, 2026-12-14, through the same [`Fire`] message
/// a click writes. A survival hunt with the bow; three Pachycephalosaurus —
/// mid-sized, two rounds of health — to shoot, and two bystanders that would
/// answer a gunshot: an Allosaurus 160 m off and a Triceratops 45 m off,
/// both blind to the hunter, so only a noise could move them.
///
/// 1. **An arrow in flight**, photographed side-on: `bow_flight.png`.
/// 2. **Body arrows** into a Pachycephalosaurus 30 m off, broadside, until it
///    drops: four. The first wounds it as a rifle round would — it bleeds.
///    The body, with the arrows in it, is photographed: `bow_hit.png`.
/// 3. **One arrow through the skull** of a second: down.
/// 4. **Past range**: a third at 70 m, held over exactly for 70 m. The arrow
///    is spent at 50 m and the animal is untouched.
/// 5. **Into the ground** 15 m off: three arrows left standing where they
///    went in, photographed close: `bow_stuck.png`.
/// 6. **Into the sea**: a splash, and no arrow left.
///
/// Throughout, **no gunshot**, ever, and neither bystander so much as turns.
#[derive(Resource, Default)]
struct BowTest {
    phase: u8,
    step: u8,
    started: f32,
    next_shot: f32,
    /// Arrows asked for, this phase and in all.
    shots: u32,
    fired: u32,
    loosed: u32,
    gunshots: u32,
    spent: u32,
    spent_before: u32,
    hits: u32,
    target: Option<Entity>,
    header: Option<Entity>,
    far: Option<Entity>,
    allosaurus: Option<Entity>,
    bystander: Option<Entity>,
    anchor: Vec3,
    health_before: f32,
    wounded: Option<bool>,
    splashed: bool,
    alerted: Option<String>,
    aimed: Vec3,
    failures: Vec<String>,
}

/// Where each animal stands, off the hunter, and which way it faces.
const BOW_TARGET: Vec2 = Vec2::new(30.0, 0.0);
const BOW_HEADER: Vec2 = Vec2::new(-24.0, 12.0);
const BOW_FAR: Vec2 = Vec2::new(0.0, -70.0);

type BowAnimals<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut Transform,
        Option<&'static mut Behaviour>,
        &'static Species,
        Option<&'static mut Creature>,
        Option<&'static Health>,
        Option<&'static crate::tracking::Bleeding>,
    ),
    (Without<Player>, Without<crate::arrows::Flying>),
>;

/// Arrows at rest, and where.
type BowStuck<'w, 's> =
    Query<'w, 's, (&'static GlobalTransform, Option<&'static ChildOf>), With<crate::arrows::Stuck>>;

/// Arrows in the air. Their own transforms, which are world ones — a
/// global transform lags a frame, and a new arrow's is still the origin.
type BowFlying<'w, 's> =
    Query<'w, 's, &'static Transform, (With<crate::arrows::Flying>, Without<Player>)>;

/// What the island heard, and where arrows came down.
type BowHeard<'w, 's> = (
    MessageReader<'w, 's, crate::weapons::Gunshot>,
    MessageReader<'w, 's, crate::weapons::Loosed>,
    MessageReader<'w, 's, crate::weapons::ArrowLanded>,
);

/// Facing across a shot from the hunter to `offset`, so it is broadside.
fn broadside(offset: Vec2) -> f32 {
    let to_hunter = -offset.normalize_or(Vec2::X);
    to_hunter.x.atan2(to_hunter.y) + std::f32::consts::FRAC_PI_2
}

/// The point within a few hundred metres of `around` whose ground stays
/// nearest its own height at every one of `spots` (offsets from it), with a
/// clear line from a standing hunter's eye to an animal standing on each,
/// and dry. The default island is ridged, and a stand picked without this put
/// a 30 m shot twenty metres uphill and the head shot into a bank.
///
/// **It does not avoid a compound's pad.** A pad is the flattest ground on
/// the island, and the palisade round it stops every round. That is harmless
/// for `--bow-test`, `--gun-shots` and `--sights-shots`, which use it now.
/// Anything new that uses it near a compound should refuse pads
/// (`Heightfield::on_pad`), as `recovery::level_stand` does. Found on
/// 2026-12-16, when a stand for `--shoot-test` landed on one.
pub(crate) fn flattest_near(field: &Heightfield, around: Vec2, spots: &[Vec2]) -> (Vec2, f32) {
    let mut best = (f32::MAX, around);
    for gx in -16..=16 {
        for gz in -16..=16 {
            let centre = around + Vec2::new(gx as f32, gz as f32) * 30.0;
            let level = field.height_at(centre.x, centre.y);
            if level < SEA_LEVEL + 3.0 {
                continue;
            }
            let eye = Vec3::new(centre.x, level + 1.75, centre.y);
            let mut worst = 0.0f32;
            for offset in spots {
                let spot = centre + *offset;
                let ground = field.height_at(spot.x, spot.y);
                let body = Vec3::new(spot.x, ground + 1.2, spot.y);
                let reach = body.distance(eye);
                let clear = crate::weapons::terrain_stops(
                    field,
                    eye,
                    (body - eye).normalize_or_zero(),
                    reach,
                ) >= reach - 0.6;
                worst = worst.max(if ground < SEA_LEVEL + 0.5 || !clear {
                    f32::MAX
                } else {
                    (ground - level).abs()
                });
            }
            if worst < best.0 {
                best = (worst, centre);
            }
        }
    }
    (best.1, best.0)
}

/// Run the bow's rules in order. See [`BowTest`].
#[expect(
    clippy::too_many_arguments,
    reason = "the test chooses the bow, places the animals and the hunter, \
              looses arrows and judges them against the island's ears, the \
              arrows left lying and the camera"
)]
fn bow_test(
    mut commands: Commands,
    time: Res<Time>,
    field: Res<Heightfield>,
    drop_zone: Res<crate::world::terrain::DropZone>,
    mut hunt: ResMut<crate::weapons::Hunt>,
    weapon_params: Res<crate::weapons::WeaponParams>,
    mut state: ResMut<BowTest>,
    mut fire: MessageWriter<crate::weapons::Fire>,
    mut exit: MessageWriter<AppExit>,
    mut heard: BowHeard,
    mut animals: BowAnimals,
    stuck: BowStuck,
    flying: BowFlying,
    puffs: MissPuffs,
    player: Single<(&mut Transform, &mut Player)>,
) {
    use crate::weapons::{HuntType, Landing, Region, Rifle, Weapon, aim_point, holdover};

    let now = time.elapsed_secs();
    let (gunshots, loosed, landed) = &mut heard;
    state.gunshots += gunshots.read().count() as u32;
    state.loosed += loosed.read().count() as u32;
    state.spent += landed
        .read()
        .filter(|it| matches!(it.into, Landing::Spent(_)))
        .count() as u32;
    if now < 3.0 {
        return;
    }
    let (mut hunter, mut hunter_state) = player.into_inner();
    let elapsed = now - state.started;
    let gun = weapon_params.gun(Weapon::Bow);
    let gravity = weapon_params.gravity;
    // As a hunter aims: at the point, held over for the drop to it.
    let aim = |from: Vec3, point: Vec3| {
        let held = point + Vec3::Y * holdover(gun, gravity, point.distance(from));
        (held - from).normalize_or_zero()
    };
    let on_the_ground = |xz: Vec2, up: f32| Vec3::new(xz.x, field.height_at(xz.x, xz.y) + up, xz.y);
    // The middle of the body of the Pachycephalosaurus pinned at `offset`:
    // the torso runs forward from the hips its root sits at.
    let body_at = |anchor: Vec3, offset: Vec2| {
        let species = Species::pachycephalosaurus();
        let root = on_the_ground(anchor.xz() + offset, species.leg_length);
        aim_point(Region::Body, root, broadside(offset), 0.0, &species)
    };
    let alive = |animals: &BowAnimals, entity: Option<Entity>| {
        entity
            .and_then(|it| animals.get(it).ok())
            .is_some_and(|(.., creature, _, _)| creature.is_some())
    };
    let health_of = |animals: &BowAnimals, entity: Option<Entity>| {
        entity
            .and_then(|it| animals.get(it).ok())
            .and_then(|(.., health, _)| health.map(|it| it.current))
            .unwrap_or(f32::NAN)
    };
    // Stood still where the test put it, so it is a test of the bow and not
    // of leading a running animal.
    let pin = |animals: &mut BowAnimals, entity: Option<Entity>, offset: Vec2, anchor: Vec3| {
        let Some(entity) = entity else { return };
        let Ok((_, mut at, behaviour, species, Some(mut creature), ..)) = animals.get_mut(entity)
        else {
            return;
        };
        let spot = anchor.xz() + offset;
        at.translation = on_the_ground(spot, species.leg_length);
        creature.heading = broadside(offset);
        if let Some(mut behaviour) = behaviour {
            behaviour.home = spot;
            behaviour.errand = None;
        }
    };
    let mut shoot = |state: &mut BowTest, from: Vec3, dir: Vec3| {
        fire.write(crate::weapons::Fire { from, dir });
        state.shots += 1;
        state.fired += 1;
    };
    let fail = |state: &mut BowTest, what: String| {
        warn!("--bow-test: FAIL — {what}");
        state.failures.push(what);
    };
    let photograph = |commands: &mut Commands, name: &str| {
        std::fs::create_dir_all(SHOT_DIR).ok();
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(format!("{SHOT_DIR}/{name}.png")));
        info!("--bow-test: photographed to {SHOT_DIR}/{name}.png");
    };

    // The bystanders, every frame: the gunfire rule's two answers are a
    // predator investigating (score 3.2) and a herbivore pushed off (5.5).
    // Nothing else on the island makes either.
    if state.phase > 0 && state.alerted.is_none() {
        for (entity, who) in [
            (state.allosaurus, "Allosaurus"),
            (state.bystander, "Triceratops"),
        ] {
            if let Some((_, _, Some(behaviour), ..)) = entity.and_then(|it| animals.get(it).ok())
                && let Some(errand) = behaviour.errand
                && (errand.act == Act::Investigate
                    || (errand.act == Act::Flee && (errand.score - 5.5).abs() < 1e-3))
            {
                let what = format!("the {who} answered the bow: {:?}", errand.act);
                warn!("--bow-test: {what}");
                state.alerted = Some(what);
            }
        }
    }

    match state.phase {
        0 => {
            // The flattest open ground near the drop zone: the default
            // island drops the hunter among ridges, where a 30 m shot is a
            // 30 m climb and the photographs are of rock.
            let (here, rise) = flattest_near(
                &field,
                drop_zone.0.xz(),
                &[
                    BOW_TARGET,
                    BOW_HEADER,
                    BOW_FAR,
                    Vec2::new(-15.0, 9.0),
                    Vec2::new(15.0, 9.0),
                    Vec2::new(20.0, 45.0),
                ],
            );
            state.anchor = on_the_ground(here, 1.75);
            info!(
                "--bow-test: shooting from {:.0}, {:.0}, {:.0} m from the drop zone; every \
                 animal stands within {rise:.1} m of the hunter's ground, in clear sight",
                here.x,
                here.y,
                here.distance(drop_zone.0.xz()),
            );
            hunter.translation = state.anchor;
            hunter_state.noclip = false;
            let by_name = |name: &str| -> Vec<Entity> {
                animals
                    .iter()
                    .filter(|(_, _, _, species, ..)| species.name == name)
                    .map(|(entity, ..)| entity)
                    .collect()
            };
            let pachys = by_name("Pachycephalosaurus");
            let allosaurus = by_name("Allosaurus");
            let triceratops = by_name("Triceratops");
            if pachys.len() < 3 || allosaurus.is_empty() || triceratops.is_empty() {
                warn!("--bow-test: FAIL — the roster did not place");
                exit.write(AppExit::error());
                state.phase = 99;
                return;
            }
            state.target = Some(pachys[0]);
            state.header = Some(pachys[1]);
            state.far = Some(pachys[2]);
            state.allosaurus = Some(allosaurus[0]);
            state.bystander = Some(triceratops[0]);
            let anchor = state.anchor;
            for (entity, offset) in [
                (pachys[0], BOW_TARGET),
                (pachys[1], BOW_HEADER),
                (pachys[2], BOW_FAR),
                (allosaurus[0], Vec2::new(-160.0, -20.0)),
                (triceratops[0], Vec2::new(20.0, 45.0)),
            ] {
                if let Ok((_, mut at, Some(mut behaviour), species, ..)) = animals.get_mut(entity) {
                    let spot = anchor.xz() + offset;
                    at.translation = on_the_ground(spot, species.leg_length);
                    behaviour.home = spot;
                    behaviour.errand = None;
                    behaviour.ignoring_hunter_for = 1e6;
                    behaviour.since_fed = 0.0;
                }
            }
            hunt.kind = HuntType::Survival;
            hunt.rifle = Rifle::Bow;
            state.phase = 1;
            state.started = now;
            info!(
                "--bow-test: survival hunt with the bow; an Allosaurus 160 m west and a \
                 Triceratops 45 m north, both blind to the hunter"
            );
            info!("--bow-test: 1 — an arrow in flight, side-on");
        }
        1 => {
            let anchor = state.anchor;
            for (entity, offset) in [
                (state.target, BOW_TARGET),
                (state.header, BOW_HEADER),
                (state.far, BOW_FAR),
            ] {
                pin(&mut animals, entity, offset, anchor);
            }
            // The flight line: thirty metres west to east, nine north of the
            // stand, a metre and a half over the highest ground under it —
            // and the camera hovering four metres off it, looking across.
            let west = anchor.xz() + Vec2::new(-15.0, 9.0);
            let top = (0..=30)
                .map(|i| field.height_at(west.x + i as f32, west.y))
                .chain([field.height_at(anchor.x, anchor.z + 5.0)])
                .fold(f32::MIN, f32::max);
            let from = Vec3::new(west.x, top + 1.5, west.y);
            let middle = from + Vec3::X * 15.0;
            match state.step {
                0 => {
                    hunter_state.noclip = true;
                    hunter.translation = middle - Vec3::Z * 4.0;
                    hunter.look_at(middle, Vec3::Y);
                    if elapsed >= 1.0 {
                        shoot(&mut state, from, aim(from, middle + Vec3::X * 15.0));
                        state.step = 1;
                        state.started = now;
                    }
                }
                1 => {
                    // Caught a couple of metres before it crosses the middle
                    // of the frame: the capture lands a frame or two later.
                    let arrow = flying.iter().next().map(|it| it.translation);
                    let near = arrow.is_some_and(|it| it.x >= middle.x - 3.0);
                    if near || elapsed >= 0.5 {
                        let pass = near;
                        info!(
                            "--bow-test: 1 — {} — an arrow drawn in the air{}",
                            if pass { "PASS" } else { "FAIL" },
                            arrow
                                .map(|it| format!(
                                    ", {:.1} m short of the middle of the frame, {:.2} m below \
                                     where it left",
                                    middle.x - it.x,
                                    from.y - it.y,
                                ))
                                .unwrap_or_default(),
                        );
                        if !pass {
                            fail(&mut state, "no arrow drawn in flight".into());
                        }
                        photograph(&mut commands, "bow_flight");
                        state.step = 2;
                        state.started = now;
                    }
                }
                _ => {
                    if elapsed >= SHOT_WRITE_GRACE {
                        hunter_state.noclip = false;
                        hunter.translation = anchor;
                        state.phase = 2;
                        state.step = 0;
                        state.shots = 0;
                        state.started = now;
                        state.next_shot = now + 0.5;
                        state.health_before = health_of(&animals, state.target);
                        info!("--bow-test: 2 — body arrows into a Pachycephalosaurus 30 m east");
                    }
                }
            }
        }
        2 => {
            let anchor = state.anchor;
            // A hit, read before the pin takes its errand away.
            let health = health_of(&animals, state.target);
            if health < state.health_before - 1.0 {
                let took = state.health_before - health;
                state.hits += 1;
                if state.hits == 1 {
                    let (bleeding, wounded) = state
                        .target
                        .and_then(|it| animals.get(it).ok())
                        .map_or((false, false), |(_, _, behaviour, .., bleeding)| {
                            (
                                bleeding.is_some(),
                                behaviour.is_some_and(|it| it.wounded_for > 0.0),
                            )
                        });
                    let wanted = crate::creatures::LETHAL_ROUND * gun.power;
                    let pass = bleeding && wounded && (took - wanted).abs() < 1.0;
                    info!(
                        "--bow-test: 2 — {} — the first arrow took {took:.0} (wanted {wanted:.0}); \
                         bleeding: {bleeding}, wounded: {wounded}",
                        if pass { "PASS" } else { "FAIL" },
                    );
                    state.wounded = Some(pass);
                }
                state.health_before = health;
            }
            let down = !alive(&animals, state.target);
            pin(&mut animals, state.target, BOW_TARGET, anchor);
            pin(&mut animals, state.header, BOW_HEADER, anchor);
            pin(&mut animals, state.far, BOW_FAR, anchor);
            let body = body_at(anchor, BOW_TARGET);
            // Three arrows in and still standing: photographed from its
            // flank, the camera hovering, before the fourth. The shots still
            // leave from the stand.
            match state.step {
                0 if state.hits == 3 && !down => {
                    hunter_state.noclip = true;
                    hunter.translation = body + Vec3::new(-5.0, 0.8, -4.0);
                    hunter.look_at(body, Vec3::Y);
                    state.step = 1;
                    state.started = now;
                    return;
                }
                1 => {
                    if elapsed >= 1.0 {
                        photograph(&mut commands, "bow_hit");
                        state.step = 2;
                        state.started = now;
                    }
                    return;
                }
                2 => {
                    if elapsed >= SHOT_WRITE_GRACE {
                        hunter_state.noclip = false;
                        state.step = 3;
                        state.next_shot = now;
                    }
                    return;
                }
                _ => {}
            }
            hunter.translation = anchor;
            hunter.look_at(body, Vec3::Y);
            if !down && state.shots < 10 && now >= state.next_shot {
                if state.shots == 0 {
                    let standing = state
                        .target
                        .and_then(|it| animals.get(it).ok())
                        .map_or(f32::NAN, |(_, at, ..)| at.translation.distance(anchor));
                    info!("--bow-test: 2 — it stands {standing:.1} m from the hunter");
                }
                shoot(&mut state, anchor, aim(anchor, body));
                state.next_shot = now + 0.8;
            }
            if !down && state.started + 25.0 > now {
                return;
            }
            let species = Species::pachycephalosaurus();
            let expected =
                (species.max_health() / (crate::creatures::LETHAL_ROUND * gun.power)).ceil() as u32;
            let pass = down && state.hits == expected && state.shots == expected;
            info!(
                "--bow-test: 2 — {} — down: {down} after {} arrows, {} hits (wanted {expected})",
                if pass { "PASS" } else { "FAIL" },
                state.shots,
                state.hits,
            );
            if !pass {
                fail(&mut state, "body arrows".into());
            }
            if state.wounded != Some(true) {
                fail(&mut state, "the first arrow's wound".into());
            }
            state.phase = 3;
            state.step = 0;
            state.started = now;
        }
        3 => {
            let anchor = state.anchor;
            pin(&mut animals, state.header, BOW_HEADER, anchor);
            pin(&mut animals, state.far, BOW_FAR, anchor);
            match state.step {
                // The body, with its arrows, from a few metres off.
                0 => {
                    let Some((_, at, ..)) = state.target.and_then(|it| animals.get(it).ok()) else {
                        fail(&mut state, "the body is gone".into());
                        state.step = 2;
                        return;
                    };
                    let body = at.translation;
                    // Hovering, so the bow is put away and the body is in
                    // plain view.
                    hunter_state.noclip = true;
                    hunter.translation = body + Vec3::new(-3.5, 2.2, -2.5);
                    hunter.look_at(body, Vec3::Y);
                    if elapsed < 1.0 {
                        return;
                    }
                    let target = state.target;
                    let in_it = stuck
                        .iter()
                        .filter(|(_, parent)| parent.map(|it| it.parent()) == target)
                        .count();
                    let cap = weapon_params.arrows_in_an_animal as usize;
                    let pass = in_it >= 1 && in_it <= cap;
                    info!(
                        "--bow-test: 2 — {} — {in_it} arrows left in the body (at most {cap})",
                        if pass { "PASS" } else { "FAIL" },
                    );
                    if !pass {
                        fail(&mut state, "arrows in the body".into());
                    }
                    photograph(&mut commands, "bow_body");
                    state.step = 1;
                    state.started = now;
                }
                1 => {
                    if elapsed < SHOT_WRITE_GRACE {
                        return;
                    }
                    // Back to the stand, and one arrow through the skull.
                    hunter_state.noclip = false;
                    hunter.translation = anchor;
                    let Some((_, at, _, species, Some(creature), ..)) =
                        state.header.and_then(|it| animals.get(it).ok())
                    else {
                        fail(&mut state, "the head-shot animal is gone".into());
                        state.step = 3;
                        return;
                    };
                    let skull = aim_point(
                        Region::Head,
                        at.translation,
                        creature.heading,
                        creature.pitch,
                        species,
                    );
                    hunter.look_at(skull, Vec3::Y);
                    info!("--bow-test: 3 — one arrow through a second one's skull, 27 m off");
                    state.shots = 0;
                    shoot(&mut state, anchor, aim(anchor, skull));
                    state.step = 2;
                    state.started = now;
                }
                2 => {
                    if elapsed < 1.0 {
                        return;
                    }
                    let down = !alive(&animals, state.header);
                    let pass = down && state.shots == 1;
                    info!(
                        "--bow-test: 3 — {} — down: {down} after {} arrow (wanted 1)",
                        if pass { "PASS" } else { "FAIL" },
                        state.shots,
                    );
                    if !pass {
                        fail(&mut state, "head shot".into());
                    }
                    state.step = 3;
                }
                _ => {
                    state.phase = 4;
                    state.step = 0;
                    state.started = now;
                    state.health_before = health_of(&animals, state.far);
                    info!("--bow-test: 4 — a third one 70 m south, held over exactly for 70 m");
                }
            }
        }
        4 => {
            let anchor = state.anchor;
            pin(&mut animals, state.far, BOW_FAR, anchor);
            hunter.translation = anchor;
            let body = body_at(anchor, BOW_FAR);
            if state.step == 0 {
                if elapsed < 0.5 {
                    return;
                }
                hunter.look_at(body, Vec3::Y);
                state.spent_before = state.spent;
                state.shots = 0;
                shoot(&mut state, anchor, aim(anchor, body));
                state.step = 1;
                state.started = now;
                return;
            }
            if elapsed < 2.5 {
                return;
            }
            let health = health_of(&animals, state.far);
            let spent = state.spent - state.spent_before;
            let pass = (health - state.health_before).abs() < 1e-3 && spent == 1;
            info!(
                "--bow-test: 4 — {} — spent: {spent}, the animal at 70 m took {:.0}",
                if pass { "PASS" } else { "FAIL" },
                state.health_before - health,
            );
            if !pass {
                fail(&mut state, "past range".into());
            }
            state.phase = 5;
            state.step = 0;
            state.started = now;
            info!("--bow-test: 5 — three arrows into the ground 15 m off");
        }
        5 => {
            let anchor = state.anchor;
            pin(&mut animals, state.far, BOW_FAR, anchor);
            match state.step {
                0 => {
                    hunter.translation = anchor;
                    let Some(point) = ground_in_view(&field, anchor, 15.0) else {
                        fail(&mut state, "no open ground in sight 15 m off".into());
                        state.phase = 6;
                        return;
                    };
                    state.aimed = point;
                    hunter.look_at(point, Vec3::Y);
                    state.shots = 0;
                    state.next_shot = now;
                    state.step = 1;
                }
                1 => {
                    hunter.translation = anchor;
                    let across = (state.aimed - anchor)
                        .with_y(0.0)
                        .normalize_or(Vec3::X)
                        .cross(Vec3::Y);
                    if now >= state.next_shot && state.shots < 3 {
                        let point = state.aimed + across * (state.shots as f32 - 1.0) * 0.7;
                        shoot(&mut state, anchor, aim(anchor, point));
                        state.next_shot = now + 0.5;
                        state.started = now;
                    }
                    if state.shots == 3 && elapsed >= 1.0 {
                        let standing = stuck
                            .iter()
                            .filter(|(at, parent)| {
                                parent.is_none() && at.translation().distance(state.aimed) < 4.0
                            })
                            .count();
                        let pass = standing == 3;
                        info!(
                            "--bow-test: 5 — {} — {standing} of 3 arrows standing where they \
                             went in",
                            if pass { "PASS" } else { "FAIL" },
                        );
                        if !pass {
                            fail(&mut state, "arrows in the ground".into());
                        }
                        // Up close, beside the line they came in on, the bow
                        // put away so it hides nothing.
                        let back = (anchor - state.aimed).with_y(0.0).normalize_or(Vec3::X);
                        let stand = state.aimed.xz() + (back * 2.4 + across * 1.0).xz();
                        hunter_state.noclip = true;
                        hunter.translation = on_the_ground(stand, 1.3);
                        state.step = 2;
                        state.started = now;
                    }
                }
                2 => {
                    hunter.look_at(state.aimed + Vec3::Y * 0.15, Vec3::Y);
                    if elapsed >= 1.2 {
                        photograph(&mut commands, "bow_stuck");
                        state.step = 3;
                        state.started = now;
                    }
                }
                _ => {
                    if elapsed >= SHOT_WRITE_GRACE {
                        state.phase = 6;
                        state.step = 0;
                        state.started = now;
                        info!("--bow-test: 6 — an arrow into the sea");
                    }
                }
            }
        }
        6 => {
            let corner = crate::world::heightfield::WORLD_MIN + 60.0;
            let eye = Vec3::new(corner, SEA_LEVEL + 6.0, corner);
            let point = Vec3::new(corner + 18.0, SEA_LEVEL, corner + 18.0);
            match state.step {
                0 => {
                    hunter_state.noclip = true;
                    hunter.translation = eye;
                    hunter.look_at(point, Vec3::Y);
                    if elapsed >= 0.5 {
                        shoot(&mut state, eye, aim(eye, point));
                        state.aimed = point;
                        state.step = 1;
                        state.started = now;
                    }
                }
                1 => {
                    hunter.translation = eye;
                    state.splashed |= puffs.iter().any(|(at, puff)| {
                        puff.kick == crate::impact::Kick::Splash
                            && at.translation().distance(state.aimed) < 6.0
                    });
                    if elapsed < 2.0 {
                        return;
                    }
                    let left = flying.iter().count()
                        + stuck
                            .iter()
                            .filter(|(at, _)| at.translation().distance(state.aimed) < 10.0)
                            .count();
                    let pass = state.splashed && left == 0;
                    info!(
                        "--bow-test: 6 — {} — a splash: {}, arrows left: {left}",
                        if pass { "PASS" } else { "FAIL" },
                        state.splashed,
                    );
                    if !pass {
                        fail(&mut state, "into the sea".into());
                    }
                    state.phase = 7;
                }
                _ => {}
            }
        }
        7 => {
            let silent = state.gunshots == 0 && state.loosed == state.fired;
            info!(
                "--bow-test: {} — {} arrows loosed of {} asked, {} gunshots; bystanders: {}",
                if silent && state.alerted.is_none() {
                    "PASS"
                } else {
                    "FAIL"
                },
                state.loosed,
                state.fired,
                state.gunshots,
                state.alerted.as_deref().unwrap_or("undisturbed"),
            );
            if !silent {
                fail(&mut state, "the bow was heard".into());
            }
            if let Some(what) = state.alerted.clone() {
                fail(&mut state, what);
            }
            if state.failures.is_empty() {
                info!(
                    "--bow-test: PASS — silent, weak, lethal through the head, and spent past 50 m."
                );
            } else {
                warn!("--bow-test: FAIL — {}", state.failures.join(", "));
            }
            exit.write(verdict(state.failures.is_empty()));
            state.phase = 99;
        }
        _ => {}
    }
}

/// `--session-test`: every way a hunt ends, and the quarry rules.
///
/// 1. **Hunt and survive** ends when the last predator is down.
/// 2. **A trophy hunt** names a species; one of it killed by something else
///    is a reassignment message, one captured is the finish prompt.
/// 3. **The sea**: over your head with the chance at one, and the hunter is
///    taken — death, which ends the hunt.
/// 4. **Extraction**: the call, the ship overhead waiting for the hunter, the
///    beam, and away. Photographed while waiting, and the summary after.
///
/// A new island between phases, through the same `NewHunt` the `Enter` key
/// writes — so starting over is tested too. The pickup wait is cut to three
/// seconds; that it is fifteen is a default, not a mechanism.
#[derive(Resource, Default)]
struct SessionTest {
    phase: u8,
    started: f32,
    step: u8,
    failures: Vec<String>,
    seed_before: u32,
}

const SESSION_TEST_TIMEOUT: f32 = 25.0;

/// Whether this is an unattended run: one of the flags that drives itself and
/// exits on its own.
///
/// Such a run must not take the mouse or the keyboard focus. Locking the cursor
/// for a test the human did not ask to watch takes their pointer away from
/// whatever they were doing until the process exits — which is exactly what it
/// did before this existed.
/// How a self-test leaves: an error exit when it failed, so the shell — and
/// any sweep of the self-tests that reads exit codes — sees it, since `main`
/// returns the [`AppExit`]. Until 2026-12-16 every self-test in this file left
/// with `Success` whatever it had found, so a failure was only in the log: a
/// sweep reported `--shoot-test` passing while its log said the head shot and
/// the darts had failed.
pub(crate) fn verdict(passed: bool) -> AppExit {
    if passed {
        AppExit::Success
    } else {
        AppExit::error()
    }
}

pub fn is_automated() -> bool {
    // Every flag that drives itself and exits on its own. New self-tests go
    // here as they are written, or they take the human's mouse and speakers
    // for as long as they run — which the perception, behaviour, attack and
    // predation tests all did until this list caught up with them.
    [
        "--shot",
        "--regen-test",
        "--lava-test",
        "--perception-test",
        "--behaviour-test",
        "--attack-test",
        "--predation-test",
        "--clash-test",
        "--scatter-test",
        "--climb-test",
        "--lake-test",
        "--shoot-test",
        "--track-test",
        "--miss-test",
        "--bow-test",
        "--gun-shots",
        "--sights-shots",
        "--session-test",
        "--view-compound",
        "--compound-test",
        "--hub-shot",
        "--trophy-shot",
        "--profiles-shot",
        "--perks-shot",
        "--recovery-test",
        "--flyer-test",
    ]
    .iter()
    .any(|flag| has_flag(flag))
        || is_benchmark()
}

/// `--benchmark` needs the window and the renderer configured before the app is
/// built, so [`main`](crate::main) asks about it directly.
pub fn is_benchmark() -> bool {
    has_flag("--benchmark")
}

/// `--igpu` asks for the low-power adapter — the Intel integrated GPU on this
/// machine — so the performance floor can be measured without rebooting into
/// different graphics settings. Always confirm which adapter actually answered:
/// the benchmark prints it, because the request is only a preference.
pub fn wants_integrated_gpu() -> bool {
    has_flag("--igpu")
}

/// `--quality low|medium|high` forces a preset, so a benchmark can measure one
/// without disturbing the saved settings file.
pub fn forced_quality() -> Option<crate::settings::Quality> {
    let args: Vec<String> = std::env::args().collect();
    let index = args.iter().position(|arg| arg == "--quality")?;
    let name = args.get(index + 1)?;

    match crate::settings::Quality::parse(name) {
        Some(quality) => Some(quality),
        None => {
            warn!("--quality {name} is not one of low, medium, high");
            None
        }
    }
}

/// `--wind <degrees>` pins the bearing the wind blows from, which is otherwise
/// rolled from the clock and different every run.
///
/// Exists because the one value in the game that is deliberately *not* derived
/// from the island seed is also the one a wind or scent bug has to be reproduced
/// against. `--seed 2 --wind 90` is a repeatable situation; `--seed 2` alone is
/// not, by design.
pub fn forced_wind_bearing() -> Option<f32> {
    let args: Vec<String> = std::env::args().collect();
    let index = args.iter().position(|arg| arg == "--wind")?;

    match args
        .get(index + 1)
        .and_then(|value| value.parse::<f32>().ok())
    {
        Some(degrees) => Some(degrees.rem_euclid(360.0)),
        None => {
            warn!("--wind wants a bearing in degrees, e.g. --wind 225");
            None
        }
    }
}

/// `--island tropical|badlands|glacier` picks the kind of island, so any of
/// them can be looked at and tested without touching the panel. Public so a
/// test flag that pins its own seed can keep the biome asked for.
pub fn forced_biome() -> Option<crate::world::heightfield::Biome> {
    use crate::world::heightfield::Biome;
    let args: Vec<String> = std::env::args().collect();
    let index = args.iter().position(|arg| arg == "--island")?;
    let name = args.get(index + 1)?;

    match Biome::parse(name) {
        Some(biome) => Some(biome),
        None => {
            let names: Vec<&str> = Biome::ALL.iter().map(|it| it.name()).collect();
            warn!("--island {name} is not one of {}", names.join(", "));
            None
        }
    }
}

pub fn has_flag(name: &str) -> bool {
    std::env::args().any(|arg| arg == name)
}

/// Drives `--benchmark`: fly a fixed path, measure frame times, print the
/// numbers and exit.
///
/// Exists because "it feels smooth" is not a measurement, and because the
/// project's stated floor — 1080p at 60 fps on integrated graphics — can only
/// be defended by a figure that can be re-measured after every change. The path
/// is deterministic so two runs are comparable.
#[derive(Resource)]
struct Benchmark {
    phase: usize,
    phase_started: f32,
    frames: Vec<f32>,
    results: Vec<(&'static str, bool, Stats)>,
}

/// Frame-time statistics.
///
/// Be careful with the average in both directions. Windows composites windowed
/// applications, so when the GPU has headroom the frame rate is pinned to the
/// refresh rate whatever present mode is requested — the average came back as
/// exactly 60.0 on a 60 Hz panel in every phase, which says only that vsync
/// works, and says nothing about how much budget is spare. It is only
/// informative once it falls *below* the refresh rate, which it can only do by
/// the game genuinely being slower.
///
/// So the average is the headline but not the whole picture, and
/// `worst_second_fps` is what the verdict leans on.
struct Stats {
    frames: usize,
    average_fps: f32,
    low_1_percent_fps: f32,
    worst_frame_ms: f32,
    /// Share of frames that took longer than the floor-spec budget.
    over_budget: f32,
    /// The worst one-second stretch of the phase, as an average frame rate.
    ///
    /// This is the figure the pass/fail rule is actually written against, and
    /// the reason it exists is Andrew's, 2026-12-03: "if there are certain times
    /// where it drops to averages of say 28, 27, 24.5 but then jumps back up to
    /// 30, 40, 60 that would be acceptable". A single late frame barely moves a
    /// one-second window; a stretch that *stays* down moves it a lot. So this
    /// separates the hitch the remake is happy to live with from the stall it
    /// is not, which counting individual missed frames cannot do.
    worst_second_fps: f32,
}

/// The frame rate the spec asks for **on average**, as opposed to the refresh
/// rate the game runs at when it can.
///
/// 30, not 60. This is a remake of games from 1998-2002 and 30 fps is what
/// they ran at; a recorded decision rather than a concession. It matters more
/// than it looks, because it is the difference between the Intel UHD having no
/// headroom and having roughly double the budget it needs — and animated
/// creatures are the next thing to spend that on.
///
/// Andrew, 2026-12-03: "30 fps is not a floor — if it could maintain that
/// average it would be great." So this is a target for the average and
/// [`SUSTAINED_FLOOR_FPS`] is the actual floor, which is lower.
const FLOOR_SPEC_FPS: f32 = 30.0;
/// The floor-spec budget in milliseconds.
const FRAME_BUDGET_MS: f32 = 1000.0 / FLOOR_SPEC_FPS;
/// What counts as a missed frame, as a multiple of the budget.
///
/// Not 1.0. Under vsync the measured delta jitters either side of the refresh
/// interval, so counting everything above the budget counted noise — 27% of
/// frames on an adapter that had in fact dropped none. Missing a vsync
/// interval costs a whole frame, so 1.5× is the first threshold that means
/// something.
const MISSED_FRAME_FACTOR: f32 = 1.5;
/// The frame rate no one-second stretch of play may fall below.
///
/// Andrew's rule, 2026-12-03, and the whole shape of the verdict: **30 fps is a
/// target average, not a floor every frame has to clear.** Dipping to a second
/// or two averaging 28, 27, even 24.5 and then recovering to 30, 40, 60 is
/// acceptable in a remake of a 1998 game — "we are not making a movie quality
/// game". What is not acceptable is settling down there.
///
/// 24 rather than 24.5 so the figure he named as tolerable passes rather than
/// sits exactly on the line.
const SUSTAINED_FLOOR_FPS: f32 = 24.0;

impl Stats {
    fn from(mut frames: Vec<f32>) -> Self {
        // Measured before sorting, because it is the only figure here that
        // depends on what order the frames arrived in.
        let worst_second_fps = worst_second_fps(&frames);

        frames.sort_by(f32::total_cmp);
        let count = frames.len().max(1);
        let total: f32 = frames.iter().sum();
        // The slowest 1% of frames, by frame time.
        let index = (count as f32 * 0.99) as usize;
        let missed = frames
            .iter()
            .filter(|&&f| f * 1000.0 > FRAME_BUDGET_MS * MISSED_FRAME_FACTOR)
            .count();

        Self {
            frames: frames.len(),
            average_fps: count as f32 / total.max(f32::EPSILON),
            low_1_percent_fps: 1.0 / frames.get(index.min(count - 1)).copied().unwrap_or(1.0),
            worst_frame_ms: frames.last().copied().unwrap_or(0.0) * 1000.0,
            over_budget: missed as f32 / count as f32,
            worst_second_fps,
        }
    }

    /// Two conditions, and they are deliberately about *sustained* frame rate
    /// rather than about individual frames.
    ///
    /// The average has to make the target, and no second of it may sit below
    /// [`SUSTAINED_FLOOR_FPS`]. Nothing fails for dropped frames any more: a
    /// previous version failed a run at 11% missed frames while it averaged
    /// 35.7 fps, which is not the game this project is trying to protect
    /// against. A hitch is acceptable; a stall is not. The missed-frame share
    /// is still reported, because it is the first thing to look at once a run
    /// *has* failed.
    fn holds_frame_rate(&self) -> bool {
        self.average_fps >= FLOOR_SPEC_FPS && self.worst_second_fps >= SUSTAINED_FLOOR_FPS
    }
}

/// The lowest frame rate sustained over any one second of a phase.
///
/// A sliding window that always covers at least a second of wall time, taking
/// the worst. Windowing by time rather than by a fixed number of frames is the
/// point: at 60 fps a hundred-frame window is nearly two seconds, and at 20 fps
/// it is five, so a frame-count window would measure a different duration
/// exactly when the frame rate is the thing in question.
fn worst_second_fps(frames: &[f32]) -> f32 {
    const WINDOW_SECONDS: f32 = 1.0;

    let total: f32 = frames.iter().sum();
    if frames.is_empty() {
        return 0.0;
    }
    // A phase shorter than the window has no one-second stretch to speak of, so
    // its own average is the honest answer.
    if total < WINDOW_SECONDS {
        return frames.len() as f32 / total.max(f32::EPSILON);
    }

    let mut worst = f32::MAX;
    let mut start = 0usize;
    let mut window = 0.0f32;

    for (end, &frame) in frames.iter().enumerate() {
        window += frame;
        // Shrink from the left while the window still covers a full second, so
        // it is always the *tightest* second ending at this frame.
        while start < end && window - frames[start] >= WINDOW_SECONDS {
            window -= frames[start];
            start += 1;
        }
        if window >= WINDOW_SECONDS {
            worst = worst.min((end - start + 1) as f32 / window);
        }
    }

    worst
}

/// One leg of the benchmark path.
struct Phase {
    name: &'static str,
    seconds: f32,
    /// Whether frames are recorded. The warm-up is not: the first second is
    /// shader and pipeline compilation, which would dominate the worst-frame
    /// figure and tell you nothing about play.
    measured: bool,
    /// Whether the verdict depends on it. The airborne orbit is a *stress*
    /// phase: on foot the player cannot get there, so failing it does not mean
    /// the game is unplayable on this hardware — it means an aerial view would
    /// be. Judging the floor spec on it would be judging against a view the
    /// game does not have yet, and quietly passing it would be worse.
    gameplay: bool,
}

const BENCHMARK_PHASES: [Phase; 4] = [
    Phase {
        name: "warm-up",
        seconds: 3.0,
        measured: false,
        gameplay: false,
    },
    Phase {
        name: "ground level, dense foliage",
        seconds: 6.0,
        measured: true,
        gameplay: true,
    },
    Phase {
        name: "airborne, whole island [stress]",
        seconds: 6.0,
        measured: true,
        gameplay: false,
    },
    Phase {
        name: "crater rim",
        seconds: 4.0,
        measured: true,
        gameplay: true,
    },
];

pub struct DevToolsPlugin;

impl Plugin for DevToolsPlugin {
    fn build(&self, app: &mut App) {
        let args: Vec<String> = std::env::args().collect();
        let has = |name: &str| args.iter().any(|arg| arg == name);

        // `--seed N` pins the island, which is how a specific case — an island
        // with no volcano, a bad drop zone — gets reproduced on demand. Runs
        // before the world is built, so it simply replaces the default params.
        // `--island glacier|tropical` picks the kind of island, and combines
        // with it: `--seed 9 --island glacier` is seed 9's terrain, dressed cold.
        let seed = args
            .iter()
            .position(|arg| arg == "--seed")
            .and_then(|i| args.get(i + 1))
            .and_then(|value| value.parse::<u32>().ok());
        let biome = forced_biome();
        if seed.is_some() || biome.is_some() {
            let mut terrain = TerrainParams::default();
            if let Some(seed) = seed {
                info!("--seed: generating island {seed}");
                terrain.seed = seed;
            }
            if let Some(biome) = biome {
                info!("--island: a {} island", biome.name());
                terrain.biome = biome;
            }
            app.insert_resource(terrain);
        }

        if has("--shot") {
            app.init_resource::<AutoShot>()
                .add_systems(Update, auto_screenshot);
        }
        if has("--view-volcano") {
            app.insert_resource(FrameVolcano { done: false })
                .add_systems(Update, frame_volcano);
        }
        if has("--view-lake") {
            app.insert_resource(FrameLake { done: false })
                .add_systems(Update, frame_lake);
        }
        // The self-tests that read the island's own animals were written
        // against the fixed default roster, and the benchmark's numbers are
        // only comparable run to run on one; since 2026-12-11 an island rolls
        // its own mix, so these keep the default instead. Before `--creatures`,
        // which scales whatever this leaves.
        if [
            "--perception-test",
            "--behaviour-test",
            "--predation-test",
            "--attack-test",
            "--benchmark",
        ]
        .iter()
        .any(|flag| has(flag))
        {
            app.insert_resource(CreatureParams {
                roll: false,
                ..default()
            });
        }
        // Strip the vegetation. Nothing to do with gameplay: it exists because
        // inspecting a creature's shape against a palm trunk in shadow tells
        // you nothing, and because it isolates what a creature actually costs
        // from what the forest costs.
        if let Some(count) = args
            .iter()
            .position(|arg| arg == "--creatures")
            .and_then(|i| args.get(i + 1))
            .and_then(|value| value.parse::<usize>().ok())
        {
            // A **total**, scaled across the default roster rather than
            // assigned to one species — so the mix stays the mix and a
            // benchmark at 40 animals is still measuring four species, not
            // forty of one.
            //
            // Rounding is distributed rather than per-species, because
            // rounding four small counts independently loses or gains several
            // animals and the flag's whole job is to place the number asked
            // for. Every species that was on the roster stays on it, with at
            // least one, so `--creatures 4` cannot silently drop the carnivore
            // that `--predation-test` needs.
            let mut params = CreatureParams::default();
            let total = params.total_count().max(1);
            let mut placed = 0usize;
            let slots = params.roster.len();
            for (slot, population) in params.roster.iter_mut().enumerate() {
                let share = population.count as f32 / total as f32;
                let want = if slot + 1 == slots {
                    // The last one absorbs the rounding.
                    count.saturating_sub(placed)
                } else {
                    (count as f32 * share).round() as usize
                };
                population.count = want.max(1).min(count.saturating_sub(placed).max(1));
                placed += population.count;
            }
            info!(
                "--creatures: {count} asked for, placing {}",
                params.summary()
            );
            // The counts asked for, not a fresh roll that would replace them.
            params.roll = false;
            app.insert_resource(params);
        }
        if has("--bare") {
            info!("--bare: no trees, ferns, boulders or grass");
            app.insert_resource(FoliageParams {
                tree_density: 0.0,
                fern_density: 0.0,
                rock_density: 0.0,
                // The glacier has its own, or `--bare` there leaves the
                // erratics standing in front of the subject, and so do the
                // badlands.
                glacier_tree_density: 0.0,
                glacier_rock_density: 0.0,
                oasis_tree_density: 0.0,
                cycad_density: 0.0,
                scrub_density: 0.0,
                badlands_rock_density: 0.0,
                ..default()
            })
            .insert_resource(GrassParams {
                enabled: false,
                ..default()
            })
            // The quality preset applies at `Startup` and turns grass back on,
            // so inserting the resource is not enough - it has to be switched
            // off again afterwards.
            .add_systems(PostStartup, |mut grass: ResMut<GrassParams>| {
                grass.enabled = false;
            });
        }
        if has("--view-creature") {
            // `--view-creature steg` is enough: matched as a case-insensitive
            // substring of the species name, so you never have to spell
            // "Stegosaurus" to look at one.
            let wanted = args
                .iter()
                .position(|arg| arg == "--view-creature")
                .and_then(|i| args.get(i + 1))
                .filter(|next| !next.starts_with("--"))
                .map(|name| name.to_lowercase())
                .unwrap_or_default();
            // A named species may not be in this island's roll, so the
            // island carries three of it and nothing else.
            if !wanted.is_empty()
                && let Some(species) = crate::creatures::Species::island_pool()
                    .into_iter()
                    .chain(crate::creatures::Species::glacier_pool())
                    .find(|it| it.name.to_lowercase().contains(&wanted))
            {
                info!("--view-creature: an island of {}", species.name);
                app.insert_resource(CreatureParams {
                    roster: vec![Population { species, count: 3 }],
                    enabled: true,
                    roll: false,
                });
            }
            app.insert_resource(FrameCreature {
                subject: None,
                wanted,
            })
            // After the herd, so a respawn is seen the frame it happens rather
            // than the frame after.
            .add_systems(Update, frame_creature.after(crate::creatures::Deciding));
            // `--demo`: a hands-off look at a weapon in use, for reviewing the
            // visuals — the gun on screen, firing at the framed animal.
            if has("--demo") {
                app.add_systems(Update, demo_fire.after(frame_creature));
            }
        }
        if has("--aerial") {
            app.insert_resource(FrameIsland { done: false })
                .add_systems(Update, frame_island);
        }
        if has("--regen-test") {
            app.insert_resource(RegenTest {
                remaining: 3,
                next_at: AUTO_SHOT_DELAY,
                shot_pending: false,
            })
            .add_systems(Update, regen_test);
        }
        if has("--lava-test") {
            app.insert_resource(LavaTest { placed: false })
                .add_systems(Update, lava_test);
        }
        if has("--behaviour-test") {
            app.insert_resource(BehaviourTest {
                phase: 0,
                started: 0.0,
                all_passed: true,
                target: None,
            })
            // After the decision has been made this frame, not before it.
            .add_systems(Update, behaviour_test.after(crate::creatures::Deciding));
        }
        if has("--predation-test") {
            app.insert_resource(PredationTest {
                gathered: false,
                started: 0.0,
                reported: 0.0,
                kills: 0,
                alive: 0,
                most_eating: 0,
                most_scattered: 0,
            })
            .add_systems(Update, predation_test.after(crate::creatures::Deciding));
        }
        if has("--clash-test") {
            // Its own roster: two Tyrannosaurus so there is a same-species
            // fight to watch, and two Allosaurus so the pecking order has a
            // smaller animal to express itself on. No herbivores at all —
            // a predator with prey in reach hunts it rather than squaring up,
            // and the point here is the squaring up.
            app.insert_resource(CreatureParams {
                roster: vec![
                    Population {
                        species: Species::tyrannosaurus(),
                        count: 2,
                    },
                    Population {
                        species: Species::allosaurus(),
                        count: 2,
                    },
                ],
                enabled: true,
                roll: false,
            })
            // Every pair fights. The test is about what a fight *does* —
            // damage, the break-off, the pecking order — and the 40%/65% roll
            // would make whether it sees one at all depend on two ids.
            .insert_resource(BehaviourParams {
                rival_aggression: 1.0,
                big_rival_aggression: 1.0,
                ..default()
            })
            .insert_resource(ClashTest {
                gathered: false,
                started: 0.0,
                reported: 0.0,
                lowest: 1.0,
                saw_a_retreat: false,
                saw_the_pecking_order: false,
            })
            .add_systems(Update, clash_test.after(crate::creatures::Deciding));
        }
        if has("--scatter-test") {
            // The island's herbivores and nothing else — see `ScatterTest`.
            let roster = CreatureParams::default()
                .roster
                .into_iter()
                .filter(|it| it.species.temperament == Temperament::Benign)
                .collect();
            app.insert_resource(CreatureParams {
                roster,
                enabled: true,
                roll: false,
            })
            .insert_resource(BehaviourParams {
                settle_seconds: SCATTER_TEST_SETTLE,
                ..default()
            })
            .init_resource::<ScatterTest>()
            .add_systems(Update, scatter_test.after(crate::creatures::Deciding));
        }
        if has("--climb-test") {
            // One of each kind of predator, and nothing for them to hunt
            // instead of the hunter.
            app.insert_resource(CreatureParams {
                roster: vec![
                    Population {
                        species: Species::allosaurus(),
                        count: 1,
                    },
                    Population {
                        species: Species::tyrannosaurus(),
                        count: 1,
                    },
                ],
                enabled: true,
                roll: false,
            })
            .insert_resource(BehaviourParams {
                give_up_seconds: CLIMB_TEST_GIVE_UP,
                ..default()
            })
            .init_resource::<ClimbTest>()
            .add_systems(Update, climb_test.after(crate::creatures::Deciding));
        }
        if has("--lake-test") {
            if !has("--seed") {
                // The first volcano-free seed, so there is a lake to swim in.
                app.insert_resource(TerrainParams {
                    seed: 2,
                    biome: forced_biome().unwrap_or_default(),
                    ..default()
                });
            }
            app.insert_resource(CreatureParams {
                roster: vec![Population {
                    species: Species::allosaurus(),
                    count: 1,
                }],
                enabled: true,
                roll: false,
            })
            .insert_resource(crate::session::SessionParams {
                marine_chance: 0.0,
                ..default()
            })
            .init_resource::<LakeTest>()
            .add_systems(Update, lake_test.after(crate::creatures::Deciding));
        }
        if has("--track-test") {
            // One Stegosaurus to wound, and one Allosaurus parked far off
            // until the last phase sends it after the blood.
            app.insert_resource(CreatureParams {
                roster: vec![
                    Population {
                        species: Species::stegosaurus(),
                        count: 1,
                    },
                    Population {
                        species: Species::allosaurus(),
                        count: 1,
                    },
                ],
                enabled: true,
                roll: false,
            })
            .insert_resource(crate::weapons::WeaponParams {
                bleed_out_seconds: TRACK_TEST_BLEED_OUT,
                ..default()
            })
            .init_resource::<TrackTest>()
            .add_systems(Update, track_test.after(crate::creatures::Deciding));
        }
        if has("--miss-test") {
            // Nothing alive to hit by accident.
            app.insert_resource(CreatureParams {
                roster: Vec::new(),
                enabled: false,
                roll: false,
            })
            .init_resource::<MissTest>()
            .add_systems(Update, miss_test.after(crate::weapons::Shooting));
        }
        if has("--bow-test") {
            app.insert_resource(CreatureParams {
                roster: vec![
                    Population {
                        species: Species::pachycephalosaurus(),
                        count: 3,
                    },
                    Population {
                        species: Species::allosaurus(),
                        count: 1,
                    },
                    Population {
                        species: Species::triceratops(),
                        count: 1,
                    },
                ],
                enabled: true,
                roll: false,
            })
            .init_resource::<BowTest>()
            .add_systems(Update, bow_test.after(crate::creatures::Deciding));
        }
        if has("--gun-shots") {
            app.add_plugins(crate::gun_shots::GunShotsPlugin);
        }
        if has("--sights-shots") {
            app.add_plugins(crate::sights_shots::SightsShotsPlugin);
        }
        if has("--shoot-test") {
            app.insert_resource(CreatureParams {
                roster: vec![
                    Population {
                        species: Species::allosaurus(),
                        count: 1,
                    },
                    Population {
                        species: Species::stegosaurus(),
                        count: 3,
                    },
                    Population {
                        species: Species::triceratops(),
                        count: 2,
                    },
                ],
                enabled: true,
                roll: false,
            })
            .init_resource::<ShootTest>()
            .add_systems(Update, shoot_test.after(crate::creatures::Deciding));
        }
        if has("--session-test") {
            app.insert_resource(CreatureParams {
                roster: vec![
                    Population {
                        species: Species::allosaurus(),
                        count: 1,
                    },
                    Population {
                        species: Species::stegosaurus(),
                        count: 3,
                    },
                    Population {
                        species: Species::triceratops(),
                        count: 3,
                    },
                ],
                enabled: true,
                roll: false,
            })
            .init_resource::<SessionTest>()
            .add_systems(Update, session_test.after(crate::creatures::Deciding));
        }
        if has("--attack-test") {
            app.insert_resource(AttackTest {
                was: None,
                health: 0.0,
                placed: false,
                started: 0.0,
            })
            .add_systems(Update, attack_test.after(crate::creatures::Deciding));
        }
        if has("--perception-test") {
            app.insert_resource(PerceptionTest {
                phase: 0,
                started: 0.0,
                all_passed: true,
                target: None,
                tree: None,
                turn: None,
                pinned: None,
            })
            // After perception, so the senses judged are this frame's rather
            // than the ones from before the hunter was placed; and after the
            // animals decide, so the turn and the pin written here are the
            // last word before the next frame's senses. Unordered against
            // them, the animal's own steering overwrote the turn on some
            // runs, and saw nothing dead ahead at 30 m (2026-12-17).
            .add_systems(
                Update,
                perception_test
                    .after(crate::perception::Sensing)
                    .after(crate::creatures::Deciding),
            );
        }
        if has("--benchmark") {
            app.insert_resource(Benchmark {
                phase: 0,
                phase_started: 0.0,
                frames: Vec::with_capacity(4096),
                results: Vec::new(),
            })
            .add_systems(Update, benchmark);
        }
        app.add_systems(Update, manual_screenshot);
    }
}

/// Fly the benchmark path and collect frame times.
#[expect(
    clippy::too_many_arguments,
    reason = "driving the camera along a scripted path needs the clock, the \
              terrain under it and the player it moves; and a frame-time \
              figure is only meaningful beside what produced it, which is the \
              adapter, the window and the monitor that window is on. A wrapper \
              struct would hide that, not simplify it"
)]
fn benchmark(
    time: Res<Time>,
    adapter: Res<RenderAdapterInfo>,
    windows: Query<(&Window, Option<&OnMonitor>)>,
    monitors: Query<(&Monitor, Option<&PrimaryMonitor>)>,
    field: Res<Heightfield>,
    params: Res<PlayerParams>,
    mut state: ResMut<Benchmark>,
    mut exit: MessageWriter<AppExit>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    let now = time.elapsed_secs();
    if state.phase_started == 0.0 {
        state.phase_started = now;
    }

    let Some(phase) = BENCHMARK_PHASES.get(state.phase) else {
        return;
    };
    let elapsed = now - state.phase_started;

    // Drive the camera along this phase's path. Flight mode throughout, so
    // gravity and collision cannot deflect a path that has to be repeatable.
    let (mut player, mut transform) = player.into_inner();
    player.noclip = true;
    let (eye, target) = benchmark_path(state.phase, elapsed, &field, params.stand_eye_height);
    let direction = (target - eye).normalize_or(Vec3::NEG_Z);
    let horizontal = Vec2::new(direction.x, direction.z).normalize_or(Vec2::NEG_Y);
    player.yaw = (-horizontal.x).atan2(-horizontal.y);
    player.pitch = direction.y.asin();
    transform.translation = eye;
    transform.rotation = Quat::from_rotation_y(player.yaw) * Quat::from_rotation_x(player.pitch);

    if phase.measured {
        state.frames.push(time.delta_secs());
    }

    if elapsed < phase.seconds {
        return;
    }

    if phase.measured {
        let frames = std::mem::take(&mut state.frames);
        state
            .results
            .push((phase.name, phase.gameplay, Stats::from(frames)));
    }
    state.frames.clear();
    state.phase += 1;
    state.phase_started = now;

    if state.phase < BENCHMARK_PHASES.len() {
        return;
    }

    // --- Report ---
    let window = windows.iter().next();
    let resolution = window
        .map(|(w, _)| {
            format!(
                "{}x{} {:?}",
                w.physical_width(),
                w.physical_height(),
                w.present_mode
            )
        })
        .unwrap_or_else(|| "unknown".into());

    // Which screen the window is on, for the same reason the adapter is
    // printed. On 2026-12-03 the same binary on the same reported adapter
    // measured 35.7 fps with 11.1% late frames and then a clean 60.0 fps with
    // 0.0% late an hour later, because a DisplayLink display was attached at
    // exactly this resolution and the window opened on it one time and not the
    // other. The adapter line was identical and correct both times, so it
    // could not tell the two runs apart. This can.
    //
    // Andrew, 2026-12-03: the window should be on "internal display 1 on the
    // intel uhd graphics". Anything else in this line, and the numbers below
    // are measuring the wrong machine.
    let screen = window
        .and_then(|(_, on)| on)
        .and_then(|on| monitors.get(on.0).ok())
        .map(|(monitor, primary)| {
            format!(
                "{} {}x{}{}{}",
                monitor.name.as_deref().unwrap_or("unnamed monitor"),
                monitor.physical_width,
                monitor.physical_height,
                monitor
                    .refresh_rate_millihertz
                    .map(|mhz| format!(" @{:.0}Hz", mhz as f32 / 1000.0))
                    .unwrap_or_default(),
                if primary.is_some() { ", primary" } else { "" },
            )
        })
        .unwrap_or_else(|| "monitor unknown — treat the numbers with suspicion".into());

    info!("");
    info!(
        "Benchmark — {resolution}, {} ({:?})",
        adapter.name, adapter.device_type
    );
    info!("Displayed on: {screen}");
    info!(
        "{:<32} {:>8} {:>10} {:>9} {:>12} {:>9}",
        "phase", "avg fps", "worst sec", "1% low", "worst frame", "late"
    );

    let mut gameplay_holds = true;
    let mut stress_holds = true;
    // Slowest average frame among the phases the player can actually reach,
    // which is what the headroom line below is measured against.
    let mut slowest_gameplay_ms = 0.0f32;
    for (name, gameplay, stats) in &state.results {
        info!(
            "{:<32} {:>8.1} {:>10.1} {:>9.1} {:>9.1} ms {:>8.1}%   ({} frames)",
            name,
            stats.average_fps,
            stats.worst_second_fps,
            stats.low_1_percent_fps,
            stats.worst_frame_ms,
            stats.over_budget * 100.0,
            stats.frames,
        );
        if *gameplay {
            gameplay_holds &= stats.holds_frame_rate();
            slowest_gameplay_ms =
                slowest_gameplay_ms.max(1000.0 / stats.average_fps.max(f32::EPSILON));
        } else {
            stress_holds &= stats.holds_frame_rate();
        }
    }

    info!("");
    info!(
        "The target is a {:.0} fps average with no second below {:.0}. Brief dips that \
         recover are fine — this is a remake of a 1998 game, not a movie. 'late' is the \
         share of frames over {:.1} ms and is reported, not judged; a hitch is \
         acceptable, a stall is not, and 'worst sec' is what tells them apart.",
        FLOOR_SPEC_FPS,
        SUSTAINED_FLOOR_FPS,
        FRAME_BUDGET_MS * MISSED_FRAME_FACTOR
    );
    if gameplay_holds {
        info!(
            "VERDICT: holds a {:.0} fps average in play on this adapter.",
            FLOOR_SPEC_FPS
        );
    } else {
        warn!(
            "VERDICT: does NOT hold a {:.0} fps average in play on this adapter.",
            FLOOR_SPEC_FPS
        );
    }
    if !stress_holds {
        info!(
            "The [stress] phase fell short. That is an aerial vantage the player \
             cannot reach on foot, so it does not block the target — but it would \
             if a map or flying view is ever added."
        );
    }

    // What is left for creatures. Stated as a lower bound on purpose: vsync
    // caps the measured frame time, so the real spare budget is at least this
    // and probably more. It is still the number worth watching as M2 lands.
    if gameplay_holds {
        let spare = (1.0 - slowest_gameplay_ms / FRAME_BUDGET_MS).max(0.0) * 100.0;
        info!(
            "Headroom: at least {spare:.0}% of the {FRAME_BUDGET_MS:.1} ms budget was spare in \
             the slowest phase the player can reach. A lower bound, because vsync caps \
             the frame times this is measured from. That is the budget animated \
             creatures have to fit into."
        );
    }
    exit.write(verdict(gameplay_holds));
}

/// The path itself, kept separate so the phases read as a description of what
/// is being stressed rather than as camera maths.
fn benchmark_path(
    phase: usize,
    elapsed: f32,
    field: &Heightfield,
    eye_height: f32,
) -> (Vec3, Vec3) {
    match phase {
        // Warm-up: sit at the drop zone looking out.
        0 => {
            let spot = field.find_drop_zone();
            let eye = spot + Vec3::Y * eye_height;
            (eye, eye + Vec3::NEG_Z * 100.0)
        }
        // Ground level: walk a straight line at sprint speed through whatever
        // the island puts in the way. The worst case for foliage and shadows.
        1 => {
            let start = field.find_drop_zone().xz();
            let heading = Vec2::new(0.6, 0.8).normalize();
            let here = start + heading * elapsed * 8.0;
            let ahead = here + heading * 40.0;
            (
                Vec3::new(here.x, field.height_at(here.x, here.y) + eye_height, here.y),
                Vec3::new(
                    ahead.x,
                    field.height_at(ahead.x, ahead.y) + eye_height,
                    ahead.y,
                ),
            )
        }
        // Airborne: orbit the island so most of it is on screen at once, which
        // is the worst case for draw calls and LOD churn.
        2 => {
            let angle = elapsed * 0.35;
            let radius = WORLD_SIZE * 0.34;
            let here = Vec2::from_angle(angle) * radius;
            (Vec3::new(here.x, 420.0, here.y), Vec3::new(0.0, 60.0, 0.0))
        }
        // The crater: emissive lava, two point lights and basalt up close.
        _ => {
            let site = field.volcano().copied();
            let centre = site.map(|s| s.center).unwrap_or(Vec2::ZERO);
            let rim = site.map(|s| s.rim_height).unwrap_or(100.0);
            let radius = site.map(|s| s.radius).unwrap_or(150.0);

            let angle = elapsed * 0.5;
            let here = centre + Vec2::from_angle(angle) * radius * 0.8;
            (
                Vec3::new(here.x, rim + 12.0, here.y),
                Vec3::new(centre.x, rim - 30.0, centre.y),
            )
        }
    }
}

/// Hold the hunter in four positions around one animal and report what it
/// senses in each.
///
/// The hunter is re-placed every frame rather than once per phase, so the
/// geometry stays exact while the animal wanders and turns. That makes the
/// hunter read as permanently sprinting, which is why **hearing is not judged
/// here** — a teleporting player is not a gait. The footstep rules are covered
/// by unit tests in `perception`, where speed can be stated rather than
/// simulated; what cannot be unit-tested without an island is the part this
/// checks: whether the wind, the sight cone and the terrain agree with the
/// world the player is standing in.
#[expect(
    clippy::too_many_arguments,
    reason = "judging a detection means holding everything that produced it: \
              the wind, the terrain, the animal's own dimensions and facing, \
              the hunter, and the sense thresholds"
)]
fn perception_test(
    time: Res<Time>,
    field: Res<Heightfield>,
    player_params: Res<PlayerParams>,
    perception: Res<PerceptionParams>,
    wind: Res<Wind>,
    trees: Res<crate::world::foliage::Trees>,
    mut state: ResMut<PerceptionTest>,
    mut exit: MessageWriter<AppExit>,
    // The animals to read, and — for the tree placements, which turn the
    // animal to face the tree — the same animals to write. A `ParamSet`, as
    // the two may not be borrowed at once.
    mut queries: ParamSet<(PerceivingAnimals, Query<(&mut Creature, &mut Transform)>)>,
    // `Without<Creature>` is load-bearing: both queries touch `Transform`, and
    // Bevy rejects a system holding one mutably and one immutably unless it
    // can prove they cannot overlap. It panics at startup rather than at the
    // moment of conflict, which at least makes it quick to find.
    player: Single<(&mut Player, &mut Transform), Without<Creature>>,
) {
    let now = time.elapsed_secs();

    // Give the world a moment to build and the herd to be placed.
    if now < 1.0 {
        return;
    }

    // Last frame's turn, for a tree placement: face the tree. And the animal
    // held where it stood.
    if let Some(target) = state.target
        && let Ok((mut creature, mut transform)) = queries.p1().get_mut(target)
    {
        if let Some(heading) = state.turn {
            creature.heading = heading;
        }
        if let Some(at) = state.pinned {
            transform.translation = at;
        }
    }
    let creatures = queries.p0();

    let target = match state.target {
        Some(target) => target,
        None => {
            let Some((first, at)) = creatures
                .iter()
                .next()
                .map(|(entity, transform, ..)| (entity, transform.translation))
            else {
                warn!("--perception-test: no creatures on this island");
                exit.write(AppExit::error());
                return;
            };
            state.target = Some(first);
            state.pinned = Some(at);
            state.started = now;
            first
        }
    };

    let Ok((_, animal, creature, senses, species)) = creatures.get(target) else {
        warn!("--perception-test: the animal under test is gone");
        exit.write(AppExit::error());
        return;
    };

    let Some(case) = PERCEPTION_CASES.get(state.phase) else {
        info!(
            "--perception-test: {}",
            if state.all_passed {
                "all six placements behaved as specified."
            } else {
                "FAILED — see the placements above."
            }
        );
        exit.write(verdict(state.all_passed));
        return;
    };

    // Where the hunter has to stand for this placement, in world XZ.
    let flow = wind.flow();
    let facing = heading_vector(creature.heading);
    let here = animal.translation.xz();
    let eye_above_root = species.eye_height() - species.leg_length;
    let animal_eye = animal.translation + Vec3::Y * eye_above_root;
    let mut turn_to = None;
    let stand = match case.placement {
        PerceptionPlacement::BehindTree | PerceptionPlacement::BesideTree => {
            // The nearest tree 12–200 m off with the ground clear between,
            // and the animal turned to face it: the only thing that can hide
            // the hunter there is the tree. Turning the animal rather than
            // searching its cone, because what was in its cone depended on
            // where the session's rolled wind had walked it, and one run in
            // three found nothing.
            //
            // Both tree placements use the same tree: the control is only a
            // control if it is the other side of the one that hid the hunter.
            //
            // Behind: tucked in at the trunk. The control stands clear of the
            // tree's widest point and a metre more — the first version stood
            // 0.8 m from the trunk on both sides, which for a conifer is
            // inside its own lowest skirt, so the "visible" hunter was hidden
            // by the tree he was meant to be in front of. Which tree was
            // nearest depended on where the rolled wind had walked the animal,
            // which is why it failed one run in four (2026-12-14).
            let spots = |tree: &crate::world::foliage::TreeSpot, from: Vec2| {
                let away = (tree.base.xz() - from).normalize_or(Vec2::X);
                let behind = tree.base.xz() + away * 0.8;
                let before =
                    tree.base.xz() - away * (tree.radius + perception.tree_cover_margin + 1.0);
                (away, behind, before)
            };
            let eye_at = |at: Vec2| {
                Vec3::new(
                    at.x,
                    field.height_at(at.x, at.y) + player_params.stand_eye_height,
                    at.y,
                )
            };
            let margin = perception.tree_cover_margin;
            // And no *other* tree on either line, or the behind case passes
            // on the wrong trunk (seen: a conifer 2.6 m from the animal) and
            // the control fails on one.
            let found = state.tree.or_else(|| {
                trees
                    .spots
                    .iter()
                    .filter(|tree| {
                        let (_, behind, before) = spots(tree, here);
                        let ground_clear = |to: Vec3| {
                            crate::perception::line_of_sight_clear(
                                &field,
                                animal_eye,
                                to,
                                perception.sight_step,
                            )
                        };
                        (12.0..200.0).contains(&tree.base.xz().distance(here))
                            && ground_clear(eye_at(behind))
                            && ground_clear(eye_at(before))
                            && !trees.hides(animal_eye, eye_at(behind), margin, Some(tree.entity))
                            && !trees.hides(animal_eye, eye_at(before), margin, None)
                    })
                    .min_by(|a, b| {
                        here.distance(a.base.xz())
                            .total_cmp(&here.distance(b.base.xz()))
                    })
                    .copied()
            });
            let Some(tree) = found else {
                warn!(
                    "--perception-test: {} [FAIL] — no tree in the animal's view",
                    case.what
                );
                state.all_passed = false;
                state.phase += 1;
                state.started = now;
                return;
            };
            state.tree = Some(tree);
            let (away, behind, before) = spots(&tree, here);
            turn_to = Some(away.x.atan2(away.y));
            if matches!(case.placement, PerceptionPlacement::BehindTree) {
                behind
            } else {
                before
            }
        }
        // Dead ahead, on a bearing the trees leave open: the animal is
        // turned to it, as for the tree placements. Herds standing in forest
        // (2026-12-11) put a trunk in the way on whatever bearing the animal
        // happened to face, and the case is about the cone, not the trees.
        PerceptionPlacement::InFront => {
            let clear = (0..36)
                .map(|step| creature.heading + step as f32 * std::f32::consts::TAU / 36.0)
                .find(|&heading| {
                    let stand = here + heading_vector(heading) * case.distance;
                    let eye = Vec3::new(
                        stand.x,
                        field.height_at(stand.x, stand.y) + player_params.stand_eye_height,
                        stand.y,
                    );
                    crate::perception::line_of_sight_clear(
                        &field,
                        animal_eye,
                        eye,
                        perception.sight_step,
                    ) && !trees.hides(animal_eye, eye, perception.tree_cover_margin, None)
                })
                .unwrap_or(creature.heading);
            turn_to = Some(clear);
            here + heading_vector(clear) * case.distance
        }
        _ => {
            let offset = match case.placement {
                // For the animal to be downwind of the hunter, the hunter
                // stands *against* the flow from the animal — upwind of it.
                PerceptionPlacement::AnimalDownwind => -flow,
                PerceptionPlacement::AnimalUpwind => flow,
                _ => -facing,
            };
            here + offset * case.distance
        }
    };

    let (mut player_state, mut transform) = player.into_inner();
    player_state.noclip = false;
    player_state.vertical_velocity = 0.0;
    transform.translation = Vec3::new(
        stand.x,
        field.height_at(stand.x, stand.y) + player_params.stand_eye_height,
        stand.y,
    );

    state.turn = turn_to;
    if now - state.started < PERCEPTION_PHASE_SECONDS {
        return;
    }

    // Judge it. Reported with the geometry that produced it, because a failure
    // here is nearly always the terrain or the animal's heading rather than
    // the rule under test.
    let clear = crate::perception::line_of_sight_clear(
        &field,
        animal_eye,
        transform.translation,
        perception.sight_step,
    );
    let blocker = trees.hiding(
        animal_eye,
        transform.translation,
        perception.tree_cover_margin,
        None,
    );
    let met = |actual: bool, expected: Option<bool>| expected.is_none_or(|want| actual == want);
    let chosen = state.tree.map(|tree| tree.entity);
    let the_test_tree = |it: &crate::world::foliage::TreeSpot| chosen == Some(it.entity);
    // Behind the tree means hidden by *that* tree: another trunk on the line
    // would pass the case without testing it.
    let right_tree = !matches!(case.placement, PerceptionPlacement::BehindTree)
        || blocker.is_some_and(the_test_tree);
    let passed =
        met(senses.smells, case.expect_smell) && met(senses.sees, case.expect_see) && right_tree;
    state.all_passed &= passed;

    let stated = |actual: bool, expected: Option<bool>| match expected {
        Some(want) => format!("{actual} (want {want})"),
        None => format!("{actual} (not asserted)"),
    };
    // Which tree, if any, and whether it is the one the placement chose: a
    // trunk somewhere else on the line is a placement problem, not a rule one.
    let trees_said = match blocker {
        None => "clear".to_string(),
        Some(it) => format!(
            "in the way ({:?} {:.1} m wide, {:.1} m from the animal, {}the test's tree)",
            it.kind,
            it.radius,
            it.base.xz().distance(here),
            if the_test_tree(it) { "" } else { "not " },
        ),
    };
    info!(
        "--perception-test: {} [{}] — smells {}, sees {}, hears {}; terrain {}, trees {}; hunter {:.1} m off",
        case.what,
        if passed { "PASS" } else { "FAIL" },
        stated(senses.smells, case.expect_smell),
        stated(senses.sees, case.expect_see),
        senses.hears,
        if clear { "clear" } else { "blocked" },
        trees_said,
        transform.translation.xz().distance(here),
    );

    state.phase += 1;
    state.started = now;
}

/// Show the hunter to one animal and report what it decides.
///
/// Parks the hunter dead ahead of the animal's own facing, so sight is
/// guaranteed rather than left to where the animal happens to be looking —
/// what is under test here is the *decision*, and `--perception-test` already
/// covers whether the cone and the plume work.
fn behaviour_test(
    time: Res<Time>,
    field: Res<Heightfield>,
    player_params: Res<PlayerParams>,
    mut state: ResMut<BehaviourTest>,
    mut exit: MessageWriter<AppExit>,
    mut creatures: Query<(
        Entity,
        &Transform,
        &Creature,
        &Behaviour,
        &Senses,
        &mut Species,
    )>,
    player: Single<(&mut Player, &mut Transform), Without<Creature>>,
) {
    let now = time.elapsed_secs();
    if now < 1.0 {
        return;
    }

    let target = match state.target {
        Some(target) => target,
        None => {
            let Some(first) = creatures.iter().next().map(|(entity, ..)| entity) else {
                warn!("--behaviour-test: no creatures on this island");
                exit.write(AppExit::error());
                return;
            };
            state.target = Some(first);
            state.started = now;
            first
        }
    };

    let Ok((_, animal, creature, behaviour, senses, mut species)) = creatures.get_mut(target)
    else {
        warn!("--behaviour-test: the animal under test is gone");
        exit.write(AppExit::error());
        return;
    };

    let Some(case) = BEHAVIOUR_CASES.get(state.phase) else {
        info!(
            "--behaviour-test: {}",
            if state.all_passed {
                "every situation produced the behaviour it should."
            } else {
                "FAILED — see the situations above."
            }
        );
        exit.write(verdict(state.all_passed));
        return;
    };

    // Flipping this one animal.s temperament mid-run is the point: the
    // roster has both temperaments on it now, but a rule is only checkable
    // against a fixed animal in a known place, and that means one animal
    // standing in for both halves. Written to the component rather than to
    // `CreatureParams`, so it stays local to the animal under test.
    species.temperament = case.temperament;

    let here = animal.translation.xz();
    let stand = match case.hunter_ahead {
        Some(distance) => here + heading_vector(creature.heading) * distance,
        // Far enough that no sense reaches, and the memory has expired.
        None => here + Vec2::new(900.0, 900.0),
    };

    let (mut player_state, mut transform) = player.into_inner();
    player_state.noclip = false;
    player_state.vertical_velocity = 0.0;
    transform.translation = Vec3::new(
        stand.x,
        field.height_at(stand.x, stand.y) + player_params.stand_eye_height,
        stand.y,
    );

    if now - state.started < BEHAVIOUR_PHASE_SECONDS {
        return;
    }

    let passed = behaviour.act == case.expect;
    state.all_passed &= passed;

    info!(
        "--behaviour-test: {} [{}] — {} (want {}); senses smell {} hear {} see {}, \
         {:.0} m from the hunter, {:.0} m from home",
        case.what,
        if passed { "PASS" } else { "FAIL" },
        behaviour.act.name(),
        case.expect.name(),
        senses.smells,
        senses.hears,
        senses.sees,
        here.distance(stand),
        here.distance(behaviour.home),
    );

    state.phase += 1;
    state.started = now;
}

/// Put the carnivores nose to nose and report what they do to each other.
///
/// The hunter goes to the far corner, as in `--predation-test` and for the same
/// reason: a human outranks every other target a predator has, so leaving the
/// player anywhere near this would measure the attack rules again rather than
/// these.
fn clash_test(
    time: Res<Time>,
    field: Res<Heightfield>,
    params: Res<BehaviourParams>,
    mut state: ResMut<ClashTest>,
    mut exit: MessageWriter<AppExit>,
    mut animals: Query<(&mut Transform, &Behaviour, &Species, &Health), With<Creature>>,
    player: Single<&mut Transform, (With<Player>, Without<Creature>)>,
) {
    let now = time.elapsed_secs();
    if now < 1.0 {
        return;
    }

    if !state.gathered {
        let mut hunter = player.into_inner();
        hunter.translation = Vec3::new(1300.0, 400.0, 1300.0);

        // Everyone to one spot, in pairs twenty metres apart: close enough to
        // notice each other immediately, far enough that the first frame is an
        // approach rather than a bite.
        let mut placed = 0usize;
        let anchor = animals
            .iter()
            .next()
            .map(|(at, ..)| at.translation.xz())
            .unwrap_or(Vec2::ZERO);
        for (mut at, _, species, _) in &mut animals {
            let spot = anchor + Vec2::new(placed as f32 * 20.0, 0.0);
            at.translation = Vec3::new(
                spot.x,
                field.height_at(spot.x, spot.y) + species.leg_length,
                spot.y,
            );
            placed += 1;
        }
        if placed == 0 {
            return;
        }
        state.gathered = true;
        state.started = now;
        info!(
            "--clash-test: {placed} carnivores gathered within {} m of each other at \
             {:.0}, {:.0}. Hunter sent to the far corner. Watching for \
             {CLASH_TEST_SECONDS:.0} s.",
            (placed - 1) * 20,
            anchor.x,
            anchor.y,
        );
        return;
    }

    // What is happening, every few seconds, with the health of each animal —
    // because "they fought" and "they stood next to each other" look identical
    // in a position log and differ entirely in a health one. Two
    // `--predation-test` runs were wasted on exactly that confusion.
    let mut worst = 1.0f32;
    for (_, behaviour, species, health) in &animals {
        let fraction = health.fraction();
        worst = worst.min(fraction);
        if behaviour.act == Act::Flee {
            if fraction < params.retreat_health {
                state.saw_a_retreat = true;
            }
            // The smaller species running is the pecking order, and it should
            // happen whether or not it has been hurt.
            if species.total_length() < params.apex_length {
                state.saw_the_pecking_order = true;
            }
        }
    }
    state.lowest = state.lowest.min(worst);

    if now - state.started > state.reported + 10.0 {
        state.reported += 10.0;
        // Distance to the nearest animal of the **same species** as well as
        // the act, because "charging" and "charging and never arriving" read
        // identically without it — and that is exactly the shape of the bug
        // this flag found on its second run. Two predation-test runs were once
        // spent theorising about the same class of failure.
        let positions: Vec<(Vec2, u32)> = animals
            .iter()
            .map(|(at, _, species, _)| {
                (
                    at.translation.xz(),
                    crate::creatures::behaviour::Neighbour::kind_of(&species.name),
                )
            })
            .collect();
        let roll: Vec<String> = animals
            .iter()
            .map(|(at, behaviour, species, health)| {
                let here = at.translation.xz();
                let kind = crate::creatures::behaviour::Neighbour::kind_of(&species.name);
                let nearest = positions
                    .iter()
                    .filter(|(other, other_kind)| *other_kind == kind && *other != here)
                    .map(|(other, _)| here.distance(*other))
                    .fold(f32::MAX, f32::min);
                format!(
                    "{} {:.0}% {} ({:.0} m from its own kind)",
                    species.name,
                    health.fraction() * 100.0,
                    behaviour.act.name(),
                    nearest,
                )
            })
            .collect();
        info!(
            "--clash-test: t+{:.0}s  {}",
            now - state.started,
            roll.join("  ·  "),
        );
    }

    if now - state.started <= CLASH_TEST_SECONDS {
        return;
    }

    // A fight has to have actually cost somebody something. Everything else
    // this checks is downstream of that, so it is reported first and judged
    // hardest.
    //
    // Breaking off below half health is reported, not judged. Andrew,
    // 2026-12-04, on a run where two Tyrannosaurus traded bites down to 54%
    // and then walked away from each other: "they can fight and quit, that's
    // acceptable." So a fight that ends early is a result, not a failure.
    let fought = state.lowest < 1.0;
    let passed = fought && state.saw_the_pecking_order;
    info!(
        "--clash-test: {} — bites landed: {} (worst seen {:.0}% health), \
         broke off below {:.0}%: {}, smaller species ran: {}",
        if passed { "PASS" } else { "FAIL" },
        fought,
        state.lowest * 100.0,
        params.retreat_health * 100.0,
        state.saw_a_retreat,
        state.saw_the_pecking_order,
    );
    if !passed && !fought {
        warn!(
            "--clash-test: nothing bit anything. Check that a fight is reachable at all: \
             two of one species within reach, strike cooldowns running down, and the \
             pecking order not sending both of them away from each other.",
        );
    }
    exit.write(verdict(passed));
}

/// Gather the herbivores, attack the middle of them, and follow the scatter.
#[expect(
    clippy::too_many_arguments,
    reason = "staging an attack needs the herd to move, the terrain to stand it \
              on, the hunter to send away, the rule's own numbers to judge it \
              by, and a way to raise the attack and to exit"
)]
fn scatter_test(
    time: Res<Time>,
    field: Res<Heightfield>,
    params: Res<BehaviourParams>,
    mut state: ResMut<ScatterTest>,
    mut attacks: MessageWriter<Attack>,
    mut exit: MessageWriter<AppExit>,
    mut animals: Query<(Entity, &mut Transform, &mut Behaviour, &Species), With<Creature>>,
    player: Single<&mut Transform, (With<Player>, Without<Creature>)>,
) {
    let now = time.elapsed_secs();
    if now < 1.0 {
        return;
    }

    if !state.gathered {
        // The hunter to the far corner, so nothing is running from *them*.
        let mut hunter = player.into_inner();
        hunter.translation = Vec3::new(1300.0, 400.0, 1300.0);

        // The herd round the first animal: most of them inside the alarm
        // radius at a spread of distances, and the last two **outside** it,
        // because a radius that scatters everything on the island would pass
        // every other check here.
        let Some(anchor) = animals.iter().next().map(|(_, at, ..)| at.translation.xz()) else {
            return;
        };
        let count = animals.iter().count();
        for (index, (_, mut at, mut behaviour, species)) in animals.iter_mut().enumerate() {
            let outside = index + 2 >= count;
            let reach = if outside {
                params.alarm_radius + 60.0
            } else {
                20.0 + (index as f32 / count.max(1) as f32) * (params.alarm_radius - 40.0)
            };
            let spot = anchor + Vec2::from_angle(index as f32 * 2.4) * reach;
            at.translation = Vec3::new(
                spot.x,
                field.height_at(spot.x, spot.y) + species.leg_length,
                spot.y,
            );
            // This is their patch now: a herd is somewhere, and that is where
            // the regroup has to bring them back to.
            behaviour.home = spot;
        }
        state.gathered = true;
        state.site = anchor;
        state.started = now;
        info!(
            "--scatter-test: {count} herbivores gathered round {:.0}, {:.0}, the last two \
             outside the {:.0} m alarm radius. Attacking the middle of them in a moment.",
            anchor.x, anchor.y, params.alarm_radius,
        );
        return;
    }

    if !state.attacked {
        if now - state.started < 0.5 {
            return;
        }
        let site = state.site;
        attacks.write(Attack { at: site });
        state.tracks = animals
            .iter()
            .map(|(entity, at, behaviour, species)| ScatterTrack {
                entity,
                name: species.name.clone(),
                within: at.translation.xz().distance(site) <= params.alarm_radius,
                ran: false,
                rolled: behaviour.attack_scatter_distance(&params),
                furthest: at.translation.xz().distance(site),
                waited: false,
                regroup_from: None,
                closest_home: f32::MAX,
                regrouping_for: 0.0,
                home_again: false,
                last_run: None,
                ran_out_the_clock: false,
            })
            .collect();
        state.attacked = true;
        state.started = now;
        return;
    }

    let dt = time.delta_secs();
    let site = state.site;
    for track in &mut state.tracks {
        let Ok((_, at, behaviour, _)) = animals.get(track.entity) else {
            continue;
        };
        let here = at.translation.xz();
        let home = here.distance(behaviour.home);
        // The frame it stops running, say why.
        if let Some(Scatter::Running {
            distance,
            left,
            best,
            stalled,
            via,
            ..
        }) = track.last_run
            && !matches!(behaviour.scatter, Scatter::Running { .. })
        {
            info!(
                "--scatter-test: a {} stopped {:.0} m out of {distance:.0} after {:.0} s, \
                 best {best:.0} m, stalled {stalled:.1} s{}",
                track.name,
                here.distance(site),
                params.attack_scatter_seconds - left,
                via.map_or(String::new(), |gap| format!(", was making for {gap:.0}")),
            );
            if left <= dt && here.distance(site) < distance {
                track.ran_out_the_clock = true;
            }
        }
        track.last_run =
            matches!(behaviour.scatter, Scatter::Running { .. }).then_some(behaviour.scatter);
        match behaviour.scatter {
            Scatter::Running { .. } => track.ran = true,
            Scatter::Wary { .. } => track.waited = true,
            Scatter::Regrouping => {
                track.regroup_from.get_or_insert(home);
                track.closest_home = track.closest_home.min(home);
                track.regrouping_for += dt;
            }
            Scatter::Settled => {
                if track.waited {
                    track.home_again = true;
                }
            }
        }
        // Furthest from the attack at any point after it broke, not only
        // while running: drifting on outwards once it has stopped would be
        // something towing it, and the overshoot check should catch that too.
        if track.ran {
            track.furthest = track.furthest.max(here.distance(site));
        }
    }

    let elapsed = now - state.started;
    if elapsed > state.reported + 10.0 {
        state.reported += 10.0;
        let roll: Vec<String> = state
            .tracks
            .iter()
            .filter_map(|track| {
                let (_, at, behaviour, _) = animals.get(track.entity).ok()?;
                Some(format!(
                    "{} {}/{} {:.0} m out",
                    track.name.chars().take(5).collect::<String>(),
                    behaviour.scatter.name(),
                    behaviour.act.name(),
                    at.translation.xz().distance(site),
                ))
            })
            .collect();
        info!("--scatter-test: t+{elapsed:.0}s  {}", roll.join("  ·  "));
    }

    // Done when every animal that should have run has been watched walking
    // home for long enough, or is already there.
    let finished = state
        .tracks
        .iter()
        .filter(|it| it.within)
        .all(|it| it.home_again || it.regrouping_for >= SCATTER_TEST_REGROUP_SECONDS);
    if !finished && elapsed < SCATTER_TEST_SECONDS {
        return;
    }

    let mut failures: Vec<String> = Vec::new();
    for track in &state.tracks {
        let who = &track.name;
        if !track.within {
            if track.ran {
                failures.push(format!("a {who} outside the alarm radius scattered"));
            }
            continue;
        }
        if !track.ran {
            failures.push(format!("a {who} inside the alarm radius never ran"));
            continue;
        }
        if track.furthest > params.attack_scatter_max + 40.0 {
            failures.push(format!(
                "a {who} ran to {:.0} m, past the {:.0} m maximum",
                track.furthest, params.attack_scatter_max,
            ));
        }
        if !track.waited {
            failures.push(format!("a {who} never stopped to wait"));
        }
        let closed = track
            .regroup_from
            .map_or(0.0, |from| from - track.closest_home);
        if !track.home_again && closed < 8.0 {
            failures.push(format!(
                "a {who} did not come back: {closed:.0} m closer to home in {:.0} s of \
                 regrouping",
                track.regrouping_for,
            ));
        }
    }

    // Reaching the rolled distance is **reported, not judged.** The terrain
    // decides it: on the default seed four Stegosaurus sit in a bowl whose
    // every way out is too steep, and stop at ~80 m — local steering's known
    // limit, recorded in DESIGN.md's "Why no navmesh yet". What *is* judged
    // is the bug that found: an animal running on the spot until the time
    // cap, rather than noticing it is boxed in and stopping.
    let scattered: Vec<&ScatterTrack> = state.tracks.iter().filter(|it| it.ran).collect();
    let reached = scattered
        .iter()
        .filter(|it| it.furthest + 5.0 >= it.rolled)
        .count();
    for track in scattered.iter().filter(|it| it.ran_out_the_clock) {
        failures.push(format!(
            "a {} ran for the whole {:.0} s cap without getting clear",
            track.name, params.attack_scatter_seconds,
        ));
    }
    if reached < scattered.len() {
        info!(
            "--scatter-test: {} of {} stopped short of their rolled distance, boxed in by \
             terrain — see the 'stopped' lines above",
            scattered.len() - reached,
            scattered.len(),
        );
    }
    let furthest = scattered.iter().map(|it| it.furthest).fold(0.0, f32::max);

    if failures.is_empty() {
        info!(
            "--scatter-test: PASS — {} of {} scattered, {reached} reached their rolled \
             distance (furthest {furthest:.0} m), all waited and started home; the two \
             outside the radius grazed on. {elapsed:.0} s.",
            scattered.len(),
            state.tracks.len(),
        );
    } else {
        for failure in &failures {
            warn!("--scatter-test: FAIL — {failure}");
        }
    }
    exit.write(verdict(failures.is_empty()));
}

/// Put the hunter up a tree, send one predator at a time at it, and report.
#[expect(
    clippy::too_many_arguments,
    reason = "the test drives the climb, the animals and the clock, and judges \
              against the tree's own sway and the hunter's health"
)]
fn climb_test(
    time: Res<Time>,
    field: Res<Heightfield>,
    trees: Res<crate::world::foliage::Trees>,
    climb_params: Res<crate::player::ClimbParams>,
    mut climb: ResMut<crate::player::Climb>,
    vitals: Res<PlayerVitals>,
    mut state: ResMut<ClimbTest>,
    mut exit: MessageWriter<AppExit>,
    mut animals: Query<(&mut Transform, &mut Creature, &mut Behaviour, &Species)>,
    swaying: Query<(&crate::world::foliage::Tree, &Transform), Without<Creature>>,
    mut wind: ResMut<crate::world::wind::Wind>,
    perception: Res<crate::perception::PerceptionParams>,
) {
    use crate::player::climb::ClimbState;

    // From the east, so the hunter's scent blows west — away from the side
    // the Allosaurus is sent from and walks back off to.
    wind.from_bearing = 90.0;

    let now = time.elapsed_secs();
    if now < 1.5 {
        return;
    }

    // Stand one predator 35 m from the tree, facing it, and the other far
    // off where it cannot interfere.
    let send = |animals: &mut Query<(&mut Transform, &mut Creature, &mut Behaviour, &Species)>,
                tree: Vec3,
                rex: bool| {
        for (mut at, mut creature, mut behaviour, species) in animals.iter_mut() {
            let is_rex = species.name == "Tyrannosaurus";
            let spot = if is_rex == rex {
                tree.xz() + Vec2::new(35.0, 0.0)
            } else {
                // Well away, and told to forget the hunter so it stays there.
                behaviour.ignoring_hunter_for = 600.0;
                behaviour.leaving_tree = None;
                tree.xz() + Vec2::new(-700.0, 0.0)
            };
            at.translation = Vec3::new(
                spot.x,
                field.height_at(spot.x, spot.y) + species.leg_length,
                spot.y,
            );
            if is_rex == rex {
                // Facing the tree: west, which on the project compass is 270°.
                creature.heading = 270.0f32.to_radians();
                behaviour.ignoring_hunter_for = 0.0;
                behaviour.home = spot;
            }
        }
    };

    if state.phase == 0 {
        // A tall tree on gentle ground near the middle of the island, with
        // land 35 m east and 700 m west of it for the two animals to stand on.
        let usable = |at: Vec2| {
            field.height_at(at.x, at.y) > 3.0 && 1.0 - field.normal_at(at.x, at.y).y < 0.2
        };
        // And a clear view of the perch from where the Allosaurus starts:
        // since 2026-12-07 trees block sight, and one in the way would leave
        // it never knowing the hunter was there.
        let in_view = |tree: &crate::world::foliage::TreeSpot| {
            let start = tree.base.xz() + Vec2::new(35.0, 0.0);
            let eye = Vec3::new(start.x, field.height_at(start.x, start.y) + 3.0, start.y);
            let perch = tree.base + Vec3::Y * climb_params.perch_height;
            !trees.hides(eye, perch, perception.tree_cover_margin, Some(tree.entity))
        };
        let Some(tree) = trees.spots.iter().copied().find(|tree| {
            let at = tree.base.xz();
            tree.height >= climb_params.min_tree_height()
                && at.length() < 900.0
                && usable(at)
                && usable(at + Vec2::new(35.0, 0.0))
                && usable(at + Vec2::new(-700.0, 0.0))
                && in_view(tree)
        }) else {
            if now > 5.0 {
                warn!("--climb-test: FAIL — no climbable tree with room around it");
                exit.write(AppExit::error());
            }
            return;
        };
        climb.state = ClimbState::Perched { tree };
        climb.side = Vec2::X;
        send(&mut animals, tree.base, false);
        state.tree = Some(tree);
        state.health_at_start = vitals.health;
        state.phase = 1;
        state.started = now;
        info!(
            "--climb-test: hunter perched in a {:.0} m tree at {:.0}, {:.0}; an Allosaurus \
             35 m off, facing it.",
            tree.height, tree.base.x, tree.base.z,
        );
        return;
    }

    let Some(tree) = state.tree else {
        return;
    };
    let elapsed = now - state.started;

    let mut make_noise = false;
    for (at, _, behaviour, species) in animals.iter() {
        let wanted = (species.name == "Tyrannosaurus") == (state.phase == 2);
        if !wanted {
            continue;
        }
        if behaviour.act == Act::Besiege {
            state.saw_besieged = true;
        }
        if state.phase == 1 {
            let leaving = behaviour.leaving_tree.is_some();
            if leaving && !state.saw_give_up {
                state.saw_give_up = true;
                info!("--climb-test: the Allosaurus gave up and is walking away");
            }
            // Walking off, back turned, still in earshot: shift on the trunk.
            if leaving && !state.made_noise && behaviour.turning_away_for <= 0.0 {
                make_noise = true;
                state.made_noise = true;
                info!(
                    "--climb-test: hunter shifts on the trunk with the Allosaurus {:.1} m off",
                    at.translation.xz().distance(tree.base.xz()),
                );
            }
            if state.made_noise && !state.came_back && !leaving && !make_noise {
                state.came_back = true;
                info!(
                    "--climb-test: it heard, and is coming back ({})",
                    behaviour.act.name()
                );
            }
            if state.came_back && leaving && !state.gave_up_again {
                state.gave_up_again = true;
                info!("--climb-test: it gave up a second time; the hunter keeps still");
            }
        }
        if elapsed > state.reported + 5.0 {
            state.reported += 5.0;
            info!(
                "--climb-test: t+{elapsed:.0}s  {} {} {:.1} m from the trunk  ·  hunter {:?}, \
                 health {:.0}, shaken {:.1} s",
                species.name,
                behaviour.act.name(),
                at.translation.xz().distance(tree.base.xz()),
                climb.state.name(),
                vitals.health,
                climb.shaken_for,
            );
        }
    }
    if make_noise {
        // Most of the way up again: a third of a second of climb noise, then
        // the perch.
        climb.state = ClimbState::Climbing { tree, t: 0.9 };
    }
    if climb.shaken_for > 0.0 {
        state.saw_shaking = true;
    }
    if let Ok((planted, now_at)) = swaying.get(tree.entity)
        && now_at.rotation.angle_between(planted.planted) > 0.01
    {
        state.saw_sway = true;
    }

    if state.phase == 1 {
        let allosaurus_away = animals
            .iter()
            .find(|(.., species)| species.name == "Allosaurus")
            .is_some_and(|(at, ..)| at.translation.xz().distance(tree.base.xz()) > 30.0);
        let bitten = vitals.health < state.health_at_start;
        let done = state.gave_up_again && allosaurus_away;
        if !done && !bitten && elapsed < CLIMB_TEST_FIRST_SECONDS {
            return;
        }
        state.passed_first = state.saw_besieged
            && state.saw_give_up
            && state.made_noise
            && state.came_back
            && done
            && !bitten
            && climb.perched();
        info!(
            "--climb-test: Allosaurus — {} — came to the trunk: {}, bit the hunter: {bitten}, \
             gave up: {}, heard the hunter and came back: {}, gave up again and left: {done}, \
             hunter still up: {}",
            if state.passed_first { "PASS" } else { "FAIL" },
            state.saw_besieged,
            state.saw_give_up,
            state.made_noise && state.came_back,
            climb.perched(),
        );
        // Back up the tree if anything moved the hunter, then the next one.
        climb.state = ClimbState::Perched { tree };
        climb.shaken_for = 0.0;
        send(&mut animals, tree.base, true);
        state.phase = 2;
        state.started = now;
        state.reported = 0.0;
        state.saw_besieged = false;
        info!("--climb-test: now a Tyrannosaurus, 35 m off, facing it.");
        return;
    }

    let fell = climb.state == ClimbState::Ground;
    if !fell && elapsed < CLIMB_TEST_SECONDS {
        return;
    }
    let passed = state.saw_besieged && state.saw_shaking && state.saw_sway && fell;
    info!(
        "--climb-test: Tyrannosaurus — {} — came to the trunk: {}, shook it: {}, the tree \
         swayed first: {}, hunter fell: {fell} after {elapsed:.0} s",
        if passed { "PASS" } else { "FAIL" },
        state.saw_besieged,
        state.saw_shaking,
        state.saw_sway,
    );
    if state.passed_first && passed {
        info!("--climb-test: PASS — a tree saves you from one and betrays you to the other.");
    } else {
        warn!("--climb-test: FAIL");
    }
    exit.write(verdict(state.passed_first && passed));
}

/// A shore, the water beside it, and dry ground behind it: where to put the
/// hunter and the predator for one half of [`lake_test`].
///
/// Along each of sixteen bearings, marches from `start(way)` along `way` to
/// the first dry ground, and takes the first bearing where the predator would
/// have room to stand behind the shore and the hunter is out of their depth
/// in front of it — in the lake or the sea, as asked. Returns (hunter,
/// predator).
fn lake_test_site(
    field: &Heightfield,
    start: impl Fn(Vec2) -> Vec2,
    lake: bool,
    eye_height: f32,
) -> Option<(Vec2, Vec2)> {
    use crate::world::heightfield::SEA_LEVEL;
    let usable = |at: Vec2| {
        field.height_at(at.x, at.y) > SEA_LEVEL + 1.0 && 1.0 - field.normal_at(at.x, at.y).y < 0.2
    };
    let deep = |at: Vec2| SEA_LEVEL - field.height_at(at.x, at.y) > eye_height + 1.0;
    for turn in 0..16 {
        let way = heading_vector(turn as f32 / 16.0 * std::f32::consts::TAU);
        let from = start(way);
        let Some(shore) = (1..800)
            .map(|n| from + way * n as f32 * 2.0)
            .find(|&at| field.height_at(at.x, at.y) > SEA_LEVEL)
        else {
            continue;
        };
        // Back the way it came into the water, to the first spot over the
        // hunter's head, and a little further.
        let Some(water) = (1..60).map(|n| shore - way * n as f32).find(|&at| deep(at)) else {
            continue;
        };
        let hunter = water - way * 4.0;
        let predator = shore + way * 25.0;
        if deep(hunter) && usable(predator) && field.in_lake(hunter) == lake {
            return Some((hunter, predator));
        }
    }
    None
}

/// Put the hunter in the lake, then the sea, with an Allosaurus on the shore.
/// See [`LakeTest`].
#[expect(
    clippy::too_many_arguments,
    reason = "the test places the hunter and the animal, watches the water \
              under the animal, and judges against the hunter's health"
)]
fn lake_test(
    mut commands: Commands,
    time: Res<Time>,
    field: Res<Heightfield>,
    player_params: Res<PlayerParams>,
    mut vitals: ResMut<PlayerVitals>,
    mut state: ResMut<LakeTest>,
    mut exit: MessageWriter<AppExit>,
    mut animals: Query<(&mut Transform, &mut Creature, &mut Behaviour, &Species), Without<Player>>,
    player: Single<(&mut Transform, &mut Player)>,
) {
    use crate::world::heightfield::SEA_LEVEL;

    let now = time.elapsed_secs();
    if now < 2.0 || state.phase >= 3 {
        return;
    }
    let (mut hunter, mut hunter_state) = player.into_inner();

    // Stand the predator at `spot`, facing the hunter, with the hunter fresh
    // in its mind.
    let send = |animals: &mut Query<
        (&mut Transform, &mut Creature, &mut Behaviour, &Species),
        Without<Player>,
    >,
                spot: Vec2,
                hold: Vec2| {
        for (mut at, mut creature, mut behaviour, species) in animals.iter_mut() {
            at.translation = Vec3::new(
                spot.x,
                field.height_at(spot.x, spot.y) + species.leg_length,
                spot.y,
            );
            let towards = hold - spot;
            creature.heading = towards.x.atan2(towards.y);
            behaviour.home = spot;
            behaviour.errand = None;
            behaviour.ignoring_hunter_for = 0.0;
        }
    };

    if state.phase == 0 {
        // The badlands have no lake, and their oases' ponds are lakes by
        // every rule: the first one stands in.
        let Some(centre) = field
            .lake()
            .map(|it| it.center)
            .or_else(|| field.oases().first().map(|it| it.center))
        else {
            warn!("--lake-test: FAIL — this island has a volcano and no lake; try --seed 2");
            exit.write(AppExit::error());
            state.phase = 3;
            return;
        };
        let Some((hold, spot)) =
            lake_test_site(&field, |_| centre, true, player_params.stand_eye_height)
        else {
            warn!("--lake-test: FAIL — no shore round the lake with room to stand");
            exit.write(AppExit::error());
            state.phase = 3;
            return;
        };
        state.hold = hold;
        send(&mut animals, spot, hold);
        state.health_at_start = vitals.health;
        state.phase = 1;
        state.started = now;
        info!(
            "--lake-test: hunter swimming in the lake at {:.0}, {:.0}; an Allosaurus {:.0} m \
             off on the shore, facing them.",
            hold.x,
            hold.y,
            hold.distance(spot),
        );
    }

    // Hold the hunter where they were put: swimming, not drifting off.
    hunter_state.noclip = false;
    hunter.translation.x = state.hold.x;
    hunter.translation.z = state.hold.y;
    let elapsed = now - state.started;

    let Some((at, _, behaviour, species)) = animals.iter().next() else {
        return;
    };
    let here = at.translation.xz();
    let ground = field.height_at(here.x, here.y);
    let swimming = ground + species.leg_length < SEA_LEVEL;
    let distance = here.distance(state.hold);
    if elapsed > state.reported + 5.0 {
        state.reported += 5.0;
        info!(
            "--lake-test: t+{elapsed:.0}s  {} {} {distance:.1} m from the hunter, ground {:.1} m \
             {}  ·  hunter health {:.0}",
            species.name,
            behaviour.act.name(),
            ground - SEA_LEVEL,
            if swimming { "(swimming)" } else { "" },
            vitals.health,
        );
    }
    let bitten = vitals.health < state.health_at_start;

    if state.phase == 1 {
        if swimming {
            state.saw_swimming = true;
            // Photograph it from the hunter's eye, in the water, coming on.
            if !state.photographed && distance < 25.0 {
                let look = (at.translation + Vec3::Y * 1.0 - hunter.translation).normalize();
                let flat = Vec2::new(look.x, look.z).normalize_or(Vec2::NEG_Y);
                hunter_state.yaw = (-flat.x).atan2(-flat.y);
                hunter_state.pitch = look.y.asin();
                hunter.rotation = Quat::from_rotation_y(hunter_state.yaw)
                    * Quat::from_rotation_x(hunter_state.pitch);
                std::fs::create_dir_all(SHOT_DIR).ok();
                commands
                    .spawn(Screenshot::primary_window())
                    .observe(save_to_disk(format!("{SHOT_DIR}/lake.png")));
                state.photographed = true;
            }
        }
        if !bitten && elapsed < LAKE_TEST_SECONDS {
            return;
        }
        state.passed_lake = state.saw_swimming && bitten;
        info!(
            "--lake-test: the lake — {} — swam out: {}, bit the hunter: {bitten} after {elapsed:.0} s",
            if state.passed_lake { "PASS" } else { "FAIL" },
            state.saw_swimming,
        );

        // The sea: in from the edge of the world to the coast.
        let Some((hold, spot)) = lake_test_site(
            &field,
            |way| -way * WORLD_SIZE * 0.47,
            false,
            player_params.stand_eye_height,
        ) else {
            warn!("--lake-test: FAIL — no coast with room to stand");
            exit.write(AppExit::error());
            state.phase = 3;
            return;
        };
        vitals.health = player_params.max_health;
        state.health_at_start = vitals.health;
        state.hold = hold;
        send(&mut animals, spot, hold);
        state.phase = 2;
        state.started = now;
        state.reported = 0.0;
        state.closest = f32::MAX;
        state.deepest = 0.0;
        info!(
            "--lake-test: now the sea — hunter swimming at {:.0}, {:.0}, the Allosaurus {:.0} m \
             off on the beach.",
            hold.x,
            hold.y,
            hold.distance(spot),
        );
        return;
    }

    // The sea half.
    state.closest = state.closest.min(distance);
    state.deepest = state.deepest.max(SEA_LEVEL - ground);
    if !bitten && elapsed < SEA_TEST_SECONDS {
        return;
    }
    // It came for them — down to the water, not off somewhere else — and
    // stopped at it: never out of its depth, which is where swimming starts.
    let came = state.closest < 40.0;
    let stayed_dry = state.deepest < species.leg_length;
    let passed = came && stayed_dry && !bitten;
    info!(
        "--lake-test: the sea — {} — came within {:.1} m, deepest water stood in {:.1} m \
         (swims past {:.1}), bit the hunter: {bitten}",
        if passed { "PASS" } else { "FAIL" },
        state.closest,
        state.deepest,
        species.leg_length,
    );
    if state.passed_lake && passed {
        info!("--lake-test: PASS — a lake does not save you; the sea does.");
    } else {
        warn!("--lake-test: FAIL");
    }
    state.phase = 3;
    exit.write(verdict(state.passed_lake && passed));
}

type ShootAnimals<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut Transform,
        Option<&'static mut Behaviour>,
        &'static Species,
        Option<&'static mut Creature>,
        Option<&'static crate::creatures::Body>,
    ),
    Without<Player>,
>;

/// Run the weapon rules in order and judge each. See [`ShootTest`].
#[expect(
    clippy::too_many_arguments,
    reason = "the test chooses the hunt and the gun, places the animals and the \
              hunter, pulls the trigger, and judges against the gunfire, the \
              wind and the armoury"
)]
fn shoot_test(
    mut commands: Commands,
    time: Res<Time>,
    field: Res<Heightfield>,
    wind: Res<Wind>,
    mut hunt: ResMut<crate::weapons::Hunt>,
    armoury: Res<crate::weapons::Armoury>,
    params: Res<BehaviourParams>,
    weapon_params: Res<crate::weapons::WeaponParams>,
    audio: Res<crate::audio::AudioParams>,
    mut state: ResMut<ShootTest>,
    mut fire: MessageWriter<crate::weapons::Fire>,
    mut heard: MessageReader<crate::weapons::Gunshot>,
    mut exit: MessageWriter<AppExit>,
    mut animals: ShootAnimals,
    player: Single<(&mut Transform, &mut Player)>,
) {
    use crate::weapons::{HuntType, Region, Rifle};

    let now = time.elapsed_secs();
    state.gunshots += heard.read().count() as u32;
    if now < 2.0 {
        return;
    }
    let (mut hunter, mut hunter_state) = player.into_inner();

    // Stand an animal at an offset from the anchor, at home there, with
    // nothing on its mind — and standing still. It is calmed as well as
    // moved, because "nothing on its mind" is what each shot is judged
    // against: without it an animal carried the flight the last phase's
    // gunfire had started into the new one, turning at full rate as it
    // arrived, and the head shot and the darts landed or missed by chance.
    let place = |animals: &mut ShootAnimals, entity: Entity, anchor: Vec3, offset: Vec2| {
        if let Ok((_, mut at, behaviour, species, creature, _)) = animals.get_mut(entity) {
            let spot = anchor.xz() + offset;
            at.translation = Vec3::new(
                spot.x,
                field.height_at(spot.x, spot.y) + species.leg_length,
                spot.y,
            );
            if let Some(mut creature) = creature {
                creature.gait = 0.0;
            }
            if let Some(mut behaviour) = behaviour {
                behaviour.act = Act::Idle;
                behaviour.committed_for = 0.0;
                behaviour.fled_from = None;
                behaviour.scatter = Scatter::Settled;
                behaviour.home = spot;
                behaviour.errand = None;
            }
        }
    };
    let alive = |animals: &ShootAnimals, entity: Option<Entity>| {
        entity
            .and_then(|it| animals.get(it).ok())
            .is_some_and(|(.., creature, _)| creature.is_some())
    };
    let distance_of_errand = |animals: &ShootAnimals, entity: Option<Entity>, anchor: Vec3| {
        entity
            .and_then(|it| animals.get(it).ok())
            .and_then(|(_, _, behaviour, ..)| behaviour.and_then(|it| it.errand))
            .map(|errand| errand.to.distance(anchor.xz()))
    };

    if state.phase == 0 {
        // On the badlands the landing spot can be beside a mesa's wall or
        // on a bench over a drop, and the darts at 40 m went into the
        // ground at 13 (2026-12-17): there the stand is level ground under
        // every placement the test makes. The tropical island's stand is
        // the one every earlier run was judged from, and stays.
        let landed = hunter.translation.xz();
        let landed = if field.oases().is_empty() {
            landed
        } else {
            let (stand, rise) = crate::recovery::level_stand(
                &field,
                landed,
                &[
                    Vec2::new(40.0, 0.0),
                    Vec2::new(40.0, 15.0),
                    Vec2::new(40.0, -15.0),
                    Vec2::new(25.0, -30.0),
                    Vec2::new(0.0, 150.0),
                ],
            );
            info!("--shoot-test: standing on level ground, within {rise:.1} m of every placement");
            stand
        };
        let ground = field.height_at(landed.x, landed.y);
        let anchor = Vec3::new(landed.x, ground, landed.y);
        hunter.translation = anchor + Vec3::Y * 1.75;
        state.anchor = anchor;

        let by_name = |name: &str| -> Vec<Entity> {
            animals
                .iter()
                .filter(|(.., species, _, _)| species.name == name)
                .map(|(entity, ..)| entity)
                .collect()
        };
        let allosaurus = by_name("Allosaurus");
        let stegosaurs = by_name("Stegosaurus");
        let triceratops = by_name("Triceratops");
        if allosaurus.is_empty() || stegosaurs.len() < 3 || triceratops.len() < 2 {
            warn!("--shoot-test: FAIL — the roster did not place");
            exit.write(AppExit::error());
            return;
        }
        place(&mut animals, allosaurus[0], anchor, Vec2::new(-200.0, 0.0));
        place(&mut animals, stegosaurs[0], anchor, Vec2::new(40.0, 0.0));
        place(&mut animals, stegosaurs[1], anchor, Vec2::new(-60.0, 260.0));
        place(&mut animals, stegosaurs[2], anchor, Vec2::new(60.0, 260.0));
        place(&mut animals, triceratops[0], anchor, Vec2::new(0.0, 150.0));
        place(
            &mut animals,
            triceratops[1],
            anchor,
            Vec2::new(250.0, 250.0),
        );
        state.allosaurus = Some(allosaurus[0]);
        state.stegosaurs = stegosaurs;
        state.bystander = Some(triceratops[0]);
        state.dart_target = Some(triceratops[1]);
        state.target = Some(state.stegosaurs[0]);
        state.allosaurus_from = 200.0;
        state.bystander_from = 150.0;
        hunt.kind = HuntType::Survival;
        hunt.rifle = Rifle::SemiAuto;
        state.phase = 1;
        state.started = now;
        state.next_shot = now + 0.5;
        state.gunshots = 0;
        info!(
            "--shoot-test: 1 — semi-auto into a Stegosaurus at 40 m; an Allosaurus 200 m \
             west, a Triceratops 150 m north"
        );
        return;
    }

    let anchor = state.anchor;
    let elapsed = now - state.started;
    let from = hunter.translation;
    // How fast the target is moving across the ground, for leading it.
    let target_at = state
        .target
        .and_then(|it| animals.get(it).ok())
        .map(|(_, at, ..)| at.translation);
    let moving = target_at
        .zip(state.target_was)
        .map(|(now_at, was)| (now_at - was).with_y(0.0) / time.delta_secs().max(1e-3))
        .filter(|it| it.length() < 30.0)
        .unwrap_or(Vec3::ZERO);
    state.target_was = target_at;
    let aim = |animals: &ShootAnimals, entity: Option<Entity>, head: bool| {
        let (_, at, _, species, creature, _) = animals.get(entity?).ok()?;
        let creature = creature?;
        // The skull, or the body — which runs forward from the hips the root
        // sits at, so the root itself is the rump — at a point the hunter can
        // see: over the rump of an animal going away, not up its tail.
        let point = crate::weapons::clear_aim(
            from,
            if head { Region::Head } else { Region::Body },
            at.translation,
            creature.heading,
            creature.pitch,
            species,
            weapon_params.hit_allowance,
        );
        // Held over for the drop and led for the flight, as a hunter would:
        // since 2026-12-07 a round falls and takes time, and a dart at sixty
        // metres lands half a metre low and half a second late — time enough
        // for a running Triceratops to be four metres on.
        let gun = weapon_params.gun(hunt.weapon());
        let flight = point.distance(from) / gun.speed.max(1.0);
        let point = point + moving * flight;
        let point = point
            + Vec3::Y * crate::weapons::holdover(gun, weapon_params.gravity, point.distance(from));
        Some((point - from).normalize_or_zero())
    };

    // Fire at the target, on a cadence, while it lives — and only until the
    // two darts a large animal needs have *landed*, so the test sees the
    // capture rule and not the effect of emptying the gun into it. Landed,
    // not fired: since darts fly at 120 m/s, one aimed at a running animal can
    // fall behind it.
    let head = state.phase == 3;
    let cadence = match state.phase {
        3 => 999.0,
        4 => 0.26,
        _ => 0.4,
    };
    let darts_in = state
        .dart_target
        .and_then(|it| animals.get(it).ok())
        .and_then(|(_, _, behaviour, ..)| behaviour.map(|it| it.darts))
        .unwrap_or(0);
    if alive(&animals, state.target)
        && now >= state.next_shot
        && !(state.phase == 4 && darts_in >= 2)
        && let Some(dir) = aim(&animals, state.target, head)
    {
        fire.write(crate::weapons::Fire { from, dir });
        state.shots += 1;
        state.next_shot = now + cadence;
        state.last_shot = now;
    }

    let down = state.target.is_some() && !alive(&animals, state.target);
    let timed_out = elapsed > SHOOT_TEST_PHASE_SECONDS;
    // Since 2026-12-16 an animal answers a shot when its report reaches it,
    // at the speed of sound. So each phase waits for the last shot's report
    // to pass everything in earshot before it is judged and the next animal
    // is placed: the gunfire rule is judged on every shot heard, not on the
    // ones that had reached the Allosaurus by the time the target dropped,
    // and the next animal is placed calm on a quiet island rather than
    // overtaken by a report still on its way out.
    let reported =
        now - state.last_shot >= params.gunfire_radius / audio.speed_of_sound.max(1.0) + 0.1;
    if down && !reported && !timed_out {
        return;
    }
    if !down && !timed_out {
        if state.phase == 4
            && let Some((_, _, Some(behaviour), ..)) =
                state.dart_target.and_then(|it| animals.get(it).ok())
            && behaviour.darts >= 1
            && behaviour.errand.is_some_and(|it| it.act == Act::Flee)
        {
            state.fled_after_first_dart = true;
        }
        if state.phase < 5 {
            return;
        }
    }

    match state.phase {
        1 => {
            let steg = Species::stegosaurus();
            let expected = (steg.max_health() / crate::creatures::LETHAL_ROUND).ceil() as u32;
            let pulled = distance_of_errand(&animals, state.allosaurus, anchor);
            let pushed = distance_of_errand(&animals, state.bystander, anchor);
            let pull_ok = pulled.is_some_and(|to| {
                (to - (state.allosaurus_from - params.gunfire_pull * state.gunshots as f32)).abs()
                    < 20.0
            });
            let push_ok =
                pushed.is_some_and(|to| to > state.bystander_from + params.gunfire_push_min * 0.8);
            info!(
                "--shoot-test: 1 — {} — down: {down} after {} shots (wanted {expected}); the \
                 Allosaurus is now making for {} m from the hunter (from {:.0}); the \
                 Triceratops for {} m (from {:.0})",
                if down && state.gunshots == expected && pull_ok && push_ok {
                    "PASS"
                } else {
                    "FAIL"
                },
                state.gunshots,
                pulled.map_or("nowhere".into(), |it| format!("{it:.0}")),
                state.allosaurus_from,
                pushed.map_or("nowhere".into(), |it| format!("{it:.0}")),
                state.bystander_from,
            );
            if !(down && state.gunshots == expected) {
                state.failures.push("semi-auto kill".into());
            }
            if !pull_ok {
                state.failures.push("gunfire pull".into());
            }
            if !push_ok {
                state.failures.push("gunfire push".into());
            }
            state.first_body = state
                .target
                .and_then(|it| animals.get(it).ok())
                .map(|(_, at, ..)| at.translation.xz());

            hunt.rifle = Rifle::Double;
            let next = state.stegosaurs[1];
            let stand = Vec2::new(40.0, 15.0);
            place(&mut animals, next, anchor, stand);
            // Broadside and unaware until the first round lands, as the darted
            // Triceratops is below: seeing the hunter, it bolted in the half
            // second before the first shot and took it in the leg one time in
            // eight — a third shot for the right reason, as a minor wound, but
            // not the double rifle's two.
            if let Ok((_, _, Some(mut behaviour), _, Some(mut creature), _)) = animals.get_mut(next)
            {
                creature.heading = broadside(stand);
                behaviour.ignoring_hunter_for = SHOOT_TEST_PHASE_SECONDS;
            }
            state.target = Some(next);
            info!("--shoot-test: 2 — double rifle into a second Stegosaurus");
        }
        2 => {
            let pass = down && state.gunshots == 2;
            info!(
                "--shoot-test: 2 — {} — down: {down} after {} shots (wanted 2: three rounds a hit)",
                if pass { "PASS" } else { "FAIL" },
                state.gunshots,
            );
            if !pass {
                state.failures.push("double rifle".into());
            }
            hunt.rifle = Rifle::SemiAuto;
            let next = state.stegosaurs[2];
            let stand = Vec2::new(40.0, -15.0);
            place(&mut animals, next, anchor, stand);
            // Side-on to the hunter, so the skull is not behind the body. A
            // head shot through the torso *should* miss the head, and the
            // first run of this phase found exactly that.
            if let Ok((.., Some(mut creature), _)) = animals.get_mut(next) {
                creature.heading = broadside(stand);
            }
            state.target = Some(next);
            info!("--shoot-test: 3 — one semi-auto round through a third Stegosaurus's head");
        }
        3 => {
            let pass = down && state.gunshots == 1;
            info!(
                "--shoot-test: 3 — {} — down: {down} after {} shot (wanted 1)",
                if pass { "PASS" } else { "FAIL" },
                state.gunshots,
            );
            if !pass {
                state.failures.push("head shot".into());
            }
            hunt.kind = HuntType::Trophy;
            if let Some(trike) = state.dart_target {
                let stand = Vec2::new(25.0, -30.0);
                place(&mut animals, trike, anchor, stand);
                // Broadside, and unaware of the hunter. Unaware, because a
                // Triceratops that sees the hunter is already running at eight
                // metres a second, and since darts fly at 120 m/s that is a
                // marksmanship test, not a capture test. Broadside, because the
                // second dart lands a quarter of a second after the first, when
                // the animal has begun to bolt: this used to be a Triceratops
                // facing away, and on the hillside the hunter lands on its run
                // lifted its tail into the second dart's path about one time in
                // three — which, since a dart in the tail stopped counting
                // (2026-12-15), left the capture to a third dart at 75 m over
                // the brow of the hill. Side-on, the first steps of a bolt
                // carry the body across the dart's path, not out of it.
                if let Ok((_, _, Some(mut behaviour), _, Some(mut creature), _)) =
                    animals.get_mut(trike)
                {
                    creature.heading = broadside(stand);
                    behaviour.ignoring_hunter_for = SHOOT_TEST_PHASE_SECONDS;
                }
            }
            state.target = state.dart_target;
            state.target_was = None;
            info!("--shoot-test: 4 — tranquiliser into a Triceratops at 40 m");
        }
        4 => {
            let captured = state
                .target
                .and_then(|it| animals.get(it).ok())
                .and_then(|(.., body)| body.copied())
                .is_some_and(|body| body.captured);
            let pass = captured && state.fled_after_first_dart && state.gunshots == 0;
            info!(
                "--shoot-test: 4 — {} — ran after the first dart: {}, captured: {captured}, \
                 silent: {} ({} captures)",
                if pass { "PASS" } else { "FAIL" },
                state.fled_after_first_dart,
                state.gunshots == 0,
                armoury.captures,
            );
            if !pass {
                state.failures.push("tranquiliser".into());
            }
            // The Allosaurus, just downwind of the first body.
            if let (Some(body), Some(allosaurus)) = (state.first_body, state.allosaurus) {
                let offset = body - anchor.xz() + wind.flow() * 12.0;
                place(&mut animals, allosaurus, anchor, offset);
            }
            state.target = None;
            info!("--shoot-test: 5 — the Allosaurus 12 m downwind of the first body");
        }
        5 => {
            let smelled = state
                .allosaurus
                .and_then(|it| animals.get(it).ok())
                .and_then(|(_, _, behaviour, ..)| behaviour.and_then(|it| it.carcass))
                .zip(state.first_body)
                .is_some_and(|(carcass, body)| carcass.distance(body) < 2.0);
            if !smelled && elapsed < 3.0 {
                return;
            }
            info!(
                "--shoot-test: 5 — {} — the Allosaurus made the hunter's kill its carcass: {smelled}",
                if smelled { "PASS" } else { "FAIL" },
            );
            if !smelled {
                state.failures.push("body attracts a predator".into());
            }
            if state.failures.is_empty() {
                info!("--shoot-test: PASS — every weapon rule held.");
            } else {
                warn!("--shoot-test: FAIL — {}", state.failures.join(", "));
            }
            // Look at the bodies: a kill lying on its side is a visual
            // change, and this project verifies those by looking.
            if let Some(body) = state.first_body {
                let ground = field.height_at(body.x, body.y);
                let eye = Vec3::new(body.x - 18.0, ground + 6.0, body.y - 12.0);
                // Hovering, so gravity does not drag the camera down the
                // hillside during the second it waits — which the first try
                // did, and photographed the slope.
                hunter_state.noclip = true;
                hunter.translation = eye;
                hunter.look_at(Vec3::new(body.x, ground + 0.5, body.y), Vec3::Y);
                info!(
                    "--shoot-test: looking at the first body from {:.1}, {:.1}, {:.1}",
                    eye.x, eye.y, eye.z
                );
            }
            state.phase = 6;
            state.started = now;
            return;
        }
        6 => {
            if elapsed > 1.0 && state.next_shot < f32::MAX {
                for (_, at, _, species, _, body) in animals.iter() {
                    if body.is_some() {
                        let p = at.translation;
                        info!(
                            "--shoot-test: a {} body at {:.1}, {:.1}, {:.1} (ground {:.1})",
                            species.name,
                            p.x,
                            p.y,
                            p.z,
                            field.height_at(p.x, p.z),
                        );
                    }
                }
                std::fs::create_dir_all(SHOT_DIR).ok();
                commands
                    .spawn(Screenshot::primary_window())
                    .observe(save_to_disk(format!("{SHOT_DIR}/bodies.png")));
                state.next_shot = f32::MAX;
            }
            if elapsed > 1.0 + SHOT_WRITE_GRACE {
                exit.write(verdict(state.failures.is_empty()));
            }
            return;
        }
        _ => {}
    }
    state.phase += 1;
    state.started = now;
    // The head shot goes the moment the animal is placed, before it can turn.
    state.next_shot = now + if state.phase == 3 { 0.05 } else { 0.5 };
    state.shots = 0;
    state.gunshots = 0;
}

/// Run every ending in turn. See [`SessionTest`].
#[expect(
    clippy::too_many_arguments,
    reason = "the test drives the whole session: the hunt, the island, the \
              hunter, the animals, the pickup and the camera"
)]
fn session_test(
    mut commands: Commands,
    time: Res<Time>,
    field: Res<Heightfield>,
    terrain: Res<TerrainParams>,
    mut session: ResMut<crate::session::Session>,
    mut session_params: ResMut<crate::session::SessionParams>,
    mut hunt: ResMut<crate::weapons::Hunt>,
    vitals: Res<PlayerVitals>,
    mut assets: (ResMut<Assets<Mesh>>, ResMut<Assets<StandardMaterial>>),
    mut new_hunt: MessageWriter<crate::session::NewHunt>,
    mut exit: MessageWriter<AppExit>,
    mut state: ResMut<SessionTest>,
    mut animals: Query<(Entity, &Species, &mut Behaviour), With<Creature>>,
    obelisk: Query<&Transform, (With<crate::session::Obelisk>, Without<Player>)>,
    player: Single<(&mut Transform, &mut Player)>,
) {
    use crate::creatures::{Body, fell};
    use crate::session::{Ending, Extraction};
    use crate::weapons::HuntType;

    let now = time.elapsed_secs();
    if now < 2.0 {
        return;
    }
    let (mut hunter, mut hunter_state) = player.into_inner();
    let elapsed = now - state.started;
    // A fresh island is ready when its herd and its obelisk are both there.
    let ready = !animals.is_empty() && !obelisk.is_empty() && elapsed > 1.5;
    let fail = |state: &mut SessionTest, what: String| {
        warn!("--session-test: FAIL — {what}");
        state.failures.push(what);
    };

    match (state.phase, state.step) {
        // --- 1. Hunt and survive, cleared ---
        (0, 0) => {
            hunt.kind = HuntType::Survival;
            state.started = now;
            state.step = 1;
            info!("--session-test: 1 — hunt and survive; the last predator falls");
        }
        (0, 1) => {
            if !ready {
                return;
            }
            // Keep the predator off the hunter for the rest of it, and then
            // take it out.
            for (entity, species, mut behaviour) in &mut animals {
                behaviour.ignoring_hunter_for = 1e6;
                if species.temperament == Temperament::Dangerous {
                    fell(
                        &mut commands,
                        entity,
                        Body {
                            captured: false,
                            claimed: true,
                        },
                    );
                }
            }
            state.step = 2;
        }
        (0, 2) => {
            if session.ending.is_none() && elapsed < SESSION_TEST_TIMEOUT {
                return;
            }
            let pass = session.ending == Some(Ending::IslandCleared);
            info!(
                "--session-test: 1 — {} — ending {:?}",
                if pass { "PASS" } else { "FAIL" },
                session.ending
            );
            if !pass {
                fail(
                    &mut state,
                    "survival did not end on the last predator".into(),
                );
            }
            state.seed_before = terrain.seed;
            new_hunt.write(crate::session::NewHunt);
            state.phase = 1;
            state.step = 0;
            state.started = now;
        }

        // --- 2. The trophy quarry ---
        (1, 0) => {
            if !ready {
                return;
            }
            let fresh = terrain.seed != state.seed_before
                && session.ending.is_none()
                && vitals.health > 0.0;
            info!(
                "--session-test: new hunt — {} — island {} (was {}), session reset: {}",
                if fresh { "PASS" } else { "FAIL" },
                terrain.seed,
                state.seed_before,
                session.ending.is_none(),
            );
            if !fresh {
                fail(&mut state, "a new hunt did not start fresh".into());
            }
            for (.., mut behaviour) in &mut animals {
                behaviour.ignoring_hunter_for = 1e6;
            }
            hunt.kind = HuntType::Trophy;
            state.step = 1;
            info!("--session-test: 2 — a trophy hunt; one of the quarry killed, one captured");
        }
        (1, 1) => {
            let Some(name) = session.quarry.clone() else {
                if elapsed > SESSION_TEST_TIMEOUT {
                    fail(&mut state, "no quarry was named".into());
                    state.phase = 2;
                    state.step = 0;
                }
                return;
            };
            let of_it: Vec<Entity> = animals
                .iter()
                .filter(|(_, species, _)| species.name == name)
                .map(|(entity, ..)| entity)
                .collect();
            info!(
                "--session-test: 2 — the quarry is the {name}, {} on the island",
                of_it.len()
            );
            if let Some(&first) = of_it.first() {
                fell(
                    &mut commands,
                    first,
                    Body {
                        captured: false,
                        claimed: true,
                    },
                );
            }
            state.step = if of_it.len() >= 2 { 2 } else { 4 };
            state.started = now;
        }
        (1, 2) => {
            if elapsed < 0.5 {
                return;
            }
            let said = session
                .message
                .as_ref()
                .is_some_and(|(text, _)| text.contains("Main Quarry died"));
            info!(
                "--session-test: 2 — {} — reassignment announced: {said}",
                if said { "PASS" } else { "FAIL" }
            );
            if !said {
                fail(&mut state, "no 'Main Quarry died' message".into());
            }
            let name = session.quarry.clone().unwrap_or_default();
            if let Some((entity, ..)) = animals.iter().find(|(_, species, _)| species.name == name)
            {
                fell(
                    &mut commands,
                    entity,
                    Body {
                        captured: true,
                        claimed: true,
                    },
                );
            }
            state.step = 3;
            state.started = now;
        }
        (1, 3) => {
            if elapsed < 0.5 {
                return;
            }
            let prompted = session.prompt_for > 0.0;
            info!(
                "--session-test: 2 — {} — capture prompt offered: {prompted}",
                if prompted { "PASS" } else { "FAIL" }
            );
            if !prompted {
                fail(
                    &mut state,
                    "no finish prompt on capturing the quarry".into(),
                );
            }
            if session.trophies != 1 {
                fail(
                    &mut state,
                    format!("a named capture paid {} trophies, not 1", session.trophies),
                );
            }
            // Andrew, 2026-12-15: another species taken on a named hunt is a
            // cull — listed, never paid.
            let quarry = session.quarry.clone().unwrap_or_default();
            if let Some((entity, ..)) = animals
                .iter()
                .find(|(_, species, _)| species.name != quarry)
            {
                fell(
                    &mut commands,
                    entity,
                    Body {
                        captured: true,
                        claimed: true,
                    },
                );
            }
            session.message = None;
            state.step = 7;
            state.started = now;
            info!("--session-test: 2a — another species darted on the named hunt");
        }
        (1, 7) => {
            if elapsed < 0.5 {
                return;
            }
            let said = session
                .message
                .as_ref()
                .is_some_and(|(text, _)| text.contains("CULLED — a"));
            let pass = said && session.culled.len() == 1 && session.trophies == 1;
            info!(
                "--session-test: 2a — {} — culled: {:?}, trophies still {} (a cull pays nothing)",
                if pass { "PASS" } else { "FAIL" },
                session.culled,
                session.trophies,
            );
            if !pass {
                fail(&mut state, "a cull on a named hunt".into());
            }
            // Now the same island as an "any animal" hunt.
            hunt.any_animal = true;
            session.message = None;
            session.prompt_for = 0.0;
            state.step = 5;
            state.started = now;
            info!("--session-test: 2b — any animal; one killed, then anything captured");
        }
        (1, 5) => {
            if elapsed < 0.5 {
                return;
            }
            let mut standing = animals.iter().map(|(entity, ..)| entity);
            let (Some(killed), Some(darted)) = (standing.next(), standing.next()) else {
                fail(&mut state, "too few animals left for the open hunt".into());
                hunt.any_animal = false;
                state.phase = 2;
                state.step = 0;
                return;
            };
            fell(
                &mut commands,
                killed,
                Body {
                    captured: false,
                    claimed: true,
                },
            );
            fell(
                &mut commands,
                darted,
                Body {
                    captured: true,
                    claimed: true,
                },
            );
            state.step = 6;
            state.started = now;
        }
        (1, 6) => {
            if elapsed < 0.5 {
                return;
            }
            let said = |what: &str| {
                session
                    .message
                    .as_ref()
                    .is_some_and(|(text, _)| text.contains(what))
            };
            // Andrew, 2026-12-15: the any-animal hunt is a trophy hunt, so the
            // capture pays — the named quarry's one, and now this one.
            let pass = said("TROPHY — a")
                && !said("QUARRY")
                && !said("Main Quarry")
                && session.prompt_for > 0.0
                && session.quarry.is_none()
                && session.trophies == 2
                && session.paid.len() == 2;
            info!(
                "--session-test: 2b — {} — capture of anything offered the finish: {}, no \
                 quarry or reassignment: {}, trophies now {} (any animal pays: wanted 2)",
                if pass { "PASS" } else { "FAIL" },
                session.prompt_for > 0.0,
                session.quarry.is_none() && !said("Main Quarry"),
                session.trophies,
            );
            if !pass {
                fail(&mut state, "the any-animal rules did not hold".into());
            }
            // Andrew, 2026-12-15: a cull — remove every one of a species.
            hunt.any_animal = false;
            hunt.kind = HuntType::Cull;
            session.message = None;
            session.prompt_for = 0.0;
            state.step = 8;
            state.started = now;
            info!("--session-test: 2c — a cull; every one of the species taken off the island");
        }
        (1, 8) => {
            let Some(name) = session.quarry.clone() else {
                if elapsed > SESSION_TEST_TIMEOUT {
                    fail(&mut state, "the cull named no species".into());
                    hunt.kind = HuntType::Trophy;
                    state.phase = 2;
                    state.step = 0;
                }
                return;
            };
            // Every one of it down, however it went: the cull is that they
            // are gone.
            let of_it: Vec<Entity> = animals
                .iter()
                .filter(|(_, species, _)| species.name == name)
                .map(|(entity, ..)| entity)
                .collect();
            info!(
                "--session-test: 2c — culling the {name}, {} on the island",
                of_it.len()
            );
            for entity in of_it {
                fell(
                    &mut commands,
                    entity,
                    Body {
                        captured: false,
                        claimed: true,
                    },
                );
            }
            state.step = 9;
            state.started = now;
        }
        (1, 9) => {
            if elapsed < 0.5 {
                return;
            }
            let said = session
                .message
                .as_ref()
                .is_some_and(|(text, _)| text.contains("CULL COMPLETE"));
            let pass = said
                && session.cull_done
                && session.trophies == 3
                && session.prompt_for > 0.0
                && session.paid.last() == session.quarry.as_ref();
            info!(
                "--session-test: 2c — {} — the cull complete: {}, a trophy for it: trophies {} \
                 (wanted 3)",
                if pass { "PASS" } else { "FAIL" },
                session.cull_done,
                session.trophies,
            );
            if !pass {
                fail(&mut state, "the cull".into());
            }
            hunt.kind = HuntType::Trophy;
            state.phase = 2;
            state.step = 0;
            state.started = now;
        }
        (1, 4) => {
            // Only one of the quarry: killing it is the end of the quarry.
            if elapsed < 0.5 {
                return;
            }
            let said = session.survival_run;
            info!(
                "--session-test: 2 — {} — the last of the quarry gone; survival run: {said}",
                if said { "PASS" } else { "FAIL" }
            );
            if !said {
                fail(
                    &mut state,
                    "no 'survival mode now' after the last quarry".into(),
                );
            }
            state.phase = 2;
            state.step = 0;
            state.started = now;
        }

        // --- 3. The sea ---
        (2, 0) => {
            // The nearest point of open sea over the hunter's head.
            let at = hunter.translation.xz();
            let mut best: Option<Vec2> = None;
            for j in -60..=60 {
                for i in -60..=60 {
                    let p = at + Vec2::new(i as f32 * 25.0, j as f32 * 25.0);
                    if p.abs().max_element() > WORLD_SIZE * 0.45 {
                        continue;
                    }
                    if field.height_at(p.x, p.y) < -6.0
                        && !crate::session::in_a_lake(&field, p)
                        && best.is_none_or(|b| b.distance(at) > p.distance(at))
                    {
                        best = Some(p);
                    }
                }
            }
            let Some(sea) = best else {
                fail(&mut state, "no deep sea found".into());
                state.phase = 3;
                return;
            };
            session_params.marine_chance = 1.0;
            session.sea_armed = false;
            hunter_state.noclip = false;
            // On the beach first, which arms the roll, then out.
            hunter.translation = Vec3::new(sea.x, 0.3, sea.y);
            session.sea_armed = true;
            state.step = 1;
            state.started = now;
            info!(
                "--session-test: 3 — swimming at {:.0}, {:.0} with the chance at one",
                sea.x, sea.y
            );
        }
        (2, 1) => {
            if session.ending.is_none() && elapsed < 5.0 {
                return;
            }
            let taken = matches!(&session.ending, Some(Ending::Died(cause)) if cause.contains("deep water"));
            info!(
                "--session-test: 3 — {} — swimming: {}, ending {:?}",
                if taken { "PASS" } else { "FAIL" },
                hunter_state.swimming,
                session.ending,
            );
            if !taken {
                fail(&mut state, "the sea took nobody".into());
            }
            session_params.marine_chance = crate::session::SessionParams::default().marine_chance;
            new_hunt.write(crate::session::NewHunt);
            state.phase = 3;
            state.step = 0;
            state.started = now;
        }

        // --- 4. Extraction ---
        (3, 0) => {
            if !ready {
                return;
            }
            for (.., mut behaviour) in &mut animals {
                behaviour.ignoring_hunter_for = 1e6;
            }
            hunt.kind = HuntType::Survival;
            session_params.call_seconds = 3.0;
            let Ok(site) = obelisk.single().map(|it| it.translation) else {
                return;
            };
            let (meshes, materials) = &mut assets;
            crate::session::call(
                &mut commands,
                meshes,
                materials,
                &session_params,
                &mut session,
                site,
            );
            // Out of the beam, watching, so the ship has to wait.
            hunter_state.noclip = true;
            hunter.translation = site + Vec3::new(-40.0, 12.0, -30.0);
            hunter.look_at(site + Vec3::Y * 14.0, Vec3::Y);
            state.step = 1;
            state.started = now;
            info!("--session-test: 4 — the pickup called; watching from outside the beam");
        }
        (3, 1) => {
            if session.extraction != Extraction::Waiting {
                if elapsed > SESSION_TEST_TIMEOUT {
                    fail(&mut state, "the ship never arrived".into());
                    state.step = 3;
                }
                return;
            }
            if elapsed < 4.0 {
                return;
            }
            std::fs::create_dir_all(SHOT_DIR).ok();
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(format!("{SHOT_DIR}/pickup.png")));
            state.step = 2;
            state.started = now;
        }
        (3, 2) => {
            if elapsed < 1.0 {
                return;
            }
            // Still waiting — the beam does not come to you — then step in.
            let waited = session.extraction == Extraction::Waiting;
            if let Ok(site) = obelisk.single().map(|it| it.translation) {
                hunter_state.noclip = false;
                hunter.translation = site + Vec3::new(2.0, 2.0, 0.0);
            }
            if !waited {
                fail(&mut state, "the ship left without the hunter".into());
            }
            state.step = 3;
            state.started = now;
        }
        (3, 3) => {
            if session.ending.is_none() && elapsed < 10.0 {
                return;
            }
            let pass = session.ending == Some(Ending::Extracted);
            info!(
                "--session-test: 4 — {} — ending {:?}",
                if pass { "PASS" } else { "FAIL" },
                session.ending
            );
            if !pass {
                fail(&mut state, "not extracted".into());
            }
            state.step = 4;
            state.started = now;
        }
        (3, 4) => {
            if elapsed < 1.0 {
                return;
            }
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(format!("{SHOT_DIR}/summary.png")));
            state.step = 5;
            state.started = now;
        }
        (3, 5) => {
            if elapsed < SHOT_WRITE_GRACE {
                return;
            }
            if state.failures.is_empty() {
                info!("--session-test: PASS — every ending, and the quarry rules.");
            } else {
                warn!("--session-test: FAIL — {}", state.failures.join(", "));
            }
            exit.write(verdict(state.failures.is_empty()));
        }
        _ => {}
    }
}

/// Gather the herd, then report the predation loop as it runs.
fn predation_test(
    time: Res<Time>,
    field: Res<Heightfield>,
    mut state: ResMut<PredationTest>,
    mut exit: MessageWriter<AppExit>,
    mut animals: Query<(&mut Transform, &Behaviour, &Species), With<Creature>>,
    player: Single<&mut Transform, (With<Player>, Without<Creature>)>,
) {
    let now = time.elapsed_secs();
    if now < 1.0 {
        return;
    }

    if !state.gathered {
        state.gathered = true;
        state.started = now;

        // The hunter goes to the far corner. A predator would rather have a
        // human than a herbivore, and this test is about the herbivores.
        let mut hunter = player.into_inner();
        hunter.translation = Vec3::new(1300.0, 400.0, 1300.0);

        // Where the predators are, then the prey moved in among them.
        let dens: Vec<Vec3> = animals
            .iter()
            .filter(|(_, _, s)| s.temperament == Temperament::Dangerous)
            .map(|(at, ..)| at.translation)
            .collect();
        if dens.is_empty() {
            warn!("--predation-test: no predators — pass --creatures 4 or more");
            exit.write(AppExit::error());
            return;
        }

        let mut moved = 0usize;
        for (index, (mut at, _, species)) in animals.iter_mut().enumerate() {
            if species.temperament != Temperament::Benign {
                continue;
            }
            let hip = species.leg_length;
            let den = dens[index % dens.len()];
            let offset = Vec2::from_angle(index as f32 * 1.7) * 45.0;
            let spot = den.xz() + offset;
            at.translation = Vec3::new(spot.x, field.height_at(spot.x, spot.y) + hip, spot.y);
            moved += 1;
        }

        // Counted from here, not from `usize::MAX` — which is what the first
        // version did, and it reported 18446744073709551590 kills.
        state.alive = animals.iter().count();

        info!(
            "--predation-test: {} predators, {moved} prey moved to within 45 m of one. \
             Hunter sent to the far corner. Watching for {PREDATION_TEST_SECONDS:.0} s.",
            dens.len(),
        );
        return;
    }

    let alive = animals.iter().count();
    let prey = animals
        .iter()
        .filter(|(_, _, s)| s.temperament == Temperament::Benign)
        .count();
    let eating = animals.iter().filter(|(_, b, _)| b.unaware()).count();
    state.most_eating = state.most_eating.max(eating);
    let scattering = animals
        .iter()
        .filter(|(_, b, _)| matches!(b.scatter, Scatter::Running { .. }))
        .count();
    state.most_scattered = state.most_scattered.max(scattering);

    // A kill is an animal that is no longer there. Counted by watching the
    // population rather than by plumbing an event through, because the
    // population dropping is the thing that actually matters and it cannot be
    // faked.
    if alive < state.alive {
        state.kills += state.alive - alive;
    }
    state.alive = alive;

    // Every few seconds, what the herd is doing and how close anything has
    // got. Two failed runs were spent guessing at why no kill happened; this
    // is cheaper than a third.
    if now - state.started > state.reported + 10.0 {
        state.reported += 10.0;

        let mut closest = f32::MAX;
        for (hunter, _, predator) in animals.iter() {
            if predator.temperament != Temperament::Dangerous {
                continue;
            }
            for (target, _, quarry) in animals.iter() {
                if quarry.temperament == Temperament::Benign {
                    closest = closest.min(hunter.translation.distance(target.translation));
                }
            }
        }

        info!(
            "--predation-test: t+{:.0}s  {}  ·  closest predator to prey {:.1} m",
            now - state.started,
            Activity::tally(animals.iter().map(|(_, b, _)| b)).summary(),
            closest,
        );
    }

    if now - state.started > PREDATION_TEST_SECONDS {
        info!(
            "--predation-test: {alive} animals left, {prey} of them prey. \
             {} were eating at once at the peak.",
            state.most_eating,
        );
        if state.most_eating == 0 {
            warn!("--predation-test: FAIL — nothing ever stopped to eat.");
        } else if state.kills == 0 {
            warn!(
                "--predation-test: FAIL — nothing was taken in \
                 {PREDATION_TEST_SECONDS:.0} s with prey at 45 m."
            );
        } else {
            info!("--predation-test: {} taken. The loop works.", state.kills);
        }
        // An attack with prey forty-five metres off has to have sent some of
        // them running. Judged only when something was actually attacked.
        if state.kills > 0 && state.most_scattered == 0 {
            warn!("--predation-test: FAIL — animals were taken and nothing scattered from it.");
        } else {
            info!(
                "--predation-test: up to {} herbivores were scattering from an attack at once.",
                state.most_scattered,
            );
        }
        // Something ate, something was taken, and the taking scattered the
        // herd: the three FAIL lines above, as one verdict.
        exit.write(verdict(
            state.most_eating > 0 && state.kills > 0 && state.most_scattered > 0,
        ));
    }
}

/// Stand in front of a predator and report the attack as it unfolds.
#[expect(
    clippy::too_many_arguments,
    reason = "an attack is only checkable against everything that produced \
              it: the animal, what it is doing, what it can sense, the \
              hunter's health and the terrain they are both standing on"
)]
fn attack_test(
    time: Res<Time>,
    field: Res<Heightfield>,
    player_params: Res<PlayerParams>,
    vitals: Res<PlayerVitals>,
    mut state: ResMut<AttackTest>,
    mut exit: MessageWriter<AppExit>,
    creatures: Query<(&Transform, &Creature, &Behaviour, &Senses, &Species)>,
    player: Single<(&mut Player, &mut Transform), Without<Creature>>,
) {
    let now = time.elapsed_secs();
    if now < 1.0 {
        return;
    }

    // The first *carnivore*, not the first animal: the island now carries
    // fourteen Stegosaurus that would never charge anything, and standing in
    // front of one and reporting no bite would be a pass dressed as a failure.
    let Some((animal, creature, behaviour, senses, species)) = creatures
        .iter()
        .find(|(.., species)| species.temperament == Temperament::Dangerous)
    else {
        warn!("--attack-test: no carnivore on this island");
        exit.write(AppExit::error());
        return;
    };

    let (mut player_state, mut transform) = player.into_inner();

    player_state.noclip = false;
    player_state.vertical_velocity = 0.0;

    // Placed **once**, dead ahead of the animal and outside the range at which
    // it warns, then left alone.
    //
    // The first version re-placed the hunter every frame at a fixed distance
    // *ahead of the animal*, so the animal charged for twenty-five seconds and
    // never closed a metre — it was chasing a target pinned to its own nose.
    // The test reported "charging" and no bite, which looks exactly like a
    // broken strike rule and is not. Standing still is the whole point of this
    // check: it measures the animal, not an evasion.
    if !state.placed {
        state.placed = true;
        state.started = now;
        state.health = vitals.health;

        let ahead = species.strike_reach + 10.0;
        let stand = animal.translation.xz() + heading_vector(creature.heading) * ahead;
        transform.translation = Vec3::new(
            stand.x,
            field.height_at(stand.x, stand.y) + player_params.stand_eye_height,
            stand.y,
        );

        info!(
            "--attack-test: standing {ahead:.0} m in front of a {:.1} m {} whose bite \
             does {:.0}, against {:.0} health. Not moving.",
            species.total_length(),
            species.name,
            species.bite_damage(),
            player_params.max_health,
        );
    }

    if state.was != Some(behaviour.act) {
        state.was = Some(behaviour.act);
        info!(
            "--attack-test: {:>12}  at {:.1} m  (smell {} see {})",
            behaviour.act.name(),
            animal.translation.distance(transform.translation),
            senses.smells,
            senses.sees,
        );
    }

    if vitals.health < state.health {
        let bite = state.health - vitals.health;
        state.health = vitals.health;
        if vitals.health > 0.0 {
            info!(
                "--attack-test: BITTEN for {bite:.0}, {:.0} health left",
                vitals.health
            );
        } else {
            info!("--attack-test: KILLED. The sequence works.");
            exit.write(AppExit::Success);
            return;
        }
    }

    if now - state.started > ATTACK_TEST_SECONDS {
        warn!(
            "--attack-test: gave up after {ATTACK_TEST_SECONDS:.0} s — the animal was \
             {} and the hunter still had {:.0} health. It should have closed and bitten.",
            behaviour.act.name(),
            vitals.health,
        );
        exit.write(AppExit::error());
    }
}

/// Put the player in the crater after a second, then report their health every
/// frame it changes until they die and respawn.
fn lava_test(
    time: Res<Time>,
    field: Res<Heightfield>,
    vitals: Res<PlayerVitals>,
    mut state: ResMut<LavaTest>,
    mut exit: MessageWriter<AppExit>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    let now = time.elapsed_secs();

    if !state.placed {
        if now < 1.0 {
            return;
        }
        state.placed = true;

        let Some(site) = field.volcano().copied() else {
            warn!("--lava-test: this island has no volcano — reroll the seed");
            exit.write(AppExit::error());
            return;
        };

        let (mut player, mut transform) = player.into_inner();
        player.noclip = false;
        player.vertical_velocity = 0.0;
        transform.translation = Vec3::new(
            site.center.x,
            field.height_at(site.center.x, site.center.y) + player.eye_height,
            site.center.y,
        );
        info!(
            "--lava-test: standing in the crater at {:.0}, {:.0}",
            site.center.x, site.center.y
        );
        return;
    }

    if vitals.burning_for > 0.0 && vitals.health > 0.0 {
        info!(
            "--lava-test: burning for {:.2} s, health {:.0}",
            vitals.burning_for, vitals.health
        );
        return;
    }

    // Dead of it: death ends the hunt now, rather than respawning, so what
    // is under test is that the lava killed and said so.
    if now > 2.0 {
        let killed = vitals.health <= 0.0
            && vitals
                .killed_by
                .as_deref()
                .is_some_and(|cause| cause.contains("lava"));
        info!(
            "--lava-test: {} — health {:.0}, {}",
            if killed { "PASS" } else { "FAIL" },
            vitals.health,
            vitals.killed_by.as_deref().unwrap_or("never took damage"),
        );
        exit.write(verdict(killed));
    }
}

/// Move the player to a vantage overlooking the volcano.
///
/// Runs in `Update` rather than `PostStartup` so it is guaranteed to happen
/// after the player has spawned.
/// Stand on the shore of the lake and look across it.
///
/// On the ground rather than airborne, unlike the volcano's vantage: a lake is
/// a thing you walk up to, and the shoreline is the part that has to look
/// right.
fn frame_lake(
    mut state: ResMut<FrameLake>,
    field: Res<Heightfield>,
    params: Res<PlayerParams>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    if state.done {
        return;
    }
    state.done = true;

    // No lake on the badlands: their first oasis's pond instead, whose water
    // is about the middle half of its basin.
    let pond = field
        .oases()
        .first()
        .map(|it| crate::world::heightfield::LakeSite {
            center: it.center,
            radius: it.pond * 0.5,
            surface: crate::world::heightfield::SEA_LEVEL,
        });
    let Some(site) = field.lake().copied().or(pond) else {
        warn!("--view-lake: this island has no lake, showing it from above instead");
        aerial_vantage(&field, params.stand_eye_height, player);
        return;
    };

    // Try every bearing and keep the flattest shore. A fixed bearing put the
    // camera at the foot of a hillside that filled half the frame, which says
    // nothing about the lake.
    let mut best: Option<(f32, Vec2)> = None;
    for s in 0..32 {
        let bearing = Vec2::from_angle(s as f32 / 32.0 * std::f32::consts::TAU);
        // Walk out from the centre until the ground is dry: the beach.
        let mut shore = None;
        for step in 0..40 {
            let candidate = site.center + bearing * (site.radius * (0.70 + step as f32 * 0.02));
            if field.height_at(candidate.x, candidate.y) > site.surface + 2.0 {
                shore = Some(candidate);
                break;
            }
        }
        let Some(shore) = shore else { continue };

        // Lowest shore wins: that is the one with the open approach, and it
        // keeps the camera near the waterline so the lake fills the frame
        // instead of being a puddle seen from above.
        let height = field.height_at(shore.x, shore.y);
        if best.is_none_or(|(h, _)| height < h) {
            best = Some((height, shore));
        }
    }

    let spot = best.map_or(
        site.center + Vec2::from_angle(2.1) * site.radius,
        |(_, s)| s,
    );

    let eye = Vec3::new(spot.x, field.height_at(spot.x, spot.y) + 8.0, spot.y);
    let target = Vec3::new(site.center.x, site.surface, site.center.y);

    place_camera(player, params.stand_eye_height, eye, target);
    info!(
        "--view-lake: lake {:.0} m across at {:.0}, {:.0}; watching from the shore at {:.0}, {:.0}",
        site.radius * 2.0,
        site.center.x,
        site.center.y,
        spot.x,
        spot.y
    );
}

/// Stand off a creature at a few body-lengths and look at it, lit from behind
/// the camera.
///
/// Three things had to be got right before this view said anything useful. It
/// picks the animal standing on the flattest ground, because a creature on a
/// slope is half-buried in it. It stands on the sun's side, because the first
/// attempt put the camera between the sun and the subject and produced a
/// featureless black silhouette. And it looks slightly down from above head
/// height, because from below the body hides the legs.
///
/// It also **keeps following** its subject rather than latching a position on
/// the frame the herd first exists — see [`FrameCreature::subject`].
fn frame_creature(
    mut state: ResMut<FrameCreature>,
    field: Res<Heightfield>,
    params: Res<PlayerParams>,
    sky: Res<SkyParams>,
    mut creatures: Query<(Entity, &mut Transform, &Species, &mut Creature)>,
    player: Single<(&mut Player, &mut Transform), Without<Creature>>,
) {
    // Fifteen metres for a dinosaur, closer for anything small: a wolf or a
    // Yeti at fifteen is a few dozen pixels and says nothing.
    let stand_off = |species: &Species| (species.total_length() * 1.6).clamp(7.0, 15.0);

    let matches = |species: &Species| {
        state.wanted.is_empty() || species.name.to_lowercase().contains(&state.wanted)
    };

    // Pick a subject if there is not already a live one. Flattest surroundings
    // wins, sampled at exactly the distance the camera will stand off — the
    // first version sampled 14 m and stood at 15, one metre outside everything
    // it had checked.
    if !state.subject.is_some_and(|it| creatures.contains(it)) {
        let mut best: Option<(f32, Entity)> = None;
        for (entity, at, species, _) in &creatures {
            if !matches(species) {
                continue;
            }
            let here = at.translation.xz();
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            for s in 0..12 {
                let probe = here
                    + Vec2::from_angle(s as f32 / 12.0 * std::f32::consts::TAU)
                        * stand_off(species);
                let h = field.height_at(probe.x, probe.y);
                low = low.min(h);
                high = high.max(h);
            }
            let spread = high - low;
            if best.is_none_or(|(b, _)| spread < b) {
                best = Some((spread, entity));
            }
        }
        // Nothing spawned yet, or nothing matching. Try again next frame.
        let Some((spread, entity)) = best else {
            return;
        };
        state.subject = Some(entity);
        let chosen = creatures.get(entity).ok().map(|(_, _, s, _)| s);
        info!(
            "--view-creature: watching a {}, ground spread {spread:.1} m over {:.0} m",
            chosen.map_or("creature", |s| s.name.as_str()),
            chosen.map_or(15.0, stand_off),
        );
    }

    let Ok((_, mut at, species, mut creature)) =
        creatures.get_mut(state.subject.expect("just chosen"))
    else {
        return;
    };
    // `--rear`: held stood up, as it stands to warn, for a picture of the
    // upright plan at full height. Behaviour eases it back down a little
    // each frame and this puts it straight back.
    if has_flag("--rear") {
        creature.pitch = species.upright + species.rear;
        at.rotation = crate::creatures::body_rotation(creature.heading, creature.pitch);
    }
    let subject = at.translation;

    // Stand side-on, because a creature seen end-on is a vertical stack of
    // foreshortened parts that says nothing about whether its body is level or
    // its legs are under it.
    let facing = at.rotation.to_euler(EulerRot::YXZ).0;
    let across = Vec2::new(facing.cos(), -facing.sin());
    // Sunlit side first: the first version of this put the camera between the
    // sun and the subject and produced a featureless black silhouette.
    let bearing = sky.sun_bearing.to_radians();
    let toward_sun = Vec2::new(bearing.sin(), bearing.cos());
    let sides = if across.dot(toward_sun) >= 0.0 {
        [across, -across]
    } else {
        [-across, across]
    };
    // `--from-front`: three-quarters on from ahead of the head, for what a
    // side-on portrait hides behind the skull — a trunk, a pair of tusks, a
    // frill seen face-on.
    let sides = if has_flag("--from-front") {
        let ahead = crate::world::wind::heading_vector(facing);
        sides.map(|side| (side * 0.4 + ahead).normalize())
    } else {
        sides
    };

    // Just above the near foot: the feet rather than the body, because that is
    // the part the ground takes away, and a legless animal reads as a bug in
    // the mesh when it is a bug in the camera.
    let feet = subject - Vec3::Y * species.leg_length * 0.9;
    let mut vantage = None;
    'search: for side in sides {
        let stand = subject.xz() + side * stand_off(species);
        let ground = field.height_at(stand.x, stand.y);
        // Eye level first, then from above the animal's own back. The second
        // is what rescues a subject standing on higher ground, which on these
        // islands is most of them.
        for height in [ground + 3.4, subject.y.max(ground) + 6.0] {
            let eye = Vec3::new(stand.x, height, stand.y);
            if crate::perception::line_of_sight_clear(&field, eye, feet, 1.0) {
                vantage = Some(eye);
                break 'search;
            }
        }
    }

    // Nothing clear on either side: look down from above rather than produce
    // no picture at all.
    let eye = vantage.unwrap_or_else(|| {
        let stand = subject.xz() + sides[0] * stand_off(species);
        Vec3::new(stand.x, subject.y + 10.0, stand.y)
    });

    place_camera(player, params.stand_eye_height, eye, subject);
}

/// `--demo`, with `--view-creature`: fire the hunt's weapon at the framed
/// animal every couple of seconds — as often as a bow or a crossbow is
/// ready again, if that is longer — aimed at its middle with the holdover
/// its range needs, so a reviewer sees the gun kick, the round land and the
/// animal react without touching the mouse. Every weapon: `--rifle lever`,
/// `--rifle crossbow`, `--hunt trophy`. A review aid, not a test: it checks
/// nothing and does not exit. `--gun-shots` is the photographed version.
#[expect(
    clippy::too_many_arguments,
    reason = "a demo shot reads the clock, the framed subject, the gun and \
              the hunter, and pulls the trigger"
)]
fn demo_fire(
    time: Res<Time>,
    state: Res<FrameCreature>,
    hunt: Res<crate::weapons::Hunt>,
    params: Res<crate::weapons::WeaponParams>,
    creatures: Query<(&Transform, &Species), With<Creature>>,
    player: Single<&Transform, (With<Player>, Without<Creature>)>,
    mut fire: MessageWriter<crate::weapons::Fire>,
    mut next_at: Local<f32>,
) {
    let now = time.elapsed_secs();
    if *next_at == 0.0 {
        // Let the island and the herd settle, and the framing find its feet.
        *next_at = now + 3.0;
    }
    let Some((at, species)) = state.subject.and_then(|it| creatures.get(it).ok()) else {
        return;
    };
    if now < *next_at {
        return;
    }
    let weapon = hunt.weapon();
    let gun = params.gun(weapon);
    // A magazine of one — the bow, the crossbow — is ready when it is
    // reloaded; the bow's 0.3 s is quicker than anyone can watch, so a
    // second.
    *next_at = now
        + if gun.magazine == 1 {
            gun.reload_seconds.max(1.0) + 0.05
        } else {
            2.0
        };
    let from = player.translation;
    // The middle of the body, not the hips the root sits at.
    let middle = at.translation + at.rotation * Vec3::Z * species.body_length * 0.4;
    let distance = from.distance(middle);
    let aim = middle + Vec3::Y * crate::weapons::holdover(gun, params.gravity, distance);
    fire.write(crate::weapons::Fire {
        from,
        dir: (aim - from).normalize_or(Vec3::NEG_Z),
    });
}

fn frame_volcano(
    mut state: ResMut<FrameVolcano>,
    field: Res<Heightfield>,
    params: Res<PlayerParams>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    if state.done {
        return;
    }
    state.done = true;

    let Some(site) = field.volcano().copied() else {
        warn!("--view-volcano: this island has no volcano, showing it from above instead");
        aerial_vantage(&field, params.stand_eye_height, player);
        return;
    };

    // An airborne vantage, because standing on the ground means whatever ridge
    // happens to be in the way fills the frame. Needs noclip or gravity drags
    // the camera out of shot before the capture fires.
    let spot = site.center + Vec2::from_angle(0.9) * site.radius * 2.4;
    let eye = Vec3::new(spot.x, site.rim_height + 95.0, spot.y);
    let target = Vec3::new(site.center.x, site.crater_floor, site.center.y);

    place_camera(player, params.stand_eye_height, eye, target);
    info!("--view-volcano: watching from {:.0}, {:.0}", spot.x, spot.y);
}

/// Look at the whole island from one corner — the vantage for judging terrain
/// shape, coastline and forest cover, and the fallback when there is no
/// volcano to frame.
///
/// Pushes the fog back, because at this range the haze hides exactly what the
/// view exists to show. This is a diagnostic vantage, not a representative
/// one: do not judge the game's look from it.
fn frame_island(
    mut state: ResMut<FrameIsland>,
    mut sky: ResMut<SkyParams>,
    field: Res<Heightfield>,
    params: Res<PlayerParams>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    if state.done {
        return;
    }
    state.done = true;

    sky.fog_start = WORLD_SIZE * 1.5;
    sky.fog_end = WORLD_SIZE * 3.0;

    aerial_vantage(&field, params.stand_eye_height, player);
}

fn aerial_vantage(
    field: &Heightfield,
    eye_height: f32,
    player: Single<(&mut Player, &mut Transform)>,
) {
    let centre = Vec2::ZERO;
    let back = Vec2::from_angle(0.8) * WORLD_SIZE * 0.52;
    let eye = Vec3::new(back.x, 900.0, back.y);
    let target = Vec3::new(centre.x, field.height_at(centre.x, centre.y), centre.y);

    place_camera(player, eye_height, eye, target);
    info!("aerial vantage from {:.0}, {:.0}", back.x, back.y);
}

/// Point the camera at something, in flight mode so gravity cannot drag it out
/// of frame before a capture fires.
/// Generic over the query filter so a caller that also reads other
/// Transforms - --view-creature has to look at a creature while moving the
/// player - can pass a Without<..> filter to keep the two queries disjoint.
fn place_camera<F: bevy::ecs::query::QueryFilter + 'static>(
    player: Single<(&mut Player, &mut Transform), F>,
    eye_height: f32,
    eye: Vec3,
    target: Vec3,
) {
    let direction = (target - eye).normalize();
    let (mut player, mut transform) = player.into_inner();

    player.noclip = true;
    let horizontal = Vec2::new(direction.x, direction.z).normalize_or(Vec2::NEG_Y);
    player.yaw = (-horizontal.x).atan2(-horizontal.y);
    player.pitch = direction.y.asin();
    player.eye_height = eye_height;

    transform.translation = eye;
    transform.rotation = Quat::from_rotation_y(player.yaw) * Quat::from_rotation_x(player.pitch);
}

fn manual_screenshot(mut commands: Commands, keys: Res<ButtonInput<KeyCode>>) {
    if !keys.just_pressed(KeyCode::F12) {
        return;
    }

    capture_timestamped(&mut commands);
}

/// Save a screenshot under a timestamped name. Shared by `F12` and the dev
/// panel's button.
pub fn capture_timestamped(commands: &mut Commands) {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    capture(commands, &format!("{SHOT_DIR}/shot-{stamp}.png"));
}

fn auto_screenshot(
    mut commands: Commands,
    time: Res<Time>,
    mut state: ResMut<AutoShot>,
    mut exit: MessageWriter<AppExit>,
) {
    let now = time.elapsed_secs();

    match state.requested_at {
        None if now >= AUTO_SHOT_DELAY => {
            state.requested_at = Some(now);
            capture(&mut commands, &format!("{SHOT_DIR}/auto.png"));
        }
        // Quit once the file has had time to reach disk, so `--shot` is usable
        // from a script.
        Some(at) if now >= at + SHOT_WRITE_GRACE => {
            info!("--shot: capture complete, exiting");
            exit.write(AppExit::Success);
        }
        _ => {}
    }
}

/// Regenerate the island a few times from fresh seeds, screenshotting each one,
/// then exit. Exercises the whole rebuild path end to end.
fn regen_test(
    mut commands: Commands,
    time: Res<Time>,
    mut state: ResMut<RegenTest>,
    mut terrain: ResMut<TerrainParams>,
    mut rebuild: ResMut<WorldRebuild>,
    mut exit: MessageWriter<AppExit>,
) {
    let now = time.elapsed_secs();
    if now < state.next_at {
        return;
    }

    // A frame after asking for the rebuild, capture what it produced.
    if state.shot_pending {
        state.shot_pending = false;
        state.next_at = now + 1.5;
        capture(
            &mut commands,
            &format!("{SHOT_DIR}/regen-{}.png", 3 - state.remaining),
        );
        return;
    }

    if state.remaining == 0 {
        info!("--regen-test: done, exiting");
        exit.write(AppExit::Success);
        return;
    }

    state.remaining -= 1;
    state.shot_pending = true;
    state.next_at = now + 0.75;

    terrain.seed = terrain
        .seed
        .wrapping_mul(1_664_525)
        .wrapping_add(1_013_904_223);
    rebuild.requested = true;
    info!("--regen-test: rebuilding with seed {}", terrain.seed);
}

fn capture(commands: &mut Commands, path: &str) {
    if let Err(err) = std::fs::create_dir_all(SHOT_DIR) {
        error!("could not create {SHOT_DIR}: {err}");
        return;
    }

    info!("saving screenshot to {path}");
    commands
        .spawn(Screenshot::primary_window())
        // The owned `String` is not redundant, whatever clippy says: the
        // observer `save_to_disk` returns is an `impl FnMut`, which under
        // edition 2024 captures the lifetime of its argument, so passing `&str`
        // fails with "borrowed data escapes outside of function". Verified by
        // trying it.
        .observe(save_to_disk(
            #[allow(clippy::unnecessary_to_owned)]
            path.to_string(),
        ));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A phase of frames all the same length.
    fn steady(fps: f32, seconds: f32) -> Vec<f32> {
        vec![1.0 / fps; (fps * seconds) as usize]
    }

    /// Andrew's acceptance rule, 2026-12-03, as a test: "if there are certain
    /// times where it drops to averages of say 28, 27, 24.5 but then jumps back
    /// up to 30, 40, 60 that would be acceptable for this remake."
    ///
    /// This is the whole reason the verdict is not a missed-frame count. The
    /// previous rule failed a run that averaged 35.7 fps because 11% of frames
    /// were late, which is not the thing worth protecting against.
    #[test]
    fn a_dip_that_recovers_passes_and_a_stall_does_not() {
        // Four seconds at 60, a dip averaging 24.5, four more at 60. The dip is
        // comfortably longer than a second on purpose: a dip of *exactly* one
        // second has no full second inside it that is not partly made of the
        // fast frames either side, and the window honestly measures 25.7 — the
        // first version of this test asserted otherwise and was wrong about
        // what it had built, not about the code.
        let mut dips = steady(60.0, 4.0);
        dips.extend(steady(24.5, 1.5));
        dips.extend(steady(60.0, 4.0));

        let stats = Stats::from(dips);
        assert!(
            (stats.worst_second_fps - 24.5).abs() < 0.6,
            "the worst second should be the 24.5 fps stretch, measured {:.1}",
            stats.worst_second_fps,
        );
        assert!(
            stats.holds_frame_rate(),
            "a second at 24.5 fps that recovers should pass: {:.1} avg, {:.1} worst second",
            stats.average_fps,
            stats.worst_second_fps,
        );

        // The same run, but the dip settles at 20 and stays there.
        let mut stalls = steady(60.0, 4.0);
        stalls.extend(steady(20.0, 3.0));
        stalls.extend(steady(60.0, 4.0));

        let stats = Stats::from(stalls);
        assert!(
            !stats.holds_frame_rate(),
            "three seconds at 20 fps should fail even at {:.1} fps average",
            stats.average_fps,
        );
    }

    /// One very late frame is a hitch, not a stall, and must not fail a run.
    /// A single 100 ms frame is the kind of thing a shader compile or an
    /// allocation spike produces, and it barely moves a one-second window —
    /// which is exactly why the window is the measure.
    #[test]
    fn a_single_late_frame_is_a_hitch_and_not_a_stall() {
        let mut frames = steady(60.0, 2.0);
        frames.insert(60, 0.100);
        frames.extend(steady(60.0, 2.0));

        let stats = Stats::from(frames);
        assert!(
            stats.worst_frame_ms > 99.0,
            "the 100 ms frame should show up as the worst frame, got {:.1} ms",
            stats.worst_frame_ms,
        );
        assert!(
            stats.worst_second_fps > SUSTAINED_FLOOR_FPS,
            "one late frame dragged the worst second to {:.1} fps",
            stats.worst_second_fps,
        );
        assert!(stats.holds_frame_rate());
    }

    /// A steady sub-target run fails on the average even though it has no
    /// late frames at all — the slideshow case, which a missed-frame rule
    /// alone used to pass at 29.5 fps with 0.0% missed.
    #[test]
    fn a_steady_slideshow_fails_on_the_average() {
        let stats = Stats::from(steady(26.0, 6.0));

        assert!(
            stats.over_budget < 0.01,
            "26 fps frames are not individually late, got {:.1}% late",
            stats.over_budget * 100.0,
        );
        assert!(
            !stats.holds_frame_rate(),
            "a flat 26 fps should miss the {FLOOR_SPEC_FPS} fps average",
        );
    }

    /// The window is measured in time, not in frames, so it covers one second
    /// of wall clock whatever the frame rate is doing.
    #[test]
    fn the_window_is_a_second_of_time_not_a_count_of_frames() {
        // Uniform runs: the worst second is simply the frame rate.
        for fps in [15.0, 30.0, 60.0, 144.0] {
            let measured = worst_second_fps(&steady(fps, 4.0));
            assert!(
                (measured - fps).abs() < fps * 0.05,
                "{fps} fps steady measured as {measured:.1}",
            );
        }

        // A phase too short to hold a window reports its own average rather
        // than a sentinel.
        let short = worst_second_fps(&steady(60.0, 0.25));
        assert!((short - 60.0).abs() < 3.0, "short phase gave {short:.1}");
        assert_eq!(worst_second_fps(&[]), 0.0);
    }
}
