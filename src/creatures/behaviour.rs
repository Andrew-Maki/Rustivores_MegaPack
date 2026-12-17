//! What an animal does about what it knows.
//!
//! [`perception`](crate::perception) fills in a `Senses` per creature and
//! stops. This decides what to do with it: a state per animal, chosen by
//! scoring the options against the current perception, and a
//! [`Goal`](super::steering::Goal) handed to steering to carry out.
//!
//! **Utility scoring rather than a state machine with transitions.** DESIGN.md
//! asks for "utility-scored behaviour selection over perception state", and
//! the reason is worth restating: a transition table needs an edge for every
//! pair of states and silently has holes, where scoring every option against
//! the current situation cannot have a hole — the worst case is that the wrong
//! option wins, which is a number to tune rather than a case to find. It also
//! means a new behaviour is a new candidate, not a rewiring.
//!
//! The rules implemented here are Andrew's, recorded in DESIGN.md:
//!
//! * **Predators stalk towards scent** and investigate sounds.
//! * **Predators are solitary and territorial** — each holds a patch rather
//!   than roaming the island, so dangerous ground can be learned.
//! * **Prey drifts away from scent** and **flees on sight**, by a distance
//!   rolled per animal rather than per species.
//! * **Prey scatters when a carnivore comes within 100 m** — on proximity, not
//!   on being attacked.
//! * **On an actual attack the herd scatters up to 500 m**, then **regroups
//!   slowly once the danger has gone** — see [`Scatter`] and [`Attack`].

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::steering::{Goal, SteeringParams, turn_towards};
use super::{Creature, Species};
use crate::perception::{HunterSignals, Senses};
use crate::player::{PlayerParams, PlayerVitals};
use crate::util::{hash3, unit};
use crate::world::heightfield::{Heightfield, SEA_LEVEL};
use crate::world::volcano::LavaHazard;

/// Whether a species hunts or is hunted.
///
/// One axis rather than a per-species behaviour script, because every rule
/// Andrew gave splits exactly this way: predators close in and prey leaves.
/// Individual variation lives in the numbers and in the per-animal rolls, not
/// in a different set of states.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Temperament {
    /// Closes on what it detects. Solitary and territorial.
    #[default]
    Dangerous,
    /// Leaves. May be in a herd.
    Benign,
}

impl Temperament {
    pub fn name(self) -> &'static str {
        match self {
            Temperament::Dangerous => "dangerous",
            Temperament::Benign => "benign",
        }
    }
}

/// What an animal is doing, and why.
///
/// Named states rather than a bag of weights, because the dev panel has to say
/// *why* an animal is walking where it is walking. "Utility scored 0.62" is
/// not a thing anyone can debug; "Stalking" is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Act {
    /// Nothing known. Drifting about its patch.
    #[default]
    Idle,
    /// Heard something it cannot place. Moves towards it, warily.
    Investigate,
    /// Knows where the hunter is and is closing.
    Stalk,
    /// Running from something, flat out.
    Flee,
    /// Moving off without panic — the scent-drift that costs the player a shot
    /// rather than the animal.
    Withdraw,
    /// Too far from home. Going back.
    Return,
    /// Head down, eating. Stationary, and **not watching.**
    ///
    /// Andrew, 2026-12-03: "herbivores do stop and eat on a regular basis",
    /// and separately that a carnivore kills prey "if it was unaware of the
    /// carnivore". Those two rules meet here: grazing is what makes an animal
    /// unaware, so this state is both why the island looks inhabited and the
    /// only reason an ambush can ever succeed. It is also what makes an animal
    /// stalkable — a feeding animal is a stationary one with its sight cone
    /// pointed at the ground.
    Graze,
    /// Head down at a carcass.
    ///
    /// A predator returns to a kill repeatedly until it is finished, which is
    /// what makes a carcass *a place the player can learn*: find a kill and
    /// you know where the dangerous animal will be, for a long time, without
    /// anyone having authored it.
    Feed,
    /// Rearing up and calling, about to commit. The warning.
    ///
    /// DESIGN.md's roster says *Ceratosaurus* "attacks without warning", which
    /// only means anything if the others do — so this is that warning, and
    /// Ceratosaurus will be the species that skips it. It is also what makes a
    /// fatal bite fair rather than merely hard: with no lethal weapon and no
    /// footrace to win, the player needs a window, and this is it.
    Threaten,
    /// Committed, closing at charge speed. Faster than a sprinting player.
    Charge,
    /// Walking back to its patch after an attack scattered it — at a walk,
    /// and stopping to graze on the way, which is what makes it *slow*.
    ///
    /// Its own state rather than [`Act::Return`] for two reasons: it is slower
    /// (Return is a purposeful 1.5× walk; a herd drifting back together is
    /// not), and the dev panel has to tell "out of position" from "recovering
    /// from an attack", because only the second says something happened.
    Regroup,
    /// At the foot of the tree the hunter has climbed. Standing — and, if it
    /// is big enough, shaking the trunk until they fall
    /// ([`shake_the_tree`]). One that is not gives up after
    /// [`BehaviourParams::give_up_seconds`] and loses interest.
    Besiege,
    /// Following a blood trail, nose down. Andrew, 2026-12-07: a predator
    /// that has not fed in half an hour may pick up a wounded animal's trail
    /// and follow it — to the animal, or to wherever it fell.
    Trail,
}

impl Act {
    pub fn name(self) -> &'static str {
        match self {
            Act::Idle => "idle",
            Act::Investigate => "investigating",
            Act::Stalk => "stalking",
            Act::Flee => "fleeing",
            Act::Withdraw => "withdrawing",
            Act::Return => "returning",
            Act::Graze => "grazing",
            Act::Feed => "feeding",
            Act::Threaten => "threatening",
            Act::Charge => "charging",
            Act::Regroup => "regrouping",
            Act::Besiege => "at the tree",
            Act::Trail => "on a blood trail",
        }
    }

    /// How fast the animal moves in this state, in m/s.
    ///
    /// Returns a speed rather than a multiplier on `walk_speed`, which the
    /// earlier version did. A charge has to beat the player's 8 m/s sprint —
    /// Andrew, 2026-12-03, choosing "no, terrain is the answer" — and
    /// expressing that as a multiple of a 1.3 m/s wandering pace would have
    /// meant a factor of seven, which is a number nobody can reason about and
    /// which silently changes meaning every time the wander speed is tuned.
    pub fn speed(self, species: &Species) -> f32 {
        match self {
            // Head down and stationary. The stillness is the whole mechanic:
            // it is what makes one animal ambushable and the other
            // approachable.
            Act::Graze | Act::Feed => 0.0,
            // Standing its ground. The whole point of the warning is that it
            // is not closing while it gives it.
            Act::Threaten => 0.0,
            // Planted at the trunk. A charge that kept going would orbit the
            // tree — the same turn-circle trap two fighting Tyrannosaurus fell
            // into — and nothing shakes a tree while running past it.
            Act::Besiege => 0.0,
            Act::Idle | Act::Regroup => species.walk_speed,
            Act::Withdraw => species.walk_speed * 1.2,
            Act::Investigate => species.walk_speed * 1.3,
            Act::Return => species.walk_speed * 1.5,
            // Purposeful, not a chase: it is following its nose, not its quarry.
            Act::Trail => species.walk_speed * 1.6,
            Act::Stalk => species.walk_speed * 1.8,
            Act::Flee => species.charge_speed * 0.85,
            Act::Charge => species.charge_speed,
        }
    }
}

/// Something was just attacked, here.
///
/// A pounce on an unaware animal, a kill, a bite traded between two
/// carnivores, or a bite on the hunter. All four are violent, loud and close,
/// and to a grazing herbivore they are the same piece of news: something is
/// being eaten nearby. That is the trigger for the 500 m scatter, and the
/// reason it is a message rather than a call: the systems that know an attack
/// happened ([`hunt_the_herd`], [`strike_the_hunter`]) are not the ones that
/// should be reaching into every herbivore on the island, and a dev self-test
/// can raise one without staging a predator.
///
/// **Not gunfire.** DESIGN.md gives a gunshot its own, smaller rule — benign
/// animals within 300 m move 50–75 m away, one step per shot — and keeping
/// them apart is the point: a shot is a noise, an attack is a death.
#[derive(Message, Clone, Copy, Debug)]
pub struct Attack {
    pub at: Vec2,
}

/// Where a herbivore is in the scatter-and-regroup cycle after an attack.
///
/// Andrew, 2026-12-03: herbivores "scatter up to 500 m on an actual attack,
/// and regroup slowly once the danger has gone." Four phases, because each of
/// those words is a different behaviour:
///
/// | Phase | What it does |
/// | --- | --- |
/// | `Settled` | Nothing has happened. Ordinary life. |
/// | `Running` | Flat out, away from the attack, until this animal's rolled distance or a time cap |
/// | `Wary` | Stopped wherever it ended up. Grazes, does **not** head home |
/// | `Regrouping` | Walks home at a walk, grazing on the way |
///
/// **"Once the danger has gone" is the `Wary` phase, and it is reset by any
/// fright.** An animal cannot know from 500 m whether the predator has left
/// the kill, so it does not try: it waits, and anything that makes it run
/// again — a carnivore inside 100 m, the hunter in sight — starts the wait
/// over. The consequence is that a herd whose patch is next to a fresh
/// carcass, with a predator going back and forth to it, takes a long time to
/// come home, and comes home in fits, which is the right answer and needed no
/// rule about carcasses at all.
///
/// The free consequences DESIGN.md records are worth repeating, because they
/// are the reason to build it: **a region emptying is a predator detector**
/// the player learns to read, and **the regroup is what refills it**, so an
/// early disturbance on an island that never respawns is a temporary cost and
/// not a permanent one.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Scatter {
    #[default]
    Settled,
    /// Running from `from` until it is `distance` away. Two ways to stop
    /// short, both because the terrain decides how far an animal can actually
    /// get: `left` is a hard time cap, and `stalled` counts seconds without
    /// gaining ground on `best`, the furthest it has got.
    ///
    /// **The stall is the one that matters.** `--scatter-test` found four
    /// Stegosaurus in a bowl ninety metres from the attack, every heading away
    /// from it a slope too steep to take inside fourteen metres, sprinting
    /// back and forth along the rim for the full ninety-second cap. Local
    /// steering cannot see the way out of that — DESIGN.md's "Why no navmesh
    /// yet" names exactly this weakness — so halfway to giving up, the animal
    /// looks further: [`steering::escape_waypoint`](super::steering::escape_waypoint)
    /// marches rays out over walkable ground, and if one ends meaningfully
    /// further from the attack it runs there first, as `via`. Only if there is
    /// no such way out does it stop, which is what a cornered animal does.
    Running {
        from: Vec2,
        distance: f32,
        left: f32,
        best: f32,
        stalled: f32,
        via: Option<Vec2>,
    },
    /// Stopped, and waiting `left` more seconds before it trusts the island.
    Wary { left: f32 },
    /// On its way home.
    Regrouping,
}

impl Scatter {
    /// The next phase. Pure, so the whole cycle is testable without a world.
    ///
    /// `frightened` is whether the animal chose to flee *from something else*
    /// this frame — the thing that says the danger has not gone.
    pub fn advance(
        self,
        here: Vec2,
        home: Vec2,
        range: f32,
        frightened: bool,
        dt: f32,
        params: &BehaviourParams,
    ) -> Self {
        let wary = Scatter::Wary {
            left: params.settle_seconds,
        };
        match self {
            Scatter::Settled => Scatter::Settled,
            Scatter::Running {
                from,
                distance,
                left,
                best,
                stalled,
                via,
            } => {
                let out = here.distance(from);
                let left = left - dt;
                // A metre of new ground counts as progress; less is jitter
                // along a rim. While taking a detour there is no stall at all:
                // the way out of a bowl can run back past the attack before it
                // gets anywhere, and that is not getting nowhere.
                let (best, stalled) = if out > best + 1.0 {
                    (out, 0.0)
                } else if via.is_some() {
                    (best, 0.0)
                } else {
                    (best, stalled + dt)
                };
                if out >= distance || left <= 0.0 || stalled >= params.scatter_stall_seconds {
                    wary
                } else {
                    Scatter::Running {
                        from,
                        distance,
                        left,
                        best,
                        stalled,
                        via,
                    }
                }
            }
            Scatter::Wary { left } => {
                if frightened {
                    wary
                } else if left - dt <= 0.0 {
                    Scatter::Regrouping
                } else {
                    Scatter::Wary { left: left - dt }
                }
            }
            Scatter::Regrouping => {
                if frightened {
                    wary
                } else if here.distance(home) <= range {
                    Scatter::Settled
                } else {
                    Scatter::Regrouping
                }
            }
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Scatter::Settled => "settled",
            Scatter::Running { .. } => "scattering",
            Scatter::Wary { .. } => "wary",
            Scatter::Regrouping => "regrouping",
        }
    }
}

/// Per-animal behaviour state.
///
/// The rolled values are per *animal*, not per species, which is DESIGN.md's
/// point about flight distance: "a single flee distance per species would make
/// every encounter play the same". Rolled from a hash of the animal's index so
/// a given island always produces the same individuals.
#[derive(Component, Clone, Copy, Debug)]
pub struct Behaviour {
    pub act: Act,
    /// The patch this animal belongs to: a predator's territory, or where a
    /// prey animal was grazing before it was disturbed.
    pub home: Vec2,
    /// How far it will go from `home` before heading back.
    pub range: f32,
    /// How far this individual runs when it breaks. Rolled per animal.
    pub flee_distance: f32,
    /// Seconds left of the current flight. A flee that ended the instant the
    /// hunter was out of sight would make breaking contact trivial.
    pub committed_for: f32,
    /// Seconds left of the warning before it commits to a charge.
    pub threatening_for: f32,
    /// Whether the warning has been given, so a charge may follow.
    ///
    /// Cleared when the animal loses the hunter, which means breaking contact
    /// does not merely interrupt a charge — it costs the animal its whole
    /// commitment, and it has to warn again before the next one. That is what
    /// makes getting behind something a real answer rather than a delay.
    pub warned: bool,
    /// Seconds until it can strike again.
    pub strike_in: f32,
    /// Seconds left of the current graze or feed. Zero means it is not eating.
    pub eating_for: f32,
    /// Seconds until it next stops to eat.
    pub hungry_in: f32,
    /// **Wounded, and for how much longer.**
    ///
    /// DESIGN.md: any wounded creature attacks, herbivores included, and it
    /// "calms down after about a minute, exhausted". So this is both the fury
    /// timer and what slows it to half speed, which is the second of
    /// Andrew's routes to a kill: it cannot get away, unless it is fast
    /// enough that half is still more than the predator has.
    pub wounded_for: f32,
    /// The carcass this animal is working through, if it has one.
    ///
    /// A predator returns to its own kill rather than to the nearest, which is
    /// what makes a carcass a *territory* feature rather than a shared
    /// trough — and what stops five predators converging on one body.
    pub carcass: Option<Vec2>,
    /// Meals left on that carcass. At zero it is finished and the animal
    /// "wanders off for its next meal".
    pub meals_left: u32,
    /// Seconds left of being **ambushed**: a predator reached pouncing range
    /// while this animal's head was down, and it is now being run down.
    ///
    /// This is the second half of Andrew's rule, and it took two attempts to
    /// get right. "A carnivore could kill a herbivore if it was unaware of the
    /// carnivore **and the predator could overtake it**" — the overtake clause
    /// only means anything if the prey is *running*, so unawareness cannot be
    /// tested at the moment of contact. By then every ambushed animal is
    /// sprinting and alert, which is exactly why the first two builds recorded
    /// no kills at all: the prey bolted at ten metres and became
    /// un-killable in the same instant.
    ///
    /// So unawareness is tested when the predator commits, and this carries
    /// that fact through the chase. The overtake is then simply whether the
    /// predator is fast enough to close the head start before it expires —
    /// which is where relative speed decides the outcome, and why the roster
    /// writes its own results.
    pub ambushed_for: f32,
    /// This animal's place on the island's roster, stable for the island.
    /// What a pair's fight-or-walk-away roll is seeded from — see
    /// [`pair_fights`].
    pub id: u32,
    /// Where it is in the scatter-and-regroup cycle after an attack.
    pub scatter: Scatter,
    /// How far *this* animal runs when an attack scatters it, as a position
    /// 0–1 in [`BehaviourParams::attack_scatter_min`]..`max`. Rolled per
    /// animal for the same reason `flee_distance` is — "up to 500 m" means
    /// some go the whole way and some do not — but kept as a fraction so the
    /// panel's sliders still move it live.
    pub scatter_roll: f32,
    /// What it last fled from, so a flight that outlasts its cause keeps
    /// running *from that*.
    ///
    /// Without it the committed tail of a flight fell back on the hunter's
    /// last known position — or, with none, on the animal's own, which steers
    /// nowhere — so a Stegosaurus that bolted from an Allosaurus spent the
    /// rest of its six seconds running away from wherever the player had last
    /// been, which could be straight back towards the Allosaurus.
    pub fled_from: Option<Vec2>,
    /// Seconds spent at the foot of the hunter's tree without being able to
    /// do anything about it.
    pub besieged_for: f32,
    /// Seconds left of having lost interest in the hunter. While it runs the
    /// animal behaves as though it had never noticed them — which is how a
    /// tree ends a chase rather than merely pausing it.
    pub ignoring_hunter_for: f32,
    /// Walking away from the hunter's tree after giving up on it, and from
    /// where. Andrew, 2026-12-07: "after two minutes they will start to wander
    /// away. but if they see, smell or hear you before they are out of range
    /// .. they are coming back." So unlike a plain [`Self::ignoring_hunter_for`]
    /// — which the self-tests also use to park animals out of the way — this
    /// one is cancelled by any real detection once it has turned its back.
    pub leaving_tree: Option<Vec2>,
    /// Seconds left of turning away from the trunk, during which what it
    /// senses does not call it back — it was looking straight at the hunter a
    /// moment ago, and without this it would give up and come back in the
    /// same frame.
    pub turning_away_for: f32,
    /// A single step somewhere, then back to normal life: the gunfire rule.
    /// See [`Errand`].
    pub errand: Option<Errand>,
    /// Seconds since it last ate at a carcass. Past
    /// [`BehaviourParams::trail_hunger_seconds`], a predator will follow blood.
    pub since_fed: f32,
    /// Tranquiliser darts that have landed. They do not wear off — the
    /// session has no clock for them to wear off against, and DESIGN.md's
    /// "the first dart commits you" means it.
    pub darts: u32,
    /// Seconds until the darts take effect. DESIGN.md: 4 s onset, counted
    /// from the first dart — later darts do not push it back.
    pub dart_onset_left: f32,
    /// Seconds left of coming for the hunter because they were seen when the
    /// dart landed. DESIGN.md: a darted dangerous animal "flees or attacks
    /// depending on whether it had seen the hunter before the dart landed".
    pub provoked_for: f32,
}

/// One discrete step towards or away from somewhere, after which the animal
/// resumes what it was doing.
///
/// DESIGN.md's gunfire rule is per shot: "every shot alerts dangerous
/// creatures within 300 m, and each one moves 30 m towards where the shot came
/// from ... every shot also scatters benign creatures within 300 m, each
/// moving 50–75 m away from it. Both are per shot — one discrete step each
/// time the trigger is pulled." A goal with a destination and a time limit is
/// exactly that, and the same shape serves a darted animal running off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Errand {
    pub to: Vec2,
    /// What it looks like while it goes: investigating for a predator,
    /// fleeing for prey.
    pub act: Act,
    /// How much it matters against everything else the animal could be doing.
    pub score: f32,
    /// Seconds before it gives up getting there.
    pub left: f32,
}

