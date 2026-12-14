//! `--view-compound` and `--compound-test`.
//!
//! ```sh
//! cargo run -- --view-compound    # three pictures of a compound, then exit
//! cargo run -- --compound-test    # drive the incursion end to end, PASS/FAIL
//! ```
//!
//! Registered from the compound's own plugin rather than `devtools.rs`, so
//! the compounds can be merged and read as one piece; the flags are listed in
//! `devtools::is_automated` like every other self-test, so neither takes the
//! mouse.

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};

use super::{CompoundParams, Compounds, LadderClimb, ladder};
use crate::creatures::behaviour::{Act, Behaviour, BehaviourParams};
use crate::creatures::{Creature, CreatureParams, Health, Population, Species};
use crate::devtools::has_flag;
use crate::perception::Senses;
use crate::player::{Player, PlayerParams, PlayerVitals};
use crate::world::heightfield::Heightfield;
use crate::world::wind::Wind;

const SHOT_DIR: &str = "userdata/screenshots";

pub(super) fn register(app: &mut App) {
    if has_flag("--view-compound") {
        app.init_resource::<ViewCompound>()
            .add_systems(Update, view_compound);
    }
    if has_flag("--compound-test") {
        // One raptor and nothing else to hunt instead of the hunter, and a
        // short wait under the roof: the give-up is the same rule whatever
        // the number, and two minutes of it proves nothing extra.
        app.insert_resource(CreatureParams {
            roster: vec![Population {
                species: Species::velociraptor(),
                count: 1,
            }],
            enabled: true,
            roll: false,
        })
        .insert_resource(BehaviourParams {
            give_up_seconds: TEST_GIVE_UP,
            ..default()
        })
        .init_resource::<CompoundTest>()
        // After the animals have decided, so this frame's act is judged; and
        // before the ladder, so an `E` pressed here is seen by it this frame.
        .add_systems(
            Update,
            compound_test
                .after(crate::creatures::Deciding)
                .before(ladder::climb_ladders),
        );
    }
}

fn capture(commands: &mut Commands, name: &str) {
    if let Err(err) = std::fs::create_dir_all(SHOT_DIR) {
        error!("could not create {SHOT_DIR}: {err}");
        return;
    }
    let path = format!("{SHOT_DIR}/{name}");
    info!("saving screenshot to {path}");
    commands
        .spawn(Screenshot::primary_window())
        .observe(save_to_disk(path));
}

/// Point the camera, flying, so gravity does not drag it out of frame.
fn place_camera(player: &mut Player, transform: &mut Transform, eye: Vec3, target: Vec3) {
    let direction = (target - eye).normalize_or(Vec3::NEG_Z);
    let horizontal = Vec2::new(direction.x, direction.z).normalize_or(Vec2::NEG_Y);
    player.noclip = true;
    player.yaw = (-horizontal.x).atan2(-horizontal.y);
    player.pitch = direction.y.asin();
    transform.translation = eye;
    transform.rotation = Quat::from_rotation_y(player.yaw) * Quat::from_rotation_x(player.pitch);
}

fn world(site: &super::Compound, a: f32, n: f32, up: f32) -> Vec3 {
    let p = site.centre + site.across * a + site.inward * n;
    Vec3::new(p.x, site.level + up, p.y)
}

#[derive(Resource, Default)]
struct ViewCompound {
    step: usize,
}

