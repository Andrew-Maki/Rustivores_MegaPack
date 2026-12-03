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
use super::{Creature, CreatureParams};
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
    pub fn speed(self, params: &CreatureParams) -> f32 {
        match self {
            // Head down and stationary. The stillness is the whole mechanic:
            // it is what makes one animal ambushable and the other
            // approachable.
            Act::Graze | Act::Feed => 0.0,
            // Standing its ground. The whole point of the warning is that it
            // is not closing while it gives it.
            Act::Threaten => 0.0,
            Act::Idle => params.walk_speed,
            Act::Withdraw => params.walk_speed * 1.2,
            Act::Investigate => params.walk_speed * 1.3,
            Act::Return => params.walk_speed * 1.5,
            Act::Stalk => params.walk_speed * 1.8,
            Act::Flee => params.charge_speed * 0.85,
            Act::Charge => params.charge_speed,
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
    /// Whether **this animal** hunts or is hunted.
    ///
    /// Per animal rather than per species, which is a **development
    /// affordance** and not the shipping model: temperament is a property of a
    /// species and will live in species data. It is here because with one
    /// species there is otherwise no way to have a predator and prey on the
    /// same island, so predation — the rule this whole file now turns on —
    /// would be unobservable until a second species exists. See
    /// `BehaviourParams::prey_share`, which is 0 by default, so shipping
    /// behaviour is the species temperament and nothing else.
    pub temperament: Temperament,
}

impl Behaviour {
    /// Roll an individual. `index` is the animal's place in the herd, which is
    /// stable for a given island.
    pub fn roll(params: &BehaviourParams, species: Temperament, home: Vec2, index: u32) -> Self {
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
            temperament: if unit(hash3(0xB1A5_0001, index, 0x9F)) < params.prey_share {
                Temperament::Benign
            } else {
                species
            },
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
    /// Share of the herd that behaves as prey regardless of the species.
    ///
    /// **A development affordance, 0 by default.** Predation needs a predator
    /// and prey on the same island, and there is one species — so without this
    /// the rule that the whole behaviour layer now turns on could not be
    /// watched until a second species landed. Set it to 0.5 in the panel and
    /// half the Allosaurus behave as herbivores: they graze, they flee, and
    /// the other half hunt them.
    ///
    /// It goes away when species become data.
    pub prey_share: f32,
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
            prey_share: crate::devtools::forced_prey_share().unwrap_or(0.0),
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
    reason = "a decision reads the hunter, the herd around it and its own \
              senses; carrying it out reads the terrain, the lava and both \
              sets of tuning numbers"
)]
pub fn decide_and_move(
    time: Res<Time>,
    field: Res<Heightfield>,
    hazard: Res<LavaHazard>,
    params: Res<BehaviourParams>,
    steering: Res<SteeringParams>,
    creature_params: Res<CreatureParams>,
    signals: Res<HunterSignals>,
    mut creatures: Query<(&mut Transform, &mut Creature, &mut Behaviour, &Senses)>,
) {
    let dt = time.delta_secs();
    if !params.enabled || dt <= 0.0 {
        return;
    }

    // Where the dangerous animals are, for the prey-scatter rule. Collected
    // first because it is a query over the same creatures being moved, and
    // 25 positions is nothing to copy. Read per animal rather than per
    // species, so a mixed herd works — see `BehaviourParams::prey_share`.
    let predators: Vec<Vec2> = creatures
        .iter()
        .filter(|(_, _, behaviour, _)| behaviour.temperament == Temperament::Dangerous)
        .map(|(transform, ..)| transform.translation.xz())
        .collect();
    // And where the prey is, so a predator with nothing else to do hunts.
    let prey: Vec<Vec2> = creatures
        .iter()
        .filter(|(_, _, behaviour, _)| behaviour.temperament == Temperament::Benign)
        .map(|(transform, ..)| transform.translation.xz())
        .collect();
    let hunt_range = creature_params.senses.sight_range;

    for (mut transform, mut creature, mut behaviour, senses) in &mut creatures {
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

        let (act, goal) = choose(
            &params,
            behaviour.temperament,
            here,
            &behaviour,
            senses,
            &signals,
            &predators,
            &prey,
            hunt_range,
        );

        // Starting a warning sets its clock, and finishing one is what earns
        // the right to charge.
        if act == Act::Threaten && behaviour.act != Act::Threaten && !behaviour.warned {
            behaviour.threatening_for = creature_params.threaten_seconds;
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
        let speed = act.speed(&creature_params) * hurt;
        let wanted_gait = if speed > 0.0 { 1.0 } else { 0.0 };
        creature.gait += (wanted_gait - creature.gait).clamp(-dt * 3.0, dt * 2.0);
        let step = speed * creature.gait * dt;
        let next = here + super::super::world::wind::heading_vector(creature.heading) * step;

        transform.translation.x = next.x;
        transform.translation.z = next.y;
        transform.translation.y = field.height_at(next.x, next.y) + creature_params.leg_length;
        transform.rotation = Quat::from_rotation_y(creature.heading);

        // Phase advances with distance so the feet do not slide, whatever the
        // state is doing to the speed. The stride length is a property of the
        // animal, not of how fast it happens to be going.
        if creature_params.walk_speed > 0.0 {
            let stride = creature_params.walk_speed / creature_params.stride_rate.max(0.01);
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
    params: Res<CreatureParams>,
    player_params: Res<PlayerParams>,
    signals: Res<HunterSignals>,
    mut vitals: ResMut<PlayerVitals>,
    mut attackers: Query<(&Transform, &mut Behaviour, &Senses)>,
) {
    if !signals.present || vitals.health <= 0.0 {
        return;
    }
    let bite = params.bite_damage();

    for (transform, mut behaviour, senses) in &mut attackers {
        if behaviour.act != Act::Charge || behaviour.strike_in > 0.0 || !senses.can_place_hunter() {
            continue;
        }
        // Flat 3D distance: an animal cannot bite the player standing on a
        // ledge four metres above its head.
        if transform.translation.distance(signals.eye) > params.strike_reach {
            continue;
        }

        behaviour.strike_in = params.strike_cooldown;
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
            warn!("Killed by an Allosaurus. The hunt is over.");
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

/// Predators taking prey, and the carcasses it leaves.
///
/// Andrew's rule, 2026-12-03: "a carnivore could kill a herbivore if it was
/// unaware of the carnivore and the predator could overtake it. Or if it was
/// wounded and unable to get away." Two routes, neither automatic:
///
/// 1. **Ambush** — the prey is head-down and has not noticed.
/// 2. **The wounded** — it noticed, but cannot get away.
///
/// Which means **being alert is a herbivore's survival mechanism**, exactly as
/// the perception rules already imply, and an alert herd is a safe herd. The
/// contest is decided by relative speed, so the roster writes its own outcomes
/// rather than anyone scripting who eats whom.
///
/// The kill leaves a carcass on the predator that made it, which is what turns
/// a death into *a place the player can learn*.
pub fn hunt_the_herd(
    params: Res<BehaviourParams>,
    creature_params: Res<CreatureParams>,
    mut commands: Commands,
    mut animals: Query<(Entity, &Transform, &mut Behaviour)>,
) {
    if !params.enabled {
        return;
    }

    // Who is where, and what they are. Collected first because the kill has to
    // read one animal while writing another.
    let roster: Vec<(Entity, Vec2, Temperament, bool, bool)> = animals
        .iter()
        .map(|(entity, transform, behaviour)| {
            (
                entity,
                transform.translation.xz(),
                behaviour.temperament,
                // Unaware *or still being run down from a pounce*: the second
                // is what carries an ambush through the chase.
                behaviour.unaware() || behaviour.ambushed_for > 0.0,
                behaviour.wounded(),
            )
        })
        .collect();

    let mut killed: Vec<(Entity, Vec2)> = Vec::new();
    let mut fed: Vec<(Entity, Vec2)> = Vec::new();
    let mut ambushed: Vec<Entity> = Vec::new();

    for (hunter, at, temperament, _, _) in &roster {
        if *temperament != Temperament::Dangerous {
            continue;
        }

        for (prey, prey_at, prey_temperament, prey_unaware, prey_wounded) in &roster {
            if *prey_temperament != Temperament::Benign || killed.iter().any(|(e, _)| e == prey) {
                continue;
            }
            let range = at.distance(*prey_at);

            // **The pounce.** A predator that gets this close while the prey's
            // head is down has committed, and the prey is run down from here
            // whether or not it has looked up since. Unawareness is tested
            // now, not at the moment of contact — by then everything is
            // sprinting and alert.
            if *prey_unaware && range <= params.threaten_distance {
                ambushed.push(*prey);
            }

            if range > creature_params.strike_reach {
                continue;
            }

            // In reach, and a kill still needs one of Andrew's two routes:
            // ambushed and overtaken, or wounded and unable to get away. An
            // alert, unhurt animal that has outrun the chase is not caught.
            let ambushed_now = *prey_unaware || ambushed.contains(prey);
            if !(ambushed_now || *prey_wounded) {
                continue;
            }

            killed.push((*prey, *prey_at));
            fed.push((*hunter, *prey_at));
            info!(
                "A predator took a herbivore at {:.0}, {:.0} — {}",
                prey_at.x,
                prey_at.y,
                if *prey_wounded {
                    "it was wounded and could not get away"
                } else {
                    "it never saw it coming"
                },
            );
            break;
        }
    }

    // The head start, carried through the chase. A prey animal that was
    // pounced on stays catchable for a few seconds even once it is running,
    // which is what makes "could overtake it" a real contest: a fast predator
    // closes the gap inside the window and a slow one does not.
    for entity in ambushed {
        if let Ok((_, _, mut behaviour)) = animals.get_mut(entity) {
            behaviour.ambushed_for = params.ambush_seconds;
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
        if let Ok((_, _, mut behaviour)) = animals.get_mut(entity) {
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
    temperament: Temperament,
    here: Vec2,
    behaviour: &Behaviour,
    senses: &Senses,
    signals: &HunterSignals,
    predators: &[Vec2],
    prey: &[Vec2],
    hunt_range: f32,
) -> (Act, Goal) {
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
                && let Some(target) = nearest(here, prey)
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
            if let Some(near) = nearest(here, predators)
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
        Behaviour::roll(params, Temperament::Dangerous, home, 0)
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

        let (act, goal) = choose(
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

        let (act, goal) = choose(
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

        let (act, _) = choose(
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
        let (act, _) = choose(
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

        let (act, goal) = choose(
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
        let (_, goal) = choose(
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
        let (act, goal) = choose(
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
        let (act, _) = choose(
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
            .map(|index| {
                Behaviour::roll(&params, Temperament::Benign, Vec2::ZERO, index).flee_distance
            })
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
        let (act, _) = choose(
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
        let (act, goal) = choose(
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
            Act::Threaten.speed(&CreatureParams::default()),
            0.0,
            "and it has to actually stand still",
        );

        // Warning given: now it comes.
        behaviour.warned = true;
        behaviour.threatening_for = 0.0;
        let (act, goal) = choose(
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
        let (act, _) = choose(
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

        let (act, _) = choose(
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
        behaviour.temperament = Temperament::Benign;
        behaviour.eating_for = params.graze_seconds;

        // Nothing happening: head down.
        let (act, _) = choose(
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
        let (act, _) = choose(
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
        animal.temperament = Temperament::Benign;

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
        behaviour.temperament = Temperament::Benign;
        behaviour.wounded_for = params.wounded_seconds;

        let (act, goal) = choose(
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
        let (act, _) = choose(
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

        let (act, goal) = choose(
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
        let params_for_speed = CreatureParams::default();
        assert!(
            Act::Charge.speed(&params_for_speed) > Act::Stalk.speed(&params_for_speed) * 3.0,
            "and a charge has to be much faster than a stalk for that to matter",
        );

        // But the hunter outranks the herd: a human is the more interesting
        // meal, and the one the player cares about.
        let hunter = Vec2::new(30.0, 0.0);
        let (_, goal) = choose(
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
        let (act, _) = choose(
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

        let (act, _) = choose(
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
        let (act, _) = choose(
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
}