/// How much of a quarry's own length counts towards a biter's reach.
///
/// A creature's transform sits at its hips and its head is forward of that, so
/// the gap between two animals' *positions* overstates the gap between their
/// bodies by most of a body length. A quarter is about where the shoulder is.
///
/// This only applies animal-to-animal. The player is a point and
/// `strike_reach` is already measured against one.
const BODY_ALLOWANCE: f32 = 0.25;

/// Another animal, as much of one as deciding needs to know.
///
/// This replaced two bare `&[Vec2]` slices — one of predators, one of prey —
/// the moment Andrew made the island's violence depend on *who* was nearby
/// rather than only on what kind: 2026-12-03, "carnivores may prey on other
/// carnivores if they are different species", and a pecking order on top of
/// that. Positions alone cannot answer "is that one bigger than me", "is that
/// one my own kind", or "are there enough of us".
#[derive(Clone, Copy, Debug)]
pub struct Neighbour {
    pub at: Vec2,
    /// Nose to tail. The only measure of who wins, which is deliberate: the
    /// roster's difficulty ordering is already expressed in lengths, and
    /// DESIGN.md derives both bite damage and hits-to-down from the same
    /// figure, so size is the one axis everything already agrees on.
    pub length: f32,
    pub dangerous: bool,
    /// Which species, as a hash of its name — enough to answer "same kind as
    /// me?" without carrying a `String` into a hot loop.
    pub kind: u32,
    /// Which individual, for the pair roll. See [`pair_fights`].
    pub id: u32,
    /// Whether this animal and the one deciding have noticed each other —
    /// seen or smelled, within [`BehaviourParams::rival_notice`], by either
    /// of them. See [`notice_each_other`]. Only rivals need it, so it is only
    /// computed for those.
    pub noticed: bool,
}

/// Whether two rivals who have noticed each other fight, or go their separate
/// ways.
///
/// Andrew, 2026-12-04: same-species carnivores are aggressive towards one
/// another "40 percent of the time ... except trex and larger. about 65
/// percent of the time." So it is a property of the **pair**, not of either
/// animal: one roll, seeded from both ids in either order so both animals
/// reach the same answer, and stable for the island. A given pair of
/// Allosaurus are the sort that fight or the sort that do not, and across the
/// island 40% of pairs are the first sort.
///
/// It replaced a per-animal "quarrelsome" flag with an either-of-them rule,
/// which sounded like a 67% share and actually produced 1 − 0.33² ≈ 89%.
pub fn pair_fights(a: &Neighbour, b: &Neighbour, params: &BehaviourParams) -> bool {
    let share = if a.length >= params.big_rival_length && b.length >= params.big_rival_length {
        params.big_rival_aggression
    } else {
        params.rival_aggression
    };
    let (low, high) = (a.id.min(b.id), a.id.max(b.id));
    unit(hash3(0xF1_6117, low, high)) < share
}

/// Whether two animals have noticed each other: either one **sees** the other
/// — inside its cone, terrain not in the way — or **smells** it, being
/// downwind, all within `range`.
///
/// Andrew: "see or smell them within 50 meters". Mutual on purpose, for the
/// same reason the pair roll is: if only one animal knew, the other would
/// stand there being bitten, which is an execution rather than a fight. And a
/// ten-tonne animal that has started towards you is not hard to notice.
///
/// The geometry is perception's, reused rather than restated —
/// [`scent_reaches`](crate::perception::scent_reaches) and
/// [`line_of_sight_clear`](crate::perception::line_of_sight_clear) — because
/// restating the scent rule is precisely how it got inverted once already.
pub fn notice_each_other(
    field: &Heightfield,
    a: &Sighted,
    b: &Sighted,
    flow: Vec2,
    plume_cosine: f32,
    range: f32,
) -> bool {
    let apart = a.at.xz().distance(b.at.xz());
    if apart > range {
        return false;
    }
    // Close enough to hear, feel and smell regardless of the wind or which
    // way either is facing. `--clash-test` found the version without this:
    // two Tyrannosaurus five metres apart, mid-fight at 54% health, both
    // turned away from each other with the wind crosswise — so neither "saw"
    // nor "smelled" the other, and they forgot the fight and walked off.
    if apart <= CLOSE_QUARTERS {
        return true;
    }
    let sees = |from: &Sighted, to: &Sighted| {
        let bearing = (to.at.xz() - from.at.xz()).normalize_or_zero();
        (bearing == Vec2::ZERO || bearing.dot(from.facing) >= from.cone_cosine)
            && crate::perception::line_of_sight_clear(field, from.at, to.at, 2.0)
    };
    let smells = |from: &Sighted, to: &Sighted| {
        crate::perception::scent_reaches(to.at.xz(), from.at.xz(), flow, plume_cosine, range)
    };
    sees(a, b) || sees(b, a) || smells(a, b) || smells(b, a)
}

/// Within this many metres two animals notice each other whatever their
/// senses say: a ten-tonne animal at arm's length is not something you can
/// fail to notice. About a large animal's own length.
const CLOSE_QUARTERS: f32 = 15.0;

/// Where an animal's eyes are and which way they point, for
/// [`notice_each_other`].
#[derive(Clone, Copy, Debug)]
pub struct Sighted {
    /// The eye, in world space.
    pub at: Vec3,
    pub facing: Vec2,
    /// Cosine of half the sight cone.
    pub cone_cosine: f32,
}

impl Neighbour {
    /// Species identity, hashed. Names are stable and unique on a roster, and
    /// the panel does not let them be edited.
    pub fn kind_of(name: &str) -> u32 {
        name.bytes().fold(0x811C_9DC5u32, |acc, b| {
            (acc ^ u32::from(b)).wrapping_mul(16_777_619)
        })
    }

    /// Whether this animal is something `me` would **fight** rather than
    /// hunt or run from: its own kind, or another species near enough its own
    /// size that neither can simply take the other.
    ///
    /// The same test the kill loop uses to tell a fight from a predation, kept
    /// here so the two cannot drift. If they did, an animal would break off
    /// from a fight it was not having, or stand its ground against something
    /// that was about to eat it.
    fn is_a_rival_of(&self, me: &Neighbour, params: &BehaviourParams) -> bool {
        if self.kind == me.kind {
            return true;
        }
        self.dangerous
            && self.length <= me.length * params.bully_margin
            && me.length <= self.length * params.bully_margin
    }
}

impl Behaviour {
    /// Roll an individual. `index` is the animal's place in the herd, which is
    /// stable for a given island.
    pub fn roll(params: &BehaviourParams, home: Vec2, index: u32) -> Self {
        let spread = params.flee_distance_max - params.flee_distance_min;
        Self {
            act: Act::Idle,
            home,
            range: params.territory_radius,
            flee_distance: params.flee_distance_min
                + unit(hash3(0xF1EE_0001, index, 0x5CA7)) * spread.max(0.0),
            committed_for: 0.0,
            threatening_for: 0.0,
            warned: false,
            strike_in: 0.0,
            eating_for: 0.0,
            // Staggered per animal, so a herd does not all put its head down
            // on the same frame — and so the player always has something that
            // is and something that is not watching.
            hungry_in: unit(hash3(0xEA70_0001, index, 0x1234)) * params.graze_interval,
            wounded_for: 0.0,
            carcass: None,
            meals_left: 0,
            ambushed_for: 0.0,
            id: index,
            scatter: Scatter::Settled,
            scatter_roll: unit(hash3(0x5CA7_7E12, index, 0x500)),
            fled_from: None,
            besieged_for: 0.0,
            ignoring_hunter_for: 0.0,
            leaving_tree: None,
            turning_away_for: 0.0,
            errand: None,
            // Somewhere in its last hour, rolled per animal: an island where
            // every predator had just eaten would never show a trail followed
            // in a short hunt, and one where none had would send them all.
            since_fed: unit(hash3(0xFED0_0001, index, 0x77)) * params.trail_hunger_seconds * 2.0,
            darts: 0,
            dart_onset_left: 0.0,
            provoked_for: 0.0,
        }
    }

    /// How far this individual runs from an attack, on the current sliders.
    pub fn attack_scatter_distance(&self, params: &BehaviourParams) -> f32 {
        let spread = (params.attack_scatter_max - params.attack_scatter_min).max(0.0);
        params.attack_scatter_min + self.scatter_roll * spread
    }

    /// Hear an attack at `at`, and break.
    ///
    /// A second attack while already running restarts the flight from the
    /// new place rather than being ignored: two kills in a row is worse news
    /// than one, and the animal should be getting away from the latest.
    pub fn alarmed_by(&mut self, at: Vec2, params: &BehaviourParams, here: Vec2) {
        self.scatter = Scatter::Running {
            from: at,
            distance: self.attack_scatter_distance(params),
            left: params.attack_scatter_seconds,
            best: here.distance(at),
            stalled: 0.0,
            via: None,
        };
    }

    /// Whether this animal is currently unaware of its surroundings.
    ///
    /// Head down is the whole of it. Andrew's ambush route — "if it was
    /// unaware of the carnivore" — resolves to exactly this, which is why
    /// grazing had to exist before predation could.
    pub fn unaware(&self) -> bool {
        self.act == Act::Graze || self.act == Act::Feed
    }

    pub fn wounded(&self) -> bool {
        self.wounded_for > 0.0
    }
}

/// The numbers behind the decisions. All first-pass and all on sliders.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BehaviourParams {
    /// How far a predator wanders from the middle of its territory.
    pub territory_radius: f32,
    /// Shortest and longest distance an individual runs when it flees.
    /// DESIGN.md: "some may not run far".
    pub flee_distance_min: f32,
    pub flee_distance_max: f32,
    /// Distance at which prey scatters from a carnivore. Andrew's figure.
    pub scatter_radius: f32,
    /// Seconds an animal stays committed to running once it has broken.
    pub flee_seconds: f32,
    /// How long an ambushed animal stays catchable once it has bolted.
    ///
    /// The head start, in seconds. This is where "could overtake it" lives: a
    /// predator faster than its prey closes the gap inside the window, a
    /// slower one does not, and nobody has to script which.
    ///
    /// **It has to be long enough for the chase to actually resolve**, and the
    /// arithmetic is unforgiving: the predator must close from the pounce
    /// range to its reach — about ten metres — on whatever speed advantage it
    /// has. With the Allosaurus's 1.4 m/s that is seven seconds, and a
    /// five-second window missed every single kill by two. `--predation-test`
    /// reported predators sitting 1.1 m behind prey indefinitely, which is
    /// what that failure looks like from outside.
    ///
    /// When species become data the speed difference will do this work
    /// properly — a fast herbivore simply escapes — and this window becomes
    /// the upper bound on how long any chase lasts rather than the thing that
    /// decides it.
    pub ambush_seconds: f32,
    /// How much of its scatter radius a **head-down** animal still notices at,
    /// 0 to 1.
    ///
    /// **This is the ambush mechanism, and without it there is none.** The
    /// first build had a grazing animal scatter from a predator at the full
    /// 100 m like any other, which meant being head-down never actually made
    /// it unaware — so no predator could ever catch an unwounded animal, and
    /// `--predation-test` sat for seventy seconds with prey at forty-five
    /// metres and recorded not one kill. Andrew's rule needs grazing to cost
    /// the animal its awareness; this is that cost, as a number.
    pub grazing_alertness: f32,
    /// Average seconds between an animal stopping to eat.
    pub graze_interval: f32,
    /// How long one graze lasts.
    pub graze_seconds: f32,
    /// How long one visit to a carcass lasts. Longer than a graze: there is
    /// more on a carcass than on a bush.
    pub feed_seconds: f32,
    /// How many visits a carcass gives before it is finished.
    ///
    /// The number that decides whether a kill is a place worth learning.
    /// Andrew: a carnivore "may eat at a kill several times a day until the
    /// carcass is consumed" — so several, not one.
    pub carcass_meals: u32,
    /// How long a wounded animal stays furious, in seconds. DESIGN.md: about a
    /// minute, then exhausted.
    pub wounded_seconds: f32,
    /// What fraction of its speed a wounded animal keeps: half. Andrew,
    /// 2026-12-17: "wounded animals move at half speed and if they are
    /// strong enough, may still outrun the carnivores". So a wounded animal
    /// is taken only by a predator faster than what it has left ([`takes`]).
    pub wounded_speed: f32,
    /// What fraction of its speed an animal keeps out of its depth.
    ///
    /// DESIGN.md: a carnivore follows you into a lake. The hunter swims at
    /// 1.6 m/s, so at this share an Allosaurus's charge is still twice that —
    /// a lake buys time, not safety, which is the rule.
    pub swim_speed: f32,
    /// How close a predator closes before it rears up and warns.
    ///
    /// Comfortably outside its reach, so the warning arrives while the player
    /// still has somewhere to go. Too close and the telegraph is a formality.
    pub threaten_distance: f32,

    // --- Carnivore against carnivore, 2026-12-03 ---
    /// Health fraction at which a carnivore in a fight tries to break off.
    ///
    /// Andrew: "once the trex hits 50 percent life it will attempt to flee",
    /// and universal across the species rather than per-species bravery. Note
    /// what it does **not** cover: his next sentence was "wounded carnivores
    /// do not flee the hunter if they can see/smell the hunter", so this is a
    /// rule about disengaging from *other animals* only. A mauled predator
    /// still comes for you, which is the whole reason a half-finished kill is
    /// a mistake.
    pub retreat_health: f32,
    /// How much longer another carnivore must be before it is simply avoided
    /// rather than fought, as a multiple of your own length.
    ///
    /// Above this it is a threat to run from — the pecking order. Below it in
    /// either direction the two are near enough matched to fight.
    pub bully_margin: f32,
    /// Nose-to-tail length past which an animal is **apex**: nothing attacks
    /// it, cornered or outnumbered or otherwise.
    ///
    /// Andrew: "what ever is bigger than a trex .. everything flees from it."
    /// So the two exceptions below — being trapped, and being enough of a pack
    /// — both stop applying at this size. The Tyrannosaurus is 12.5 m, so this
    /// sits just above it and the Spinosaurus the roster has waiting is past
    /// it.
    pub apex_length: f32,
    /// How many of one species have to be close together before they will take
    /// on something bigger than themselves.
    ///
    /// Andrew: "if there were a number/pack of velociraptors hunting they may
    /// attack a larger carnivore." No such species exists yet — the small fast
    /// ones are still to come — so this is a rule waiting for its animals. It
    /// is built now because it is three lines where it belongs and would be a
    /// re-think later, and because `--clash-test` can demonstrate it with the
    /// Allosaurus meanwhile.
    pub pack_courage: usize,
    /// How close together they have to be to count as a pack.
    pub pack_radius: f32,
    /// How close a carnivore has to be to an equal, **and see or smell it**,
    /// before the two decide whether to fight. Andrew, 2026-12-04: "see or
    /// smell them within 50 meters .. are they going to fight or go their
    /// separate ways".
    ///
    /// Short, and that is what keeps the island from being a permanent brawl:
    /// predators are solitary and territorial, so two of them only come this
    /// close by chance as they transit — or, once weapons exist, because
    /// gunfire pulled them both towards the same place.
    pub rival_notice: f32,
    /// Share of same-sized **pairs** that fight when they meet, rather than
    /// going their separate ways. Andrew: "40 percent of the time". See
    /// [`pair_fights`].
    pub rival_aggression: f32,
    /// The same for the big ones — "except trex and larger. about 65 percent
    /// of the time they are agressive."
    pub big_rival_aggression: f32,
    /// Length from which a pair counts as big. Just under the
    /// Tyrannosaurus's 12.5 m, so it and anything larger is in.
    pub big_rival_length: f32,

    // --- The scatter on an attack, and the regroup after it ---
    /// How far off a herbivore hears an attack and breaks.
    ///
    /// Andrew gave the 500 m a herd *runs*, not the distance at which it
    /// *notices*; this is mine. Twice the 100 m proximity scatter, on the
    /// grounds that a kill is far louder than a predator walking past — and
    /// short of the 300 m a gunshot carries, because a rifle is the loudest
    /// thing on the island by design and nothing an animal does should
    /// outshout it.
    pub alarm_radius: f32,
    /// Shortest and longest distance from the attack that an individual runs
    /// to. Andrew: "up to 500 m". Rolled per animal, like `flee_distance`.
    pub attack_scatter_min: f32,
    pub attack_scatter_max: f32,
    /// Longest a scatter may last before the animal gives up running. A cap,
    /// not the mechanism: an animal with the sea at its back cannot get its
    /// 500 m and must not sprint on the spot for ever. 500 m at a
    /// Stegosaurus's flight speed is ~80 s.
    pub attack_scatter_seconds: f32,
    /// Seconds of running without gaining ground before a scattering animal
    /// accepts it is boxed in and stops. See [`Scatter::Running`] for the
    /// bowl that needed it. Long enough that weaving round one obstacle does
    /// not trip it, short enough that a trapped animal is not seen sprinting
    /// along a rim for a minute and a half.
    pub scatter_stall_seconds: f32,
    /// How long a scattered animal waits, wherever it stopped, before it
    /// starts back — and it starts this wait over every time something else
    /// frightens it. That reset is "once the danger has gone", as a rule.
    pub settle_seconds: f32,

    // --- A hunter up a tree ---
    /// How close to the trunk an animal comes before it stops and stands
    /// there. Measured hip to trunk, so a little more than nose to bark.
    pub besiege_distance: f32,
    /// Nose-to-tail length from which an animal **shakes** the tree rather
    /// than waiting under it. Andrew: "large dinos can shake the tree". Just
    /// under the Tyrannosaurus's 12.5 m, so it and anything larger shakes,
    /// and the Allosaurus — DESIGN.md's example of what a tree saves you
    /// from — does not.
    pub shake_length: f32,
    /// How long an animal that cannot shake the tree waits under it before
    /// giving up and walking away. Andrew, 2026-12-07: two minutes. Without
    /// this a tree is a prison: the player is safe for ever and can never
    /// come down.
    pub give_up_seconds: f32,
    /// And how long it then walks away for — long enough to get well clear,
    /// so that climbing down is a real choice and not a trap. Any sight,
    /// scent or sound of the hunter on the way calls it back.
    pub bored_seconds: f32,
    /// Seconds after giving up during which what it senses does not yet call
    /// it back: the time to turn its back on the tree.
    pub turn_away_seconds: f32,

    // --- Blood ---
    /// Andrew, 2026-12-07: "predators might follow blood trail if they
    /// haven't fed in the past 30 minutes". Seconds since feeding before a
    /// predator will.
    pub trail_hunger_seconds: f32,
    /// How far a predator smells a drop of blood, downwind of it, before
    /// per-species scent sensitivity. Blood is a strong smell; this is half
    /// again the hunter's own scent in still air.
    pub blood_scent_range: f32,

    // --- Gunfire, and darts ---
    /// How far a shot is heard. DESIGN.md: 300 m, the loudest thing on the
    /// island by a factor of two.
    pub gunfire_radius: f32,
    /// How far each shot pulls a predator towards it. DESIGN.md: 30 m — so
    /// ten shots bring one from the edge of its hearing to the player.
    pub gunfire_pull: f32,
    /// How far each shot pushes prey away, rolled per animal per shot.
    /// DESIGN.md: 50–75 m.
    pub gunfire_push_min: f32,
    pub gunfire_push_max: f32,
    /// How far a darted animal runs during the onset. DESIGN.md: "scores of
    /// metres, not a token few steps", so that the second dart lands on a
    /// running animal and the player has to watch where it drops.
    pub dart_flee_min: f32,
    pub dart_flee_max: f32,
    pub enabled: bool,
}

