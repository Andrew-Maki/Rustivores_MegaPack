//! Local steering over the heightfield.
//!
//! Creatures walk the islands by scoring a fan of candidate headings and
//! taking the best one. No navmesh, no paths, no graph — DESIGN.md, "Why no
//! navmesh yet": a heightfield is already a complete description of where the
//! ground is, and a navmesh only earns its keep once there is geometry a
//! heightfield cannot describe, which is compounds and Detroit.
//!
//! It is the same scored-candidate pattern that sites volcanoes and lakes, and
//! for the same reason: a hard filter on a procedurally generated world either
//! rejects everything on some seeds or accepts nonsense on others, where a
//! score always has a best answer.
//!
//! **This is deliberately behind a small interface.** [`steer`] takes a
//! [`Goal`] and returns a heading; nothing outside this module knows how the
//! choice was made. When compounds need a navmesh, this is the one function
//! that changes.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::world::compound::{Body, Compounds};
use crate::world::heightfield::{Heightfield, SEA_LEVEL, WORLD_SIZE};
use crate::world::volcano::LavaHazard;
use crate::world::wind::heading_vector;

/// What a creature is currently trying to do with its feet.
///
/// Behaviour decides the goal; steering works out how to honour it without
/// walking into the sea. Keeping the two apart is what stops every behaviour
/// state having to re-learn that lava is fatal.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Goal {
    /// Close on a position — stalking, investigating, regrouping.
    Approach(Vec2),
    /// Put distance between itself and a position. Fleeing, and the slow drift
    /// away from a scent.
    Avoid(Vec2),
    /// Stay near a position: a predator holding its territory, a herd settling
    /// again after a scare.
    ///
    /// **This is also how wandering works.** Inside the radius it imposes no
    /// preference at all, so the turn cost keeps the animal going roughly
    /// straight and the hazard terms steer it off cliffs and out of the sea —
    /// which is exactly a wander. There is no separate `Wander` goal because
    /// it would be this with the radius set to infinity.
    Hold { centre: Vec2, radius: f32 },
}

/// How the candidate headings are scored. Every weight is a dev-panel slider,
/// because what "avoids steep ground" means in practice is only visible by
/// watching an animal walk.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SteeringParams {
    /// How many headings to consider, spread evenly around the compass.
    ///
    /// A fan rather than a cone: an animal that has walked into a dead end has
    /// to be able to choose the way it came, and a forward-only fan leaves it
    /// grinding along a cliff face.
    pub candidates: usize,
    /// How far ahead each candidate is sampled, in metres.
    ///
    /// The one number that decides whether steering looks like an animal or a
    /// bumper car: too short and it commits to a direction it cannot see the
    /// end of, too long and it turns away from hills it was never going to
    /// reach.
    pub look_ahead: f32,
    /// Penalty for turning away from the current heading, per radian. Keeps a
    /// creature committed to a direction instead of jittering between two
    /// almost equal ones.
    pub turn_cost: f32,
    /// How sharply it may turn, in radians per second.
    pub turn_rate: f32,
    /// Penalty for ground steeper than a creature wants to climb.
    pub slope_penalty: f32,
    /// Steepness, as deviation from vertical, above which the penalty applies
    /// at all.
    pub max_steepness: f32,
    /// Penalty for water. Large: DESIGN.md has predators following the player
    /// into a lake, but *nothing* wades for the sake of it.
    pub water_penalty: f32,
    /// Penalty for lava, which kills.
    pub lava_penalty: f32,
    /// Reward for a heading that serves the goal.
    pub goal_weight: f32,
}

impl Default for SteeringParams {
    fn default() -> Self {
        Self {
            // Every 30 degrees. Finer buys nothing an animal's turn rate can
            // express.
            candidates: 12,
            look_ahead: 14.0,
            turn_cost: 0.55,
            turn_rate: 1.4,
            slope_penalty: 14.0,
            max_steepness: 0.30,
            water_penalty: 40.0,
            lava_penalty: 400.0,
            goal_weight: 10.0,
        }
    }
}