/// Three pictures: from the air over the gate, at the gate on foot, and in
/// the yard looking at the building, the ladder and the catwalk with the
/// gate open behind. The first is placed by two seconds, so `--shot` alongside
/// captures it as `auto.png` too.
fn view_compound(
    mut commands: Commands,
    time: Res<Time>,
    mut state: ResMut<ViewCompound>,
    mut compounds: ResMut<Compounds>,
    mut exit: MessageWriter<AppExit>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    let now = time.elapsed_secs();
    let (mut player, mut transform) = player.into_inner();
    let Some(site) = compounds.sites.first().cloned() else {
        if now > 3.0 {
            warn!("--view-compound: this island has no compound");
            exit.write(AppExit::error());
        }
        return;
    };
    let h = site.half;
    // (when, what): place a view, or take its picture.
    let plan: [(f32, &str); 11] = [
        (2.0, "aerial"),
        (4.5, "compound_aerial.png"),
        (5.0, "gate"),
        (6.5, "compound_gate.png"),
        (7.0, "inside"),
        (8.8, "compound_inside.png"),
        (9.0, "ladder"),
        (10.5, "compound_ladder.png"),
        (11.0, "catwalk"),
        (12.5, "compound_catwalk.png"),
        (13.5, "exit"),
    ];
    let Some(&(at, what)) = plan.get(state.step) else {
        return;
    };
    if now < at {
        return;
    }
    state.step += 1;
    match what {
        "aerial" => {
            let eye = world(&site, -h * 0.9, -h - 34.0, 30.0);
            place_camera(
                &mut player,
                &mut transform,
                eye,
                world(&site, 0.0, 0.0, 0.0),
            );
            info!(
                "--view-compound: over the compound at {:.0}, {:.0}",
                site.centre.x, site.centre.y
            );
        }
        "gate" => {
            let eye = world(&site, 2.5, -h - 11.0, 1.75);
            place_camera(&mut player, &mut transform, eye, world(&site, 0.0, -h, 2.2));
        }
        "inside" => {
            // The gate open behind, so the slid door shows.
            if let Some(first) = compounds.sites.first_mut() {
                first.gate.open = 1.0;
                first.gate.held_for = 0.0;
            }
            let eye = world(&site, h * 0.55, -h + 3.0, 4.2);
            place_camera(
                &mut player,
                &mut transform,
                eye,
                world(&site, -h * 0.3, h * 0.45, 1.5),
            );
        }
        "ladder" => {
            // Close in on the ladder and the roof's edge, from the yard.
            let ladder = site.ladder;
            let out = Vec3::new(ladder.out.x, 0.0, ladder.out.y);
            let side = Vec3::new(-ladder.out.y, 0.0, ladder.out.x);
            let foot = Vec3::new(ladder.foot.x, ladder.bottom, ladder.foot.y);
            let eye = foot + out * 5.5 + side * 3.0 + Vec3::Y * 1.75;
            place_camera(&mut player, &mut transform, eye, foot + Vec3::Y * 2.2);
        }
        "catwalk" => {
            // From the roof, across the yard to the catwalk and its stair.
            let ladder = site.ladder;
            let eye = Vec3::new(ladder.top.x, ladder.roof + 1.75, ladder.top.y);
            let stair = (site.stair.min + site.stair.max) * 0.5;
            place_camera(
                &mut player,
                &mut transform,
                eye,
                Vec3::new(stair.x, site.level + 1.6, stair.y),
            );
        }
        "exit" => {
            info!("--view-compound: done");
            exit.write(AppExit::Success);
        }
        name => capture(&mut commands, name),
    }
}

/// How long the raptor waits under the roof in the test before giving up.
const TEST_GIVE_UP: f32 = 12.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Setup,
    GateOpens,
    GateCloses,
    Walls,
    Incursion,
    Siege,
    Shoot,
    Done,
}

#[derive(Resource, Default)]
struct CompoundTest {
    phase: Phase,
    started: f32,
    failures: Vec<String>,
    passes: Vec<String>,
    opened_after: Option<f32>,
    closing_after: Option<f32>,
    // Walls.
    deepest: f32,
    nearest: f32,
    // Incursion.
    path: Vec<Vec2>,
    leg: usize,
    pressed_e: bool,
    raptor_inside: bool,
    hunter_inside: bool,
    gate_at_entry: f32,
    reported: f32,
    health_on_roof: f32,
    // Siege.
    besieged: bool,
    gave_up: bool,
    raptor_highest: f32,
    // Shoot.
    fired: bool,
    eye: Vec3,
    wall_plane: (Vec2, f32),
    wall_hit: Option<Vec3>,
    struck: bool,
    seen_through_wall: bool,
    sight_checks: u32,
    raptor_health: f32,
}

