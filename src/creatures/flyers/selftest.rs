//! `--flyer-test`: the flyers end to end, unattended, exiting non-zero on a
//! failure. And `--view-flyer NAME`, a camera that flies beside one flyer of
//! that kind, for a `--shot`.
//!
//! Every kind is put over the test island, a flock of three each, so one run
//! sees all four. In turn:
//!
//! 1. **They fly, and keep off the ground.** Eight seconds of every flyer:
//!    each has gone a good way, and hardly a moment is spent lower than the
//!    clearance over the ground.
//! 2. **Portraits.** A camera beside one of each kind, photographed to
//!    `flyer-<name>.png`.
//! 3. **A shot flushes a flock.** One circling 150 m off; a gunshot where the
//!    hunter stands. Once the report has reached it, it is flushed, and six
//!    seconds on it is further away and higher.
//! 4. **The hunter flushes a flock.** One brought round low over the hunter's
//!    head is flushed, from the hunter.
//! 5. **Ravens come to a kill.** A Stegosaurus killed 120 m off, the ravens
//!    circling 200 m from it, and a Pteranodon flock as far the other side:
//!    the ravens find it and circle low over it, and the Pteranodons, which
//!    are not scavengers, do not. Photographed from beside the body,
//!    `flyer-carrion.png`.

use bevy::prelude::*;

use super::{Flock, FlockMode, Flocks, Flyer, FlyerCalled, FlyerParams, Flying, circle_floor};
use crate::creatures::{Body, Creature, CreatureParams, Population, Species};
use crate::player::Player;
use crate::world::foliage::Trees;
use crate::world::heightfield::{Heightfield, SEA_LEVEL};

const SHOT_DIR: &str = "userdata/screenshots";

/// Phase 4's circle: its middle, off where the hunter stands, and its size.
const LOW_CENTRE: Vec2 = Vec2::new(8.0, 0.0);
const LOW_RADIUS: f32 = 18.0;
/// Where phase 5's kill is, off where the hunter stands.
const KILL_OFFSET: Vec2 = Vec2::new(0.0, 120.0);

pub fn register(app: &mut App) {
    let test = crate::devtools::has_flag("--flyer-test");
    let view = viewed_kind();
    if !test && view.is_none() {
        return;
    }
    // Every kind over this island, one flock each, so the kind asked for is
    // there whichever island it is.
    let biome = crate::devtools::forced_biome().unwrap_or_default();
    let mut params = FlyerParams::default();
    for species in &mut params.species {
        species.island = biome;
        species.flocks = 1;
        species.flock = [3, 3];
    }
    app.insert_resource(params);
    if let Some(wanted) = view {
        app.insert_resource(ViewFlyer { wanted })
            .add_systems(Update, view_flyer.after(Flying));
    }
    if test {
        // One animal, to be the kill.
        app.insert_resource(CreatureParams {
            roster: vec![Population {
                species: Species::stegosaurus(),
                count: 1,
            }],
            enabled: true,
            roll: false,
        })
        .init_resource::<FlyerTest>()
        .add_systems(Update, flyer_test.after(Flying));
    }
}

/// `--view-flyer NAME`: which kind, lower-cased, matched as a substring.
fn viewed_kind() -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    let index = args.iter().position(|arg| arg == "--view-flyer")?;
    Some(
        args.get(index + 1)
            .filter(|next| !next.starts_with("--"))
            .map(|name| name.to_lowercase())
            .unwrap_or_default(),
    )
}

#[derive(Resource)]
struct ViewFlyer {
    wanted: String,
}

type Flyers<'w, 's> =
    Query<'w, 's, (Entity, &'static mut Transform, &'static mut Flyer), Without<Player>>;

type Hunter<'w, 's> = Single<
    'w,
    's,
    (&'static mut Transform, &'static mut Player),
    (Without<Flyer>, Without<Creature>),
>;

/// The animal phase 5 kills, kept apart from the hunter and the flyers.
type Animals<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static mut Transform),
    (With<Creature>, Without<Player>, Without<Flyer>),
