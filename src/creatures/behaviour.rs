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
//!
//! Not here yet, and both need something that does not exist: the 500 m
//! scatter on an *attack* and the slow regroup after it need an attack to
//! happen, which needs weapons (M3); and a wounded animal fighting only while
//! it can see or smell the hunter needs wounding, same. The perception side of
//! that rule is already built and tested — `Senses::can_place_hunter`.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::steering::{Goal, SteeringParams, steer, turn_towards};
use super::{Creature, Species};
use crate::perception::{HunterSignals, Senses};
use crate::player::{PlayerParams, PlayerVitals};
use crate::util::{hash3, unit};
use crate::world::heightfield::Heightfield;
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
            Act::Idle => species.walk_speed,
            Act::Withdraw => species.walk_speed * 1.2,
            Act::Investigate => species.walk_speed * 1.3,
            Act::Return => species.walk_speed * 1.5,
            Act::Stalk => species.walk_speed * 1.8,
            Act::Flee => species.charge_speed * 0.85,
            Act::Charge => species.charge_speed,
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
    /// timer and the thing that makes an animal catchable — a wounded animal
    /// moves slower and is the second of Andrew's two routes to a kill, the
    /// one that does not need an ambush.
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
    /// Whether this individual picks fights with its equals. Rolled once and
    /// stable for the island. See [`BehaviourParams::quarrelsome_share`].
    pub quarrelsome: bool,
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
    /// Whether this individual will pick a fight with an equal.
    ///
    /// Carried on the *neighbour* and not only on the animal itself so that
    /// both parties reach the same answer: a quarrel is a property of the pair.
    /// Andrew said two Tyrannosaurus that meet "**may** fight each other", and
    /// if only the aggressor knew that, the other would stand there being
    /// bitten — which is not a fight, it is an execution.
    pub quarrelsome: bool,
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
            quarrelsome: unit(hash3(0xF1_6117, index, 0xBAD)) < params.quarrelsome_share,
        }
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
    /// What fraction of its speed a wounded animal keeps.
    ///
    /// This is "unable to get away", as a number. A derivation rather than
    /// Andrew's instruction, flagged as such in DESIGN.md.
    pub wounded_speed: f32,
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
    /// How far off a carnivore notices an equal worth squaring up to.
    ///
    /// Andrew: two of them meet "probably coming together after hearing
    /// gunshots or randomly as they transit the island". The gunshot half
    /// needs weapons; this is the random-transit half, and it is only ever
    /// rare because predators are solitary and territorial, which already
    /// spreads them across the island. Make this large and the island becomes
    /// a permanent brawl.
    pub rival_notice: f32,
    /// Share of individuals that will start a fight with an equal.
    ///
    /// This is the word "may" in "they **may** fight eachother", as a number.
    /// Rolled per animal and stable for the island, so a given Tyrannosaurus
    /// is or is not the sort that squares up — which means two of them meeting
    /// is sometimes a fight and sometimes two animals walking past each other,
    /// and the player cannot learn a rule that says which.
    pub quarrelsome_share: f32,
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
            wounded_speed: 0.55,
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
            rival_notice: 80.0,
            // Two in three. High enough that gathering two predators is
            // usually a fight — which is what makes the rule observable at all
            // — and low enough that it is not a certainty.
            quarrelsome_share: 0.67,
            enabled: true,
        }
    }
}

