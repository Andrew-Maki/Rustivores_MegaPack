//! `--gun-shots`: every weapon there is, photographed in use.
//!
//! A self-test, unattended (see [`crate::devtools::is_automated`]): for each
//! weapon in turn — the three every hunter has, the five the trophies open,
//! and the tranquiliser — the hunter stands on open ground with a
//! Triceratops broadside sixteen metres off, fires once at it through the
//! same [`Fire`] message a click writes, and the screen is photographed a
//! few hundredths of a second later: the gun on screen and kicking.
//! `userdata/screenshots/gun-<name>.png`. The crossbow is also photographed
//! spanned, a bolt on the rail, before its shot (`gun-crossbow-ready.png`),
//! and is fired twice: once from behind the gun like the rest, and once
//! photographed side-on, where its bolt can be seen in the air
//! (`gun-crossbow-flight.png`) and then in the animal
//! (`gun-crossbow-stuck.png`) — from behind, a bolt flying away is a dot.
//!
//! Each shot is also judged against the rules it should keep: the guns are
//! heard by the island at their own report, the bow and crossbow are not but
//! the hunter hears them, the shotgun sends its whole charge of pellets, and
//! each lethal weapon hits what it was aimed at. Exits 0 if all held.
//!
//! The weapons ignore the trophy locks here, as `--rifle` does: this is
//! development, not a hunter.

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};

use crate::creatures::behaviour::Behaviour;
use crate::creatures::{Body, Creature, CreatureParams, Health, Population, Species};
use crate::player::{Player, PlayerVitals};
use crate::weapons::{Armoury, Fire, Hunt, HuntType, InFlight, Rifle, Weapon, WeaponParams};
use crate::world::heightfield::{Heightfield, TerrainParams};

const SHOT_DIR: &str = "userdata/screenshots";
/// Where the animal being shot stands, off the hunter: east, broadside.
const TARGET: Vec2 = Vec2::new(16.0, 0.0);
/// Seconds from the gun coming up to the shot, from the shot to the
/// photograph, and from the shot to the judgement and the next gun.
const SETTLE: f32 = 0.9;
const PHOTO_AFTER: f32 = 0.05;
/// The side-on bolt: photographed as it nears the middle of its flight —
/// given at most this long to get there — and then close, where it went in.
const FLIGHT_WAIT: f32 = 0.32;
const STUCK_AFTER: f32 = 1.1;
const JUDGE_AFTER: f32 = 1.6;

/// Where the camera is for a shot: behind the gun, as the hunter sees it,
/// or off to the side of the flight and then beside the animal — for the
/// crossbow's bolt, which from behind is a dot.
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Hunter,
    Side,
}

/// The order they are fired in: the open three, the unlocked five, the
/// crossbow again side-on, and the tranquiliser last, since a trophy hunt
/// changes the session's quarry.
const ORDER: [(Weapon, &str, View); 11] = [
    (Weapon::SemiAuto, "semi-auto", View::Hunter),
    (Weapon::DoubleRifle, "double", View::Hunter),
    (Weapon::Bow, "bow", View::Hunter),
    (Weapon::LeverAction, "lever", View::Hunter),
    (Weapon::HeavySemiAuto, "heavy", View::Hunter),
    (Weapon::Nitro, "nitro", View::Hunter),
    (Weapon::Crossbow, "crossbow", View::Hunter),
    (Weapon::Crossbow, "crossbow-flight", View::Side),
    (Weapon::Shotgun, "shotgun", View::Hunter),
    (Weapon::Mp5, "mp5", View::Hunter),
    (Weapon::Tranquiliser, "tranquiliser", View::Hunter),
];

pub struct GunShotsPlugin;

impl Plugin for GunShotsPlugin {
    fn build(&self, app: &mut App) {
        // Open ground: no compound, whose palisade would fill every picture
        // if the flattest stand on the island were its yard.
        let mut terrain = app
            .world()
            .get_resource::<TerrainParams>()
            .cloned()
            .unwrap_or_default();
        terrain.compounds.count = 0;
        app.insert_resource(terrain)
            .insert_resource(CreatureParams {
                roster: vec![Population {
                    species: Species::triceratops(),
                    count: 8,
                }],
                enabled: true,
                roll: false,
            })
            .init_resource::<GunShots>()
            .add_systems(Update, gun_shots.after(crate::weapons::Shooting));
    }
}