>;

/// Put the camera under a flyer, a little ahead of it and to one side,
/// looking up at it against the sky as the hunter sees one: the shape of
/// its wings, and both wingtips in the picture. From above, a dark wing was
/// lost against the sea and the forest; from level with it, the wings were
/// edge on, a sliver.
fn beside(field: &Heightfield, at: Vec3, velocity: Vec3, wingspan: f32) -> (Vec3, Vec3) {
    let along = velocity.xz().normalize_or(Vec2::X);
    let side = Vec2::new(-along.y, along.x);
    let off = wingspan * 2.2 + 2.0;
    let flat = (side * 0.6 + along * 0.4).normalize();
    let mut eye = at + Vec3::new(flat.x, 0.0, flat.y) * off * 0.55 - Vec3::Y * off * 0.85;
    eye.y = eye
        .y
        .max(field.height_at(eye.x, eye.z).max(SEA_LEVEL) + 2.0);
    (eye, at)
}

/// Somewhere to photograph a kill and the flock over it from: on the ground
/// 40 to 75 m off, with neither the island nor a tree between the eye and
/// the body, the middle of the circle or either side of it; and, if
/// anywhere has it, with the sky behind the flock rather than a hillside. A
/// fixed vantage on a hillside looked into the slope, and one that minded
/// only the terrain looked into a pine. A kill in a hollow may have nowhere
/// on the ground that sees it all, and then it is from the air, over
/// everything near. Says which.
fn vantage(
    field: &Heightfield,
    trees: &Trees,
    site: Vec2,
    over: f32,
    radius: f32,
) -> (Vec3, &'static str) {
    let ground = |xz: Vec2| field.height_at(xz.x, xz.y).max(SEA_LEVEL);
    let body = Vec3::new(site.x, ground(site) + 1.0, site.y);
    let flock = body + Vec3::Y * over;
    let sees_it_all = |eye: Vec3, at: Vec2| {
        // Not in a tree: one at the eye's own end of a line hides nothing
        // by `Trees::hides`, and a camera in its crown sees only needles.
        if trees.climbable_near(at, 4.0, 0.0).is_some() {
            return false;
        }
        let across = (site - at).normalize_or(Vec2::X).perp() * radius;
        let across = Vec3::new(across.x, 0.0, across.y);
        [body, flock, flock + across, flock - across]
            .iter()
            .all(|mark| {
                crate::perception::line_of_sight_clear(field, eye, *mark, 2.0)
                    && !trees.hides(eye, *mark, 0.5, None)
            })
    };
    // Whether the sky is what is behind the flock seen from `eye`, for a
    // black bird to stand out: in a valley, a vantage on the ground looked
    // down on the ravens against the far slope, and they were lost on it.
    let sky_behind = |eye: Vec3| {
        let beyond = flock + (flock - eye).normalize_or(Vec3::Y) * 400.0;
        crate::perception::line_of_sight_clear(field, flock, beyond, 4.0)
    };
    for (pass, how) in [(0, "the ground, the sky behind them"), (1, "the ground")] {
        for distance in [50.0, 40.0, 60.0, 75.0] {
            for k in 0..24 {
                let at =
                    site + Vec2::from_angle(k as f32 / 24.0 * std::f32::consts::TAU) * distance;
                let eye = Vec3::new(at.x, ground(at) + 3.0, at.y);
                if (pass == 1 || sky_behind(eye)) && sees_it_all(eye, at) {
                    return (eye, how);
                }
            }
        }
    }
    let aside = site + Vec2::new(45.0, 0.0);
    let highest = (0..12)
        .map(|k| site + Vec2::from_angle(k as f32 / 12.0 * std::f32::consts::TAU) * 45.0)
        .map(ground)
        .fold(flock.y, f32::max);
    (Vec3::new(aside.x, highest + 20.0, aside.y), "the air")
}