impl Default for BehaviourParams {
    fn default() -> Self {
        Self {
            territory_radius: 220.0,
            // 40 to 180 m: the bottom of the range is an animal that trots off
            // and settles, the top is one that is gone. Both read as the same
            // species behaving differently, which is the point.
            flee_distance_min: 40.0,
            flee_distance_max: 180.0,
            scatter_radius: 100.0,
            flee_seconds: 6.0,
            // A tenth: a feeding animal lets something get to within ten
            // metres of it. That is the window, and it is small enough that
            // the predator still has to arrive quietly and large enough that
            // it sometimes can.
            ambush_seconds: 9.0,
            grazing_alertness: 0.1,
            // Grazing roughly a third of the time: often enough that the
            // island reads as inhabited and that there is usually something
            // ambushable, rarely enough that a herd is not permanently
            // defenceless.
            graze_interval: 26.0,
            graze_seconds: 12.0,
            feed_seconds: 25.0,
            carcass_meals: 5,
            wounded_seconds: 60.0,
            wounded_speed: 0.5,
            swim_speed: 0.35,
            // Four times the Allosaurus's 3.2 m reach, so the warning comes
            // from far enough out to be worth something.
            threaten_distance: 13.0,
            retreat_health: 0.5,
            // A fifth longer. The Tyrannosaurus at 12.5 m against the
            // Allosaurus at 9.6 m is 1.3×, so it bullies; the Allosaurus
            // against the 8.5 m Triceratops is 1.13×, so if those two ever
            // fought it would be a fight. That is the ordering the roster
            // already implies, read off one number.
            bully_margin: 1.2,
            // Just over the Tyrannosaurus's 12.5 m.
            apex_length: 12.6,
            // Three. Two of anything is a pair, not a pack.
            pack_courage: 3,
            pack_radius: 60.0,
            // Andrew's three numbers, 2026-12-04.
            rival_notice: 50.0,
            rival_aggression: 0.40,
            big_rival_aggression: 0.65,
            big_rival_length: 12.0,
            alarm_radius: 200.0,
            // Half to all of Andrew's 500 m. Every animal that hears it goes
            // a long way — further than any of the player's senses reach —
            // which is what makes an emptied region legible.
            attack_scatter_min: 250.0,
            attack_scatter_max: 500.0,
            attack_scatter_seconds: 90.0,
            scatter_stall_seconds: 6.0,
            // Most of a minute standing about before it trusts the island.
            // Plus the walk home at a grazing pace, a 500 m scatter takes the
            // best part of ten minutes to undo — slow enough that the empty
            // region is something the player can find and read, quick enough
            // that one early kill does not strip the island for the session.
            settle_seconds: 45.0,
            besiege_distance: 6.0,
            shake_length: 12.0,
            give_up_seconds: 120.0,
            bored_seconds: 60.0,
            turn_away_seconds: 3.0,
            trail_hunger_seconds: 1800.0,
            blood_scent_range: 40.0,
            gunfire_radius: 300.0,
            gunfire_pull: 30.0,
            gunfire_push_min: 50.0,
            gunfire_push_max: 75.0,
            dart_flee_min: 60.0,
            dart_flee_max: 120.0,
            enabled: true,
        }
    }
}

/// Decide every animal's act and move it.
///
/// One system rather than decide-then-move, because the decision is cheap and
/// splitting it would mean a component to carry the goal between them for no
/// benefit.
#[expect(
    clippy::too_many_arguments,
    reason = "a system's parameters are its inputs: the terrain to steer over, \
              the hazards and the walls, the rules, the hunter, and the wind \
              and perception numbers that decide whether two rivals have \
              noticed each other"
)]
pub fn decide_and_move(
    time: Res<Time>,
    field: Res<Heightfield>,
    hazard: Res<LavaHazard>,
    params: Res<BehaviourParams>,
    steering: Res<SteeringParams>,
    signals: Res<HunterSignals>,
    wind: Res<crate::world::wind::Wind>,
    perception: Res<crate::perception::PerceptionParams>,
    walls: (
        Res<crate::world::compound::Compounds>,
        Res<crate::world::compound::CompoundParams>,
    ),
    mut creatures: Query<(
        &mut Transform,
        &mut Creature,
        &mut Behaviour,
        &Senses,
        &Species,
        &crate::creatures::Health,
    )>,
) {
    let dt = time.delta_secs();
    if !params.enabled || dt <= 0.0 {
        return;
    }

    // Everyone on the island, as much of each as deciding needs. Collected
    // first because it is a query over the same creatures being moved, and 25
    // of these is nothing to copy. Read off each animal's own `Species`, which
    // is why a mixed island works at all: the same system, unchanged, sees
    // three Allosaurus, a Tyrannosaurus, nine Stegosaurus and five
    // Triceratops and gets a food chain out of it.
    //
    // One list rather than the two position slices this used to be — see
    // [`Neighbour`]. The pecking order needs sizes and species, not points.
    let everyone: Vec<(Neighbour, Sighted)> = creatures
        .iter()
        .map(|(transform, creature, behaviour, _, species, _)| {
            (
                Neighbour {
                    at: transform.translation.xz(),
                    length: species.total_length(),
                    dangerous: species.temperament == Temperament::Dangerous,
                    kind: Neighbour::kind_of(&species.name),
                    id: behaviour.id,
                    noticed: false,
                },
                Sighted {
                    at: transform.translation
                        + Vec3::Y * (species.eye_height() - species.leg_length),
                    facing: super::super::world::wind::heading_vector(creature.heading),
                    cone_cosine: (species.senses.sight_cone * 0.5).to_radians().cos(),
                },
            )
        })
        .collect();
    let flow = wind.flow();
    let plume_cosine = perception.plume_half_angle.to_radians().cos();
    let (compounds, compound_params) = (&*walls.0, &*walls.1);
    let clearance = compound_params.body_clearance;

    for (mut transform, mut creature, mut behaviour, senses, species, health) in &mut creatures {
        let here = transform.translation.xz();
        // The compounds' walls: what this body can get through and onto, and
        // so the hunter as it sees them — treed, at the foot of a roof or a
        // shut gate, if it cannot get at them. The tree rules below then do
        // the rest. See `world::compound`.
        let body = crate::world::compound::Body::of(species, &steering);
        let feet = transform.translation.y - species.leg_length;
        let as_seen = compounds.hunter_as_seen(&signals, here, &body, clearance);
        let signals = &as_seen;

        behaviour.committed_for = (behaviour.committed_for - dt).max(0.0);
        behaviour.threatening_for = (behaviour.threatening_for - dt).max(0.0);
        behaviour.strike_in = (behaviour.strike_in - dt).max(0.0);
        behaviour.wounded_for = (behaviour.wounded_for - dt).max(0.0);
        behaviour.ambushed_for = (behaviour.ambushed_for - dt).max(0.0);
        behaviour.provoked_for = (behaviour.provoked_for - dt).max(0.0);
        // A step finishes when it arrives, or gives up.
        if let Some(errand) = &mut behaviour.errand {
            errand.left -= dt;
            if errand.left <= 0.0 || here.distance(errand.to) < 3.0 {
                behaviour.errand = None;
            }
        }
        behaviour.eating_for = (behaviour.eating_for - dt).max(0.0);
        if behaviour.eating_for <= 0.0 {
            behaviour.hungry_in = (behaviour.hungry_in - dt).max(0.0);
        }
        behaviour.since_fed = if behaviour.act == Act::Feed {
            0.0
        } else {
            behaviour.since_fed + dt
        };

        // Losing the hunter costs the animal its commitment, not just its
        // current move: it has to warn again before the next charge. That is
        // what makes getting behind something a real answer rather than a
        // delay.
        if !senses.can_place_hunter() {
            behaviour.warned = false;
            behaviour.threatening_for = 0.0;
        }

        let me = Neighbour {
            at: here,
            length: species.total_length(),
            dangerous: species.temperament == Temperament::Dangerous,
            kind: Neighbour::kind_of(&species.name),
            id: behaviour.id,
            noticed: false,
        };
        let my_eyes = everyone
            .iter()
            .find(|(it, _)| it.id == me.id)
            .map(|(_, eyes)| *eyes);
        // Everyone but me — and, for the rivals only, whether we have seen
        // or smelled each other. Line of sight is a terrain march, so it is
        // not worked out for the herbivores and strangers that do not need it.
        let others: Vec<Neighbour> = everyone
            .iter()
            .filter(|(it, _)| it.id != me.id)
            .map(|(it, eyes)| {
                let mut it = *it;
                if me.dangerous
                    && it.is_a_rival_of(&me, &params)
                    && let Some(mine) = &my_eyes
                {
                    it.noticed = notice_each_other(
                        &field,
                        mine,
                        eyes,
                        flow,
                        plume_cosine,
                        params.rival_notice,
                    );
                }
                it
            })
            .collect();

        // Ways out, away from the nearest thing bigger than this animal. Only
        // computed when there *is* something bigger, because it is twelve
        // heightfield samples and most animals most frames have nothing to run
        // from. This is what makes "trapped by environment" a real condition
        // rather than a mood.
        let escapes = others
            .iter()
            .filter(|it| {
                it.dangerous && it.kind != me.kind && it.length > me.length * params.bully_margin
            })
            .min_by(|a, b| here.distance(a.at).total_cmp(&here.distance(b.at)))
            .filter(|it| here.distance(it.at) < params.scatter_radius)
            .map_or(usize::MAX, |threat| {
                super::steering::escape_routes(&field, &hazard, &steering, here, threat.at)
            });

        // Lost interest in the hunter, after waiting under a tree it could not
        // shake. It behaves as though it had never noticed them — unless they
        // come down and walk up to it, which is too close to ignore.
        behaviour.ignoring_hunter_for = (behaviour.ignoring_hunter_for - dt).max(0.0);
        behaviour.turning_away_for = (behaviour.turning_away_for - dt).max(0.0);
        if behaviour.ignoring_hunter_for > 0.0
            && signals.present
            && !signals.treed
            && here.distance(signals.eye.xz()) < params.threaten_distance
        {
            behaviour.ignoring_hunter_for = 0.0;
        }
        // Walking away from the tree, and Andrew's rule for it: anything it
        // sees, smells or hears of the hunter before it is out of range brings
        // it back. Its back is to the tree, so sight rarely does it; the wind
        // and a careless climb down are what give the hunter away.
        if behaviour.leaving_tree.is_some() && behaviour.turning_away_for <= 0.0 && senses.detects()
        {
            info!(
                "A {} {} the hunter on its way from the tree, and comes back",
                species.name,
                if senses.sees {
                    "sees"
                } else if senses.smells {
                    "smells"
                } else {
                    "hears"
                },
            );
            behaviour.ignoring_hunter_for = 0.0;
        }
        if behaviour.ignoring_hunter_for <= 0.0 {
            behaviour.leaving_tree = None;
        }
        let blind = Senses::default();
        let absent = HunterSignals::default();
        let (senses_now, signals_now) = if behaviour.ignoring_hunter_for > 0.0 {
            (&blind, &absent)
        } else {
            (senses, signals)
        };

        let (mut act, mut goal) = choose(
            &params,
            &me,
            species.temperament,
            &behaviour,
            senses_now,
            signals_now,
            &others,
            species.senses.sight_range,
            health.fraction(),
            escapes,
        );

        // On its way from the tree: walking away from it, unhurried, unless
        // something more pressing than an ordinary day has come up.
        if let Some(tree) = behaviour.leaving_tree
            && matches!(act, Act::Idle | Act::Return | Act::Regroup | Act::Graze)
        {
            act = Act::Withdraw;
            goal = Goal::Avoid(tree);
        }

        // Waiting under a tree. One that can shake it keeps at it; one that
        // cannot gives up, which is what makes a tree an escape and not a
        // prison.
        if act == Act::Besiege {
            behaviour.besieged_for += dt;
            if species.total_length() < params.shake_length
                && behaviour.besieged_for >= params.give_up_seconds
            {
                info!(
                    "A {} gives up on the hunter up the tree and wanders off",
                    species.name
                );
                behaviour.besieged_for = 0.0;
                behaviour.ignoring_hunter_for = params.bored_seconds;
                behaviour.leaving_tree = Some(signals.tree_base);
                behaviour.turning_away_for = params.turn_away_seconds;
                behaviour.warned = false;
            }
        } else {
            behaviour.besieged_for = 0.0;
        }

        // Starting a warning sets its clock, and finishing one is what earns
        // the right to charge.
        if act == Act::Threaten && behaviour.act != Act::Threaten && !behaviour.warned {
            behaviour.threatening_for = species.threaten_seconds;
        }
        if behaviour.act == Act::Threaten && behaviour.threatening_for <= 0.0 {
            behaviour.warned = true;
        }

        // Starting to eat sets its clock; being interrupted by anything else
        // costs the animal the whole meal and it has to get hungry again. That
        // is what stops a disturbed animal pecking at the ground between
        // alarms, and it is why a busy island has fewer ambushable animals on
        // it than a quiet one.
        let eating = act == Act::Graze || act == Act::Feed;
        if eating && behaviour.eating_for <= 0.0 {
            behaviour.eating_for = if act == Act::Feed {
                params.feed_seconds
            } else {
                params.graze_seconds
            };
            behaviour.hungry_in = params.graze_interval;
        } else if !eating && behaviour.eating_for > 0.0 {
            behaviour.eating_for = 0.0;
            behaviour.hungry_in = params.graze_interval;
        }

        // A finished meal uses up the carcass. When it is gone the animal
        // "wanders off for its next meal" — Andrew's words, and the thing that
        // stops a kill being a permanent feeding station and a predator a
        // permanent fixture.
        if behaviour.act == Act::Feed && behaviour.eating_for <= 0.0 {
            behaviour.meals_left = behaviour.meals_left.saturating_sub(1);
            if behaviour.meals_left == 0 {
                info!("A carcass is finished; the predator moves on");
                behaviour.carcass = None;
            }
        }

        behaviour.act = act;
        if act == Act::Flee && behaviour.committed_for <= 0.0 {
            behaviour.committed_for = params.flee_seconds;
        }
        // Remember what it is running from, for the committed tail of the
        // flight. See `Behaviour::fled_from`.
        if act == Act::Flee {
            if let Goal::Avoid(from) = goal {
                behaviour.fled_from = Some(from);
            }
        } else if behaviour.committed_for <= 0.0 {
            behaviour.fled_from = None;
        }

        // The scatter cycle. Any flight while waiting or walking home is a
        // fright, and starts the wait over: the danger has not gone.
        let was_running = matches!(behaviour.scatter, Scatter::Running { .. });
        behaviour.scatter = behaviour.scatter.advance(
            here,
            behaviour.home,
            behaviour.range,
            act == Act::Flee,
            dt,
            &params,
        );
        if was_running && !matches!(behaviour.scatter, Scatter::Running { .. }) {
            // It has run its distance. The committed tail of the flight would
            // otherwise carry it on for up to another `flee_seconds` past the
            // distance it was supposed to stop at — and count as a fresh
            // fright the moment it started waiting.
            behaviour.committed_for = 0.0;
        }
        // Boxed in: halfway to giving up, look for a way out that steering's
        // fourteen metres cannot see. See `Scatter::Running`.
        if let Scatter::Running {
            from,
            ref mut stalled,
            ref mut via,
            ref mut best,
            ..
        } = behaviour.scatter
        {
            if let Some(waypoint) = *via
                && here.distance(waypoint) < steering.look_ahead
            {
                // Through the gap. Progress is measured from here now, so the
                // ground lost getting round counts against nothing.
                *via = None;
                *best = here.distance(from);
            } else if via.is_none() && *stalled >= params.scatter_stall_seconds * 0.5 {
                let reach = params.attack_scatter_max;
                match super::steering::escape_waypoint(
                    &field, &hazard, &steering, here, from, reach,
                ) {
                    Some(waypoint) => {
                        *via = Some(waypoint);
                        *stalled = 0.0;
                    }
                    // Truly boxed in. Give up now rather than re-plan every
                    // frame for the rest of the stall: it stops where it is,
                    // which is what a cornered animal does.
                    None => *stalled = params.scatter_stall_seconds,
                }
            }
        }

        // Steering decides where to point; the creature turns at its own rate.
        // Through a gate first, if the goal is on the other side of a wall.
        let goal = compounds.steer_goal(here, goal, &body, clearance);
        let wade = wades(
            species.temperament == Temperament::Dangerous,
            act,
            goal,
            &field,
        );
        let wanted = super::steering::steer_with(
            &field,
            &hazard,
            &steering,
            here,
            creature.heading,
            goal,
            wade,
            Some(super::steering::Walls {
                compounds,
                body: &body,
                feet,
                probe: compound_params.wall_probe,
                penalty: compound_params.wall_penalty,
                clearance,
            }),
        );
        creature.heading = turn_towards(creature.heading, wanted, steering.turn_rate, dt);

        // Out of its depth: hips below the surface, so it swims — slowly, and
        // held up at the waterline rather than walking the bed of the lake
        // with only its head showing, or none of it.
        let ground = field.height_at(here.x, here.y);
        let swimming = ground + species.leg_length < SEA_LEVEL;

        // Walk. Gait eases in so a creature that has just decided to run does
        // not snap from standing to flat out — and eases out while it holds
        // still to warn, so the legs stop rather than sliding on the spot.
        // A wounded animal is slower, which is the mechanical content of
        // Andrew's "unable to get away": it is the second of his two routes to
        // a predator's kill, the one that needs no ambush. It applies to a
        // wounded predator too — a hurt Allosaurus is still coming, just not
        // as fast.
        let hurt = if behaviour.wounded() {
            params.wounded_speed.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let speed = act.speed(species) * hurt * if swimming { params.swim_speed } else { 1.0 };
        let wanted_gait = if speed > 0.0 { 1.0 } else { 0.0 };
        creature.gait += (wanted_gait - creature.gait).clamp(-dt * 3.0, dt * 2.0);
        let step = speed * creature.gait * dt;
        let next = here + super::super::world::wind::heading_vector(creature.heading) * step;
        // Refused at the water's edge it may not cross: it stands and turns.
        let (next, step) = if super::steering::may_step(&field, here, next, wade) {
            (next, step)
        } else {
            (here, 0.0)
        };
        // And never through a wall: steering only scores headings, and an
        // animal turns slower than it runs.
        let next = compounds.push_out(next, feet, &body, clearance);
        let ground = field.height_at(next.x, next.y);
        let floor = compounds
            .floor_under(next, feet, &body, clearance)
            .map_or(ground, |built| built.max(ground));

        transform.translation.x = next.x;
        transform.translation.z = next.y;
        transform.translation.y = (floor + species.leg_length).max(SEA_LEVEL);
        // Stand up to warn, if this is an animal that does (a bear), and back
        // down after: rising over about half a second, so the warning reads
        // as a movement rather than a pop.
        let stood = species.upright
            + if act == Act::Threaten {
                species.rear
            } else {
                0.0
            };
        creature.pitch += (stood - creature.pitch).clamp(-dt * 2.0, dt * 2.5);
        transform.rotation = super::body_rotation(creature.heading, creature.pitch);

        // Phase advances with distance so the feet do not slide, whatever the
        // state is doing to the speed. The stride length is a property of the
        // animal, not of how fast it happens to be going.
        if species.walk_speed > 0.0 {
            let stride = species.walk_speed / species.stride_rate.max(0.01);
            creature.phase += step / stride.max(0.01);
        }
    }
}

/// Whether an animal goes into the lake after what it is closing on.
///
/// DESIGN.md: "a lake does not save you, the ocean might." So a **predator**
/// closing on something **in the lake** — charging, stalking or
/// investigating — wades in after it. Nothing else does: a herbivore never
/// takes to the water for its own reasons, and nothing follows anyone into
/// the sea, which [`steer`] keeps whatever this says.
pub fn wades(dangerous: bool, act: Act, goal: Goal, field: &Heightfield) -> bool {
    dangerous
        && matches!(act, Act::Charge | Act::Stalk | Act::Investigate)
        && matches!(goal, Goal::Approach(target) if field.in_lake(target))
}

/// What an animal's strike on the hunter is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Blow {
    Bite,
    /// A herbivore whose back stands over the hunter's head, coming down on
    /// them.
    Stomp,
}