#[derive(Resource, Default)]
struct GunShots {
    /// Index into [`ORDER`]; `ORDER.len()` once every gun has been fired.
    next: usize,
    /// 0 placing, 1 settling, 2 shot and waiting, 3 done.
    step: u8,
    started: f32,
    anchor: Option<Vec3>,
    animals: Vec<Entity>,
    /// What the island and the hunter heard, and what was hit, since the
    /// shot.
    gunshots: Vec<f32>,
    loosed: u32,
    struck: u32,
    /// Of those, the ones called the body — Andrew's "rump to base of
    /// skull", which is where every shot here is aimed.
    in_the_body: u32,
    /// How many rounds the shot sent, counted the first frame any are seen.
    launched: Option<usize>,
    photographed: bool,
    /// The crossbow, spanned with a bolt on, photographed before its shot.
    ready_photographed: bool,
    stuck_photographed: bool,
    failures: Vec<String>,
    /// Where the last hit went in: what the side-on view looks at.
    struck_at: Option<Vec3>,
    /// Bodies already dragged out of the frame.
    moved: Vec<Entity>,
    /// After the last gun: 1 the hunt ended for its summary, 2 that
    /// photographed — with the photographs of the kills on it.
    summary: u8,
}

/// The dead, which are dragged out of the frame so the next animal does not
/// stand inside one.
type Bodies<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static mut Transform),
    (With<Body>, Without<Creature>, Without<Player>),
>;

type Heard<'w, 's> = (
    MessageReader<'w, 's, crate::weapons::Gunshot>,
    MessageReader<'w, 's, crate::weapons::Loosed>,
    MessageReader<'w, 's, crate::impact::Struck>,
);

type Animals<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut Transform,
        &'static Species,
        &'static mut Creature,
        Option<&'static mut Behaviour>,
        &'static Health,
    ),
    Without<Player>,
>;

/// Facing across the line from the hunter, so the shot is broadside.
fn broadside(offset: Vec2) -> f32 {
    let to_hunter = -offset.normalize_or(Vec2::X);
    to_hunter.x.atan2(to_hunter.y) + std::f32::consts::FRAC_PI_2
}

fn photograph(commands: &mut Commands, name: &str) {
    std::fs::create_dir_all(SHOT_DIR).ok();
    let path = format!("{SHOT_DIR}/{name}.png");
    info!("--gun-shots: photographed to {path}");
    commands
        .spawn(Screenshot::primary_window())
        .observe(save_to_disk(path));
}