/// Choose a heading, in radians on the project compass.
///
/// Returns the heading the creature should turn *towards*; the caller limits
/// how fast it actually turns. Also reports whether anything scored tolerably,
/// so a cornered animal can stop rather than walk into the sea at full speed.
///
/// `wade` lets it into the **lake**, never the sea: DESIGN.md, "a lake does
/// not save you, the ocean might". Behaviour sets it for a predator closing on
/// something in the lake; everything else still treats all water alike.
///
/// The open-island case of [`steer_with`], which is what the animals call
/// since the compounds — kept because it is the interface everything about
/// the ground is tested through.
#[allow(dead_code)]
pub fn steer(
    field: &Heightfield,
    hazard: &LavaHazard,
    params: &SteeringParams,
    from: Vec2,
    heading: f32,
    goal: Goal,
    wade: bool,
) -> f32 {
    steer_with(field, hazard, params, from, heading, goal, wade, None)
}

/// The compounds' walls, as steering sees them: what is built, the body
/// trying to get past it, and how hard to avoid walking into it.
pub struct Walls<'a> {
    pub compounds: &'a Compounds,
    pub body: &'a Body,
    /// The animal's feet, so it walks under what is above its head.
    pub feet: f32,
    /// How far ahead it looks for a wall.
    pub probe: f32,
    /// What a heading straight into a wall at arm's length costs.
    pub penalty: f32,
    pub clearance: f32,
}

/// [`steer`], with walls. A heading that runs into one within the probe
/// costs more the sooner it does, so an animal slides along a palisade
/// rather than into it; and the bearing straight at an `Approach` target is
/// tried as well as the fan's twelve, because a gap in a wall is narrower
/// than the space between two of them — a raptor lining up on a half-open
/// gate needs the heading that goes through it, not the two either side.
#[expect(
    clippy::too_many_arguments,
    reason = "steer's inputs plus the walls; a struct for the first seven \
              would only rename them"
)]
pub fn steer_with(
    field: &Heightfield,
    hazard: &LavaHazard,
    params: &SteeringParams,
    from: Vec2,
    heading: f32,
    goal: Goal,
    wade: bool,
    walls: Option<Walls>,
) -> f32 {
    let candidates = params.candidates.max(3);
    let mut best = (f32::MIN, heading);
    let direct = match (&walls, goal) {
        (Some(_), Goal::Approach(target)) if target.distance(from) > 0.01 => {
            let to = (target - from).normalize();
            Some(to.x.atan2(to.y))
        }
        _ => None,
    };

    for candidate in 0..candidates + usize::from(direct.is_some()) {
        let bearing = if candidate < candidates {
            candidate as f32 / candidates as f32 * std::f32::consts::TAU
        } else {
            direct.unwrap_or(heading)
        };
        let direction = heading_vector(bearing);
        let ahead = from + direction * params.look_ahead;

        let mut score = 0.0;

        // --- Where it would end up ---
        //
        // Water is judged half-way as well as at the end, and costs more the
        // deeper it is. `--lake-test` found both: with only the end sampled a
        // predator on a curving beach cut across the water to a dry point
        // beyond it, and once it was wet every heading cost the same, so the
        // goal won and it swam *out* after a hunter in the sea — the one place
        // DESIGN.md says nothing follows you. Grading by depth makes the way
        // back to the shore the cheapest way out of the water.
        for (fraction, share) in [(0.5, 0.5), (1.0, 1.0)] {
            let at = from + direction * params.look_ahead * fraction;
            let depth = SEA_LEVEL - field.height_at(at.x, at.y);
            if depth >= 0.0 && !(wade && field.in_lake(at)) {
                score -= params.water_penalty * share * (1.0 + depth.min(10.0) * 0.1);
            }
        }
        if hazard.touches(ahead) {
            score -= params.lava_penalty;
        }
        // Off the edge of the world is worse than water: there is nothing out
        // there and the heightfield stops being meaningful.
        if ahead.length() > WORLD_SIZE * 0.47 {
            score -= params.water_penalty * 2.0;
        }

        let steepness = 1.0 - field.normal_at(ahead.x, ahead.y).y;
        if steepness > params.max_steepness {
            score -= (steepness - params.max_steepness) * params.slope_penalty * 10.0;
        }

        // A wall in the way: the sooner, the worse. Built geometry is not in
        // the heightfield, so nothing above sees it.
        if let Some(walls) = &walls
            && let Some(hit) = walls.compounds.walks_into(
                from,
                direction,
                walls.probe,
                walls.feet,
                walls.body,
                walls.clearance,
            )
        {
            score -= walls.penalty * (1.0 - hit / walls.probe.max(0.1)).max(0.0);
        }

        // --- Whether it serves the goal ---
        score += match goal {
            // The dot product rather than the resulting distance: a direction
            // that points at the target scores well even when a hill means it
            // will not get there this step.
            Goal::Approach(target) => {
                let want = (target - from).normalize_or_zero();
                direction.dot(want) * params.goal_weight
            }
            Goal::Avoid(threat) => {
                let away = (from - threat).normalize_or_zero();
                direction.dot(away) * params.goal_weight
            }
            Goal::Hold { centre, radius } => {
                let out = from.distance(centre);
                if out <= radius {
                    // Inside its patch: no preference, wander freely.
                    0.0
                } else {
                    // Outside: head back, and the further out the stronger.
                    let back = (centre - from).normalize_or_zero();
                    direction.dot(back) * params.goal_weight * (out / radius).min(3.0)
                }
            }
        };

        // --- What it costs to turn there ---
        let turn = angle_between(heading, bearing).abs();
        score -= turn * params.turn_cost;

        if score > best.0 {
            best = (score, bearing);
        }
    }

    best.1
}