/// Aim the hunter's camera from `eye` at `target`, in noclip, as the other
/// dev views do.
fn look(hunter: &mut (Mut<Transform>, Mut<Player>), eye: Vec3, target: Vec3) {
    let (transform, player) = hunter;
    let direction = (target - eye).normalize_or(Vec3::NEG_Z);
    player.noclip = true;
    let flat = Vec2::new(direction.x, direction.z).normalize_or(Vec2::NEG_Y);
    player.yaw = (-flat.x).atan2(-flat.y);
    player.pitch = direction.y.clamp(-1.0, 1.0).asin();
    transform.translation = eye;
    transform.rotation = Quat::from_rotation_y(player.yaw) * Quat::from_rotation_x(player.pitch);
}

fn view_flyer(
    view: Res<ViewFlyer>,
    params: Res<FlyerParams>,
    field: Res<Heightfield>,
    flyers: Flyers,
    hunter: Hunter,
) {
    let subject = flyers.iter().find(|(_, _, flyer)| {
        params
            .species
            .get(flyer.kind)
            .is_some_and(|it| it.name.to_lowercase().contains(&view.wanted))
    });
    let Some((_, at, flyer)) = subject else {
        return;
    };
    let wingspan = params.species[flyer.kind].body.wingspan;
    let (eye, target) = beside(&field, at.translation, flyer.velocity, wingspan);
    let mut hunter = hunter.into_inner();
    look(&mut hunter, eye, target);
}

#[derive(Resource, Default)]
struct FlyerTest {
    phase: u8,
    started: f32,
    /// Whether this phase has been set up: once, on its first frame. A
    /// setup run on every frame of its first tenth of a second killed the
    /// Stegosaurus on one frame and found nothing to kill on the next.
    ready: bool,
    /// Where the hunter landed: everything is placed from here.
    anchor: Vec3,
    /// Phase 1: where each flyer was last frame and how far it has flown,
    /// samples taken and how many under the clearance.
    start: Vec<(Entity, Vec3, f32)>,
    samples: usize,
    low: usize,
    /// Phase 2: which kind is being photographed, and whether it has been.
    portrait: usize,
    photographed: bool,
    /// The flock a phase is about, and the second one phase 5 watches.
    flock: Option<usize>,
    other: Option<usize>,
    /// Phase 3: where the flock was, and how high, when the shot was fired.
    before: Option<(Vec2, f32)>,
    kill: Option<(Entity, Vec2)>,
    /// Phase 5: when the ravens were first over the kill and how high over
    /// it, when they were first low over it, and where it is photographed
    /// from.
    arrived: Option<(f32, f32)>,
    down: Option<f32>,
    vantage: Option<Vec3>,
    /// Phase 4: the nearest any of the flock has come to the hunter's eye.
    nearest: f32,
    calls: usize,
    failures: Vec<String>,
}

impl FlyerTest {
    fn fail(&mut self, what: String) {
        warn!("--flyer-test: FAIL — {what}");
        self.failures.push(what);
    }

    fn next(&mut self, now: f32) {
        self.phase += 1;
        self.started = now;
        self.ready = false;
        self.photographed = false;
    }
}

fn photograph(commands: &mut Commands, name: &str) {
    std::fs::create_dir_all(SHOT_DIR).ok();
    let path = format!("{SHOT_DIR}/{name}.png");
    info!("--flyer-test: photographed to {path}");
    commands
        .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
        .observe(bevy::render::view::screenshot::save_to_disk(path));
}

/// Where a flock is: the middle of its members, and how high they are over
/// the ground under them, on average.
fn whereabouts(flock: &Flock, flyers: &Flyers, field: &Heightfield) -> Option<(Vec2, f32)> {
    let at: Vec<Vec3> = flock
        .members
        .iter()
        .filter_map(|it| flyers.get(*it).ok())
        .map(|(_, transform, _)| transform.translation)
        .collect();
    if at.is_empty() {
        return None;
    }
    let middle = at.iter().map(|it| it.xz()).sum::<Vec2>() / at.len() as f32;
    let up = at
        .iter()
        .map(|it| it.y - field.height_at(it.x, it.z).max(SEA_LEVEL))
        .sum::<f32>()
        / at.len() as f32;
    Some((middle, up))
}