impl Blow {
    pub fn past(self) -> &'static str {
        match self {
            Blow::Bite => "Bitten",
            Blow::Stomp => "Stomped on",
        }
    }

    pub fn killed(self) -> &'static str {
        match self {
            Blow::Bite => "Killed",
            Blow::Stomp => "Trampled",
        }
    }
}

/// A predator always bites. A herbivore fighting back stomps if its back —
/// the hips plus the body's depth — is above the hunter's eye, and bites
/// otherwise.
pub fn strike_of(species: &Species, hips: Vec3, eye: Vec3) -> Blow {
    if species.temperament == Temperament::Benign && hips.y + species.body_radius > eye.y {
        Blow::Stomp
    } else {
        Blow::Bite
    }
}

/// Land bites on the player.
///
/// Separate from [`decide_and_move`] because it writes to `PlayerVitals`,
/// which that system has no business touching — and because an attack is an
/// event rather than a state: the `Charge` act is what the animal is *doing*,
/// and this is the moment it connects.
pub fn strike_the_hunter(
    time: Res<Time>,
    player_params: Res<PlayerParams>,
    signals: Res<HunterSignals>,
    mut vitals: ResMut<PlayerVitals>,
    mut attacks: MessageWriter<Attack>,
    mut attackers: Query<(&Transform, &mut Behaviour, &Senses, &Species)>,
) {
    if !signals.present || vitals.health <= 0.0 {
        return;
    }
    // Up a tree, nothing bites. On the way up or down, the 3D reach below
    // decides — the climb is the exposed part.
    if signals.treed {
        return;
    }

    for (transform, mut behaviour, senses, species) in &mut attackers {
        if behaviour.act != Act::Charge || behaviour.strike_in > 0.0 || !senses.can_place_hunter() {
            continue;
        }
        // Flat 3D distance: an animal cannot bite the player standing on a
        // ledge four metres above its head. Measured to the nearest part of
        // the hunter between their feet and their eyes, not to the eyes
        // alone — measured to the eyes, a Velociraptor (hips at 0.58 m, a
        // 1 m bite) could never reach a standing hunter at all, and could
        // only bite one who crouched.
        let root = transform.translation;
        let body_point = Vec3::new(
            signals.eye.x,
            root.y
                .clamp(signals.feet.y.min(signals.eye.y), signals.eye.y),
            signals.eye.z,
        );
        if root.distance(body_point) > species.strike_reach {
            continue;
        }

        // Per animal, because a Stegosaurus and an Allosaurus do very
        // different things to a person — which is the whole reason the species
        // is a component rather than a global.
        //
        // Andrew, 2026-12-14: "herbivores can bite and stomp on hunter if
        // wounded and fighting back." The charge that gets one here is the
        // wounded fight-back; what it does on arrival depends on its size
        // against you. One whose back stands over your head comes down on
        // you; anything smaller bites, as a predator does. Same damage
        // either way — it is the animal's mass, not the verb.
        let bite = species.bite_damage();
        let blow = strike_of(species, root, signals.eye);
        behaviour.strike_in = species.strike_cooldown;
        vitals.health -= bite;
        vitals.last_bite_for = 0.0;
        // A person being mauled is an attack like any other to the herd
        // grazing a hundred metres off.
        attacks.write(Attack {
            at: signals.eye.xz(),
        });

        let a = crate::util::a_or_an(&species.name);
        if vitals.health > 0.0 {
            warn!(
                "{} by {a} {} for {bite:.0} — {:.0} health left of {:.0}, and nothing heals",
                blow.past(),
                species.name,
                vitals.health,
                player_params.max_health,
            );
        } else {
            // DESIGN.md: "death ends the hunt". The session puts up the
            // summary; this records what did it.
            warn!(
                "{} by {a} {}. The hunt is over.",
                blow.killed(),
                species.name
            );
            vitals.killed_by = Some(format!(
                "{} by {a} {}",
                blow.killed().to_lowercase(),
                species.name
            ));
        }

        // One bite per frame, however many animals are in reach: being
        // surrounded should be lethal through the cooldowns, not through two
        // animals connecting on the same tick.
        break;
    }

    if vitals.last_bite_for < f32::MAX {
        vitals.last_bite_for += time.delta_secs();
    }
}

/// Animals killing animals: predation, fights, and the carcasses both leave.
///
/// **Predation** is Andrew's rule of 2026-12-03, extended by him the same day.
/// Originally: "a carnivore could kill a herbivore if it was unaware of the
/// carnivore and the predator could overtake it. Or if it was wounded and
/// unable to get away." Then: "carnivores will prey on herbivores if they can
/// ambush or run down if seen", and "carnivores may prey on other carnivores
/// if they are different species." So three routes to a kill, none automatic:
///
/// 1. **Ambush** — the quarry was head-down and never saw it coming.
/// 2. **The wounded** — it saw, but at half speed could not get away. A
///    strong enough animal still can (Andrew, 2026-12-17), so this is the
///    third route at half the quarry's speed: see [`takes`].
/// 3. **Run down** — it saw and ran, and the hunter is simply faster.
///
/// The third is the newest and it is the one that makes the roster's charge
/// speeds decide the island's food web without anyone scripting it. An
/// Allosaurus at 9.5 m/s runs down a 7.5 m/s Stegosaurus in the open; it
/// cannot catch a 9.8 m/s Triceratops at all and must ambush one. A
/// Tyrannosaurus at 11.0 catches everything that lives here. Nobody wrote
/// "Allosaurus eats Stegosaurus" — it falls out of two numbers, and changing
/// either in the dev panel rewrites the food web live.
///
/// And it means **being alert is a herbivore's survival mechanism** only if it
/// is also fast. An alert slow animal is no longer safe, which is the honest
/// version: that is what being slow costs.
///
/// **A fight** is the other half, and it happens when two carnivores are too
/// close in size for one to simply take the other — including, especially, two
/// of the same species. Andrew: "if two trexes meet each other probably coming
/// together after hearing gunshots or randomly as they transit the island ..
/// they may fight eachother. they may both be wounded during the encounter or
/// one dies after being bitten several times." So a fight is **attritional**
/// where predation is decisive: bites take health off a shared pool and either
/// animal may walk away hurt. That asymmetry is deliberate. Predation needs to
/// stay decisive or the feeding loop never starts; a fight between equals
/// needs to be survivable or the island strips itself of predators.
///
/// Every kill leaves a carcass on whoever made it — **cannibalism included**,
/// Andrew's call — which is what turns a death into *a place the player can
/// learn*, and makes two carnivores meeting the most interesting thing that
/// can happen on an island while you are watching it.
///
/// Not built: the "coming together after hearing gunshots" half. There are no
/// weapons yet. DESIGN.md already specifies gunfire pulling predators 30 m
/// closer from 300 m away, so when weapons land this gets that for free and
/// the fights will cluster where the player has been shooting.
/// How fast an animal can run now: its charge, or half of it wounded
/// ([`BehaviourParams::wounded_speed`]).
pub fn top_speed(charge: f32, wounded: bool, params: &BehaviourParams) -> f32 {
    if wounded {
        charge * params.wounded_speed.clamp(0.0, 1.0)
    } else {
        charge
    }
}

/// Whether a predator that has reached its quarry takes it: if it caught it
/// unaware, or if it is faster than the quarry can run now. The wounded
/// route is the run-down route at half speed, not a route of its own.
/// Andrew, 2026-12-17: "wounded animals move at half speed and if they are
/// strong enough, may still outrun the carnivores". Hurt, a fast animal can
/// still get away from a slow or a hurt predator, and a hurt predator is
/// slower too.
pub fn takes(ambushed: bool, hunter_speed: f32, quarry_speed: f32) -> bool {
    ambushed || hunter_speed > quarry_speed
}

pub fn hunt_the_herd(
    params: Res<BehaviourParams>,
    mut commands: Commands,
    mut attacks: MessageWriter<Attack>,
    mut animals: Query<(
        Entity,
        &Transform,
        &mut Behaviour,
        &Species,
        &mut crate::creatures::Health,
    )>,
) {
    if !params.enabled {
        return;
    }

    // Who is where and what state they are in. Collected first because a bite
    // has to read one animal while writing another.
    struct Contender {
        entity: Entity,
        at: Vec2,
        dangerous: bool,
        kind: u32,
        length: f32,
        reach: f32,
        bite: f32,
        charge: f32,
        /// Unaware *or still being run down from a pounce*. The second is what
        /// carries an ambush through the chase.
        caught_napping: bool,
        /// Already being run down from an earlier pounce, so a pounce this
        /// frame is not news. Without it every frame of a chase would raise a
        /// fresh alarm at the quarry's moving position.
        already_ambushed: bool,
        wounded: bool,
        ready_to_strike: bool,
    }

    let roster: Vec<Contender> = animals
        .iter()
        .map(|(entity, transform, behaviour, species, _)| Contender {
            entity,
            at: transform.translation.xz(),
            dangerous: species.temperament == Temperament::Dangerous,
            kind: Neighbour::kind_of(&species.name),
            length: species.total_length(),
            // Its own reach, because a Stegosaurus and an Allosaurus do not
            // grab from the same distance.
            reach: species.strike_reach,
            bite: species.bite_damage(),
            charge: species.charge_speed,
            caught_napping: behaviour.unaware() || behaviour.ambushed_for > 0.0,
            already_ambushed: behaviour.ambushed_for > 0.0,
            wounded: behaviour.wounded(),
            ready_to_strike: behaviour.strike_in <= 0.0,
        })
        .collect();

    let mut killed: Vec<(Entity, Vec2)> = Vec::new();
    let mut fed: Vec<(Entity, Vec2)> = Vec::new();
    let mut ambushed: Vec<Entity> = Vec::new();
    // Bites landed this frame: who was hit, for how much, and by whom.
    let mut bitten: Vec<(Entity, f32, Entity)> = Vec::new();

    for hunter in roster.iter().filter(|it| it.dangerous) {
        for quarry in &roster {
            if quarry.entity == hunter.entity || killed.iter().any(|(e, _)| *e == quarry.entity) {
                continue;
            }
            // Its own kind is a fight and never a meal-in-waiting; a bigger
            // animal of another species is not something to hunt. Both are
            // sorted out below — this only decides who is even a candidate.
            let same_kind = quarry.kind == hunter.kind;
            let outsized = quarry.length > hunter.length * params.bully_margin;
            if quarry.dangerous && outsized {
                continue;
            }

            let range = hunter.at.distance(quarry.at);

            // **The pounce.** A predator that gets this close while the
            // quarry's head is down has committed, and the quarry is run down
            // from here whether or not it has looked up since. Unawareness is
            // tested now, not at the moment of contact — by then everything is
            // sprinting and alert, which is why the first two builds of this
            // recorded no kills at all.
            if !same_kind && quarry.caught_napping && range <= params.threaten_distance {
                // The moment of the pounce is the attack, as far as the herd
                // is concerned — not the kill, which may never come. A
                // predator bursting out of cover onto a grazing animal is
                // what the rest of them hear.
                if !quarry.already_ambushed && !ambushed.contains(&quarry.entity) {
                    attacks.write(Attack { at: quarry.at });
                }
                ambushed.push(quarry.entity);
            }

            // **Reach between two animals is not reach against the player.**
            // These positions are hip positions, and both bodies stretch
            // several metres forward of them — so two Tyrannosaurus whose hips
            // are nine metres apart are already nose to nose. `strike_reach`
            // was sized against a human, who is a point. Allowing for the
            // quarry's own bulk is what lets a fight happen at all; without it
            // the animals circle at a distance that looks like contact and is
            // not.
            let reach = hunter.reach + quarry.length * BODY_ALLOWANCE;
            if range > reach || !hunter.ready_to_strike {
                continue;
            }

            // **A fight**, when the two are close enough in size that neither
            // simply takes the other — same species always, and different
            // species within the bully margin. Attritional: health off a
            // shared pool, and either may walk away hurt.
            if quarry.dangerous
                && (same_kind || hunter.length <= quarry.length * params.bully_margin)
            {
                bitten.push((quarry.entity, hunter.bite, hunter.entity));
                continue;
            }

            // **Predation**, and it still needs one of the three routes.
            let was_ambushed = quarry.caught_napping || ambushed.contains(&quarry.entity);
            // "Run down if seen": it saw, it ran, and the hunter is faster
            // than it can run now, which wounded is half its speed. An alert
            // animal that is quicker, hurt or not, is not caught at all.
            let hunter_speed = top_speed(hunter.charge, hunter.wounded, &params);
            let quarry_speed = top_speed(quarry.charge, quarry.wounded, &params);
            if !takes(was_ambushed, hunter_speed, quarry_speed) {
                continue;
            }

            killed.push((quarry.entity, quarry.at));
            fed.push((hunter.entity, quarry.at));
            attacks.write(Attack { at: quarry.at });
            info!(
                "A predator took {} at {:.0}, {:.0} — {}",
                if quarry.dangerous {
                    "a smaller carnivore"
                } else {
                    "a herbivore"
                },
                quarry.at.x,
                quarry.at.y,
                if was_ambushed {
                    "it never saw it coming"
                } else if quarry.wounded {
                    "it was wounded and could not get away"
                } else {
                    "it was simply slower"
                },
            );
            break;
        }
    }

    // The head start, carried through the chase. A quarry that was pounced on
    // stays catchable for a few seconds even once it is running, which is what
    // makes "could overtake it" a real contest: a fast predator closes the gap
    // inside the window and a slow one does not.
    for entity in ambushed {
        if let Ok((.., mut behaviour, _, _)) = animals.get_mut(entity) {
            behaviour.ambushed_for = params.ambush_seconds;
        }
    }

    // Fight damage, applied after the reading pass. A bite also puts the
    // biter's own cooldown on, so being surrounded is lethal through the
    // cooldowns rather than through everything connecting on one tick.
    for (target, damage, biter) in bitten {
        if let Ok((_, _, mut behaviour, species, _)) = animals.get_mut(biter) {
            behaviour.strike_in = species.strike_cooldown;
        }
        let Ok((_, at, mut behaviour, species, mut health)) = animals.get_mut(target) else {
            continue;
        };
        health.current -= damage;
        // Two carnivores tearing at each other is as loud as a kill, and the
        // herd does not wait to see who wins.
        attacks.write(Attack {
            at: at.translation.xz(),
        });
        // **Wounded, and therefore furious.** The same flag the player's shots
        // set, so a predator mauled by another predator is exactly as
        // dangerous to the hunter as one the hunter shot — which is the point
        // of a single shared health pool.
        behaviour.wounded_for = params.wounded_seconds;

        if health.alive() {
            info!(
                "Two carnivores are fighting at {:.0}, {:.0} — a {} is down to {:.0}% ",
                at.translation.x,
                at.translation.z,
                species.name,
                health.fraction() * 100.0,
            );
        } else {
            let spot = at.translation.xz();
            info!(
                "A {} was killed by its own kind at {:.0}, {:.0}",
                species.name, spot.x, spot.y,
            );
            killed.push((target, spot));
            fed.push((biter, spot));
        }
    }

    for (entity, at) in killed {
        // Down where it fell, on its side — a carcass you can see, which is
        // where the predator will be coming back to.
        crate::creatures::fell(
            &mut commands,
            entity,
            crate::creatures::Body {
                captured: false,
                claimed: true,
            },
        );
        let _ = at;
    }

    for (entity, carcass) in fed {
        if let Ok((.., mut behaviour, _, _)) = animals.get_mut(entity) {
            behaviour.carcass = Some(carcass);
            behaviour.meals_left = params.carcass_meals;
            // Straight to the kill: it has just made it and it is standing on
            // it.
            behaviour.hungry_in = 0.0;
        }
    }
}

/// Every herbivore that hears an attack breaks and runs.
///
/// Reads the [`Attack`]s raised this frame and puts every benign animal
/// within [`BehaviourParams::alarm_radius`] into [`Scatter::Running`] from the
/// nearest one. Herbivores only: a predator hearing a kill is hearing a meal
/// being taken, which is a different rule and not one Andrew has given.
///
/// **By radius, not through the senses.** An attack is not a scent drifting
/// on the wind or a rustle in the brush that a gale can cover — it is the
/// loudest thing an animal does, close by. Running it through perception
/// would have meant a herd fifty metres downwind of a kill in a gale grazing
/// on regardless, which is the wrong answer and also one nobody would ever
/// notice was happening.
pub fn raise_the_alarm(
    params: Res<BehaviourParams>,
    mut attacks: MessageReader<Attack>,
    mut animals: Query<(&Transform, &mut Behaviour, &Species)>,
) {
    let sites: Vec<Vec2> = attacks.read().map(|attack| attack.at).collect();
    if sites.is_empty() || !params.enabled {
        return;
    }

    let mut scattered = 0usize;
    for (transform, mut behaviour, species) in &mut animals {
        if species.temperament != Temperament::Benign {
            continue;
        }
        let here = transform.translation.xz();
        let Some(site) = sites
            .iter()
            .copied()
            .filter(|site| here.distance(*site) <= params.alarm_radius)
            .min_by(|a, b| here.distance(*a).total_cmp(&here.distance(*b)))
        else {
            continue;
        };
        // Not news if it is already running from much the same spot: a fight
        // is a bite every few seconds from two animals circling one place,
        // and restarting the cap on each one would let a long fight hold a
        // herd in flight indefinitely.
        if let Scatter::Running { from, .. } = behaviour.scatter
            && from.distance(site) < 20.0
        {
            continue;
        }
        behaviour.alarmed_by(site, &params, here);
        scattered += 1;
    }

    if scattered > 0 {
        info!(
            "An attack at {:.0}, {:.0} scattered {scattered} herbivore{}",
            sites[0].x,
            sites[0].y,
            if scattered == 1 { "" } else { "s" },
        );
    }
}

/// A big animal at the foot of the hunter's tree shakes it, until they fall.
///
/// Andrew, 2026-12-03: "large dinos can shake the tree and make you fall out."
/// The shake builds over [`ClimbParams::shake_seconds`](crate::player::ClimbParams)
/// and the tree visibly sways harder as it does, so the fall is something the
/// player watches coming; with nothing shaking, it eases off again. What it
/// leaves them is the worst position in the game — on the ground, hurt and
/// stunned, at the feet of the animal that put them there — which is why the
/// right answer to a Tyrannosaurus is never the tree.
pub fn shake_the_tree(
    time: Res<Time>,
    params: Res<BehaviourParams>,
    climb_params: Res<crate::player::ClimbParams>,
    signals: Res<HunterSignals>,
    mut climb: ResMut<crate::player::Climb>,
    mut vitals: ResMut<PlayerVitals>,
    animals: Query<(&Behaviour, &Species)>,
) {
    let dt = time.delta_secs();
    if !signals.treed {
        return;
    }
    let shaking = animals.iter().find(|(behaviour, species)| {
        behaviour.act == Act::Besiege && species.total_length() >= params.shake_length
    });

    match shaking {
        Some((_, species)) => {
            if climb.shaken_for <= 0.0 {
                warn!("A {} is shaking the tree", species.name);
            }
            climb.shaken_for += dt;
            if climb.shaken_for >= climb_params.shake_seconds {
                climb.shaken_out(&climb_params, &mut vitals);
            }
        }
        None => climb.shaken_for = (climb.shaken_for - dt).max(0.0),
    }
}