/// Whether a step from `from` to `to` is allowed at all.
///
/// The hard edge under [`steer`]'s soft one. Steering scores water as bad,
/// but an animal turns at a limited rate, and `--lake-test` caught an
/// Allosaurus charging a hunter in the sea: steering said turn back, and the
/// turn took it a body-length out before it came round. So a step that goes
/// **deeper into water it may not enter** is refused, and the animal turns on
/// the spot instead. Coming *out* of water is always allowed, so nothing is
/// ever stranded — a predator that waded a lake after the hunter can still
/// walk back out once the hunter has left it.
pub fn may_step(field: &Heightfield, from: Vec2, to: Vec2, wade: bool) -> bool {
    let depth = |at: Vec2| SEA_LEVEL - field.height_at(at.x, at.y);
    let forbidden = depth(to) > 0.0 && !(wade && field.in_lake(to));
    !forbidden || depth(to) <= depth(from).max(0.0)
}

/// How many ways out an animal has, away from something it wants to escape.
///
/// Reuses the same candidate fan and the same hazard rules as [`steer`], and
/// counts the headings that both lead *away* from `threat` and are somewhere an
/// animal would actually go — not water, not lava, not off the edge of the
/// world, not a cliff. Zero means **cornered**.
///
/// This exists because Andrew made being trapped a rule rather than a mood:
/// 2026-12-03, on a smaller carnivore meeting a bigger one, "random due to
/// environment. if the smaller is trapped by environment it will fight until it
/// escapes." Terrain has been the answer to every other question in this game
/// — it is what a player uses to survive a charge, what stops a chase, what
/// sites the carcasses — and this makes it the answer to that one too, read off
/// the same heightfield as all the rest. A ridge, a lake shore or a lava field
/// at an animal's back is what makes it fight, and none of it is authored.
pub fn escape_routes(
    field: &Heightfield,
    hazard: &LavaHazard,
    params: &SteeringParams,
    from: Vec2,
    threat: Vec2,
) -> usize {
    let candidates = params.candidates.max(3);
    let away = (from - threat).normalize_or_zero();
    let mut ways = 0;

    for candidate in 0..candidates {
        let bearing = candidate as f32 / candidates as f32 * std::f32::consts::TAU;
        let direction = heading_vector(bearing);

        // Away from the threat, generously: anything in the forward hemisphere
        // counts, because an animal does not need to run directly opposite to
        // get clear. Being hemmed in on three sides is not cornered.
        if away != Vec2::ZERO && direction.dot(away) <= 0.0 {
            continue;
        }

        let ahead = from + direction * params.look_ahead;
        let altitude = field.height_at(ahead.x, ahead.y);
        if altitude <= SEA_LEVEL
            || hazard.touches(ahead)
            || ahead.length() > WORLD_SIZE * 0.47
            || 1.0 - field.normal_at(ahead.x, ahead.y).y > params.max_steepness
        {
            continue;
        }
        ways += 1;
    }

    ways
}