/// Move a flock to circle `centre` at `height` and put its members on the
/// circle, flying round it.
fn relocate(
    flock: &mut Flock,
    centre: Vec2,
    radius: f32,
    height: f32,
    field: &Heightfield,
    flyers: &mut Flyers,
    airspeed: f32,
) {
    flock.home = centre;
    flock.anchor = centre;
    flock.radius = radius;
    flock.height = height;
    flock.base = circle_floor(field, centre, radius);
    flock.mode = FlockMode::Soaring;
    flock.circling_for = 600.0;
    let count = flock.members.len().max(1);
    for (k, member) in flock.members.iter().enumerate() {
        if let Ok((_, mut transform, mut flyer)) = flyers.get_mut(*member) {
            let out = Vec2::from_angle(k as f32 / count as f32 * std::f32::consts::TAU);
            let spot = centre + out * radius * flyer.reach;
            transform.translation = Vec3::new(spot.x, flock.base + height + flyer.lift, spot.y);
            let along = out.perp() * flock.sense;
            flyer.velocity = Vec3::new(along.x, 0.0, along.y) * airspeed;
        }
    }
}

/// Run the phases in turn. See the module's notes.
#[expect(
    clippy::too_many_arguments,
    reason = "the test places flocks, the hunter and a kill, fires a shot, and \
              judges against the flocks, the flyers and the camera"
)]
fn flyer_test(
    mut commands: Commands,
    time: Res<Time>,
    field: Res<Heightfield>,
    trees: Res<Trees>,
    params: Res<FlyerParams>,
    mut flocks: ResMut<Flocks>,
    mut state: ResMut<FlyerTest>,
    mut flyers: Flyers,
    mut animals: Animals,
    hunter: Hunter,
    signals: Res<crate::perception::HunterSignals>,
    mut shots: MessageWriter<crate::weapons::Gunshot>,
    mut calls: MessageReader<FlyerCalled>,
    mut exit: MessageWriter<AppExit>,
) {
    let now = time.elapsed_secs();
    state.calls += calls.read().count();
    let mut hunter = hunter.into_inner();
    let elapsed = now - state.started;
    let ground = |xz: Vec2| field.height_at(xz.x, xz.y).max(SEA_LEVEL);
    let kind_of = |flocks: &Flocks, name: &str| {
        flocks.list.iter().position(|flock| {
            params
                .species
                .get(flock.kind)
                .is_some_and(|it| it.name == name)
        })
    };

    match state.phase {
        // Wait for the island and the flocks.
        0 => {
            if now < 3.0 || flocks.list.is_empty() {
                if now > 12.0 {
                    state.fail("no flocks were ever built".into());
                    state.phase = 9;
                }
                return;
            }
            // Level ground under everything the test puts near the hunter:
            // the circle phase 4 brings round over their head, and the
            // kill. Where the hunter lands is a hillside, and that circle,
            // held over the highest ground under it, was 29 m over theirs
            // and too far off to flush.
            let mut near: Vec<Vec2> = (0..12)
                .map(|k| {
                    LOW_CENTRE
                        + Vec2::from_angle(k as f32 / 12.0 * std::f32::consts::TAU) * LOW_RADIUS
                })
                .collect();
            near.extend([LOW_CENTRE, KILL_OFFSET]);
            let (stand, rise) =
                crate::recovery::level_stand(&field, hunter.0.translation.xz(), &near);
            hunter.1.noclip = false;
            hunter.0.translation = Vec3::new(stand.x, ground(stand) + hunter.1.eye_height, stand.y);
            state.anchor = hunter.0.translation;
            info!(
                "--flyer-test: standing at {:.0}, {:.0}, everything placed near it within \
                 {rise:.1} m of its height",
                stand.x, stand.y,
            );
            state.start = flyers
                .iter()
                .map(|(entity, at, _)| (entity, at.translation, 0.0))
                .collect();
            info!(
                "--flyer-test: {} flocks, {} flyers",
                flocks.list.len(),
                flocks.flyer_count()
            );
            state.next(now);
        }
        // They fly, and keep their height over the ground.
        1 => {
            for (_, at, _) in &flyers {
                let p = at.translation;
                state.samples += 1;
                if p.y - ground(p.xz()) < params.clearance - 0.5 {
                    state.low += 1;
                }
            }
            for (entity, last, flown) in state.start.iter_mut() {
                if let Ok((_, at, _)) = flyers.get(*entity) {
                    *flown += at.translation.distance(*last);
                    *last = at.translation;
                }
            }
            if elapsed < 8.0 {
                return;
            }
            let share = state.low as f32 / state.samples.max(1) as f32;
            let mut least = f32::MAX;
            for (entity, _, flown) in &state.start {
                if let Ok((_, _, flyer)) = flyers.get(*entity) {
                    let airspeed = params.species[flyer.kind].airspeed;
                    least = least.min(flown / (airspeed * elapsed));
                }
            }
            let pass = share < 0.05 && least > 0.5;
            info!(
                "--flyer-test: 1 — {} — {:.1}% of moments under the clearance, the slowest \
                 flew {:.0}% of its airspeed's distance",
                if pass { "PASS" } else { "FAIL" },
                share * 100.0,
                least * 100.0
            );
            if !pass {
                state.fail("the flyers did not fly, or flew too low".into());
            }
            state.next(now);
        }
        // A portrait of each kind.
        2 => {
            let Some(species) = params.species.get(state.portrait) else {
                state.next(now);
                return;
            };
            let subject = flocks
                .list
                .iter()
                .find(|flock| flock.kind == state.portrait)
                .and_then(|flock| flock.members.first().copied());
            let Some((_, at, flyer)) = subject.and_then(|it| flyers.get(it).ok()) else {
                state.fail(format!("no {} to photograph", species.name));
                state.portrait += 1;
                state.started = now;
                return;
            };
            let (eye, target) = beside(
                &field,
                at.translation,
                flyer.velocity,
                species.body.wingspan,
            );
            look(&mut hunter, eye, target);
            if elapsed > 1.2 && !state.photographed {
                let name = species.name.to_lowercase().replace(' ', "-");
                photograph(&mut commands, &format!("flyer-{name}"));
                state.photographed = true;
            }
            if elapsed > 1.8 {
                state.portrait += 1;
                state.started = now;
                state.photographed = false;
            }
        }
        // A flock 150 m off, and a shot.
        3 => {
            if !state.ready {
                state.ready = true;
                hunter.1.noclip = false;
                hunter.0.translation = state.anchor;
                let Some(index) = kind_of(&flocks, "Pteranodon") else {
                    state.fail("no Pteranodon flock to shoot near".into());
                    state.phase = 9;
                    return;
                };
                let centre = state.anchor.xz() + Vec2::new(150.0, 0.0);
                let airspeed = params.species[flocks.list[index].kind].airspeed;
                relocate(
                    &mut flocks.list[index],
                    centre,
                    70.0,
                    40.0,
                    &field,
                    &mut flyers,
                    airspeed,
                );
                state.flock = Some(index);
                state.before = None;
                return;
            }
            let Some(index) = state.flock else {
                return;
            };
            // Settled on its circle, then the shot.
            if elapsed > 4.0 && state.before.is_none() {
                state.before = whereabouts(&flocks.list[index], &flyers, &field);
                shots.write(crate::weapons::Gunshot {
                    at: hunter.0.translation,
                    loudness: 1.0,
                });
                info!("--flyer-test: 3 — a shot, the Pteranodons circling 150 m off");
                return;
            }
            let Some((then, high)) = state.before else {
                return;
            };
            if elapsed < 4.0 + 6.5 {
                return;
            }
            let flushed = matches!(flocks.list[index].mode, FlockMode::Flushed { .. });
            let (now_at, now_high) =
                whereabouts(&flocks.list[index], &flyers, &field).unwrap_or((then, high));
            let shot = state.anchor.xz();
            let further = now_at.distance(shot) - then.distance(shot);
            let higher = now_high - high;
            let pass = flushed && further > 25.0 && higher > 5.0;
            info!(
                "--flyer-test: 3 — {} — flushed: {flushed}, {further:+.0} m further from the shot \
                 and {higher:+.0} m higher after 6 s",
                if pass { "PASS" } else { "FAIL" },
            );
            if !pass {
                state.fail("a gunshot did not flush the flock".into());
            }
            state.next(now);
        }
        // A flock brought low over the hunter's head.
        4 => {
            if !state.ready {
                state.ready = true;
                let Some(index) = kind_of(&flocks, "Dimorphodon") else {
                    state.fail("no Dimorphodon flock".into());
                    state.phase = 9;
                    return;
                };
                let centre = state.anchor.xz() + LOW_CENTRE;
                let airspeed = params.species[flocks.list[index].kind].airspeed;
                relocate(
                    &mut flocks.list[index],
                    centre,
                    LOW_RADIUS,
                    10.0,
                    &field,
                    &mut flyers,
                    airspeed,
                );
                state.flock = Some(index);
                state.nearest = f32::MAX;
                return;
            }
            let Some(index) = state.flock else {
                return;
            };
            let nearest = flocks.list[index]
                .members
                .iter()
                .filter_map(|it| flyers.get(*it).ok())
                .map(|(_, at, _)| at.translation.distance(signals.eye))
                .fold(f32::MAX, f32::min);
            state.nearest = state.nearest.min(nearest);
            let flushed = match flocks.list[index].mode {
                FlockMode::Flushed { from, .. } => Some(from),
                _ => None,
            };
            if flushed.is_none() && elapsed < 5.0 {
                return;
            }
            let pass = flushed.is_some_and(|from| from.distance(state.anchor.xz()) < 2.0);
            let reach = params.species[flocks.list[index].kind].flush_distance;
            info!(
                "--flyer-test: 4 — {} — the Dimorphodons over the hunter's head flushed from \
                 {flushed:?} after {elapsed:.1} s; the nearest came {:.0} m from the eye \
                 (flushes at {reach:.0} m), the ground under its circle at most {:+.1} m on the \
                 hunter's",
                if pass { "PASS" } else { "FAIL" },
                state.nearest,
                flocks.list[index].base - ground(state.anchor.xz()),
            );
            if !pass {
                state.fail("the hunter underneath did not flush the flock".into());
            }
            state.next(now);
        }
        // A kill, the ravens 200 m from it and the Pteranodons 200 m the
        // other side.
        5 => {
            if !state.ready {
                state.ready = true;
                let (Some(ravens), Some(others)) =
                    (kind_of(&flocks, "Raven"), kind_of(&flocks, "Pteranodon"))
                else {
                    state.fail("no ravens or no Pteranodons".into());
                    state.phase = 9;
                    return;
                };
                let Some((entity, mut at)) = animals.iter_mut().next() else {
                    state.fail("nothing to kill".into());
                    state.phase = 9;
                    return;
                };
                // The hunter out of the way, so nothing flushes the ravens.
                hunter.1.noclip = true;
                hunter.0.translation = state.anchor + Vec3::new(-600.0, 120.0, 0.0);
                let site = state.anchor.xz() + KILL_OFFSET;
                at.translation = Vec3::new(site.x, ground(site) + 1.0, site.y);
                crate::creatures::fell(
                    &mut commands,
                    entity,
                    Body {
                        captured: false,
                        claimed: true,
                    },
                );
                for (index, offset) in [(ravens, 200.0), (others, -200.0)] {
                    let centre = site + Vec2::new(offset, 0.0);
                    let airspeed = params.species[flocks.list[index].kind].airspeed;
                    let height = params.species[flocks.list[index].kind].height[0];
                    relocate(
                        &mut flocks.list[index],
                        centre,
                        40.0,
                        height,
                        &field,
                        &mut flyers,
                        airspeed,
                    );
                }
                state.flock = Some(ravens);
                state.other = Some(others);
                state.kill = Some((entity, site));
                info!("--flyer-test: 5 — a Stegosaurus killed, ravens 200 m off it");
                return;
            }
            let (Some(ravens), Some(others), Some((_, site))) =
                (state.flock, state.other, state.kill)
            else {
                return;
            };
            let at_kill = matches!(flocks.list[ravens].mode, FlockMode::Carrion { .. });
            let over =
                whereabouts(&flocks.list[ravens], &flyers, &field).is_some_and(|(middle, _)| {
                    middle.distance(site) < params.carrion_radius * 2.0 + 10.0
                });
            // How high the ravens are over the body, on average: low over
            // it is the point, and what a hunter would see from beside it.
            let heights: Vec<f32> = flocks.list[ravens]
                .members
                .iter()
                .filter_map(|it| flyers.get(*it).ok())
                .map(|(_, at, _)| at.translation.y - ground(site))
                .collect();
            let up = heights.iter().sum::<f32>() / heights.len().max(1) as f32;
            let low = up < params.carrion_height * 2.0;
            if at_kill && over {
                // Once they have come down to it: the scene from the ground
                // off to one side, the ravens against the sky if anywhere
                // has it, and the body under them. From beside the body the
                // ferns filled the frame and the ravens were specks.
                let (arrived, _) = *state.arrived.get_or_insert((now, up));
                if low {
                    state.down.get_or_insert(now);
                }
                let eye = match state.vantage {
                    Some(eye) => eye,
                    None => {
                        let (eye, how) = vantage(
                            &field,
                            &trees,
                            site,
                            params.carrion_height,
                            params.carrion_radius,
                        );
                        info!(
                            "--flyer-test: 5 — photographing the kill from {how}, {:.0} m off and \
                             {:+.0} m on it",
                            eye.xz().distance(site),
                            eye.y - ground(site),
                        );
                        *state.vantage.insert(eye)
                    }
                };
                let target = Vec3::new(site.x, ground(site) + params.carrion_height * 0.55, site.y);
                look(&mut hunter, eye, target);
                let settled = state.down.is_some_and(|down| now - down > 3.0);
                if !settled && now - arrived < 40.0 {
                    return;
                }
                if !state.photographed {
                    photograph(&mut commands, "flyer-carrion");
                    state.photographed = true;
                    return;
                }
            } else if elapsed < 45.0 {
                return;
            }
            let pteranodons = !matches!(flocks.list[others].mode, FlockMode::Carrion { .. });
            let pass = at_kill && over && low && pteranodons && state.calls > 0;
            let (arrived, arrived_up) = state.arrived.unwrap_or((now, up));
            info!(
                "--flyer-test: 5 — {} — the ravens found the kill and circle over it: \
                 {at_kill}/{over} after {elapsed:.0} s, {arrived_up:.0} m over it as they came, \
                 {up:.0} m {:.0} s later (circling at {:.0} m, low under {:.0}); the Pteranodons \
                 stayed away: {pteranodons}; {} calls heard in the test",
                if pass { "PASS" } else { "FAIL" },
                now - arrived,
                params.carrion_height,
                params.carrion_height * 2.0,
                state.calls,
            );
            if !pass {
                state.fail("the ravens did not come to the kill, or the wrong kind did".into());
            }
            state.phase = 9;
            state.started = now;
        }
        _ => {
            // A moment for the last photograph to reach the disk.
            if elapsed < 1.5 {
                return;
            }
            info!(
                "--flyer-test: {}",
                if state.failures.is_empty() {
                    "all passed".to_string()
                } else {
                    format!(
                        "{} failed: {}",
                        state.failures.len(),
                        state.failures.join("; ")
                    )
                }
            );
            exit.write(crate::devtools::verdict(state.failures.is_empty()));
            state.phase = 10;
        }
    }
}