/// The score of a run from something that **hit** the animal — a dart or a
/// round. Above the gunfire rule's push, which the same shot's report raises
/// when it arrives, after the round, and must not overwrite.
pub const BOLT_SCORE: f32 = 6.6;

/// What one gunshot does to one animal: the step DESIGN.md specifies, or
/// nothing if it is out of earshot. Pure, so the arithmetic — "ten shots bring
/// a predator from the edge of its hearing all the way to you" — is testable.
///
/// A predator's steps **accumulate**: a second shot before it has finished
/// the first step adds thirty metres to where it was already going, rather
/// than restarting from where it stands. Otherwise a burst of fire would be
/// no worse than one shot, which is the opposite of the rule's point.
/// `roll` is 0–1, for where in the push range this animal lands.
pub fn gunfire_errand(
    here: Vec2,
    current: Option<Errand>,
    temperament: Temperament,
    shot: Vec2,
    params: &BehaviourParams,
    roll: f32,
) -> Option<Errand> {
    if here.distance(shot) > params.gunfire_radius {
        return current;
    }
    // Already running from a hit: the shot that hit it is not news.
    if current.is_some_and(|it| it.act == Act::Flee && it.score >= BOLT_SCORE) {
        return current;
    }
    match temperament {
        Temperament::Dangerous => {
            let from = current
                .filter(|it| it.act == Act::Investigate)
                .map_or(here, |it| it.to);
            let step = params.gunfire_pull.min(from.distance(shot));
            Some(Errand {
                to: from + (shot - from).normalize_or_zero() * step,
                act: Act::Investigate,
                // Above hunting the herd and wandering; below anything to do
                // with a hunter it can actually sense. It does not know what
                // you are yet, only where the noise was.
                score: 3.2,
                left: 30.0,
            })
        }
        Temperament::Benign => {
            let away = (here - shot).normalize_or(Vec2::X);
            let distance = params.gunfire_push_min
                + roll * (params.gunfire_push_max - params.gunfire_push_min);
            Some(Errand {
                to: here + away * distance,
                act: Act::Flee,
                // Below a hunter in plain sight and a carnivore at 100 m: a
                // shot is a noise, and those are dangers.
                score: 5.5,
                left: 20.0,
            })
        }
    }
}

/// A shot's report on its way out across the island: what the gunfire rule
/// answers, as it reaches each animal.
pub struct Report {
    at: Vec2,
    /// How far this gun is heard: the rule's radius times its loudness.
    reach: f32,
    /// How far the sound has got so far.
    out: f32,
    /// Which shot of the run this was, for each animal's roll.
    shot: u32,
    /// Who has heard it, so that nobody answers one shot twice.
    heard: Vec<Entity>,
    pulled: u32,
    pushed: u32,
}

/// Every animal in earshot of a gunshot takes its step — **when the report
/// reaches it**, at the speed of sound (Andrew, 2026-12-16). Until then every
/// animal within 300 m answered in the frame the trigger was pulled, so one
/// facing the hunter 100 m off could swing its head clear of a well-aimed
/// round that takes 0.13 s to get there. A round outruns its own report (760
/// m/s against 343), so now the shot lands first, as in life, and the report
/// follows it out: 0.3 s to 100 m, 0.9 s to the rule's 300 m. The speed is
/// the one the hit's thump already waits for
/// ([`crate::audio::AudioParams::speed_of_sound`]), so what the hunter hears
/// and what the island hears cannot disagree.
pub fn hear_gunfire(
    time: Res<Time>,
    params: Res<BehaviourParams>,
    audio: Res<crate::audio::AudioParams>,
    mut shots: MessageReader<crate::weapons::Gunshot>,
    mut animals: Query<(Entity, &Transform, &mut Behaviour, &Species)>,
    mut reports: Local<Vec<Report>>,
    mut fired: Local<u32>,
) {
    for shot in shots.read() {
        *fired = fired.wrapping_add(1);
        reports.push(Report {
            at: shot.at.xz(),
            // A louder gun is heard further off — the heavy semi-auto, the
            // .600 Nitro — and answered the same way by everything that
            // hears it.
            reach: params.gunfire_radius * shot.loudness.max(0.0),
            out: 0.0,
            shot: *fired,
            heard: Vec::new(),
            pulled: 0,
            pushed: 0,
        });
    }
    let travel = audio.speed_of_sound.max(1.0) * time.delta_secs();
    for report in reports.iter_mut() {
        report.out += travel;
        let heard_as = BehaviourParams {
            gunfire_radius: report.reach,
            ..params.clone()
        };
        let front = report.out.min(report.reach);
        for (entity, transform, mut behaviour, species) in &mut animals {
            let here = transform.translation.xz();
            if here.distance(report.at) > front || report.heard.contains(&entity) {
                continue;
            }
            report.heard.push(entity);
            let roll = unit(hash3(behaviour.id, report.shot, 0x6A9F));
            behaviour.errand = gunfire_errand(
                here,
                behaviour.errand,
                species.temperament,
                report.at,
                &heard_as,
                roll,
            );
            match species.temperament {
                Temperament::Dangerous => report.pulled += 1,
                Temperament::Benign => report.pushed += 1,
            }
        }
    }
    // Gone past everything in earshot: said once, for the whole shot.
    reports.retain(|report| {
        if report.out < report.reach {
            return true;
        }
        if report.pulled + report.pushed > 0 {
            info!(
                "Gunshot: {} predator{} drawn {:.0} m closer, {} herbivore{} pushed away",
                report.pulled,
                if report.pulled == 1 { "" } else { "s" },
                params.gunfire_pull,
                report.pushed,
                if report.pushed == 1 { "" } else { "s" },
            );
        }
        false
    });
}

/// A body the player left, smelled on the wind by a predator, becomes that
/// predator's carcass.
///
/// Andrew, 2026-12-04: a kill the player leaves attracts predators by smell;
/// a capture does not. So a careless kill is not the end of the problem — it
/// is a feeding site that will have a carnivore at it, and the place to stay
/// away from on the walk back. Uses the same scent rule as the hunter's own:
/// the predator has to be downwind of the body, within the range the wind at
/// the body carries scent, scaled by its nose.
///
/// The first predator to smell it claims it and nobody else comes, for the
/// same reason a predator's own kill is its own: five carnivores converging
/// on one body would make every kill a brawl.
///
/// A capture draws nothing — asleep, not dead — except a recovery's
/// specimen waiting for its ship ([`crate::recovery::Specimen`]): that one is
/// on the wind like a kill, which is what makes holding the site a stand.
pub fn smell_carcasses(
    params: Res<BehaviourParams>,
    field: Res<Heightfield>,
    wind: Res<crate::world::wind::Wind>,
    wind_params: Res<crate::world::wind::WindParams>,
    perception: Res<crate::perception::PerceptionParams>,
    mut bodies: Query<(
        &Transform,
        &mut crate::creatures::Body,
        Has<crate::recovery::Specimen>,
    )>,
    mut predators: Query<(&Transform, &mut Behaviour, &Species)>,
) {
    let flow = wind.flow();
    let plume = perception.plume_half_angle.to_radians().cos();
    for (at, mut body, specimen) in &mut bodies {
        if body.claimed || (body.captured && !specimen) {
            continue;
        }
        let spot = at.translation.xz();
        let carries = wind_params.scent_range(wind_params.speed_at(&field, spot.x, spot.y));
        for (transform, mut behaviour, species) in &mut predators {
            if species.temperament != Temperament::Dangerous || behaviour.carcass.is_some() {
                continue;
            }
            let here = transform.translation.xz();
            let range = carries * species.senses.scent_sensitivity;
            if !crate::perception::scent_reaches(spot, here, flow, plume, range) {
                continue;
            }
            info!(
                "{} {} has smelled the body at {:.0}, {:.0} and is coming to feed",
                if crate::util::a_or_an(&species.name) == "an" {
                    "An"
                } else {
                    "A"
                },
                species.name,
                spot.x,
                spot.y,
            );
            behaviour.carcass = Some(spot);
            behaviour.meals_left = params.carcass_meals.max(1);
            behaviour.hungry_in = 0.0;
            body.claimed = true;
            break;
        }
    }
}

/// Score the options and take the best. The whole of the behaviour rules.
///
/// Returns the act and the goal that serves it. Written as an ordered set of
/// candidates with scores rather than as `if` branches so that adding a
/// behaviour is adding a line, and so the ordering is visible instead of
/// implied by nesting.
#[expect(
    clippy::too_many_arguments,
    reason = "a decision reads everything the animal knows: its own state and \
              temperament, where it is, what its senses have, where the \
              hunter is, and where the other animals are in both directions \
              — the ones it fears and the ones it eats"
)]
fn choose(
    params: &BehaviourParams,
    me: &Neighbour,
    temperament: Temperament,
    behaviour: &Behaviour,
    senses: &Senses,
    signals: &HunterSignals,
    others: &[Neighbour],
    hunt_range: f32,
    health: f32,
    escapes: usize,
) -> (Act, Goal) {
    let here = me.at;
    // Who counts as what, from this animal's point of view. The same list seen
    // four different ways, which is the point of it being one list: "bigger
    // carnivore" and "my own kind" are not categories an animal belongs to,
    // they are relationships it has.
    let prey: Vec<Vec2> = others
        .iter()
        .filter(|it| !it.dangerous)
        .map(|it| it.at)
        .collect();
    let predators: Vec<Vec2> = others
        .iter()
        .filter(|it| it.dangerous && it.kind != me.kind)
        .map(|it| it.at)
        .collect();
    let hunter = signals.present.then(|| signals.eye.xz());
    // Where "home" is for the purpose of idling. Ordinarily its patch — but a
    // scattered animal that is running or waiting must not be quietly towed
    // home by the idle goal, which pulls on anything outside its radius: that
    // would turn "wait until the danger has gone" into "walk straight back to
    // the kill". So until it starts to regroup, home is wherever it is.
    let scattered = matches!(
        behaviour.scatter,
        Scatter::Running { .. } | Scatter::Wary { .. }
    );
    let home = Goal::Hold {
        centre: if scattered { here } else { behaviour.home },
        radius: behaviour.range,
    };

    // Highest score wins. The numbers are relative to each other only, which
    // is why they are not sliders: what matters is the order, and the order is
    // the design.
    let mut best = (0.0f32, Act::Idle, home);
    let mut consider = |score: f32, act: Act, goal: Goal| {
        if score > best.0 {
            best = (score, act, goal);
        }
    };

    // --- Eating ---
    //
    // Weaker than anything else, because an animal stops eating the moment
    // anything happens. That ordering *is* the ambush mechanism: an animal
    // only stays head-down while nothing has reached its senses, so the
    // predator that gets close without being detected finds a stationary,
    // unaware target, and the one that is spotted finds an alert one.
    if behaviour.eating_for > 0.0 {
        match (temperament, behaviour.carcass) {
            // A predator at its own kill. It returns to the same carcass
            // repeatedly, which is what makes a kill a place.
            (Temperament::Dangerous, Some(carcass)) => {
                consider(2.0, Act::Feed, Goal::Approach(carcass))
            }
            (Temperament::Benign, _) => consider(2.0, Act::Graze, home),
            _ => {}
        }
    } else if behaviour.hungry_in <= 0.0 {
        // Hungry. A predator goes to its carcass if it has one; a herbivore
        // simply puts its head down where it stands.
        match (temperament, behaviour.carcass) {
            (Temperament::Dangerous, Some(carcass)) => {
                // Walk back to the kill, then eat. Scored above a plain idle
                // so the trip actually happens.
                let act = if here.distance(carcass) < 4.0 {
                    Act::Feed
                } else {
                    Act::Return
                };
                consider(1.5, act, Goal::Approach(carcass));
            }
            (Temperament::Benign, _) => consider(1.5, Act::Graze, home),
            _ => {}
        }
    }

    // Too far from home. Weakest of the real options: anything happening now
    // matters more than being out of position. Not while scattered: a
    // scattered animal is out of position on purpose, and goes back by
    // regrouping, slowly, once it has decided it is safe to.
    if behaviour.scatter == Scatter::Settled && here.distance(behaviour.home) > behaviour.range {
        consider(1.0, Act::Return, home);
    }

    // --- One step somewhere: a gunshot heard, a dart run from ---
    if let Some(errand) = behaviour.errand {
        consider(errand.score, errand.act, Goal::Approach(errand.to));
    }

    // --- Darted, having seen who did it ---
    //
    // DESIGN.md: a dangerous animal "flees or attacks depending on whether it
    // had seen the hunter before the dart landed" — "seen, it comes for the
    // thing it knows is there". So for the onset it knows, whatever its senses
    // say now, and it comes at a charge. That is what makes stalking matter
    // at the moment of the shot rather than only before it.
    if behaviour.provoked_for > 0.0
        && let Some(hunter) = hunter
    {
        consider(8.6, Act::Charge, Goal::Approach(hunter));
    }

    // --- Wounded ---
    //
    // Andrew, 2026-12-04, closing open question 9: "any wounded animal larger
    // than a polar bear should fight back if it can see its attacker." So:
    //
    // * **Size decides, not species.** Above the polar-bear line every
    //   wounded animal, herbivores included, comes for you. Below it, it
    //   runs — the same line the hit scale uses, so "one round drops it" and
    //   "it will not turn on you" are the same animals.
    // * **Sight, not scent.** Narrower than the see-or-smell rule this
    //   replaced: a wounded animal that can only smell you does not charge.
    //   A predator still stalks on scent for its own reasons; what changes is
    //   that a wounded *herbivore* downwind of you is no threat until it
    //   turns and sees you.
    //
    // Scored above a herbivore's flight and below a predator's committed
    // charge.
    if behaviour.wounded()
        && let Some(hunter) = hunter
    {
        let range = here.distance(hunter);
        if crate::creatures::larger_than_a_polar_bear(me.length) {
            if senses.sees {
                if range <= params.threaten_distance {
                    consider(8.5, Act::Charge, Goal::Approach(hunter));
                } else {
                    consider(6.5, Act::Stalk, Goal::Approach(hunter));
                }
            }
        } else if senses.can_place_hunter() {
            consider(6.5, Act::Flee, Goal::Avoid(hunter));
        }
    }

    // --- The hunter up a tree ---
    //
    // Anything that came for them stops at the trunk and stands there. A big
    // one shakes it ([`shake_the_tree`]); anything else waits, and gives up
    // after `give_up_seconds`. Above every other option, because an animal
    // with its quarry treed in front of it is not doing anything else.
    let comes_for_the_hunter = temperament == Temperament::Dangerous
        || (behaviour.wounded() && crate::creatures::larger_than_a_polar_bear(me.length));
    if signals.treed
        && comes_for_the_hunter
        && senses.can_place_hunter()
        && here.distance(signals.tree_base) <= params.besiege_distance
    {
        consider(9.5, Act::Besiege, Goal::Approach(signals.tree_base));
    }

    match temperament {
        Temperament::Dangerous => {
            // --- The pecking order ---
            //
            // Andrew, 2026-12-03, asked what a smaller carnivore does when it
            // meets a bigger one and answered it himself, in three parts:
            // "random due to environment. if the smaller is trapped by
            // environment it will fight until it escapes. if there were a
            // number/pack of velociraptors hunting they may attack a larger
            // carnivore. what ever is bigger than a trex .. everything flees
            // from it."
            //
            // So the default is flight, with two exceptions and one override —
            // and the shape of that is worth more than the rule itself,
            // because the exceptions are both *situations* rather than
            // temperaments. The same Allosaurus runs or fights depending on
            // where it is standing and who is with it, which is the difference
            // between an animal and a difficulty setting.
            let bigger = others
                .iter()
                .filter(|it| {
                    it.dangerous
                        && it.kind != me.kind
                        && it.length > me.length * params.bully_margin
                })
                .min_by(|a, b| here.distance(a.at).total_cmp(&here.distance(b.at)));

            if let Some(threat) = bigger
                && here.distance(threat.at) < params.scatter_radius
            {
                // Apex: nothing applies, everything runs. The one absolute in
                // the rule, and the reason it is absolute is readability — the
                // player must be able to trust that when the island empties
                // ahead of something, it is the worst thing on it.
                let apex = threat.length > params.apex_length;
                // Trapped. Read off the terrain through the same candidate fan
                // the steering uses, so the ground that corners an animal is
                // the same ground that corners the player.
                let cornered = !apex && escapes == 0;
                // Enough of us. No species that mobs exists yet — the small
                // fast ones are still to come — so this is a rule waiting for
                // its animals.
                let pack = !apex
                    && others
                        .iter()
                        .filter(|it| {
                            it.kind == me.kind && here.distance(it.at) < params.pack_radius
                        })
                        .count()
                        + 1
                        >= params.pack_courage;

                if cornered || pack {
                    // It fights. Scored above plain flight, below breaking off
                    // when badly hurt, and below anything to do with the
                    // hunter.
                    let range = here.distance(threat.at);
                    if range <= threat.length {
                        consider(7.8, Act::Charge, Goal::Approach(threat.at));
                    } else {
                        consider(7.8, Act::Threaten, home);
                    }
                } else {
                    consider(7.5, Act::Flee, Goal::Avoid(threat.at));
                }
            }

            // --- Squaring up to an equal ---
            //
            // "If two trexes meet each other probably coming together after
            // hearing gunshots or randomly as they transit the island .. they
            // may fight eachother."
            //
            // Without this nothing ever happens: two matched carnivores twenty
            // metres apart have no reason to close, so the fight rules below
            // are unreachable and the first `--clash-test` run duly reported
            // two Tyrannosaurus standing around being idle. A fight needs a
            // *motive*, and that is what this is.
            //
            // Scored **below everything to do with the hunter**, because a
            // human is the more interesting meal and the one the player cares
            // about, and **above hunting the herd**, because a rival in your
            // face outranks a herbivore on the horizon. Also gated on not
            // already being hurt: an animal below the retreat threshold is
            // trying to leave, not to start something.
            //
            // **Who fights is decided per pair**, Andrew 2026-12-04: within
            // 50 m and seen or smelled, 40% of pairs fight and the rest go
            // their separate ways — 65% for Tyrannosaurus and larger. See
            // [`pair_fights`].
            if health >= params.retreat_health
                && let Some(rival) = others
                    .iter()
                    .filter(|it| {
                        it.is_a_rival_of(me, params) && it.noticed && pair_fights(me, it, params)
                    })
                    .min_by(|a, b| here.distance(a.at).total_cmp(&here.distance(b.at)))
            {
                // Close fast, then slow down — and the slowing down is not
                // flavour, it is the only way this works at all.
                //
                // The first build charged all the way in, and `--clash-test`
                // showed two Tyrannosaurus orbiting each other for a full
                // minute at a distance that oscillated 21 → 9 → 22 m without a
                // single bite landing. Two animals closing at 11 m/s each have
                // a turn circle far wider than the 4 m one of them needs to
                // reach the other, so they overshoot, loop, and overshoot
                // again for ever. A stationary player is easy to hit; another
                // charging animal is not.
                //
                // There is no telegraph either way. The warning exists to give
                // the *player* a window with no weapon in their hands; a
                // Tyrannosaurus does not owe another Tyrannosaurus one.
                let act = if here.distance(rival.at) > params.threaten_distance {
                    Act::Charge
                } else {
                    Act::Stalk
                };
                consider(4.5, act, Goal::Approach(rival.at));
            }

            // --- Breaking off a fight ---
            //
            // "Once the trex hits 50 percent life it will attempt to flee."
            // Universal across the carnivores, and scored in the same tier as
            // the pecking order because it is the same act: getting away from
            // another animal.
            //
            // **Deliberately below the wounded-animal charge at the hunter**,
            // which sits at 8.5. Andrew's very next sentence was "wounded
            // carnivores do not flee the hunter if they can see/smell the
            // hunter", so a mauled predator that has you breaks off from
            // everything *except* you. The consequence is the best thing in
            // this whole section: a half-dead Allosaurus fixated on the player
            // while a Tyrannosaurus closes on it from behind, and the player
            // has to decide whether to run or let it happen.
            if health < params.retreat_health
                && let Some(rival) = others
                    .iter()
                    .filter(|it| it.is_a_rival_of(me, params))
                    .min_by(|a, b| here.distance(a.at).total_cmp(&here.distance(b.at)))
                && here.distance(rival.at) < params.scatter_radius
            {
                // **Above the cornered stand at 7.8**, and the first build had
                // it below. `--clash-test` showed what that costs: two
                // Allosaurus fought each other from 100% to dead — 84, 68, 52,
                // 36, 20, 4 — while both were scored as standing their ground
                // against the Tyrannosaurus bearing down on them. They were
                // facing the wrong threat. Being cornered makes an *unhurt*
                // animal fight; once it is losing badly it tries to get out
                // regardless, and if it really is cornered the attempt fails
                // and it dies anyway, which is the right outcome rather than a
                // special case.
                consider(8.0, Act::Flee, Goal::Avoid(rival.at));
            }

            // Scent on the wind tells a predator where a meal is, and it
            // closes rather than leaving. DESIGN.md calls this the inversion
            // that makes wind worth reading in both directions.
            if let Some(hunter) = hunter {
                if senses.sees {
                    consider(6.0, Act::Stalk, Goal::Approach(hunter));
                } else if senses.smells {
                    consider(5.0, Act::Stalk, Goal::Approach(hunter));
                } else if senses.hears {
                    // A sound gives a direction, not a target — so it
                    // investigates, and it is the weakest of the three.
                    consider(3.0, Act::Investigate, Goal::Approach(hunter));
                } else if let Some(last) = senses.last_known {
                    // Lost them. Keep going to where they were, which is what
                    // makes breaking contact a thing the player has to do
                    // rather than a thing that happens.
                    consider(2.0, Act::Investigate, Goal::Approach(last.xz()));
                }

                // --- Committing to an attack ---
                //
                // Three states in sequence, and the order of these scores is
                // the whole sequence: close, warn, charge. Each outranks the
                // stalk it grew out of, and a charge already begun outranks a
                // fresh warning so that an animal cannot stutter between them.
                //
                // All of it requires `can_place_hunter` — see or smell, not
                // hear. An animal should not commit to a charge at something
                // it only heard, which is also exactly the wounded-animal rule
                // DESIGN.md states, arrived at from the other direction.
                if senses.can_place_hunter() {
                    let range = here.distance(hunter);

                    // Mid-warning. Holds position: the point of a telegraph is
                    // that it is not also an approach.
                    if behaviour.threatening_for > 0.0 {
                        consider(8.0, Act::Threaten, home);
                    } else if range <= params.threaten_distance {
                        // In range and not yet warned, so warn.
                        consider(7.0, Act::Threaten, home);
                    }

                    // Warning given and still able to place them: come.
                    if behaviour.threatening_for <= 0.0 && behaviour.warned {
                        consider(9.0, Act::Charge, Goal::Approach(hunter));
                    }
                }
            }

            // --- Hunting the herd ---
            //
            // Without this a predator only ever kills prey it happens to walk
            // into, which is almost never — so no kill, no carcass, and the
            // whole feeding loop never starts. A hungry predator with no
            // carcass of its own goes looking.
            //
            // Scored below everything to do with the hunter: a human is the
            // more interesting meal and the one the player cares about. And
            // scored above idling, so a predator with nothing else on is
            // always working.
            //
            // **Prey detection is distance only** — no cone, no occlusion.
            // A deliberate simplification: full creature-on-creature
            // perception is a refinement, and what the rule needs is that a
            // predator notices prey at all.
            if behaviour.carcass.is_none()
                && !senses.can_place_hunter()
                && let Some(target) = nearest(here, &prey)
                && here.distance(target) <= hunt_range
            {
                // **It runs at prey; it creeps at people.** A stalk is 2.3 m/s
                // and that is right for a human, who can see it coming and
                // whose attention is the thing being managed. Against a
                // herbivore it is hopeless: an alert animal bolts at 100 m, so
                // the predator has to cross most of that *inside* a twelve-
                // second graze or the head comes up and the chance is gone.
                // At a stalk that takes forty seconds; at a charge it takes
                // nine.
                //
                // `--predation-test` spent three runs failing on this, with
                // predators trailing 1.1 m behind prey they could never catch.
                consider(2.5, Act::Charge, Goal::Approach(target));
            }
        }
        Temperament::Benign => {
            // Still running from something decided earlier — from *that*,
            // not from wherever the hunter happens to have been last.
            if behaviour.committed_for > 0.0 {
                let from = behaviour
                    .fled_from
                    .or(senses.last_known.map(|at| at.xz()))
                    .unwrap_or(here);
                consider(5.0, Act::Flee, Goal::Avoid(from));
            }

            // --- The scatter on an attack ---
            //
            // Andrew: herbivores "scatter up to 500 m on an actual attack".
            // Scored above the hunter in sight (6.0) — something is being
            // eaten, and a human at 30 m is the lesser problem — and just
            // below a carnivore inside 100 m (7.0), so an animal running from
            // a kill that meets a second predator on the way swerves round it
            // rather than through it.
            match behaviour.scatter {
                // Boxed in and taking the way out it found: towards that, even
                // where it runs back past the attack for a while.
                Scatter::Running { via: Some(gap), .. } => {
                    consider(6.8, Act::Flee, Goal::Approach(gap));
                }
                Scatter::Running { from, distance, .. } if here.distance(from) < distance => {
                    consider(6.8, Act::Flee, Goal::Avoid(from));
                }
                // And back again. Above wandering and going home, below
                // grazing, so it stops to eat on the way — which is what makes
                // the regroup *slow* without a separate slowness rule.
                Scatter::Regrouping => {
                    consider(
                        1.2,
                        Act::Regroup,
                        Goal::Hold {
                            centre: behaviour.home,
                            radius: behaviour.range,
                        },
                    );
                }
                _ => {}
            }

            if let Some(hunter) = hunter {
                // Seen: break and run, as far as this individual runs.
                if senses.sees && here.distance(hunter) < behaviour.flee_distance {
                    consider(6.0, Act::Flee, Goal::Avoid(hunter));
                } else if senses.smells || senses.hears {
                    // Smelled or heard: walk off, keeping distance. "The
                    // player who announces themselves does not lose the
                    // animal, but loses the shot."
                    consider(4.0, Act::Withdraw, Goal::Avoid(hunter));
                }
            }

            // And scatter from any carnivore within the scatter radius —
            // proximity, not provocation, so a predator crossing the island
            // pushes a bow wave of fleeing animals ahead of it.
            //
            // **Unless its head is down.** A feeding animal notices at a
            // fraction of that distance, which is the whole of Andrew's
            // "unaware" clause and the only reason an ambush can ever work:
            // with the full radius applied while grazing, a grazing animal
            // bolts long before anything reaches it and no unwounded animal is
            // ever catchable. That is not a hypothetical — it is what the
            // first build did, and `--predation-test` found it.
            let notices_at = if behaviour.eating_for > 0.0 {
                params.scatter_radius * params.grazing_alertness.clamp(0.0, 1.0)
            } else {
                params.scatter_radius
            };
            if let Some(near) = nearest(here, &predators)
                && here.distance(near) < notices_at
            {
                consider(7.0, Act::Flee, Goal::Avoid(near));
            }
        }
    }

    (best.1, best.2)
}