/// Somewhere further from `threat` that can actually be walked to, by a way
/// [`steer`] could not see.
///
/// **The one piece of longer-range planning on the islands**, and it exists
/// because `--scatter-test` found what DESIGN.md's "Why no navmesh yet" said
/// local steering would eventually find: a bowl. Four Stegosaurus ninety
/// metres from an attack, every heading away from it a slope too steep to take
/// within fourteen metres, and the only flat way out running *back past the
/// attack* and on down the valley. A fourteen-metre look-ahead cannot see that
/// exit, so they sprinted along the rim for the full time cap.
///
/// So this marches a ray out along each heading of the fan, over ground
/// steering would accept, until it meets water, lava, a slope or `reach`, and
/// returns the end of whichever ray finishes furthest from the threat — if it
/// is meaningfully further than standing still. Called only when an animal has
/// stopped gaining ground, so it costs a few hundred heightfield samples once
/// every few seconds for an animal that is stuck, and nothing for one that is
/// not.
///
/// It is the smallest thing that answers the bowl, and it is deliberately not
/// a pathfinder: a ray is straight, so a dead end that needs two turns to
/// leave is still a dead end. DESIGN.md's fallback for that — a coarse grid
/// over the heightfield — is the next step if this ever proves not enough.
pub fn escape_waypoint(
    field: &Heightfield,
    hazard: &LavaHazard,
    params: &SteeringParams,
    from: Vec2,
    threat: Vec2,
    reach: f32,
) -> Option<Vec2> {
    // Half the look-ahead: fine enough not to step over a ridge crest on the
    // 4 m grid, coarse enough that a 300 m ray is under a hundred samples.
    let step = (params.look_ahead * 0.5).max(2.0);
    let candidates = params.candidates.max(3);
    let standing = from.distance(threat);
    let mut best: Option<(f32, Vec2)> = None;

    for candidate in 0..candidates {
        let bearing = candidate as f32 / candidates as f32 * std::f32::consts::TAU;
        let direction = heading_vector(bearing);
        let mut end = from;
        let mut travelled = 0.0;
        while travelled + step <= reach {
            let next = end + direction * step;
            if field.height_at(next.x, next.y) <= SEA_LEVEL
                || hazard.touches(next)
                || next.length() > WORLD_SIZE * 0.47
                || 1.0 - field.normal_at(next.x, next.y).y > params.max_steepness
            {
                break;
            }
            end = next;
            travelled += step;
        }
        let out = end.distance(threat);
        if best.is_none_or(|(score, _)| out > score) {
            best = Some((out, end));
        }
    }

    // Worth the detour only if it actually gets it somewhere: a few metres
    // along a rim is the same bowl.
    best.filter(|(out, _)| *out > standing + params.look_ahead * 2.0)
        .map(|(_, end)| end)
}