#[expect(
    clippy::too_many_arguments,
    reason = "the test chooses each gun, stands the hunter and the animal, \
              fires, photographs and judges the shot against what the island \
              heard and what was hit"
)]
fn gun_shots(
    mut commands: Commands,
    time: Res<Time>,
    field: Res<Heightfield>,
    drop_zone: Res<crate::world::terrain::DropZone>,
    mut hunt: ResMut<Hunt>,
    params: Res<WeaponParams>,
    unlocked: Res<crate::progression::Unlocked>,
    shot: (Res<Armoury>, Res<InFlight>, ResMut<PlayerVitals>),
    mut state: ResMut<GunShots>,
    mut heard: Heard,
    mut animals: Animals,
    mut bodies: Bodies,
    player: Single<(&mut Transform, &mut Player), Without<Creature>>,
    mut fire: MessageWriter<Fire>,
    mut exit: MessageWriter<AppExit>,
    mut session: ResMut<crate::session::Session>,
) {
    let (armoury, in_flight, mut vitals) = shot;
    // The hunter is not what is under test: an animal the camera flies up
    // to may lash out, and a hunter killed mid-run puts the guns away.
    vitals.health = vitals.health.max(50.0);
    let now = time.elapsed_secs();
    let (gunshots, loosed, struck) = &mut heard;
    let shots: Vec<f32> = gunshots.read().map(|it| it.loudness).collect();
    state.gunshots.extend(shots);
    state.loosed += loosed.read().count() as u32;
    for hit in struck.read() {
        state.struck += 1;
        state.struck_at = Some(hit.at);
        if hit.region == crate::weapons::Region::Body {
            state.in_the_body += 1;
        }
    }
    if now < 3.0 || state.step == 3 {
        return;
    }
    let on_the_ground = |xz: Vec2, up: f32| Vec3::new(xz.x, field.height_at(xz.x, xz.y) + up, xz.y);

    let Some(anchor) = state.anchor else {
        let (here, rise) = crate::devtools::flattest_near(
            &field,
            drop_zone.0.xz(),
            &[
                TARGET,
                TARGET + Vec2::new(0.0, 6.0),
                TARGET - Vec2::new(0.0, 6.0),
            ],
        );
        state.anchor = Some(on_the_ground(here, 1.75));
        state.animals = animals.iter().map(|(entity, ..)| entity).collect();
        info!(
            "--gun-shots: shooting from {:.0}, {:.0}, the target within {rise:.1} m of level; \
             {} Triceratops",
            here.x,
            here.y,
            state.animals.len()
        );
        if state.animals.is_empty() {
            warn!("--gun-shots: FAIL — no animals placed");
            exit.write(AppExit::error());
            state.step = 3;
        }
        return;
    };

    // The first animal still standing is the target; the rest wait out of
    // the frame. All of them stand still and pay the hunter no mind.
    let standing: Vec<Entity> = state
        .animals
        .iter()
        .copied()
        .filter(|it| animals.get(*it).is_ok_and(|(.., health)| health.alive()))
        .collect();
    let Some(&target) = standing.first() else {
        warn!("--gun-shots: FAIL — every Triceratops is down before the last gun");
        exit.write(AppExit::error());
        state.step = 3;
        return;
    };
    for (slot, entity) in standing.iter().enumerate() {
        let offset = if slot == 0 {
            TARGET
        } else {
            Vec2::new(-45.0, 20.0 * slot as f32 - 60.0)
        };
        if let Ok((_, mut at, species, mut creature, behaviour, _)) = animals.get_mut(*entity) {
            let spot = anchor.xz() + offset;
            at.translation = on_the_ground(spot, species.leg_length);
            creature.heading = broadside(offset);
            if let Some(mut behaviour) = behaviour {
                behaviour.home = spot;
                behaviour.errand = None;
                behaviour.ignoring_hunter_for = 1e6;
                behaviour.since_fed = 0.0;
            }
        }
    }
    let Ok((_, body, species, creature, ..)) = animals.get(target) else {
        return;
    };
    // The middle of the body: the torso runs forward from the hips the root
    // sits at, so aiming at the root is aiming at the rump.
    let body = crate::weapons::aim_point(
        crate::weapons::Region::Body,
        body.translation,
        creature.heading,
        creature.pitch,
        species,
    );
    for (entity, mut at) in &mut bodies {
        if state.moved.contains(&entity) {
            continue;
        }
        let from = at.translation.xz();
        let to = anchor.xz() + Vec2::new(-25.0, 12.0 * state.moved.len() as f32 - 12.0);
        let rise = field.height_at(to.x, to.y) - field.height_at(from.x, from.y);
        at.translation += Vec3::new(to.x - from.x, rise, to.y - from.y);
        state.moved.push(entity);
    }

    // The hunter: on the stand, looking at the animal — or, for the side-on
    // bolt, the camera flown off to the side of its flight and then beside
    // the animal, while the shot still leaves from the stand.
    let view = ORDER.get(state.next).map_or(View::Hunter, |it| it.2);
    let elapsed = now - state.started;
    let middle = anchor + (body - anchor) * 0.55;
    let (eye, looking_at) = match (view, state.step) {
        (View::Side, 2) if elapsed < STUCK_AFTER - 0.4 => {
            (middle + Vec3::new(0.0, 0.25, 2.2), middle)
        }
        // Close on the flank, from the hunter's side, at the bolt in it.
        (View::Side, 2) => {
            let at = state.struck_at.unwrap_or(body);
            (at + Vec3::new(-1.5, 0.35, 0.9), at)
        }
        _ => (anchor, body),
    };
    let (mut hunter, mut hunter_state) = player.into_inner();
    hunter_state.noclip = eye != anchor;
    hunter.translation = eye;
    let look = (looking_at - eye).normalize_or(Vec3::X);
    hunter_state.yaw = (-look.x).atan2(-look.z);
    hunter_state.pitch = look.y.asin();
    hunter.rotation =
        Quat::from_rotation_y(hunter_state.yaw) * Quat::from_rotation_x(hunter_state.pitch);

    if state.next >= ORDER.len() {
        // The hunt ended, so its summary shows the photographs of the kills
        // (`crate::photos`), photographed in turn.
        match state.summary {
            0 => {
                session.ending = Some(crate::session::Ending::Finished);
                state.summary = 1;
                state.started = now;
                return;
            }
            1 if now - state.started >= 1.5 => {
                photograph(&mut commands, "gun-summary");
                state.summary = 2;
                state.started = now;
                return;
            }
            1 => return,
            _ => {}
        }
        if now - state.started >= 1.0 {
            if session.photos.is_empty() {
                state.failures.push("no photographs of the kills".into());
            }
            if state.failures.is_empty() {
                info!(
                    "--gun-shots: PASS — every weapon fired, photographed and judged; {} kill \
                     photographs",
                    session.photos.len()
                );
                exit.write(AppExit::Success);
            } else {
                warn!("--gun-shots: FAIL — {}", state.failures.join("; "));
                exit.write(AppExit::error());
            }
            state.step = 3;
        }
        return;
    }
    let (weapon, name, view) = ORDER[state.next];
    let gun = unlocked.gun(&params, weapon);
    if state.step == 0 || hunt.weapon() != weapon {
        match weapon {
            Weapon::Tranquiliser => hunt.kind = HuntType::Trophy,
            _ => {
                hunt.kind = HuntType::Survival;
                hunt.rifle = *Rifle::ALL
                    .iter()
                    .find(|it| it.weapon() == weapon)
                    .expect("every survival weapon is a rifle choice");
            }
        }
        state.step = 1;
        state.started = now;
        state.ready_photographed = false;
        info!("--gun-shots: the {} ({name})", weapon.name());
        return;
    }
    match state.step {
        1 => {
            if elapsed < SETTLE || armoury.rounds == 0 || armoury.reloading_for > 0.0 {
                return;
            }
            // The crossbow loaded is half of what it looks like: the string
            // back on the latch and a bolt on the rail.
            if weapon == Weapon::Crossbow && view == View::Hunter && !state.ready_photographed {
                photograph(&mut commands, "gun-crossbow-ready");
                state.ready_photographed = true;
                state.started = now - SETTLE + 0.4;
                return;
            }
            let distance = body.distance(anchor);
            let aim = body + Vec3::Y * crate::weapons::holdover(gun, params.gravity, distance);
            fire.write(Fire {
                from: anchor,
                dir: (aim - anchor).normalize_or(Vec3::X),
            });
            state.gunshots.clear();
            state.loosed = 0;
            state.struck = 0;
            state.in_the_body = 0;
            state.launched = None;
            state.photographed = false;
            state.stuck_photographed = false;
            state.step = 2;
            state.started = now;
        }
        2 => {
            // The rounds that left the barrel: the first frame anything of
            // the shot is seen, those still in the air and those that have
            // already struck — a slow frame can carry a round sixteen metres.
            let up = in_flight.0.iter().filter(|it| it.weapon == weapon).count();
            if state.launched.is_none() && (up > 0 || state.struck > 0) {
                state.launched = Some(up + state.struck as usize);
            }
            if view == View::Hunter && !state.photographed && elapsed >= PHOTO_AFTER {
                photograph(&mut commands, &format!("gun-{name}"));
                state.photographed = true;
            }
            // Side-on, caught as it comes into the middle of the frame.
            let bolt = in_flight
                .0
                .iter()
                .find(|it| it.weapon == weapon)
                .map(|it| it.at.distance(anchor));
            let nearly = bolt.is_some_and(|it| it >= middle.distance(anchor) - 0.8);
            if view == View::Side && !state.photographed && (nearly || elapsed >= FLIGHT_WAIT) {
                if !nearly {
                    warn!("--gun-shots: FAIL — no bolt seen in the air");
                    state.failures.push("no crossbow bolt in flight".into());
                }
                photograph(&mut commands, &format!("gun-{name}"));
                state.photographed = true;
            }
            if view == View::Side && !state.stuck_photographed && elapsed >= STUCK_AFTER {
                photograph(&mut commands, "gun-crossbow-stuck");
                state.stuck_photographed = true;
            }
            if elapsed < JUDGE_AFTER {
                return;
            }
            let mut wrong = Vec::new();
            if weapon.is_loud() {
                if state.gunshots.len() != 1 {
                    wrong.push(format!("{} gunshots, wanted one", state.gunshots.len()));
                } else if (state.gunshots[0] - gun.report).abs() > 1e-4 {
                    wrong.push(format!(
                        "heard at {}× the gunfire radius, wanted {}×",
                        state.gunshots[0], gun.report
                    ));
                }
            } else if !state.gunshots.is_empty() {
                wrong.push("a silent weapon was heard".into());
            }
            if weapon.flies_visibly() && state.loosed != 1 {
                wrong.push(format!("the hunter heard {} loosings", state.loosed));
            }
            let launched = state.launched.unwrap_or(0);
            if launched != gun.pellets as usize {
                wrong.push(format!(
                    "{launched} rounds left the barrel, wanted {}",
                    gun.pellets
                ));
            }
            if weapon.is_lethal() && state.struck == 0 {
                wrong.push("missed the Triceratops".into());
            }
            // Aimed at the middle of the body, every round that hit is the
            // body — a charge's pellets most of them, at their spread.
            if weapon.is_lethal() && state.in_the_body * 3 < state.struck * 2 {
                wrong.push(format!(
                    "{} of {} hits called the body",
                    state.in_the_body, state.struck
                ));
            }
            if !weapon.is_lethal()
                && !armoury.last_result.as_ref().is_some_and(|(text, _)| {
                    text.starts_with("DART") && !text.contains("does not count")
                })
            {
                wrong.push("no dart went into the body".into());
            }
            if wrong.is_empty() {
                info!(
                    "--gun-shots: {} — PASS: {} heard by the island, {launched} rounds out, {} \
                     hits, {} in the body",
                    weapon.name(),
                    state.gunshots.len(),
                    state.struck,
                    state.in_the_body,
                );
            } else {
                let what = format!("{}: {}", weapon.name(), wrong.join(", "));
                warn!("--gun-shots: FAIL — {what}");
                state.failures.push(what);
            }
            state.next += 1;
            state.step = 0;
            state.started = now;
        }
        _ => {}
    }
}