/// Nearest of a set of positions, ignoring anything at zero distance so a
/// creature does not scatter from itself.
fn nearest(from: Vec2, others: &[Vec2]) -> Option<Vec2> {
    others
        .iter()
        .copied()
        .filter(|other| from.distance_squared(*other) > 1.0)
        .min_by(|a, b| {
            from.distance_squared(*a)
                .total_cmp(&from.distance_squared(*b))
        })
}

/// A tally of what the herd is doing, for the dev panel.
#[derive(Clone, Copy, Default, Debug)]
pub struct Activity {
    pub idle: usize,
    pub investigating: usize,
    pub stalking: usize,
    pub fleeing: usize,
    pub withdrawing: usize,
    pub returning: usize,
    pub threatening: usize,
    pub charging: usize,
    pub grazing: usize,
    pub feeding: usize,
    pub regrouping: usize,
    pub besieging: usize,
    pub trailing: usize,
}

impl Activity {
    pub fn tally<'a>(acts: impl Iterator<Item = &'a Behaviour>) -> Self {
        let mut tally = Self::default();
        for behaviour in acts {
            match behaviour.act {
                Act::Idle => tally.idle += 1,
                Act::Investigate => tally.investigating += 1,
                Act::Stalk => tally.stalking += 1,
                Act::Flee => tally.fleeing += 1,
                Act::Withdraw => tally.withdrawing += 1,
                Act::Return => tally.returning += 1,
                Act::Threaten => tally.threatening += 1,
                Act::Charge => tally.charging += 1,
                Act::Graze => tally.grazing += 1,
                Act::Feed => tally.feeding += 1,
                Act::Regroup => tally.regrouping += 1,
                Act::Besiege => tally.besieging += 1,
                Act::Trail => tally.trailing += 1,
            }
        }
        tally
    }

    /// One line, naming only what is actually happening.
    pub fn summary(&self) -> String {
        let counts = [
            ("idle", self.idle),
            ("investigating", self.investigating),
            ("stalking", self.stalking),
            ("fleeing", self.fleeing),
            ("withdrawing", self.withdrawing),
            ("returning", self.returning),
            ("threatening", self.threatening),
            ("charging", self.charging),
            ("grazing", self.grazing),
            ("feeding", self.feeding),
            ("regrouping", self.regrouping),
            ("at the tree", self.besieging),
            ("on a blood trail", self.trailing),
        ];
        let active: Vec<String> = counts
            .iter()
            .filter(|(_, n)| *n > 0)
            .map(|(name, n)| format!("{n} {name}"))
            .collect();

        if active.is_empty() {
            "no animals".to_string()
        } else {
            active.join("  ·  ")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Andrew, 2026-12-14: "herbivores can bite and stomp on hunter if
    /// wounded and fighting back." Through the real system: a charging
    /// Triceratops in reach hurts the hunter and stomps, a charging
    /// Pachycephalosaurus — its back below a standing hunter's eye — bites,
    /// and each records what killed them in its own words.
    #[test]
    fn a_herbivore_fighting_back_stomps_or_bites_the_hunter() {
        for (species, blow) in [
            (crate::creatures::Species::triceratops(), Blow::Stomp),
            (crate::creatures::Species::pachycephalosaurus(), Blow::Bite),
        ] {
            assert_eq!(species.temperament, Temperament::Benign);
            let mut app = App::new();
            let signals = HunterSignals::standing_at(Vec3::Y * 1.7);
            let eye = signals.eye;
            app.init_resource::<Time>()
                .init_resource::<PlayerParams>()
                .insert_resource(signals)
                .insert_resource(crate::player::PlayerVitals {
                    health: 1.0,
                    ..default()
                })
                .add_message::<Attack>()
                .add_systems(Update, strike_the_hunter);
            let mut behaviour = individual(&BehaviourParams::default(), Vec2::ZERO);
            behaviour.act = Act::Charge;
            behaviour.strike_in = 0.0;
            let hips = Vec3::new(0.0, species.leg_length, species.strike_reach * 0.5);
            assert_eq!(strike_of(&species, hips, eye), blow, "{}", species.name);
            app.world_mut().spawn((
                Transform::from_translation(hips),
                behaviour,
                senses(false, false, true, Vec2::ZERO),
                species.clone(),
            ));
            app.update();

            let vitals = app.world().resource::<crate::player::PlayerVitals>();
            assert!(vitals.health <= 0.0, "{} did no harm", species.name);
            let cause = vitals.killed_by.clone().unwrap_or_default();
            let word = match blow {
                Blow::Stomp => "trampled",
                Blow::Bite => "killed",
            };
            assert_eq!(cause, format!("{word} by a {}", species.name));
        }
    }

    fn senses(smells: bool, hears: bool, sees: bool, at: Vec2) -> Senses {
        Senses {
            smells,
            hears,
            sees,
            last_known: Some(Vec3::new(at.x, 0.0, at.y)),
            since_detection: Some(0.0),
        }
    }

    fn hunter_at(at: Vec2) -> HunterSignals {
        HunterSignals::standing_at(Vec3::new(at.x, 2.0, at.y))
    }

    fn individual(params: &BehaviourParams, home: Vec2) -> Behaviour {
        Behaviour::roll(params, home, 0)
    }

    /// [`choose`] in the shape it had before the roster: a lone animal at full
    /// health with somewhere to run, and the two position slices these tests
    /// were written against.
    ///
    /// A wrapper rather than a rewrite of every call, because these tests are
    /// about the rules they were written for and not about the pecking order.
    /// The neighbours it fabricates are deliberately **the same length as the
    /// animal under test**, so none of them is "bigger" and the pecking order
    /// stays out of the way — the tests that exercise *that* build their own
    /// neighbours and call `choose` directly.
    #[expect(
        clippy::too_many_arguments,
        reason = "it is a shim for a function with that many arguments"
    )]
    fn decide(
        params: &BehaviourParams,
        temperament: Temperament,
        here: Vec2,
        behaviour: &Behaviour,
        senses: &Senses,
        signals: &HunterSignals,
        predators: &[Vec2],
        prey: &[Vec2],
        sight: f32,
    ) -> (Act, Goal) {
        let me = Neighbour {
            at: here,
            length: 9.0,
            dangerous: temperament == Temperament::Dangerous,
            kind: Neighbour::kind_of("Subject"),
            id: 0,
            noticed: false,
        };
        // Nobody has *noticed* anybody, so the squaring-up rule stays out of
        // the way of tests that are not about it.
        let others: Vec<Neighbour> = predators
            .iter()
            .enumerate()
            .map(|(n, at)| Neighbour {
                at: *at,
                length: 9.0,
                dangerous: true,
                kind: Neighbour::kind_of("Other predator"),
                id: 1 + n as u32,
                noticed: false,
            })
            .chain(prey.iter().enumerate().map(|(n, at)| Neighbour {
                at: *at,
                length: 9.0,
                dangerous: false,
                kind: Neighbour::kind_of("Other prey"),
                id: 100 + n as u32,
                noticed: false,
            }))
            .collect();

        choose(
            params,
            &me,
            temperament,
            behaviour,
            senses,
            signals,
            &others,
            sight,
            1.0,
            usize::MAX,
        )
    }

    /// The inversion the islands turn on: the same detection that sends prey
    /// away brings a predator in. If these two ever agreed, the wind would
    /// stop being worth reading in both directions and the whole mechanic
    /// would collapse into "stay hidden".
    #[test]
    fn scent_pulls_a_predator_in_and_pushes_prey_away() {
        let params = BehaviourParams::default();
        let here = Vec2::ZERO;
        let hunter = Vec2::new(60.0, 0.0);
        let behaviour = individual(&params, here);
        let detected = senses(true, false, false, hunter);

        let (act, goal) = decide(
            &params,
            Temperament::Dangerous,
            here,
            &behaviour,
            &detected,
            &hunter_at(hunter),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Stalk);
        assert_eq!(goal, Goal::Approach(hunter));

        let (act, goal) = decide(
            &params,
            Temperament::Benign,
            here,
            &behaviour,
            &detected,
            &hunter_at(hunter),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Withdraw, "prey smelling the hunter moves off");
        assert_eq!(goal, Goal::Avoid(hunter));
    }

    /// Being *seen* is the panic case for prey, and it has to outrank being
    /// smelled — a withdrawal is a lost shot, a flight is a lost animal.
    #[test]
    fn prey_flees_on_sight_and_only_withdraws_from_scent() {
        let params = BehaviourParams::default();
        let here = Vec2::ZERO;
        let hunter = Vec2::new(30.0, 0.0);
        let behaviour = individual(&params, here);

        let (act, _) = decide(
            &params,
            Temperament::Benign,
            here,
            &behaviour,
            &senses(true, true, true, hunter),
            &hunter_at(hunter),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Flee, "seen at 30 m, it runs");

        // Seen from beyond this individual's flight distance, it is unmoved by
        // sight alone — DESIGN.md's "some may not run far", from the other end.
        let distant = Vec2::new(behaviour.flee_distance + 50.0, 0.0);
        let (act, _) = decide(
            &params,
            Temperament::Benign,
            here,
            &behaviour,
            &senses(false, false, true, distant),
            &hunter_at(distant),
            &[],
            &[],
            120.0,
        );
        assert_ne!(act, Act::Flee, "seen from far off, it holds");
    }

    /// Prey scatters from a carnivore within 100 m on proximity alone, and
    /// that beats everything the hunter is doing — a Tyrannosaur at 90 m is a
    /// bigger problem than a human at 30.
    #[test]
    fn a_carnivore_within_the_scatter_radius_outranks_the_hunter() {
        let params = BehaviourParams::default();
        let here = Vec2::ZERO;
        let hunter = Vec2::new(30.0, 0.0);
        let predator = Vec2::new(0.0, params.scatter_radius - 10.0);
        let behaviour = individual(&params, here);

        let (act, goal) = decide(
            &params,
            Temperament::Benign,
            here,
            &behaviour,
            &senses(false, false, true, hunter),
            &hunter_at(hunter),
            &[predator],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Flee);
        assert_eq!(goal, Goal::Avoid(predator), "it runs from the predator");

        // The same predator just outside the radius leaves it to deal with the
        // hunter instead.
        let far = Vec2::new(0.0, params.scatter_radius + 40.0);
        let (_, goal) = decide(
            &params,
            Temperament::Benign,
            here,
            &behaviour,
            &senses(false, false, true, hunter),
            &hunter_at(hunter),
            &[far],
            &[],
            120.0,
        );
        assert_eq!(goal, Goal::Avoid(hunter));
    }

    /// **Larger than a polar bear and it sees you: it fights back. Smaller,
    /// it runs. Smell alone is not enough.** Andrew, 2026-12-04, closing open
    /// question 9.
    #[test]
    fn a_wounded_animal_fights_back_by_size_and_only_on_sight() {
        let params = BehaviourParams::default();
        let here = Vec2::ZERO;
        let hunter = Vec2::new(6.0, 0.0);
        let mut behaviour = individual(&params, here);
        behaviour.wounded_for = params.wounded_seconds;
        let wounded = |length: f32, sensed: &Senses| {
            let me = Neighbour {
                at: here,
                length,
                dangerous: false,
                kind: Neighbour::kind_of("Subject"),
                id: 0,
                noticed: false,
            };
            choose(
                &params,
                &me,
                Temperament::Benign,
                &behaviour,
                sensed,
                &hunter_at(hunter),
                &[],
                120.0,
                0.4,
                usize::MAX,
            )
        };

        let seen = senses(false, false, true, hunter);
        let smelled = senses(true, false, false, hunter);

        let (act, goal) = wounded(9.0, &seen);
        assert_eq!(act, Act::Charge, "a big wounded animal that sees you comes");
        assert_eq!(goal, Goal::Approach(hunter));

        let (act, _) = wounded(9.0, &smelled);
        assert_ne!(act, Act::Charge, "smelling you is not seeing its attacker");

        let (act, goal) = wounded(2.0, &seen);
        assert_eq!(
            act,
            Act::Flee,
            "below polar-bear size a wounded animal runs"
        );
        assert_eq!(goal, Goal::Avoid(hunter));
    }

    /// Up a tree: a predator that has come for you stops at the trunk and
    /// stands there; a herbivore minding its own business does not.
    #[test]
    fn a_predator_stops_at_the_foot_of_the_hunters_tree() {
        let params = BehaviourParams::default();
        let tree = Vec2::new(4.0, 0.0);
        let mut treed = hunter_at(tree);
        treed.eye.y = 6.0;
        treed.treed = true;
        treed.tree_base = tree;
        let behaviour = individual(&params, Vec2::ZERO);
        let seen = senses(false, false, true, tree);

        let (act, goal) = decide(
            &params,
            Temperament::Dangerous,
            Vec2::ZERO,
            &behaviour,
            &seen,
            &treed,
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Besiege);
        assert_eq!(goal, Goal::Approach(tree));
        assert_eq!(
            Act::Besiege.speed(&Species::tyrannosaurus()),
            0.0,
            "and it has to stand there, or it orbits the trunk",
        );

        let (act, _) = decide(
            &params,
            Temperament::Benign,
            Vec2::ZERO,
            &behaviour,
            &seen,
            &treed,
            &[],
            &[],
            120.0,
        );
        assert_ne!(
            act,
            Act::Besiege,
            "an unhurt herbivore has no business there"
        );

        // The rule that makes the tree mean something: the animals that can
        // shake it are the big ones, and the Allosaurus is not one of them.
        assert!(Species::tyrannosaurus().total_length() >= params.shake_length);
        assert!(Species::allosaurus().total_length() < params.shake_length);
    }

    /// A predator that has lost the hunter goes to where they were, rather
    /// than forgetting instantly. Breaking contact has to be something the
    /// player does, not something that happens the moment they step behind a
    /// rock.
    #[test]
    fn a_predator_that_loses_the_hunter_searches_the_last_place() {
        let params = BehaviourParams::default();
        let here = Vec2::ZERO;
        let hunter = Vec2::new(120.0, 0.0);
        let behaviour = individual(&params, here);

        let lost = Senses {
            smells: false,
            hears: false,
            sees: false,
            last_known: Some(Vec3::new(40.0, 0.0, 10.0)),
            since_detection: Some(2.0),
        };
        let (act, goal) = decide(
            &params,
            Temperament::Dangerous,
            here,
            &behaviour,
            &lost,
            &hunter_at(hunter),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Investigate);
        assert_eq!(goal, Goal::Approach(Vec2::new(40.0, 10.0)));

        // Having never known anything, it minds its own business.
        let (act, _) = decide(
            &params,
            Temperament::Dangerous,
            here,
            &behaviour,
            &Senses::default(),
            &hunter_at(hunter),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Idle);
    }

    /// Flight distance is rolled per animal, not per species. A single value
    /// would make every encounter with a species play identically, which
    /// DESIGN.md calls out specifically.
    #[test]
    fn individuals_run_different_distances() {
        let params = BehaviourParams::default();
        let distances: Vec<f32> = (0..25)
            .map(|index| Behaviour::roll(&params, Vec2::ZERO, index).flee_distance)
            .collect();

        for distance in &distances {
            assert!(
                (params.flee_distance_min..=params.flee_distance_max).contains(distance),
                "{distance} is outside the species range",
            );
        }

        let shortest = distances.iter().copied().fold(f32::MAX, f32::min);
        let longest = distances.iter().copied().fold(f32::MIN, f32::max);
        assert!(
            longest - shortest > (params.flee_distance_max - params.flee_distance_min) * 0.5,
            "25 animals should span the range, got {shortest:.0}-{longest:.0} m",
        );
    }

    /// **The attack sequence: close, warn, charge.** Each step has to follow
    /// the last, and the warning has to actually hold position — a telegraph
    /// that is also an approach is not a telegraph. This is the window the
    /// player gets instead of a weapon, so it is the thing most worth pinning.
    #[test]
    fn a_predator_warns_before_it_charges() {
        let params = BehaviourParams::default();
        let here = Vec2::ZERO;
        let mut behaviour = individual(&params, here);

        // Seen at distance: closing, no warning yet.
        let far = Vec2::new(params.threaten_distance + 40.0, 0.0);
        let (act, _) = decide(
            &params,
            Temperament::Dangerous,
            here,
            &behaviour,
            &senses(false, false, true, far),
            &hunter_at(far),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Stalk, "out of range it stalks");

        // Inside the warning range: it rears up instead of closing.
        let near = Vec2::new(params.threaten_distance - 2.0, 0.0);
        let seen_near = senses(false, false, true, near);
        let (act, goal) = decide(
            &params,
            Temperament::Dangerous,
            here,
            &behaviour,
            &seen_near,
            &hunter_at(near),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Threaten);
        assert_ne!(
            goal,
            Goal::Approach(near),
            "a warning must not also be an approach",
        );
        assert_eq!(
            Act::Threaten.speed(&Species::allosaurus()),
            0.0,
            "and it has to actually stand still",
        );

        // Warning given: now it comes.
        behaviour.warned = true;
        behaviour.threatening_for = 0.0;
        let (act, goal) = decide(
            &params,
            Temperament::Dangerous,
            here,
            &behaviour,
            &seen_near,
            &hunter_at(near),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Charge);
        assert_eq!(goal, Goal::Approach(near));

        // Mid-warning it keeps warning rather than flickering into a charge.
        behaviour.warned = false;
        behaviour.threatening_for = 0.4;
        let (act, _) = decide(
            &params,
            Temperament::Dangerous,
            here,
            &behaviour,
            &seen_near,
            &hunter_at(near),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Threaten);
    }

    /// Nothing commits to an attack on a sound. An animal that charges
    /// something it only heard would make the quiet approach pointless and
    /// would contradict the wounded-animal rule, which is see-or-smell.
    #[test]
    fn a_sound_alone_never_starts_an_attack() {
        let params = BehaviourParams::default();
        let here = Vec2::ZERO;
        let mut behaviour = individual(&params, here);
        behaviour.warned = true;

        let near = Vec2::new(params.threaten_distance - 2.0, 0.0);
        let heard_only = Senses {
            smells: false,
            hears: true,
            sees: false,
            last_known: Some(Vec3::new(near.x, 0.0, near.y)),
            since_detection: Some(0.0),
        };

        let (act, _) = decide(
            &params,
            Temperament::Dangerous,
            here,
            &behaviour,
            &heard_only,
            &hunter_at(near),
            &[],
            &[],
            120.0,
        );
        assert_eq!(
            act,
            Act::Investigate,
            "a rustle at two metres is still only a rustle",
        );
    }

    /// **Grazing is the weakest motive there is, and that is the ambush
    /// mechanism.** Andrew gave grazing and "a carnivore could kill a
    /// herbivore if it was unaware" in consecutive breaths, and they meet
    /// here: an animal only stays head-down while nothing has reached its
    /// senses, so the predator that closes undetected finds a stationary
    /// unaware target and the one that is spotted finds an alert one. If
    /// anything ever outranked grazing in the wrong direction, predation would
    /// silently become either impossible or guaranteed.
    #[test]
    fn anything_at_all_interrupts_a_meal() {
        let params = BehaviourParams::default();
        let here = Vec2::ZERO;
        let hunter = Vec2::new(25.0, 0.0);
        let mut behaviour = individual(&params, here);
        behaviour.eating_for = params.graze_seconds;

        // Nothing happening: head down.
        let (act, _) = decide(
            &params,
            Temperament::Benign,
            here,
            &behaviour,
            &Senses::default(),
            &HunterSignals::default(),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Graze);
        assert!(
            Behaviour { act, ..behaviour }.unaware(),
            "and a grazing animal is an unaware one",
        );

        // The faintest detection ends it. Hearing alone is the weakest thing
        // the senses produce, so if that does not interrupt a meal nothing
        // short of being bitten would.
        let heard = Senses {
            hears: true,
            last_known: Some(Vec3::new(hunter.x, 0.0, hunter.y)),
            since_detection: Some(0.0),
            ..Senses::default()
        };
        let (act, _) = decide(
            &params,
            Temperament::Benign,
            here,
            &behaviour,
            &heard,
            &hunter_at(hunter),
            &[],
            &[],
            120.0,
        );
        assert_ne!(act, Act::Graze, "a noise should lift its head");
    }

    /// **An alert, unhurt animal is not catchable, however close.** This is
    /// the half of Andrew's rule that is easy to lose: reaching prey is not
    /// the same as catching it, and if it were, being alert would stop being a
    /// herbivore's survival mechanism and the 100 m scatter would be
    /// decoration.
    ///
    /// Tested on the predicate the kill reads rather than by running the
    /// system, because what matters is which animals qualify.
    #[test]
    fn only_the_unaware_or_the_wounded_can_be_taken() {
        let params = BehaviourParams::default();
        let mut animal = individual(&params, Vec2::ZERO);

        // Alert and unhurt: safe.
        animal.act = Act::Flee;
        animal.wounded_for = 0.0;
        assert!(!animal.unaware() && !animal.wounded(), "alert and unhurt");

        // Head down: the ambush route.
        animal.act = Act::Graze;
        assert!(animal.unaware(), "a grazing animal is takeable");
        animal.act = Act::Feed;
        assert!(animal.unaware(), "and so is a feeding one");

        // Running, but hurt: the second route, which needs no ambush, for
        // anything faster than what it has left.
        animal.act = Act::Flee;
        animal.wounded_for = params.wounded_seconds;
        assert!(
            !animal.unaware() && animal.wounded(),
            "wounded and running is still takeable",
        );
    }

    /// **Wounded, half speed, and a strong enough animal still gets away.**
    /// Andrew, 2026-12-17: "wounded animals move at half speed and if they
    /// are strong enough, may still outrun the carnivores". The numbers are
    /// the roster's.
    #[test]
    fn a_wounded_animal_runs_at_half_speed_and_may_still_get_away() {
        let params = BehaviourParams::default();
        assert_eq!(params.wounded_speed, 0.5, "half speed, as Andrew gave it");
        let allosaurus = 9.5;
        let (stegosaurus, triceratops, gallimimus) = (7.5, 9.8, 14.0);
        let now = |charge, wounded| top_speed(charge, wounded, &params);
        assert_eq!(now(gallimimus, true), 7.0);

        // Unhurt: the fast escape, the slow are run down.
        assert!(!takes(
            false,
            now(allosaurus, false),
            now(triceratops, false)
        ));
        assert!(takes(
            false,
            now(allosaurus, false),
            now(stegosaurus, false)
        ));
        // Wounded, the Triceratops is run down by what it outran.
        assert!(takes(false, now(allosaurus, false), now(triceratops, true)));
        // But a hurt Allosaurus is slower too, and a hurt Gallimimus, strong
        // enough, still outruns it.
        assert!(!takes(false, now(allosaurus, true), now(gallimimus, true)));
        // Caught unaware, speed does not come into it.
        assert!(takes(true, now(allosaurus, true), now(gallimimus, false)));
    }

    /// A wounded animal attacks whatever it is, which is DESIGN.md's rule in
    /// full — "there is no such thing as a harmless animal once it is
    /// bleeding" — and it only does so while it can see or smell the hunter.
    #[test]
    fn a_wounded_herbivore_comes_for_you_but_only_if_it_knows_where_you_are() {
        let params = BehaviourParams::default();
        let here = Vec2::ZERO;
        let hunter = Vec2::new(6.0, 0.0);
        let mut behaviour = individual(&params, here);
        behaviour.wounded_for = params.wounded_seconds;

        let (act, goal) = decide(
            &params,
            Temperament::Benign,
            here,
            &behaviour,
            &senses(false, false, true, hunter),
            &hunter_at(hunter),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Charge, "a wounded herbivore charges");
        assert_eq!(goal, Goal::Approach(hunter));

        // The same animal that cannot place the hunter does not: it has
        // nowhere to direct the fury.
        let heard_only = Senses {
            hears: true,
            last_known: Some(Vec3::new(hunter.x, 0.0, hunter.y)),
            since_detection: Some(0.0),
            ..Senses::default()
        };
        let (act, _) = decide(
            &params,
            Temperament::Benign,
            here,
            &behaviour,
            &heard_only,
            &hunter_at(hunter),
            &[],
            &[],
            120.0,
        );
        assert_ne!(act, Act::Charge, "a rustle is not a target");
    }

    /// A predator with nothing else on hunts the herd. Without this the
    /// carcass loop never starts: a kill would only happen if a wandering
    /// predator blundered within three metres of a grazing animal.
    #[test]
    fn a_predator_with_nothing_else_on_goes_hunting() {
        let params = BehaviourParams::default();
        let here = Vec2::ZERO;
        let herd = [Vec2::new(60.0, 0.0)];

        let (act, goal) = decide(
            &params,
            Temperament::Dangerous,
            here,
            &individual(&params, here),
            &Senses::default(),
            &HunterSignals::default(),
            &[],
            &herd,
            120.0,
        );
        // A *charge*, not a stalk, even at sixty metres. It creeps at people
        // and runs at herbivores, because an alert herbivore bolts at 100 m
        // and a 2.3 m/s stalk can never cross that inside a graze — which is
        // exactly how the first three `--predation-test` runs failed.
        assert_eq!(act, Act::Charge, "it should run at the herd");
        assert_eq!(goal, Goal::Approach(herd[0]));
        let params_for_speed = Species::allosaurus();
        assert!(
            Act::Charge.speed(&params_for_speed) > Act::Stalk.speed(&params_for_speed) * 3.0,
            "and a charge has to be much faster than a stalk for that to matter",
        );

        // But the hunter outranks the herd: a human is the more interesting
        // meal, and the one the player cares about.
        let hunter = Vec2::new(30.0, 0.0);
        let (_, goal) = decide(
            &params,
            Temperament::Dangerous,
            here,
            &individual(&params, here),
            &senses(true, false, false, hunter),
            &hunter_at(hunter),
            &[],
            &herd,
            120.0,
        );
        assert_eq!(goal, Goal::Approach(hunter), "the hunter comes first");

        // And a predator that already has a carcass does not go looking for
        // another meal: it works through the one it has.
        let mut fed = individual(&params, here);
        fed.carcass = Some(Vec2::new(10.0, 10.0));
        fed.meals_left = params.carcass_meals;
        let (act, _) = decide(
            &params,
            Temperament::Dangerous,
            here,
            &fed,
            &Senses::default(),
            &HunterSignals::default(),
            &[],
            &herd,
            120.0,
        );
        assert_ne!(
            act,
            Act::Stalk,
            "a predator with a kill in hand should not be hunting",
        );
    }

    /// An animal out of position goes home, but anything real outranks it.
    #[test]
    fn going_home_is_the_weakest_motive() {
        let params = BehaviourParams::default();
        let behaviour = individual(&params, Vec2::ZERO);
        let far_out = Vec2::new(behaviour.range + 100.0, 0.0);

        let (act, _) = decide(
            &params,
            Temperament::Dangerous,
            far_out,
            &behaviour,
            &Senses::default(),
            &HunterSignals::default(),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Return, "nothing else to do, so it heads back");

        let hunter = far_out + Vec2::new(40.0, 0.0);
        let (act, _) = decide(
            &params,
            Temperament::Dangerous,
            far_out,
            &behaviour,
            &senses(true, false, false, hunter),
            &hunter_at(hunter),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Stalk, "a meal outranks being out of position");
    }

    /// One carnivore, as a neighbour, with everything the pecking order reads.
    /// Noticed, so that whether it fights is down to the pair roll alone.
    fn carnivore(at: Vec2, length: f32, name: &str, id: u32) -> Neighbour {
        Neighbour {
            at,
            length,
            dangerous: true,
            kind: Neighbour::kind_of(name),
            id,
            noticed: true,
        }
    }

    /// Two ids whose pair roll comes out `fights` at this length. The roll is
    /// a hash, so tests that need a fighting pair or a peaceable one find one
    /// rather than hard-coding ids that would silently change meaning if the
    /// hash or the share moved.
    fn pair_that(fights: bool, length: f32, params: &BehaviourParams) -> (u32, u32) {
        (1..200)
            .map(|b| (0, b))
            .find(|&(a, b)| {
                let one = carnivore(Vec2::ZERO, length, "T", a);
                let two = carnivore(Vec2::ZERO, length, "T", b);
                pair_fights(&one, &two, params) == fights
            })
            .expect("200 pairs should include both answers")
    }

    /// `choose` for a carnivore among other carnivores, which is what the
    /// pecking order is about and what `decide` deliberately cannot express.
    fn decide_among(
        params: &BehaviourParams,
        me: &Neighbour,
        behaviour: &Behaviour,
        others: &[Neighbour],
        health: f32,
        escapes: usize,
    ) -> (Act, Goal) {
        choose(
            params,
            me,
            Temperament::Dangerous,
            behaviour,
            &Senses::default(),
            &HunterSignals::default(),
            others,
            120.0,
            health,
            escapes,
        )
    }

    /// **The pecking order, and both of its exceptions.** Andrew, 2026-12-03,
    /// on a smaller carnivore meeting a bigger one: "random due to
    /// environment. if the smaller is trapped by environment it will fight
    /// until it escapes. if there were a number/pack of velociraptors hunting
    /// they may attack a larger carnivore. what ever is bigger than a trex ..
    /// everything flees from it."
    ///
    /// Four outcomes from one situation, decided by where the animal is
    /// standing and who is with it. That is the whole value of the rule, and
    /// it is also exactly the kind of thing that silently collapses to one
    /// outcome when a score is nudged — all four reduce to "Flee" if the
    /// exceptions stop outranking it, and nothing on screen would say so.
    #[test]
    fn a_smaller_carnivore_runs_unless_it_is_cornered_or_in_a_pack() {
        let params = BehaviourParams::default();
        let here = Vec2::ZERO;
        let behaviour = individual(&params, here);
        // Nine metres of Allosaurus against twelve and a half of
        // Tyrannosaurus: outsized by more than the bully margin.
        let me = carnivore(here, 9.6, "Allosaurus", 0);
        let rex = carnivore(Vec2::new(30.0, 0.0), 12.5, "Tyrannosaurus", 1);

        // Open ground, alone: it runs.
        let (act, goal) = decide_among(&params, &me, &behaviour, &[rex], 1.0, 8);
        assert_eq!(act, Act::Flee, "alone on open ground it should run");
        assert_eq!(goal, Goal::Avoid(rex.at));

        // Cornered: it fights.
        let (act, _) = decide_among(&params, &me, &behaviour, &[rex], 1.0, 0);
        assert_ne!(act, Act::Flee, "trapped, it should stand and fight");

        // In numbers: it fights, even with somewhere to run.
        let mut pack = vec![rex];
        for n in 1..params.pack_courage {
            pack.push(carnivore(
                Vec2::new(n as f32 * 5.0, 5.0),
                9.6,
                "Allosaurus",
                10 + n as u32,
            ));
        }
        let (act, _) = decide_among(&params, &me, &behaviour, &pack, 1.0, 8);
        assert_ne!(act, Act::Flee, "a pack should take it on");

        // **Apex overrides both.** Against something past `apex_length`,
        // neither being trapped nor being a crowd changes the answer.
        let spinosaurus = carnivore(Vec2::new(30.0, 0.0), 15.0, "Spinosaurus", 2);
        let mut crowd = vec![spinosaurus];
        crowd.extend_from_slice(&pack[1..]);
        let (act, _) = decide_among(&params, &me, &behaviour, &crowd, 1.0, 0);
        assert_eq!(
            act,
            Act::Flee,
            "nothing stands up to something bigger than a Tyrannosaurus",
        );
    }

    /// **Breaking off outranks standing your ground, and the hunter outranks
    /// both.** Two of Andrew's sentences meet here and they pull in opposite
    /// directions: "once the trex hits 50 percent life it will attempt to
    /// flee", and immediately after, "wounded carnivores do not flee the
    /// hunter if they can see/smell the hunter".
    ///
    /// So a mauled predator breaks off from everything *except* the player,
    /// and the ordering that produces that is worth pinning: the first build
    /// had the retreat scored below the cornered stand, and `--clash-test`
    /// showed two Allosaurus chewing each other from full health to dead —
    /// 84, 68, 52, 36, 20, 4 — while both were facing the Tyrannosaurus
    /// instead of the animal actually killing them.
    #[test]
    fn a_hurt_carnivore_breaks_off_from_animals_but_never_from_the_hunter() {
        let params = BehaviourParams::default();
        let here = Vec2::ZERO;
        let (a, b) = pair_that(true, 12.5, &params);
        let me = carnivore(here, 12.5, "Tyrannosaurus", a);
        let rival = carnivore(Vec2::new(20.0, 0.0), 12.5, "Tyrannosaurus", b);
        let behaviour = individual(&params, here);
        let hurt = params.retreat_health - 0.1;

        // Healthy: it squares up.
        let (act, goal) = decide_among(&params, &me, &behaviour, &[rival], 1.0, 8);
        assert_eq!(goal, Goal::Approach(rival.at), "healthy, it comes on");
        assert!(
            matches!(act, Act::Charge | Act::Stalk),
            "and closes rather than posturing, got {}",
            act.name(),
        );

        // Below half, and cornered as well — the stronger of the two reasons
        // to stay. It still leaves.
        let (act, goal) = decide_among(&params, &me, &behaviour, &[rival], hurt, 0);
        assert_eq!(act, Act::Flee, "below half health it should break off");
        assert_eq!(goal, Goal::Avoid(rival.at));

        // But with the hunter in sight it comes for the hunter regardless,
        // which is the rule that makes a half-finished kill a mistake.
        let hunter = Vec2::new(8.0, 0.0);
        let mut wounded = individual(&params, here);
        wounded.wounded_for = params.wounded_seconds;
        let (act, goal) = choose(
            &params,
            &me,
            Temperament::Dangerous,
            &wounded,
            &senses(false, false, true, hunter),
            &hunter_at(hunter),
            &[rival],
            120.0,
            hurt,
            8,
        );
        assert_eq!(
            goal,
            Goal::Approach(hunter),
            "a wounded carnivore does not flee the hunter",
        );
        assert_eq!(act, Act::Charge);
    }

    /// **40% of pairs fight; 65% of Tyrannosaurus-sized ones.** Andrew,
    /// 2026-12-04. Measured over many pairs, because the share is the rule —
    /// and the old per-animal flag shows why that matters: a 67% "share" with
    /// either-of-them-is-enough was really 89%, and nothing on screen said so.
    ///
    /// And both animals must reach the same answer, whichever way round they
    /// ask, or one stands there being bitten.
    #[test]
    fn two_rivals_fight_at_the_share_andrew_gave() {
        let params = BehaviourParams::default();
        let share = |length: f32| {
            let mut fights = 0;
            let mut pairs = 0;
            for a in 0..60u32 {
                for b in (a + 1)..60 {
                    let one = carnivore(Vec2::ZERO, length, "Same", a);
                    let two = carnivore(Vec2::ZERO, length, "Same", b);
                    let verdict = pair_fights(&one, &two, &params);
                    assert_eq!(
                        verdict,
                        pair_fights(&two, &one, &params),
                        "the pair {a}, {b} disagree about whether they are fighting",
                    );
                    fights += usize::from(verdict);
                    pairs += 1;
                }
            }
            fights as f32 / pairs as f32
        };

        let allosaurus = share(9.6);
        assert!(
            (allosaurus - 0.40).abs() < 0.05,
            "Allosaurus pairs should fight 40% of the time, got {:.0}%",
            allosaurus * 100.0,
        );
        let rex = share(12.5);
        assert!(
            (rex - 0.65).abs() < 0.05,
            "Tyrannosaurus pairs should fight 65% of the time, got {:.0}%",
            rex * 100.0,
        );
    }

    /// A pair that fights squares up — **only once they have noticed each
    /// other**. A pair that does not goes its separate ways even face to face.
    #[test]
    fn rivals_fight_or_part_only_once_they_have_noticed_each_other() {
        let params = BehaviourParams::default();
        let here = Vec2::ZERO;
        let behaviour = individual(&params, here);
        let at = Vec2::new(20.0, 0.0);

        let (a, b) = pair_that(true, 12.5, &params);
        let me = carnivore(here, 12.5, "Tyrannosaurus", a);
        let rival = carnivore(at, 12.5, "Tyrannosaurus", b);
        let (_, goal) = decide_among(&params, &me, &behaviour, &[rival], 1.0, 8);
        assert_eq!(goal, Goal::Approach(at), "a fighting pair squares up");

        let unseen = Neighbour {
            noticed: false,
            ..rival
        };
        let (_, goal) = decide_among(&params, &me, &behaviour, &[unseen], 1.0, 8);
        assert_ne!(
            goal,
            Goal::Approach(at),
            "not before it has seen or smelled it"
        );

        let (a, b) = pair_that(false, 12.5, &params);
        let me = carnivore(here, 12.5, "Tyrannosaurus", a);
        let rival = carnivore(at, 12.5, "Tyrannosaurus", b);
        let (_, goal) = decide_among(&params, &me, &behaviour, &[rival], 1.0, 8);
        assert_ne!(
            goal,
            Goal::Approach(at),
            "a peaceable pair goes its separate ways"
        );
    }

    /// **"See or smell them within 50 meters."** Through perception's own
    /// geometry, so the scent rule cannot be restated backwards here.
    #[test]
    fn rivals_notice_each_other_by_sight_or_scent_within_fifty_metres() {
        let field = Heightfield::default();
        let params = BehaviourParams::default();
        let cone = (140.0f32 * 0.5).to_radians().cos();
        let eye = |x: f32, facing: Vec2| Sighted {
            at: Vec3::new(x, 3.0, 0.0),
            facing,
            cone_cosine: cone,
        };
        // Wind blowing north, across the line between them: no scent either
        // way, so only sight can do it.
        let crosswind = Vec2::Y;
        let plume = 20.0f32.to_radians().cos();

        // Face to face at 30 m: seen.
        assert!(notice_each_other(
            &field,
            &eye(0.0, Vec2::X),
            &eye(30.0, -Vec2::X),
            crosswind,
            plume,
            params.rival_notice,
        ));
        // Back to back at 30 m, crosswind: neither sees nor smells the other.
        assert!(!notice_each_other(
            &field,
            &eye(0.0, -Vec2::X),
            &eye(30.0, Vec2::X),
            crosswind,
            plume,
            params.rival_notice,
        ));
        // Back to back at 5 m, crosswind: close enough that it does not
        // matter. The fight `--clash-test` saw forgotten mid-bite.
        assert!(notice_each_other(
            &field,
            &eye(0.0, -Vec2::X),
            &eye(5.0, Vec2::X),
            crosswind,
            plume,
            params.rival_notice,
        ));
        // Back to back, but the wind carries one to the other: smelled.
        assert!(notice_each_other(
            &field,
            &eye(0.0, -Vec2::X),
            &eye(30.0, Vec2::X),
            Vec2::X,
            plume,
            params.rival_notice,
        ));
        // Face to face at 70 m: too far, whatever the senses say.
        assert!(!notice_each_other(
            &field,
            &eye(0.0, Vec2::X),
            &eye(70.0, -Vec2::X),
            Vec2::X,
            plume,
            params.rival_notice,
        ));
    }

    /// **"Ten shots bring a predator from the edge of its hearing all the way
    /// to you."** DESIGN.md's arithmetic, run: the steps accumulate, so a burst
    /// is ten steps and not one restarted ten times. Prey goes the other way,
    /// 50–75 m a shot, and nothing out of earshot moves.
    #[test]
    fn gunfire_pulls_predators_in_step_by_step_and_pushes_prey_away() {
        let params = BehaviourParams::default();
        let shot = Vec2::ZERO;
        let edge = Vec2::new(params.gunfire_radius - 1.0, 0.0);

        let mut errand = None;
        for _ in 0..10 {
            errand = gunfire_errand(edge, errand, Temperament::Dangerous, shot, &params, 0.5);
        }
        let errand = errand.expect("a predator in earshot is drawn in");
        assert_eq!(errand.act, Act::Investigate, "investigating, not charging");
        assert!(
            errand.to.distance(shot) < 1.0,
            "ten shots should bring it all the way, still {:.0} m out",
            errand.to.distance(shot),
        );

        let pushed = gunfire_errand(
            Vec2::new(100.0, 0.0),
            None,
            Temperament::Benign,
            shot,
            &params,
            0.0,
        )
        .expect("prey in earshot leaves");
        assert_eq!(pushed.act, Act::Flee);
        assert!((pushed.to.distance(shot) - (100.0 + params.gunfire_push_min)).abs() < 0.1);

        let far = Vec2::new(params.gunfire_radius + 10.0, 0.0);
        assert_eq!(
            gunfire_errand(far, None, Temperament::Dangerous, shot, &params, 0.5),
            None,
            "out of earshot, nothing happens",
        );
    }

    /// Reach between two animals is not reach against the player, and getting
    /// that wrong is invisible: the animals circle at a distance that looks
    /// like contact and never connect.
    ///
    /// `--clash-test` caught it as two Tyrannosaurus orbiting for a full
    /// minute at 9 to 22 m without a bite landing. Their hips were nine metres
    /// apart; their heads were touching.
    #[test]
    fn two_big_animals_can_reach_each_other() {
        let rex = crate::creatures::Species::tyrannosaurus();
        let against_player = rex.strike_reach;
        let against_animal = rex.strike_reach + rex.total_length() * BODY_ALLOWANCE;

        assert!(
            against_animal > against_player * 1.5,
            "a body length has to count for something: {against_player:.1} m against a \
             person, {against_animal:.1} m against another animal",
        );
        // And it must stay shorter than the distance at which they commit, or
        // a fight would begin already in reach and the approach would never
        // be seen.
        assert!(
            against_animal < BehaviourParams::default().threaten_distance,
            "reach {against_animal:.1} m should be inside the commit distance",
        );
    }

    /// **An attack empties a region, and further than the player can sense.**
    /// Andrew: "scatter up to 500 m on an actual attack". Every individual
    /// that hears one runs a long way, no two the same distance, none past
    /// 500 m — and the flight outranks a human in plain sight, because
    /// something is being eaten and the human is the lesser problem.
    #[test]
    fn an_attack_scatters_the_herd_a_long_way() {
        let params = BehaviourParams::default();
        assert_eq!(params.attack_scatter_max, 500.0, "Andrew's figure");
        assert!(
            params.attack_scatter_min > params.scatter_radius * 2.0,
            "an attack has to send them much further than a passing predator does",
        );

        let site = Vec2::new(-40.0, 0.0);
        let mut distances = Vec::new();
        for index in 0..25 {
            let mut animal = Behaviour::roll(&params, Vec2::ZERO, index);
            animal.alarmed_by(site, &params, Vec2::ZERO);
            let Scatter::Running { from, distance, .. } = animal.scatter else {
                panic!("an alarmed animal should be running");
            };
            assert_eq!(from, site);
            assert!(
                (params.attack_scatter_min..=params.attack_scatter_max).contains(&distance),
                "{distance:.0} m is outside the scatter range",
            );
            distances.push(distance);
        }
        let spread = distances.iter().copied().fold(f32::MIN, f32::max)
            - distances.iter().copied().fold(f32::MAX, f32::min);
        assert!(
            spread > (params.attack_scatter_max - params.attack_scatter_min) * 0.5,
            "individuals should not all run the same distance, spread {spread:.0} m",
        );

        // And it runs, away from the attack, with the hunter in plain view.
        let mut animal = individual(&params, Vec2::ZERO);
        animal.alarmed_by(site, &params, Vec2::ZERO);
        let hunter = Vec2::new(0.0, 30.0);
        let (act, goal) = decide(
            &params,
            Temperament::Benign,
            Vec2::ZERO,
            &animal,
            &senses(false, false, true, hunter),
            &hunter_at(hunter),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Flee);
        assert_eq!(
            goal,
            Goal::Avoid(site),
            "away from the attack, not the hunter"
        );

        // But a carnivore in its path still comes first: an animal running
        // from one kill must not run through the next predator.
        let predator = Vec2::new(60.0, 0.0);
        let (_, goal) = decide(
            &params,
            Temperament::Benign,
            Vec2::ZERO,
            &animal,
            &Senses::default(),
            &HunterSignals::default(),
            &[predator],
            &[],
            120.0,
        );
        assert_eq!(goal, Goal::Avoid(predator));
    }

    /// **Run, wait, drift home — and any fright starts the wait over.** That
    /// reset is the whole of "once the danger has gone": an animal cannot know
    /// from 500 m whether the predator has left the kill, so it waits, and the
    /// wait only finishes if nothing else frightens it in the meantime.
    #[test]
    fn a_scattered_animal_waits_until_nothing_frightens_it_then_drifts_home() {
        let params = BehaviourParams::default();
        let settle = params.settle_seconds;
        let home = Vec2::ZERO;
        let range = params.territory_radius;
        let site = Vec2::new(10.0, 0.0);
        let running = Scatter::Running {
            from: site,
            distance: 400.0,
            left: params.attack_scatter_seconds,
            best: 0.0,
            stalled: 0.0,
            via: None,
        };

        // Short of its distance and gaining ground: still running.
        let near = Vec2::new(200.0, 0.0);
        assert!(matches!(
            running.advance(near, home, range, true, 0.1, &params),
            Scatter::Running { .. }
        ));
        // Reached it: stops and waits.
        let far = Vec2::new(420.0, 0.0);
        let wary = running.advance(far, home, range, true, 0.1, &params);
        assert_eq!(wary, Scatter::Wary { left: settle });
        // Or ran out of time, backed against the sea: stops all the same.
        let out_of_time = Scatter::Running {
            from: site,
            distance: 400.0,
            left: 0.05,
            best: 0.0,
            stalled: 0.0,
            via: None,
        };
        assert_eq!(
            out_of_time.advance(near, home, range, true, 0.1, &params),
            Scatter::Wary { left: settle },
        );
        // Or is boxed in — running hard and getting no further, with no way
        // out found. (`decide_and_move` looks for one halfway through the
        // stall; this is the case where there is none, so it stops.)
        let mut boxed = Scatter::Running {
            from: site,
            distance: 400.0,
            left: params.attack_scatter_seconds,
            best: near.distance(site),
            stalled: 0.0,
            via: None,
        };
        let mut seconds = 0.0;
        while matches!(boxed, Scatter::Running { .. }) && seconds < 60.0 {
            boxed = boxed.advance(near, home, range, true, 0.1, &params);
            seconds += 0.1;
        }
        assert_eq!(boxed, Scatter::Wary { left: settle });
        assert!(
            seconds <= params.scatter_stall_seconds + 0.2,
            "a boxed-in animal should give up after {:.0} s, took {seconds:.0}",
            params.scatter_stall_seconds,
        );
        // But one taking a detour out of a bowl is not stalled, even while
        // the way out runs back past the attack and it is losing ground.
        let mut detour = Scatter::Running {
            from: site,
            distance: 400.0,
            left: params.attack_scatter_seconds,
            best: near.distance(site) + 50.0,
            stalled: 0.0,
            via: Some(Vec2::new(0.0, 300.0)),
        };
        for _ in 0..(params.scatter_stall_seconds * 3.0 / 0.1) as usize {
            detour = detour.advance(near, home, range, true, 0.1, &params);
        }
        assert!(
            matches!(detour, Scatter::Running { .. }),
            "a detour must not count as getting nowhere",
        );

        // A fright while waiting starts the wait over; quiet lets it finish.
        let partway = Scatter::Wary { left: 5.0 };
        assert_eq!(
            partway.advance(far, home, range, true, 1.0, &params),
            Scatter::Wary { left: settle },
            "the danger has not gone",
        );
        assert_eq!(
            Scatter::Wary { left: 0.5 }.advance(far, home, range, false, 1.0, &params),
            Scatter::Regrouping,
        );

        // Regrouping: frightened again, back to waiting; home, settled.
        assert_eq!(
            Scatter::Regrouping.advance(far, home, range, true, 0.1, &params),
            Scatter::Wary { left: settle },
        );
        assert_eq!(
            Scatter::Regrouping.advance(far, home, range, false, 0.1, &params),
            Scatter::Regrouping,
        );
        assert_eq!(
            Scatter::Regrouping.advance(
                Vec2::new(range - 1.0, 0.0),
                home,
                range,
                false,
                0.1,
                &params
            ),
            Scatter::Settled,
        );
    }

    /// While it waits, nothing tows it home — and when it does go, it goes
    /// slowly. Both are easy to lose: the idle goal pulls on anything outside
    /// its patch, so without care "wait until the danger has gone" silently
    /// becomes "walk straight back to the kill".
    #[test]
    fn the_regroup_is_slow_and_does_not_start_early() {
        let params = BehaviourParams::default();
        let mut animal = individual(&params, Vec2::ZERO);
        let out = Vec2::new(480.0, 0.0);

        // Waiting, 480 m from home with nothing else on: not going back.
        animal.scatter = Scatter::Wary { left: 10.0 };
        animal.hungry_in = 10.0;
        let (act, goal) = decide(
            &params,
            Temperament::Benign,
            out,
            &animal,
            &Senses::default(),
            &HunterSignals::default(),
            &[],
            &[],
            120.0,
        );
        assert_ne!(act, Act::Return, "a waiting animal is not going home yet");
        assert_eq!(
            goal,
            Goal::Hold {
                centre: out,
                radius: animal.range,
            },
            "and the idle goal must not pull it there either",
        );

        // Done waiting: it regroups, towards home.
        animal.scatter = Scatter::Regrouping;
        let (act, goal) = decide(
            &params,
            Temperament::Benign,
            out,
            &animal,
            &Senses::default(),
            &HunterSignals::default(),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Regroup);
        assert_eq!(
            goal,
            Goal::Hold {
                centre: Vec2::ZERO,
                radius: animal.range,
            },
        );

        // Slowly: a walk, slower than going home for any other reason, and it
        // stops to eat on the way.
        let steg = Species::stegosaurus();
        assert!(Act::Regroup.speed(&steg) < Act::Return.speed(&steg));
        animal.hungry_in = 0.0;
        let (act, _) = decide(
            &params,
            Temperament::Benign,
            out,
            &animal,
            &Senses::default(),
            &HunterSignals::default(),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Graze, "a hungry animal grazes on the way back");
    }

    /// The tail of a flight runs from what started it. The first version fell
    /// back on the hunter's last known position, so a herbivore that bolted
    /// from a predator could spend its last few committed seconds running
    /// straight back towards it.
    #[test]
    fn a_committed_flight_keeps_running_from_what_started_it() {
        let params = BehaviourParams::default();
        let mut animal = individual(&params, Vec2::ZERO);
        let predator_was = Vec2::new(0.0, -80.0);
        animal.committed_for = 3.0;
        animal.fled_from = Some(predator_was);

        // The hunter was last known somewhere else entirely.
        let lost = Senses {
            last_known: Some(Vec3::new(0.0, 0.0, 200.0)),
            since_detection: Some(4.0),
            ..Senses::default()
        };
        let (act, goal) = decide(
            &params,
            Temperament::Benign,
            Vec2::ZERO,
            &animal,
            &lost,
            &HunterSignals::default(),
            &[],
            &[],
            120.0,
        );
        assert_eq!(act, Act::Flee);
        assert_eq!(goal, Goal::Avoid(predator_was));
    }
}