/// Turn `heading` towards `target` by at most `rate * dt`, the short way round.
pub fn turn_towards(heading: f32, target: f32, rate: f32, dt: f32) -> f32 {
    let delta = angle_between(heading, target);
    let step = (rate * dt).min(delta.abs());
    heading + step * delta.signum()
}

/// Signed shortest angle from `from` to `to`, in radians, in `-PI..=PI`.
///
/// The wrap is the whole point and it is where this kind of code goes wrong: a
/// creature heading at 350° that wants 10° must turn 20° right, not 340° left.
pub fn angle_between(from: f32, to: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let delta = (to - from).rem_euclid(TAU);
    if delta > PI { delta - TAU } else { delta }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::heightfield::TerrainParams;

    /// The wrap-around case. A creature at 350° wanting 10° turns 20° right;
    /// getting this wrong sends it the long way round the compass, which looks
    /// like an animal spinning on the spot for no reason.
    #[test]
    fn turning_takes_the_short_way_round() {
        let d = |from: f32, to: f32| angle_between(from.to_radians(), to.to_radians()).to_degrees();

        assert!((d(350.0, 10.0) - 20.0).abs() < 0.01, "{}", d(350.0, 10.0));
        assert!((d(10.0, 350.0) + 20.0).abs() < 0.01, "{}", d(10.0, 350.0));
        assert!((d(0.0, 90.0) - 90.0).abs() < 0.01);
        assert!((d(0.0, 270.0) + 90.0).abs() < 0.01);
        assert!(d(45.0, 45.0).abs() < 0.01);

        // And turning is rate-limited, in the right direction, without
        // overshooting a target that is already close.
        let rate = 1.0;
        let nearly = turn_towards(0.0, 0.05, rate, 1.0);
        assert!(
            (nearly - 0.05).abs() < 1e-5,
            "a small turn should land exactly, got {nearly}",
        );
        let far = turn_towards(0.0, 3.0, rate, 0.1);
        assert!((far - 0.1).abs() < 1e-5, "a big turn is clamped, got {far}");
    }

    /// Steering has to serve the goal when the ground allows it. Tested on
    /// flat water-free ground so only the goal term is in play.
    #[test]
    fn a_goal_is_honoured_on_open_ground() {
        // A flat field at sea level is all water, which every candidate is
        // penalised for equally — so the goal term decides, which is what is
        // being tested.
        let field = Heightfield::default();
        let hazard = LavaHazard::default();
        let params = SteeringParams::default();
        let here = Vec2::ZERO;

        // Approach something due north (+Z).
        let target = Vec2::new(0.0, 200.0);
        let chosen = steer(
            &field,
            &hazard,
            &params,
            here,
            0.0,
            Goal::Approach(target),
            false,
        );
        let direction = heading_vector(chosen);
        assert!(
            direction.y > 0.8,
            "approaching +Z should head +Z, chose {direction:?}",
        );

        // Avoid the same thing, from a heading already pointing at it.
        let chosen = steer(
            &field,
            &hazard,
            &params,
            here,
            0.0,
            Goal::Avoid(target),
            false,
        );
        let direction = heading_vector(chosen);
        assert!(
            direction.y < -0.5,
            "avoiding something at +Z should head -Z, chose {direction:?}",
        );
    }

    /// A creature outside its territory heads back; inside it, it is free.
    #[test]
    fn holding_a_territory_pulls_a_creature_home() {
        let field = Heightfield::default();
        let hazard = LavaHazard::default();
        let params = SteeringParams::default();
        let centre = Vec2::ZERO;
        let radius = 100.0;

        // 300 m east of home, heading further east.
        let far_out = Vec2::new(300.0, 0.0);
        let east = std::f32::consts::FRAC_PI_2;
        let chosen = steer(
            &field,
            &hazard,
            &params,
            far_out,
            east,
            Goal::Hold { centre, radius },
            false,
        );
        let direction = heading_vector(chosen);
        assert!(
            direction.x < -0.5,
            "300 m out it should turn for home, chose {direction:?}",
        );

        // Inside the territory the hold imposes nothing, so the turn cost wins
        // and it keeps its heading.
        let inside = Vec2::new(20.0, 0.0);
        let chosen = steer(
            &field,
            &hazard,
            &params,
            inside,
            east,
            Goal::Hold { centre, radius },
            false,
        );
        assert!(
            angle_between(east, chosen).abs() < 0.3,
            "inside its patch it should carry on, turned {:.2} rad",
            angle_between(east, chosen),
        );
    }

    /// A way out of a bowl has to be a real one: walkable all the way, and
    /// meaningfully further from the threat than standing still. Checked over
    /// many spots on a generated island rather than one hand-picked bowl, so
    /// a terrain change cannot quietly turn this into a test of nothing.
    #[test]
    fn a_way_out_is_walkable_and_gets_somewhere() {
        let field = Heightfield::generate(&TerrainParams::default());
        let hazard = LavaHazard::default();
        let params = SteeringParams::default();
        let walkable = |at: Vec2| {
            field.height_at(at.x, at.y) > SEA_LEVEL
                && 1.0 - field.normal_at(at.x, at.y).y <= params.max_steepness
        };

        let mut found = 0;
        for i in 0..400u32 {
            let from = Vec2::new(
                (i % 20) as f32 * 120.0 - 1140.0,
                (i / 20) as f32 * 120.0 - 1140.0,
            );
            if !walkable(from) {
                continue;
            }
            let threat = from + Vec2::new(-40.0, 10.0);
            let Some(way) = escape_waypoint(&field, &hazard, &params, from, threat, 500.0) else {
                continue;
            };
            found += 1;
            assert!(
                way.distance(threat) > from.distance(threat) + params.look_ahead * 2.0,
                "a way out from {from:?} that gets nowhere: {way:?}",
            );
            // Every step of the straight line to it is ground steering takes.
            let steps = (from.distance(way) / 2.0).ceil() as usize;
            for s in 1..=steps {
                let at = from.lerp(way, s as f32 / steps as f32);
                assert!(
                    field.height_at(at.x, at.y) > SEA_LEVEL,
                    "the way out from {from:?} crosses water at {at:?}",
                );
            }
        }
        assert!(
            found > 20,
            "only {found} ways out found over a whole island"
        );

        // And on an island that is all sea, there is nowhere to go.
        let flat = Heightfield::default();
        assert_eq!(
            escape_waypoint(&flat, &hazard, &params, Vec2::ZERO, Vec2::X, 500.0),
            None,
        );
    }

    /// Lava kills, so it has to outweigh any goal. An animal that would walk
    /// into the crater to reach the player is a bug the player cannot see
    /// coming and would read as the creature being suicidal.
    #[test]
    fn lava_outweighs_wanting_to_go_somewhere() {
        let field = Heightfield::generate(&TerrainParams::default());
        let params = SteeringParams::default();
        let volcano = *field.volcano().expect("the default seed has a volcano");

        // Lava filling the crater, and the creature standing just outside it
        // with a goal on the far side.
        let hazard = LavaHazard {
            crater: Some((volcano.center, volcano.crater_radius)),
            flow: Vec::new(),
        };
        let offset = Vec2::new(volcano.crater_radius + params.look_ahead * 0.6, 0.0);
        let here = volcano.center - offset;
        let across = volcano.center + offset * 3.0;

        let chosen = steer(
            &field,
            &hazard,
            &params,
            here,
            std::f32::consts::FRAC_PI_2,
            Goal::Approach(across),
            false,
        );
        let ahead = here + heading_vector(chosen) * params.look_ahead;
        assert!(
            !hazard.touches(ahead),
            "steering walked into lava at {ahead:?} to reach {across:?}",
        );
    }

    /// DESIGN.md: "a lake does not save you, the ocean might." So a predator
    /// told to wade goes straight into the lake after its target — and still
    /// will not take a step into the sea for one, wade or no wade.
    #[test]
    fn a_wading_predator_takes_the_lake_and_never_the_sea() {
        // Seed 2 has no volcano, and so has a lake.
        let field = Heightfield::generate(&TerrainParams {
            seed: 2,
            ..TerrainParams::default()
        });
        let hazard = LavaHazard::default();
        let params = SteeringParams::default();
        let lake = *field.lake().expect("seed 2 has a lake");
        let dry = |at: Vec2| field.height_at(at.x, at.y) > SEA_LEVEL + 1.0;

        // Walk out from the lake's middle until there is dry ground: the
        // shore, with the water behind it.
        let mut shore = None;
        for bearing in 0..16 {
            let way = heading_vector(bearing as f32 / 16.0 * std::f32::consts::TAU);
            let found = (1..200)
                .map(|step| lake.center + way * step as f32 * 2.0)
                .find(|&at| dry(at));
            if let Some(at) = found
                && field.in_lake(at - way * params.look_ahead)
            {
                shore = Some(at + way * 2.0);
                break;
            }
        }
        let shore = shore.expect("a dry shore around the lake");
        let target = lake.center;
        let want = (target - shore).normalize();

        let wading = steer(
            &field,
            &hazard,
            &params,
            shore,
            0.0,
            Goal::Approach(target),
            true,
        );
        assert!(
            heading_vector(wading).dot(want) > 0.7,
            "told to wade, it still turned away from the lake",
        );
        let ahead = shore + heading_vector(wading) * params.look_ahead;
        assert!(
            field.height_at(ahead.x, ahead.y) <= SEA_LEVEL,
            "it should be heading into the water, aiming at {ahead:?}",
        );

        // Not wading, the same goal does not take it in.
        let dry_shod = steer(
            &field,
            &hazard,
            &params,
            shore,
            0.0,
            Goal::Approach(target),
            false,
        );
        let ahead = shore + heading_vector(dry_shod) * params.look_ahead;
        assert!(
            field.height_at(ahead.x, ahead.y) > SEA_LEVEL,
            "without wading it walked into the lake at {ahead:?}",
        );

        // The sea: from the coast, with the target out over open water, a
        // wading predator still keeps its feet dry.
        let edge = Vec2::new(WORLD_SIZE * 0.45, 0.0);
        let coast = (0..700)
            .map(|step| edge - Vec2::X * step as f32 * 2.0)
            .find(|&at| dry(at))
            .expect("a coast east of the middle");
        assert!(
            !field.in_lake(coast),
            "that coast is the lake's, not the sea's"
        );
        let coast = coast - Vec2::X * 4.0;
        let at_sea = steer(
            &field,
            &hazard,
            &params,
            coast,
            std::f32::consts::FRAC_PI_2,
            Goal::Approach(edge),
            true,
        );
        let ahead = coast + heading_vector(at_sea) * params.look_ahead;
        assert!(
            field.height_at(ahead.x, ahead.y) > SEA_LEVEL || field.in_lake(ahead),
            "it followed its target into the sea at {ahead:?}",
        );

        // And the hard edge under all of that: a step deeper into the sea is
        // refused whatever, a step back out of it never is, and the lake
        // takes a wading animal and refuses a dry-shod one.
        let surf = (0..200)
            .map(|step| coast + Vec2::X * step as f32)
            .find(|&at| field.height_at(at.x, at.y) < SEA_LEVEL - 1.0)
            .expect("the sea east of that coast");
        assert!(!may_step(&field, coast, surf, true), "stepped into the sea");
        assert!(may_step(&field, surf, coast, false), "stranded in the sea");
        let water = shore + want * params.look_ahead;
        assert!(may_step(&field, shore, water, true), "refused the lake");
        assert!(
            !may_step(&field, shore, water, false),
            "waded without leave"
        );
    }
}