impl CompoundTest {
    fn check(&mut self, ok: bool, what: String) {
        if ok {
            info!("--compound-test: PASS — {what}");
            self.passes.push(what);
        } else {
            warn!("--compound-test: FAIL — {what}");
            self.failures.push(what);
        }
    }

    fn next(&mut self, phase: Phase, now: f32) {
        self.phase = phase;
        self.started = now;
    }
}

/// The messages the shooting phase reads and writes.
type Rounds<'w, 's> = (
    MessageWriter<'w, crate::weapons::Fire>,
    MessageReader<'w, 's, crate::impact::Missed>,
    MessageReader<'w, 's, crate::impact::Struck>,
);

type Raptors<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Transform,
        &'static mut Creature,
        &'static mut Behaviour,
        &'static Species,
        &'static Senses,
        &'static Health,
    ),
    Without<Player>,
>;

/// Drive the whole mechanic: the gate's cycle, a wall that stops the hunter,
/// a raptor close behind slipping in through the gate, the ladder by `E`, the
/// raptor waiting under the roof and giving up, and a round stopped by the
/// palisade with the raptor behind it unable to see through.
#[expect(
    clippy::too_many_arguments,
    reason = "the test drives the hunter, the keys, the raptor, the wind and a \
              rifle, and judges against the gate, the ladder and the hunter's \
              health"
)]
fn compound_test(
    time: Res<Time>,
    field: Res<Heightfield>,
    compounds: Res<Compounds>,
    params: Res<CompoundParams>,
    player_params: Res<PlayerParams>,
    climbing: Res<LadderClimb>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut vitals: ResMut<PlayerVitals>,
    mut wind: ResMut<Wind>,
    mut state: ResMut<CompoundTest>,
    mut exit: MessageWriter<AppExit>,
    player: Single<(&mut Player, &mut Transform), Without<Creature>>,
    mut raptors: Raptors,
    rounds: Rounds,
) {
    let (mut fire, mut missed, mut struck) = rounds;
    let now = time.elapsed_secs();
    let dt = time.delta_secs();
    let elapsed = now - state.started;
    let (mut hunter, mut at) = player.into_inner();
    let eye_height = player_params.stand_eye_height;
    let walk = player_params.walk_speed;

    let Some(site) = compounds.sites.first().cloned() else {
        if now > 4.0 {
            state.check(false, "the island has a compound to test".into());
            exit.write(AppExit::error());
        }
        return;
    };
    let gate = site.gate;
    let stand = |at: &mut Transform, spot: Vec2| {
        at.translation = Vec3::new(spot.x, site.level + eye_height, spot.y);
    };
    let face = |hunter: &mut Player, at: &mut Transform, toward: Vec2| {
        let dir = (toward - at.translation.xz()).normalize_or(Vec2::Y);
        hunter.yaw = (-dir.x).atan2(-dir.y);
        hunter.pitch = 0.0;
        at.rotation = Quat::from_rotation_y(hunter.yaw);
    };
    let Ok((mut raptor_at, mut raptor, mut behaviour, species, senses, health)) =
        raptors.single_mut()
    else {
        if now > 4.0 {
            state.check(false, "one Velociraptor on the island".into());
            exit.write(AppExit::error());
        }
        return;
    };
    let put_raptor = |raptor_at: &mut Transform, spot: Vec2| {
        raptor_at.translation = Vec3::new(
            spot.x,
            field.height_at(spot.x, spot.y) + species.leg_length,
            spot.y,
        );
    };
    let bearing = |v: Vec2| v.x.atan2(v.y);

    match state.phase {
        Phase::Setup => {
            if now < 2.0 {
                return;
            }
            vitals.health = 10_000.0;
            hunter.noclip = false;
            // Out of the way while the gate and the walls are tried.
            let away = site.centre - site.inward * 420.0;
            put_raptor(&mut raptor_at, away);
            behaviour.ignoring_hunter_for = 1000.0;
            behaviour.home = away;
            stand(&mut at, gate.centre - gate.inward * 3.0);
            info!(
                "--compound-test: compound at {:.0}, {:.0}, gate facing {:?}; the hunter \
                 walks up to it",
                site.centre.x, site.centre.y, -site.inward,
            );
            state.next(Phase::GateOpens, now);
        }
        Phase::GateOpens => {
            stand(&mut at, gate.centre - gate.inward * 3.0);
            if gate.open >= 1.0 && state.opened_after.is_none() {
                state.opened_after = Some(elapsed);
            }
            if let Some(after) = state.opened_after {
                let ok = (after - params.gate_open_seconds).abs() < 0.6;
                state.check(
                    ok,
                    format!(
                        "the gate opens for the hunter in {after:.1} s (wanted {:.1})",
                        params.gate_open_seconds
                    ),
                );
                stand(&mut at, gate.centre - gate.inward * 25.0);
                state.next(Phase::GateCloses, now);
            } else if elapsed > params.gate_open_seconds + 3.0 {
                state.check(false, "the gate opens for the hunter".into());
                state.next(Phase::GateCloses, now);
            }
        }
        Phase::GateCloses => {
            stand(&mut at, gate.centre - gate.inward * 25.0);
            if gate.open < 1.0 && state.closing_after.is_none() {
                state.closing_after = Some(elapsed);
            }
            let limit = params.gate_hold_seconds + params.gate_close_seconds + 3.0;
            if gate.open <= 0.0 || elapsed > limit {
                let held = state.closing_after.unwrap_or(f32::MAX);
                state.check(
                    gate.open <= 0.0
                        && (held - params.gate_hold_seconds).abs() < 0.6
                        && (elapsed - params.gate_hold_seconds - params.gate_close_seconds).abs()
                            < 1.0,
                    format!(
                        "it holds {held:.1} s once the hunter has gone and is shut after \
                         {elapsed:.1} s (wanted {:.1} and {:.1})",
                        params.gate_hold_seconds,
                        params.gate_hold_seconds + params.gate_close_seconds,
                    ),
                );
                // Inside, walking at the right-hand wall.
                let inner = site.half - site.wall_thickness * 0.5;
                let spot = site.centre + site.across * (inner - 3.0) - site.inward * 4.0;
                stand(&mut at, spot);
                face(&mut hunter, &mut at, spot + site.across);
                keys.press(KeyCode::KeyW);
                state.deepest = f32::MIN;
                state.nearest = f32::MAX;
                state.next(Phase::Walls, now);
            }
        }
        Phase::Walls => {
            let inner = site.half - site.wall_thickness * 0.5;
            // How far the hunter's near shoulder is from the wall's inner
            // face: negative would be inside the wall.
            let gap = inner - (at.translation.xz() - site.centre).dot(site.across) - 0.3;
            state.deepest = state.deepest.max(-gap);
            state.nearest = state.nearest.min(gap);
            if elapsed < 2.5 {
                return;
            }
            keys.release(KeyCode::KeyW);
            let (deepest, nearest) = (state.deepest, state.nearest);
            state.check(
                deepest <= 0.05 && nearest < 0.15,
                format!(
                    "walking into the palisade for 2.5 s, the hunter's shoulder comes to \
                     {nearest:.2} m from it and never into it",
                ),
            );

            // The incursion: the hunter walks up to the gate with a raptor
            // twelve metres behind, through it, and to the ladder.
            let start = gate.outer() - gate.inward * 14.0;
            state.path = vec![start, gate.outer(), gate.inner(), site.ladder.foot];
            state.leg = 0;
            stand(&mut at, start);
            face(&mut hunter, &mut at, gate.outer());
            let behind = start - gate.inward * 12.0;
            put_raptor(&mut raptor_at, behind);
            raptor.heading = bearing(gate.inward);
            behaviour.ignoring_hunter_for = 0.0;
            behaviour.leaving_tree = None;
            behaviour.home = behind;
            // Scent carried along the building's ladder face, which is where a
            // raptor following the hunter to the ladder ends up — so it keeps
            // its nose on them up there when the roof hides them from its eyes.
            let from = -site.across;
            wind.from_bearing = bearing(from).to_degrees().rem_euclid(360.0);
            info!("--compound-test: the hunter walks for the gate with a Velociraptor 12 m behind");
            state.next(Phase::Incursion, now);
        }
        Phase::Incursion => {
            if keys.just_pressed(KeyCode::KeyE) || state.pressed_e {
                keys.release(KeyCode::KeyE);
            }
            let raptor_here = raptor_at.translation.xz();
            if compounds.inside(raptor_here) == Some(0) && !state.raptor_inside {
                state.raptor_inside = true;
                info!(
                    "--compound-test: the raptor is inside, through a gate {:.0}% open",
                    gate.open * 100.0
                );
            }
            if elapsed > state.reported + 2.0 {
                state.reported = elapsed;
                info!(
                    "--compound-test: t+{elapsed:.0}s raptor {} {:.1} m from the hunter, gate \
                     {:.0}%, hunter health {:.0}",
                    behaviour.act.name(),
                    raptor_here.distance(at.translation.xz()),
                    gate.open * 100.0,
                    vitals.health,
                );
            }

            if !state.pressed_e {
                // Walk the path; wait at the gate until the gap fits.
                let here = at.translation.xz();
                let Some(&next) = state.path.get(state.leg + 1) else {
                    return;
                };
                let through_gate = state.leg == 1;
                if through_gate && gate.gap() < 0.9 {
                    return;
                }
                if compounds.inside(here) == Some(0) && !state.hunter_inside {
                    state.hunter_inside = true;
                    state.gate_at_entry = gate.open;
                }
                let step = walk * dt;
                let to = next - here;
                let moved = if to.length() <= step {
                    state.leg += 1;
                    next
                } else {
                    here + to.normalize() * step
                };
                stand(&mut at, moved);
                face(&mut hunter, &mut at, next);
                if state.leg + 1 >= state.path.len() {
                    // At the foot of the ladder, facing it: `E`.
                    face(&mut hunter, &mut at, site.ladder.on);
                    keys.press(KeyCode::KeyE);
                    state.pressed_e = true;
                    info!("--compound-test: at the ladder, E");
                }
                return;
            }

            if climbing.reached_roof > 0 && !climbing.holds_the_player() {
                let on_roof = (at.translation.y - eye_height - site.ladder.roof).abs() < 0.3;
                state.check(
                    on_roof,
                    format!(
                        "E at the foot of the ladder took the hunter up onto the roof \
                         ({:.1} m)",
                        at.translation.y - eye_height - site.level,
                    ),
                );
                state.health_on_roof = vitals.health;
                state.raptor_highest = f32::MIN;
                state.next(Phase::Siege, now);
            } else if elapsed > 45.0 {
                state.check(false, "the hunter reached the roof by the ladder".into());
                state.next(Phase::Siege, now);
            }
        }
        Phase::Siege => {
            let lifted = raptor_at.translation.y - species.leg_length - site.level;
            state.raptor_highest = state.raptor_highest.max(lifted);
            if compounds.inside(raptor_at.translation.xz()) == Some(0) {
                state.raptor_inside = true;
            }
            if behaviour.act == Act::Besiege && !state.besieged {
                state.besieged = true;
                info!(
                    "--compound-test: the raptor waits under the roof, {:.1} m off",
                    raptor_at.translation.xz().distance(at.translation.xz())
                );
            }
            if behaviour.leaving_tree.is_some() && !state.gave_up {
                state.gave_up = true;
                state.started = now - TEST_GIVE_UP - 30.0 + 3.0;
                info!("--compound-test: it gives up and wanders off");
            }
            if elapsed > state.reported + 3.0 {
                state.reported = elapsed;
                info!(
                    "--compound-test: t+{elapsed:.0}s on the roof; raptor {} {:.1} m off, \
                     sees {} smells {}",
                    behaviour.act.name(),
                    raptor_at.translation.xz().distance(at.translation.xz()),
                    senses.sees,
                    senses.smells,
                );
            }
            if elapsed < TEST_GIVE_UP + 30.0 {
                return;
            }
            let bitten = vitals.health < state.health_on_roof;
            let entry = state.gate_at_entry;
            let raptor_inside = state.raptor_inside;
            state.check(
                raptor_inside,
                format!(
                    "the raptor close behind slipped in through the cycling gate (open \
                     {:.0}% as the hunter went in)",
                    entry * 100.0
                ),
            );
            let (besieged, gave_up, highest) =
                (state.besieged, state.gave_up, state.raptor_highest);
            state.check(
                besieged && gave_up && !bitten && highest < 0.3,
                format!(
                    "it could not follow onto the roof (never {highest:.2} m off the yard), \
                     waited under it: {besieged}, gave up: {gave_up}, bit the hunter up there: \
                     {bitten}"
                ),
            );

            // A wall between the hunter and the raptor.
            let raptor_here = raptor_at.translation.xz();
            let rel = raptor_here - site.centre;
            let (axis, sign) = if rel.x.abs() > rel.y.abs() {
                (Vec2::X, rel.x.signum())
            } else {
                (Vec2::Y, rel.y.signum())
            };
            let normal = axis * sign;
            let wall = site.centre.dot(normal) + site.half;
            let along = raptor_here - normal * raptor_here.dot(normal);
            let outside = along + normal * (wall + 6.0);
            hunter.noclip = false;
            stand(&mut at, outside);
            state.eye = at.translation;
            state.wall_plane = (normal, wall);
            state.raptor_health = health.current;
            behaviour.ignoring_hunter_for = 0.0;
            state.next(Phase::Shoot, now);
            info!("--compound-test: the hunter outside the wall, the raptor beyond it");
        }
        Phase::Shoot => {
            stand(&mut at, state.eye.xz());
            let target = raptor_at.translation;
            face(&mut hunter, &mut at, target.xz());
            // Turn it to face the hunter, so only the wall can hide them.
            raptor.heading = bearing(at.translation.xz() - target.xz());
            let raptor_eye = target + Vec3::Y * (species.eye_height() - species.leg_length);
            let in_range = raptor_eye.distance(at.translation) < species.senses.sight_range;
            let terrain_clear =
                crate::perception::line_of_sight_clear(&field, raptor_eye, at.translation, 4.0);
            if elapsed > 0.3 && in_range && terrain_clear {
                state.sight_checks += 1;
                state.seen_through_wall |= senses.sees;
            }
            if elapsed > 0.8 && !state.fired {
                let from = at.translation;
                let dir = (target - from).normalize();
                fire.write(crate::weapons::Fire { from, dir });
                state.fired = true;
                info!("--compound-test: a round at the raptor through the wall");
            }
            let (normal, wall) = state.wall_plane;
            for miss in missed.read() {
                let off = (miss.at.xz().dot(normal) - wall).abs();
                if off < 1.0 {
                    state.wall_hit = Some(miss.at);
                }
            }
            if struck.read().count() > 0 {
                state.struck = true;
            }
            if elapsed < 2.5 {
                return;
            }
            let (checks, seen) = (state.sight_checks, state.seen_through_wall);
            state.check(
                checks > 10 && !seen,
                format!(
                    "the raptor, facing the hunter 6 m beyond the wall with the ground clear, \
                     never saw them ({checks} frames)"
                ),
            );
            let hit = state.wall_hit;
            let untouched = !state.struck && health.current >= state.raptor_health;
            state.check(
                hit.is_some() && untouched,
                format!("the round stopped in the palisade at {hit:?}, the raptor untouched"),
            );
            state.next(Phase::Done, now);
        }
        Phase::Done => {
            let failed = state.failures.len();
            if failed == 0 {
                info!(
                    "--compound-test: PASS — {} checks: the gate leaks, the walls hold, the \
                     roof is out of reach",
                    state.passes.len()
                );
                exit.write(AppExit::Success);
            } else {
                warn!(
                    "--compound-test: FAIL — {failed} of {} checks failed",
                    failed + state.passes.len()
                );
                exit.write(AppExit::error());
            }
        }
    }
}
