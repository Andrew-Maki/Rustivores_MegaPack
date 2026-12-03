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
        }
    }

    /// Whether the animal is moving with purpose, which is what the gait
    /// multiplier reads.
    pub fn urgency(self) -> f32 {
        match self {
            Act::Idle => 1.0,
            Act::Withdraw => 1.2,
            Act::Investigate => 1.3,
            Act::Return => 1.5,
            Act::Stalk => 1.8,
            Act::Flee => 3.0,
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
        }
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
    /// How close a predator tries to get before it would attack. Nothing
    /// attacks yet; this is where it stops closing.
    pub stalk_distance: f32,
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
            stalk_distance: 8.0,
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

    let temperament = creature_params.temperament;

    // Where the dangerous animals are, for the prey-scatter rule. Collected
    // first because it is a query over the same creatures being moved, and
    // 25 positions is nothing to copy.
    let predators: Vec<Vec2> = if temperament == Temperament::Dangerous {
        creatures
            .iter()
            .map(|(transform, ..)| transform.translation.xz())
            .collect()
    } else {
        Vec::new()
    };

    for (mut transform, mut creature, mut behaviour, senses) in &mut creatures {
        let here = transform.translation.xz();

        if behaviour.committed_for > 0.0 {
            behaviour.committed_for -= dt;
        }

        let (act, goal) = choose(
            &params,
            temperament,
            here,
            &behaviour,
            senses,
            &signals,
            &predators,
        );
        behaviour.act = act;
        if act == Act::Flee && behaviour.committed_for <= 0.0 {
            behaviour.committed_for = params.flee_seconds;
        }

        // Steering decides where to point; the creature turns at its own rate.
        let wanted = steer(&field, &hazard, &steering, here, creature.heading, goal);
        creature.heading = turn_towards(creature.heading, wanted, steering.turn_rate, dt);

        // Walk. Gait eases in so a creature that has just decided to run does
        // not snap from standing to flat out.
        let urgency = act.urgency();
        creature.gait = (creature.gait + dt * 2.0).min(1.0);
        let step = creature_params.walk_speed * urgency * creature.gait * dt;
        let next = here + super::super::world::wind::heading_vector(creature.heading) * step;

        transform.translation.x = next.x;
        transform.translation.z = next.y;
        transform.translation.y = field.height_at(next.x, next.y) + creature_params.leg_length;
        transform.rotation = Quat::from_rotation_y(creature.heading);

        // Phase advances with distance so the feet do not slide, whatever the
        // urgency multiplier is doing to the speed.
        if creature_params.walk_speed > 0.0 {
            let stride = creature_params.walk_speed / creature_params.stride_rate.max(0.01);
            creature.phase += step / stride.max(0.01);
        }
    }
}

/// Score the options and take the best. The whole of the behaviour rules.
///
/// Returns the act and the goal that serves it. Written as an ordered set of
/// candidates with scores rather than as `if` branches so that adding a
/// behaviour is adding a line, and so the ordering is visible instead of
/// implied by nesting.
fn choose(
    params: &BehaviourParams,
    temperament: Temperament,
    here: Vec2,
    behaviour: &Behaviour,
    senses: &Senses,
    signals: &HunterSignals,
    predators: &[Vec2],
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

    // Too far from home. Weakest of the real options: anything happening now
    // matters more than being out of position.
    if here.distance(behaviour.home) > behaviour.range {
        consider(1.0, Act::Return, home);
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

                // Close enough. Stop walking into them — there is no attack
                // yet, and an animal standing on the player would read as
                // broken rather than as dangerous.
                if here.distance(hunter) < params.stalk_distance && senses.can_place_hunter() {
                    consider(7.0, Act::Stalk, home);
                }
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
            if let Some(near) = nearest(here, predators)
                && here.distance(near) < params.scatter_radius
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
        );
        assert_eq!(act, Act::Stalk, "a meal outranks being out of position");
    }
}