/// Decide every animal's act and move it.
///
/// One system rather than decide-then-move, because the decision is cheap and
/// splitting it would mean a component to carry the goal between them for no
/// benefit.
pub fn decide_and_move(
    time: Res<Time>,
    field: Res<Heightfield>,
    hazard: Res<LavaHazard>,
    params: Res<BehaviourParams>,
    steering: Res<SteeringParams>,
    signals: Res<HunterSignals>,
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
    let everyone: Vec<Neighbour> = creatures
        .iter()
        .map(|(transform, _, behaviour, _, species, _)| Neighbour {
            at: transform.translation.xz(),
            length: species.total_length(),
            dangerous: species.temperament == Temperament::Dangerous,
            kind: Neighbour::kind_of(&species.name),
            quarrelsome: behaviour.quarrelsome,
        })
        .collect();

    for (mut transform, mut creature, mut behaviour, senses, species, health) in &mut creatures {
        let here = transform.translation.xz();

        behaviour.committed_for = (behaviour.committed_for - dt).max(0.0);
        behaviour.threatening_for = (behaviour.threatening_for - dt).max(0.0);
        behaviour.strike_in = (behaviour.strike_in - dt).max(0.0);
        behaviour.wounded_for = (behaviour.wounded_for - dt).max(0.0);
        behaviour.ambushed_for = (behaviour.ambushed_for - dt).max(0.0);
        behaviour.eating_for = (behaviour.eating_for - dt).max(0.0);
        if behaviour.eating_for <= 0.0 {
            behaviour.hungry_in = (behaviour.hungry_in - dt).max(0.0);
        }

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
            quarrelsome: behaviour.quarrelsome,
        };
        // Everyone but me. Comparing positions rather than entities because
        // `everyone` is a plain list and an animal standing exactly where
        // another one is would be a bug elsewhere.
        let others: Vec<Neighbour> = everyone
            .iter()
            .copied()
            .filter(|it| it.at != here)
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

        let (act, goal) = choose(
            &params,
            &me,
            species.temperament,
            &behaviour,
            senses,
            &signals,
            &others,
            species.senses.sight_range,
            health.fraction(),
            escapes,
        );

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

        // Steering decides where to point; the creature turns at its own rate.
        let wanted = steer(&field, &hazard, &steering, here, creature.heading, goal);
        creature.heading = turn_towards(creature.heading, wanted, steering.turn_rate, dt);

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
        let speed = act.speed(species) * hurt;
        let wanted_gait = if speed > 0.0 { 1.0 } else { 0.0 };
        creature.gait += (wanted_gait - creature.gait).clamp(-dt * 3.0, dt * 2.0);
        let step = speed * creature.gait * dt;
        let next = here + super::super::world::wind::heading_vector(creature.heading) * step;

        transform.translation.x = next.x;
        transform.translation.z = next.y;
        transform.translation.y = field.height_at(next.x, next.y) + species.leg_length;
        transform.rotation = Quat::from_rotation_y(creature.heading);

        // Phase advances with distance so the feet do not slide, whatever the
        // state is doing to the speed. The stride length is a property of the
        // animal, not of how fast it happens to be going.
        if species.walk_speed > 0.0 {
            let stride = species.walk_speed / species.stride_rate.max(0.01);
            creature.phase += step / stride.max(0.01);
        }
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
    mut attackers: Query<(&Transform, &mut Behaviour, &Senses, &Species)>,
) {
    if !signals.present || vitals.health <= 0.0 {
        return;
    }

    for (transform, mut behaviour, senses, species) in &mut attackers {
        if behaviour.act != Act::Charge || behaviour.strike_in > 0.0 || !senses.can_place_hunter() {
            continue;
        }
        // Flat 3D distance: an animal cannot bite the player standing on a
        // ledge four metres above its head.
        if transform.translation.distance(signals.eye) > species.strike_reach {
            continue;
        }

        // Per animal, because a Stegosaurus and an Allosaurus do very
        // different things to a person — which is the whole reason the species
        // is a component rather than a global.
        let bite = species.bite_damage();
        behaviour.strike_in = species.strike_cooldown;
        vitals.health -= bite;
        vitals.last_bite_for = 0.0;

        if vitals.health > 0.0 {
            warn!(
                "Bitten for {bite:.0} — {:.0} health left of {:.0}, and nothing heals",
                vitals.health, player_params.max_health,
            );
        } else {
            // DESIGN.md: "death ends the hunt". There is no lodge to return to
            // until M5, so for now it reads as a death and a respawn, and the
            // message says which it is meant to be.
            warn!("Killed by a {}. The hunt is over.", species.name);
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
/// 2. **The wounded** — it saw, but could not get away.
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
pub fn hunt_the_herd(
    params: Res<BehaviourParams>,
    mut commands: Commands,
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
            // "Run down if seen": it saw, it ran, and the hunter is faster.
            // An alert animal that is also quicker is not caught at all.
            let run_down = hunter.charge > quarry.charge;
            if !(was_ambushed || quarry.wounded || run_down) {
                continue;
            }

            killed.push((quarry.entity, quarry.at));
            fed.push((hunter.entity, quarry.at));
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
        // Despawning the root takes the body with it. There is no carcass
        // *model* yet — the carcass is a position a predator returns to, which
        // is the half that carries the gameplay.
        commands.entity(entity).despawn();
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
    let home = Goal::Hold {
        centre: behaviour.home,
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
    // matters more than being out of position.
    if here.distance(behaviour.home) > behaviour.range {
        consider(1.0, Act::Return, home);
    }

    // --- Wounded ---
    //
    // DESIGN.md: any wounded creature attacks, herbivores included, and only
    // while it can see or smell the hunter. So this is scored *above* a
    // herbivore's flight and below a predator's charge, and it is the one
    // thing that makes a benign animal dangerous.
    if behaviour.wounded()
        && senses.can_place_hunter()
        && let Some(hunter) = hunter
    {
        let range = here.distance(hunter);
        if range <= params.threaten_distance {
            consider(8.5, Act::Charge, Goal::Approach(hunter));
        } else {
            consider(6.5, Act::Stalk, Goal::Approach(hunter));
        }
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
            if health >= params.retreat_health
                && let Some(rival) = others
                    .iter()
                    .filter(|it| it.is_a_rival_of(me, params))
                    .min_by(|a, b| here.distance(a.at).total_cmp(&here.distance(b.at)))
                && here.distance(rival.at) < params.rival_notice
                // Either of them being the sort that squares up is enough, so
                // both animals reach the same answer and it is a fight rather
                // than an execution.
                && (me.quarrelsome || rival.quarrelsome)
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
            // Still running from something decided earlier.
            if behaviour.committed_for > 0.0 {
                let from = senses.last_known.map(|at| at.xz()).unwrap_or(here);
                consider(5.0, Act::Flee, Goal::Avoid(from));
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
            // Picks no fights, so the squaring-up rule stays out of the way of
            // tests that are not about it.
            quarrelsome: false,
        };
        let others: Vec<Neighbour> = predators
            .iter()
            .map(|at| Neighbour {
                at: *at,
                length: 9.0,
                dangerous: true,
                kind: Neighbour::kind_of("Other predator"),
                quarrelsome: false,
            })
            .chain(prey.iter().map(|at| Neighbour {
                at: *at,
                length: 9.0,
                dangerous: false,
                kind: Neighbour::kind_of("Other prey"),
                quarrelsome: false,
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

        // Running, but hurt: the second route, which needs no ambush.
        animal.act = Act::Flee;
        animal.wounded_for = params.wounded_seconds;
        assert!(
            !animal.unaware() && animal.wounded(),
            "wounded and running is still takeable",
        );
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
    fn carnivore(at: Vec2, length: f32, name: &str, quarrelsome: bool) -> Neighbour {
        Neighbour {
            at,
            length,
            dangerous: true,
            kind: Neighbour::kind_of(name),
            quarrelsome,
        }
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
        let me = carnivore(here, 9.6, "Allosaurus", false);
        let rex = carnivore(Vec2::new(30.0, 0.0), 12.5, "Tyrannosaurus", false);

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
                false,
            ));
        }
        let (act, _) = decide_among(&params, &me, &behaviour, &pack, 1.0, 8);
        assert_ne!(act, Act::Flee, "a pack should take it on");

        // **Apex overrides both.** Against something past `apex_length`,
        // neither being trapped nor being a crowd changes the answer.
        let spinosaurus = carnivore(Vec2::new(30.0, 0.0), 15.0, "Spinosaurus", false);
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
        let me = carnivore(here, 12.5, "Tyrannosaurus", true);
        let rival = carnivore(Vec2::new(20.0, 0.0), 12.5, "Tyrannosaurus", true);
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

    /// **"They may fight eachother"** — so some individuals do and some do
    /// not, and either party being the quarrelsome sort is enough to make it
    /// a fight.
    ///
    /// That last part is not a detail: if only the aggressor knew, the other
    /// would stand there being bitten, which is an execution rather than a
    /// fight. Both animals have to reach the same answer from the same
    /// information.
    #[test]
    fn a_quarrel_takes_one_to_start_and_both_to_have() {
        let params = BehaviourParams::default();
        let here = Vec2::ZERO;
        let behaviour = individual(&params, here);
        let at = Vec2::new(20.0, 0.0);

        let peaceable = carnivore(here, 12.5, "Tyrannosaurus", false);
        let quarrelsome = carnivore(here, 12.5, "Tyrannosaurus", true);
        let quiet_rival = carnivore(at, 12.5, "Tyrannosaurus", false);
        let eager_rival = carnivore(at, 12.5, "Tyrannosaurus", true);

        // Neither is the sort: they walk past each other.
        let (_, goal) = decide_among(&params, &peaceable, &behaviour, &[quiet_rival], 1.0, 8);
        assert_ne!(
            goal,
            Goal::Approach(at),
            "two peaceable animals should leave each other alone",
        );

        // Either one being the sort is enough, from both sides.
        for (me, other) in [(&quarrelsome, &quiet_rival), (&peaceable, &eager_rival)] {
            let (_, goal) = decide_among(&params, me, &behaviour, &[*other], 1.0, 8);
            assert_eq!(
                goal,
                Goal::Approach(at),
                "one quarrelsome animal is enough to make it a fight",
            );
        }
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
}
