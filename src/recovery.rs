//! Recovery: specimen extraction (Andrew, 2026-12-16).
//!
//! M6's third objective, his pick of four. Dart one of a named species and
//! the ship comes to the specimen rather than to the obelisk: the hunter
//! holds the site until it lifts the animal out. His calls:
//!
//! * **The tranquiliser only.** A recovery is a capture, so the trophy
//!   hunter's rule holds: nothing the hunter carries can kill.
//! * **The ship is over the specimen 30 s after the capture**
//!   ([`SessionParams::specimen_seconds`]).
//! * **A predator feeding on the specimen ruins it after 10 s**
//!   ([`SessionParams::specimen_ruined_after`]): a window to dart it or draw
//!   it off first. And, later the same day: **"a ruined recovery will just
//!   go to the trophy room with a bite out of it."** So a ruined specimen is
//!   not lost: the ship still lifts it, it still pays, and its mount carries
//!   the bite ([`crate::creatures::mount::bite`]). What holding the site wins
//!   is a clean trophy.
//! * **The ship lifts it whether or not the hunter is there.** Staying is the
//!   hunter's choice, and the hunter's risk.
//!
//! What makes it a stand rather than a wait is that **a specimen smells**. A
//! capture on any other hunt draws nothing — asleep, not dead — but one
//! waiting for the ship is put on the wind as a kill the hunter left would be,
//! so the first predator downwind of it comes to feed
//! ([`crate::creatures::behaviour::smell_carcasses`]). Where the danger comes
//! from is the wind's to decide, as everything else on the island is.
//!
//! Each specimen lifted out is a trophy and a mount; another species darted
//! on the way is a cull, as on a named hunt. Several can wait at once, each
//! with its own ship.

use bevy::prelude::*;

use crate::creatures::behaviour::{Act, Behaviour};
use crate::creatures::{Body, Species};
use crate::player::Player;
use crate::session::{SHIP_START, Session, SessionParams, ship_height, spawn_ship};
use crate::weapons::{Hunt, HuntType};
use crate::world::heightfield::Heightfield;

/// A quarry darted on a recovery, asleep where it fell and waiting for its
/// ship.
#[derive(Component, Clone, Copy, Debug)]
pub struct Specimen {
    /// Seconds until the ship is over it.
    pub ship_in: f32,
    /// Seconds a predator has fed on it, in all.
    pub fed_on: f32,
    /// Fed on long enough to be ruined: a bite out of it, which it keeps
    /// into the trophy room.
    pub bitten: bool,
    /// The lift, 0 to 1, once the beam is on it.
    pub lift: Option<f32>,
    /// Where it lies — where the lift starts, once it has.
    pub spot: Vec3,
    /// Its ship, and the ship's beam.
    pub ship: Entity,
    pub beam: Entity,
}

/// A ship sent for a specimen: kept apart from the obelisk's
/// [`crate::session::Ship`], which there is only ever one of.
#[derive(Component)]
pub struct SpecimenShip;

/// Its beam.
#[derive(Component)]
pub struct SpecimenBeam;

/// A ship whose specimen is lifted out, climbing away until it is gone.
#[derive(Component)]
struct Departing;

/// How near its carcass a predator can be and still be feeding on it,
/// metres: it starts to feed inside 4 m of it (`behaviour::choose`), and
/// leans in from wherever it stopped.
const FEEDING_REACH: f32 = 8.0;

/// How fast a ship climbs away once it is done, metres a second.
const DEPARTING_SPEED: f32 = 60.0;

pub struct RecoveryPlugin;

impl Plugin for RecoveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                send_for_specimens,
                guard_the_specimens,
                lift_the_specimens,
                fly_home,
                describe_the_specimens,
            )
                .chain()
                .after(crate::creatures::Deciding),
        );
        if crate::devtools::has_flag("--recovery-test") {
            app.insert_resource(crate::creatures::CreatureParams {
                roster: vec![
                    crate::creatures::Population {
                        species: Species::allosaurus(),
                        count: 1,
                    },
                    crate::creatures::Population {
                        species: Species::triceratops(),
                        count: 3,
                    },
                ],
                enabled: true,
                roll: false,
            })
            .init_resource::<RecoveryTest>()
            .add_systems(Update, recovery_test.after(crate::creatures::Deciding));
        }
    }
}

/// Whether an animal standing at `here` is feeding on the body at `spot`:
/// feeding, on a carcass that is that body.
pub fn feeding_on(behaviour: &Behaviour, here: Vec2, spot: Vec2) -> bool {
    behaviour.act == Act::Feed
        && behaviour
            .carcass
            .is_some_and(|carcass| carcass.distance(spot) < 2.0)
        && here.distance(spot) < FEEDING_REACH
}

/// A capture of the quarry on a recovery becomes a specimen: put on the wind
/// for whatever is downwind of it, and a ship sent down for it.
fn send_for_specimens(
    mut commands: Commands,
    hunt: Res<Hunt>,
    params: Res<SessionParams>,
    mut session: ResMut<Session>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut fallen: Query<(Entity, &Transform, &Species, &mut Body), Added<Body>>,
) {
    if hunt.kind != HuntType::Recovery || session.over() {
        return;
    }
    let Some(quarry) = session.quarry.clone() else {
        return;
    };
    for (entity, at, species, mut body) in &mut fallen {
        if !body.captured || species.name != quarry {
            continue;
        }
        // On the wind, as a kill would be: nothing has claimed it.
        body.claimed = false;
        let spot = at.translation;
        let (ship, beam) = spawn_ship(
            &mut commands,
            &mut meshes,
            &mut materials,
            &params,
            spot + Vec3::Y * SHIP_START,
        );
        commands.entity(ship).insert(SpecimenShip);
        commands.entity(beam).insert(SpecimenBeam);
        commands.entity(entity).insert(Specimen {
            ship_in: params.specimen_seconds.max(0.0),
            fed_on: 0.0,
            bitten: false,
            lift: None,
            spot,
            ship,
            beam,
        });
        let a = crate::util::a_or_an(&species.name);
        session.say(format!(
            "SPECIMEN DOWN — {a} {}. The ship will be over it in {:.0} s. Hold the site: \
             whatever is downwind will smell it.",
            species.name, params.specimen_seconds
        ));
    }
}

/// A predator feeding on a specimen: after
/// [`SessionParams::specimen_ruined_after`] seconds of it in all, the
/// specimen is ruined — a bite out of it, there on the island and kept into
/// the trophy room. It is not lost: the ship still comes, and it still pays
/// (Andrew, 2026-12-16).
#[expect(
    clippy::too_many_arguments,
    reason = "guarding a specimen reads the clock, the rules and the session, \
              finds what is feeding on it, and builds the bite's meshes"
)]
fn guard_the_specimens(
    mut commands: Commands,
    time: Res<Time>,
    params: Res<SessionParams>,
    mut session: ResMut<Session>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut specimens: Query<(Entity, &mut Specimen, &Species)>,
    eaters: Query<(&Behaviour, &Species, &Transform), Without<Specimen>>,
) {
    if session.over() {
        return;
    }
    let dt = time.delta_secs();
    for (entity, mut specimen, species) in &mut specimens {
        // In the beam it is out of reach; bitten, there is nothing more to
        // spoil.
        if specimen.lift.is_some() || specimen.bitten {
            continue;
        }
        let spot = specimen.spot.xz();
        let Some((_, eater, _)) = eaters
            .iter()
            .find(|(behaviour, _, at)| feeding_on(behaviour, at.translation.xz(), spot))
        else {
            continue;
        };
        specimen.fed_on += dt;
        if specimen.fed_on < params.specimen_ruined_after {
            continue;
        }
        specimen.bitten = true;
        crate::creatures::mount::bite(
            &mut commands,
            &mut meshes,
            &mut materials,
            entity,
            species,
            None,
        );
        let a = crate::util::a_or_an(&eater.name);
        session.say(format!(
            "SPECIMEN BITTEN — {a} {} has taken a bite out of the {}. The ship will still take \
             it, and it will hang in the trophy room with the bite in it.",
            eater.name, species.name
        ));
    }
}

/// The ships coming down, the beam, and the lift: a specimen rises into its
/// ship and is a trophy. A predator that was coming to feed on it has
/// nothing left to come to.
#[expect(
    clippy::too_many_arguments,
    reason = "a lift moves the ship, the beam and the specimen, pays the trophy, \
              and tells the predators the carcass is gone"
)]
fn lift_the_specimens(
    mut commands: Commands,
    time: Res<Time>,
    params: Res<SessionParams>,
    field: Res<Heightfield>,
    mut session: ResMut<Session>,
    mut specimens: Query<(Entity, &mut Specimen, &mut Transform, &Species), Without<SpecimenShip>>,
    mut ships: Query<&mut Transform, (With<SpecimenShip>, Without<Specimen>)>,
    mut beams: Beams,
    mut predators: Query<&mut Behaviour>,
) {
    if session.over() {
        return;
    }
    let dt = time.delta_secs();
    for (entity, mut specimen, mut transform, species) in &mut specimens {
        let ground = field.height_at(specimen.spot.x, specimen.spot.z);
        match specimen.lift {
            None => {
                specimen.ship_in -= dt;
                if let Ok(mut ship) = ships.get_mut(specimen.ship) {
                    ship.translation = Vec3::new(
                        specimen.spot.x,
                        ship_height(
                            ground,
                            &params,
                            specimen.ship_in.max(0.0),
                            params.specimen_seconds,
                        ),
                        specimen.spot.z,
                    );
                }
                if specimen.ship_in <= 0.0 {
                    specimen.lift = Some(0.0);
                    specimen.spot = transform.translation;
                    session.say(format!(
                        "The ship is over the {}: lifting it out.",
                        species.name
                    ));
                }
            }
            Some(t) => {
                let t = (t + dt / params.beam_seconds.max(0.1)).min(1.0);
                specimen.lift = Some(t);
                let into = ground + params.ship_height - 2.0;
                transform.translation.y = specimen.spot.y + t * (into - specimen.spot.y);
                if t >= 1.0 {
                    session.recovered += 1;
                    session.trophies += 1;
                    if specimen.bitten {
                        let at = session.paid.len();
                        session.bitten.push(at);
                    }
                    session.paid.push(species.name.clone());
                    let a = crate::util::a_or_an(&species.name);
                    session.say(format!(
                        "SPECIMEN RECOVERED — {a} {}, a trophy{}. F to finish the hunt here, keep \
                         hunting, or walk to the obelisk.",
                        species.name,
                        if specimen.bitten {
                            ", with a bite out of it"
                        } else {
                            ""
                        }
                    ));
                    session.prompt_for = 12.0;
                    let spot = specimen.spot.xz();
                    for mut behaviour in &mut predators {
                        if behaviour
                            .carcass
                            .is_some_and(|carcass| carcass.distance(spot) < 2.0)
                        {
                            behaviour.carcass = None;
                        }
                    }
                    commands.entity(specimen.ship).insert(Departing);
                    commands.entity(specimen.beam).insert(Visibility::Hidden);
                    commands.entity(entity).despawn();
                    continue;
                }
            }
        }
        // The beam: on once the ship is over it, reaching down to the ground.
        if let Ok((mut beam, mut visibility)) = beams.get_mut(specimen.beam) {
            *visibility = if specimen.lift.is_some() {
                Visibility::Visible
            } else {
                Visibility::Hidden
            };
            beam.scale = Vec3::new(1.0, params.ship_height, 1.0);
            beam.translation.y = -params.ship_height * 0.5;
        }
    }
}

/// Each specimen's beam, kept apart from the ships and the specimens.
type Beams<'w, 's> = Query<
    'w,
    's,
    (&'static mut Transform, &'static mut Visibility),
    (With<SpecimenBeam>, Without<SpecimenShip>, Without<Specimen>),
>;

/// The ships that are done and leaving.
type LeavingShips<'w, 's> =
    Query<'w, 's, (Entity, &'static mut Transform), (With<SpecimenShip>, With<Departing>)>;

/// A ship that is done climbs away, and is gone.
fn fly_home(mut commands: Commands, time: Res<Time>, mut ships: LeavingShips) {
    for (entity, mut transform) in &mut ships {
        transform.translation.y += DEPARTING_SPEED * time.delta_secs();
        if transform.translation.y > SHIP_START + 200.0 {
            commands.entity(entity).try_despawn();
        }
    }
}

/// A HUD line per specimen: where it is from the hunter, and how long the
/// ship will be — or that something is feeding on it, and how long it has.
fn describe_the_specimens(
    params: Res<SessionParams>,
    mut session: ResMut<Session>,
    specimens: Query<&Specimen>,
    eaters: Query<(&Behaviour, &Species, &Transform), Without<Specimen>>,
    hunter: Option<Single<&Transform, With<Player>>>,
) {
    let from = hunter.map(|it| it.translation.xz()).unwrap_or_default();
    session.specimen_lines = specimens
        .iter()
        .map(|specimen| {
            let spot = specimen.spot.xz();
            let to = spot - from;
            let bearing = to.x.atan2(to.y).to_degrees().rem_euclid(360.0);
            let place = format!(
                "specimen {:.0} m {}",
                to.length(),
                crate::world::wind::compass_name(bearing)
            );
            if specimen.lift.is_some() {
                return format!("{place} — in the beam, going up");
            }
            let ship = format!("the ship in {:.0} s", specimen.ship_in.max(0.0));
            let eater = eaters
                .iter()
                .find(|(behaviour, _, at)| feeding_on(behaviour, at.translation.xz(), spot));
            match (eater, specimen.bitten) {
                (Some((_, eater, _)), false) => format!(
                    "{place} — {} {} is FEEDING on it: a bite out of it in {:.0} s",
                    crate::util::a_or_an(&eater.name).to_uppercase(),
                    eater.name.to_uppercase(),
                    (params.specimen_ruined_after - specimen.fed_on).max(0.0)
                ),
                (_, true) => format!("{place} — bitten; {ship}"),
                (None, false) => format!("{place} — {ship}"),
            }
        })
        .collect();
}

/// `--recovery-test`: a recovery end to end, on an island of one Allosaurus
/// and three Triceratops, with the times cut short.
///
/// 1. **Lifted out.** A Triceratops darted 15 m from the hunter, nothing
///    downwind of it: it becomes a specimen, the ship comes down over it and
///    lifts it out, and it pays one trophy, which keeps the photograph of its
///    darting. Photographed in the beam, `recovery-lift.png`.
/// 2. **Bitten.** A second, with the Allosaurus placed downwind of it: it
///    smells the specimen, comes, feeds, and after the feeding time there is
///    a bite out of the specimen. The ship still lifts it, it still pays, and
///    its trophy is marked bitten for the room. Photographed with the bite in
///    it, `recovery-bitten.png`.
#[derive(Resource, Default)]
struct RecoveryTest {
    phase: u8,
    started: f32,
    /// Where the hunter stood at the start, which everything is placed from.
    anchor: Vec3,
    specimen: Option<Entity>,
    allosaurus: Option<Entity>,
    photographed: bool,
    feeding_since: Option<f32>,
    /// When the bite was taken, and whether the hunter was told.
    bitten_at: Option<f32>,
    told: bool,
    failures: Vec<String>,
}

type TestAnimals<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut Transform,
        &'static Species,
        Option<&'static mut Behaviour>,
        Option<&'static Specimen>,
        Option<&'static Body>,
    ),
    Without<Player>,
>;

const SHOT_DIR: &str = "userdata/screenshots";

/// Level open ground near `around` for the test: where the hunter stands and
/// every one of `offsets` from it within the least height of one another,
/// none of them on a compound's pad or in the water. The hunter lands on a
/// 30° hillside, and on some winds the specimen's site was 12 m up the slope
/// from where the predator started, which local steering will not climb: it
/// stood below the specimen for the whole test, never feeding. That is the
/// steering's known limit ("Why no navmesh yet"), not the recovery's.
/// `--flyer-test` stands its hunter the same way: on that hillside, a flock
/// brought round over the hunter's head circled 29 m over their ground,
/// held up by the highest ground under its circle, and out of their reach.
pub(crate) fn level_stand(field: &Heightfield, around: Vec2, offsets: &[Vec2]) -> (Vec2, f32) {
    let mut best = (f32::MAX, around);
    for gx in -12..=12 {
        for gz in -12..=12 {
            let centre = around + Vec2::new(gx as f32, gz as f32) * 25.0;
            let level = field.height_at(centre.x, centre.y);
            let worst = std::iter::once(Vec2::ZERO)
                .chain(offsets.iter().copied())
                .map(|offset| {
                    let at = centre + offset;
                    let ground = field.height_at(at.x, at.y);
                    if ground < crate::world::heightfield::SEA_LEVEL + 2.0 || field.on_pad(at) {
                        f32::MAX
                    } else {
                        (ground - level).abs()
                    }
                })
                .fold(0.0, f32::max);
            if worst < best.0 {
                best = (worst, centre);
            }
        }
    }
    (best.1, best.0)
}

/// Run the two halves in turn. See [`RecoveryTest`].
#[expect(
    clippy::too_many_arguments,
    reason = "the test chooses the hunt, places the animals and the hunter, darts \
              the specimens, and judges against the session and the camera"
)]
fn recovery_test(
    mut commands: Commands,
    time: Res<Time>,
    field: Res<Heightfield>,
    wind: Res<crate::world::wind::Wind>,
    mut hunt: ResMut<Hunt>,
    mut chosen: ResMut<crate::creatures::ChosenQuarry>,
    mut params: ResMut<SessionParams>,
    session: Res<Session>,
    profile: Res<crate::profile::Profile>,
    mut state: ResMut<RecoveryTest>,
    mut exit: MessageWriter<AppExit>,
    mut animals: TestAnimals,
    player: Single<(&mut Transform, &mut Player)>,
) {
    let now = time.elapsed_secs();
    if now < 2.0 {
        return;
    }
    let elapsed = now - state.started;
    let (mut hunter, mut hunter_state) = player.into_inner();
    let flow = wind.flow();
    // Across the wind from the hunter, so neither the hunter nor the
    // specimen is upwind of the other.
    let across = Vec2::new(-flow.y, flow.x) * 15.0;
    if state.phase == 0 {
        // Level ground for everything the test places: the hunter, the
        // site, where the predator starts downwind of it, and where the
        // hunter waits upwind.
        let (stand, rise) = level_stand(
            &field,
            hunter.translation.xz(),
            &[
                across,
                across + flow * 9.0,
                across + flow * 18.0,
                across - flow * 22.0,
                across - flow * 40.0,
            ],
        );
        hunter.translation = Vec3::new(stand.x, field.height_at(stand.x, stand.y) + 1.75, stand.y);
        state.anchor = hunter.translation;
        info!(
            "--recovery-test: standing at {:.0}, {:.0}, everywhere the test places within \
             {rise:.1} m of it",
            stand.x, stand.y,
        );
    }
    let anchor = state.anchor;
    let site = anchor.xz() + across;
    let on_the_ground = |xz: Vec2, up: f32| Vec3::new(xz.x, field.height_at(xz.x, xz.y) + up, xz.y);
    let fail = |state: &mut RecoveryTest, what: String| {
        warn!("--recovery-test: FAIL — {what}");
        state.failures.push(what);
    };
    let photograph = |commands: &mut Commands, name: &str| {
        std::fs::create_dir_all(SHOT_DIR).ok();
        let path = format!("{SHOT_DIR}/{name}.png");
        info!("--recovery-test: photographed to {path}");
        commands
            .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
            .observe(bevy::render::view::screenshot::save_to_disk(path));
    };

    match state.phase {
        // A recovery of the Triceratops, everything parked, the Allosaurus
        // well upwind where it can smell nothing.
        0 => {
            hunt.kind = HuntType::Recovery;
            chosen.0 = Some("Triceratops".into());
            params.specimen_seconds = 6.0;
            params.specimen_ruined_after = 4.0;
            for (entity, mut at, species, behaviour, ..) in &mut animals {
                let Some(mut behaviour) = behaviour else {
                    continue;
                };
                behaviour.ignoring_hunter_for = 1e6;
                behaviour.errand = None;
                if species.name == "Allosaurus" {
                    let far = anchor.xz() - flow * 450.0;
                    at.translation = on_the_ground(far, species.leg_length);
                    behaviour.home = far;
                    state.allosaurus = Some(entity);
                }
            }
            state.phase = 1;
            state.started = now;
            info!("--recovery-test: a recovery of the Triceratops");
        }
        // Dart one, once the quarry is named.
        1 => {
            if session.quarry.as_deref() != Some("Triceratops") {
                if elapsed > 5.0 {
                    fail(&mut state, "the quarry was never named".into());
                    state.phase = 9;
                }
                return;
            }
            let Some(trike) = animals
                .iter()
                .find(|(_, _, species, behaviour, ..)| {
                    species.name == "Triceratops" && behaviour.is_some()
                })
                .map(|(entity, ..)| entity)
            else {
                fail(&mut state, "no Triceratops to dart".into());
                state.phase = 9;
                return;
            };
            if let Ok((_, mut at, species, ..)) = animals.get_mut(trike) {
                at.translation = on_the_ground(site, species.leg_length);
            }
            crate::creatures::fell(
                &mut commands,
                trike,
                Body {
                    captured: true,
                    claimed: true,
                },
            );
            state.specimen = Some(trike);
            state.phase = 2;
            state.started = now;
            info!("--recovery-test: 1 — a Triceratops darted 15 m off, nothing downwind of it");
        }
        // The ship comes and lifts it out.
        2 => {
            let Some(specimen) = state.specimen else {
                return;
            };
            let waiting = animals
                .get(specimen)
                .ok()
                .and_then(|(.., specimen, _)| specimen.copied());
            if elapsed > 1.0
                && waiting.is_none()
                && session.recovered == 0
                && animals.get(specimen).is_ok()
            {
                fail(&mut state, "the capture never became a specimen".into());
                state.phase = 9;
                return;
            }
            if let Some(waiting) = waiting
                && let Some(t) = waiting.lift
            {
                // From behind and above the hunter, to have the ship, the
                // beam and the animal in it: moved early in the lift, and
                // photographed once the view has settled.
                if !hunter_state.noclip {
                    let eye = on_the_ground(anchor.xz() - (site - anchor.xz()) * 0.8, 6.0);
                    hunter_state.noclip = true;
                    hunter.translation = eye;
                    hunter.look_at(waiting.spot + Vec3::Y * 10.0, Vec3::Y);
                }
                if t > 0.6 && !state.photographed {
                    photograph(&mut commands, "recovery-lift");
                    state.photographed = true;
                }
            }
            let lifted = animals.get(specimen).is_err();
            if !lifted && elapsed < params.specimen_seconds + params.beam_seconds + 5.0 {
                return;
            }
            let said = session
                .message
                .as_ref()
                .is_some_and(|(text, _)| text.contains("SPECIMEN RECOVERED"));
            let pass = lifted && session.recovered == 1 && session.trophies == 1 && said;
            info!(
                "--recovery-test: 1 — {} — lifted out: {lifted}, recovered {}, trophies {}, \
                 after {elapsed:.1} s (the ship due at {:.0} s, the lift {:.0} s)",
                if pass { "PASS" } else { "FAIL" },
                session.recovered,
                session.trophies,
                params.specimen_seconds,
                params.beam_seconds,
            );
            if !pass {
                fail(
                    &mut state,
                    "the specimen was not lifted out and paid".into(),
                );
            }
            hunter_state.noclip = false;
            hunter.translation = anchor;
            state.phase = 3;
            state.started = now;
            state.photographed = false;
        }
        // A second, and the Allosaurus downwind of it, hungry. The ship is
        // slower this time, so there is time for it to come and feed.
        3 => {
            if elapsed < 1.0 {
                return;
            }
            // The trophy the lift paid keeps the photograph taken where the
            // specimen was darted, half a minute before it was paid.
            let photo = profile.trophies.last().and_then(|it| it.photo.clone());
            let kept = photo
                .as_deref()
                .is_some_and(|it| it.contains("triceratops-captured"));
            info!(
                "--recovery-test: 1 — {} — the trophy's photograph: {}",
                if kept { "PASS" } else { "FAIL" },
                photo.as_deref().unwrap_or("none"),
            );
            if !kept {
                fail(&mut state, "the recovered trophy has no photograph".into());
            }
            params.specimen_seconds = 24.0;
            let Some(trike) = animals
                .iter()
                .find(|(_, _, species, behaviour, ..)| {
                    species.name == "Triceratops" && behaviour.is_some()
                })
                .map(|(entity, ..)| entity)
            else {
                fail(&mut state, "no second Triceratops to dart".into());
                state.phase = 9;
                return;
            };
            if let Ok((_, mut at, species, ..)) = animals.get_mut(trike) {
                at.translation = on_the_ground(site, species.leg_length);
            }
            crate::creatures::fell(
                &mut commands,
                trike,
                Body {
                    captured: true,
                    claimed: true,
                },
            );
            // Nothing else for it to hunt: the last Triceratops well upwind.
            for (entity, mut at, species, behaviour, ..) in &mut animals {
                if entity != trike
                    && species.name == "Triceratops"
                    && let Some(mut behaviour) = behaviour
                {
                    let far = anchor.xz() - flow * 450.0 + Vec2::new(flow.y, -flow.x) * 40.0;
                    at.translation = on_the_ground(far, species.leg_length);
                    behaviour.home = far;
                }
            }
            if let Some(allosaurus) = state.allosaurus
                && let Ok((_, mut at, species, Some(mut behaviour), ..)) =
                    animals.get_mut(allosaurus)
            {
                let downwind = site + flow * 18.0;
                at.translation = on_the_ground(downwind, species.leg_length);
                behaviour.home = downwind;
                behaviour.carcass = None;
                behaviour.errand = None;
                behaviour.act = Act::Idle;
            }
            state.specimen = Some(trike);
            // The hunter well upwind of the site, out of the way of the
            // predator coming to it: it ignores the hunter only until it
            // passes within the warning distance, and one walking up to the
            // specimen 15 m from where the hunter stood got near enough to
            // remember them, and ended the hunt.
            let stand = site - flow * 40.0;
            hunter_state.noclip = true;
            hunter.translation = on_the_ground(stand, 1.75);
            state.phase = 4;
            state.started = now;
            info!(
                "--recovery-test: 2 — a second darted, an Allosaurus 18 m downwind of it, the \
                 hunter 40 m upwind"
            );
        }
        // It smells it, comes and feeds, and takes a bite out of it; the ship
        // lifts it all the same.
        4 => {
            let (Some(specimen), Some(allosaurus)) = (state.specimen, state.allosaurus) else {
                return;
            };
            let waiting = animals
                .get(specimen)
                .ok()
                .and_then(|(.., specimen, _)| specimen.copied());
            let feeding = animals
                .get(allosaurus)
                .ok()
                .and_then(|(_, at, _, behaviour, ..)| {
                    let spot = waiting?.spot.xz();
                    behaviour.map(|it| feeding_on(it, at.translation.xz(), spot))
                })
                .unwrap_or(false);
            if feeding && state.feeding_since.is_none() {
                state.feeding_since = Some(now);
                info!("--recovery-test: 2 — the Allosaurus is feeding on the specimen");
            }
            // What it is doing, now and then, so a run where it never comes
            // says why.
            if state.feeding_since.is_none()
                && (elapsed / 3.0).floor() != ((elapsed - time.delta_secs()) / 3.0).floor()
                && let (Ok((_, at, _, Some(behaviour), ..)), Some(waiting)) =
                    (animals.get(allosaurus), waiting)
            {
                let ground = |xz: Vec2| field.height_at(xz.x, xz.y);
                let here = at.translation.xz();
                let spot = waiting.spot.xz();
                info!(
                    "--recovery-test: 2 — t+{elapsed:.0}s the Allosaurus is {}, {:.1} m from the \
                     specimen ({:+.1} m of climb), carcass {:?}, hungry in {:.0} s, eating {:.0} s",
                    behaviour.act.name(),
                    here.distance(spot),
                    ground(spot) - ground(here),
                    behaviour.carcass.map(|it| it.distance(spot)),
                    behaviour.hungry_in,
                    behaviour.eating_for,
                );
            }
            if let Some(waiting) = waiting
                && waiting.bitten
                && state.bitten_at.is_none()
            {
                state.bitten_at = Some(now);
                state.told = session
                    .message
                    .as_ref()
                    .is_some_and(|(text, _)| text.contains("SPECIMEN BITTEN"));
                info!("--recovery-test: 2 — a bite out of the specimen");
                // Upwind of it, to see the bite and the animal that took it
                // beyond: moved now, photographed once the view has settled.
                let eye = on_the_ground(site - flow * 22.0, 3.0);
                hunter_state.noclip = true;
                hunter.translation = eye;
                hunter.look_at(waiting.spot + Vec3::Y * 1.0, Vec3::Y);
            }
            if !state.photographed && state.bitten_at.is_some_and(|at| now - at > 1.5) {
                photograph(&mut commands, "recovery-bitten");
                state.photographed = true;
            }
            let lifted = animals.get(specimen).is_err();
            if !lifted && elapsed < 45.0 {
                return;
            }
            let fed = state
                .feeding_since
                .zip(state.bitten_at)
                .map_or(0.0, |(since, at)| at - since);
            let pass = lifted
                && state.told
                && session.recovered == 2
                && session.trophies == 2
                && session.bitten == [1]
                && fed >= params.specimen_ruined_after - 0.1;
            info!(
                "--recovery-test: 2 — {} — smelled and fed on: {}, bitten after {fed:.1} s of \
                 feeding (wanted {:.0}), told: {}, lifted out all the same: {lifted}, \
                 recovered {}, trophies {}, bitten {:?}",
                if pass { "PASS" } else { "FAIL" },
                state.feeding_since.is_some(),
                params.specimen_ruined_after,
                state.told,
                session.recovered,
                session.trophies,
                session.bitten,
            );
            if !pass {
                fail(
                    &mut state,
                    "a bitten specimen was not lifted out and paid".into(),
                );
            }
            state.phase = 5;
            state.started = now;
        }
        // Its trophy goes to the room with the bite, and the first without.
        5 => {
            if elapsed < 1.0 {
                return;
            }
            let marks: Vec<bool> = profile.trophies.iter().map(|it| it.bitten).collect();
            let pass = marks == [false, true];
            info!(
                "--recovery-test: 2 — {} — the trophies, bitten or not: {marks:?}",
                if pass { "PASS" } else { "FAIL" },
            );
            if !pass {
                fail(&mut state, "the bitten trophy is not marked bitten".into());
            }
            state.phase = 9;
            state.started = now;
        }
        // Done: let the photographs be written, then leave.
        _ => {
            if elapsed < 1.5 {
                return;
            }
            if state.failures.is_empty() {
                info!(
                    "--recovery-test: PASS — a specimen is lifted out and paid, and one a \
                     predator feeds on goes up with a bite out of it."
                );
            } else {
                warn!("--recovery-test: FAIL — {}", state.failures.join(", "));
            }
            exit.write(crate::devtools::verdict(state.failures.is_empty()));
            state.phase = 10;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::behaviour::BehaviourParams;

    /// Feeding on it is feeding, at a carcass that is this body, close by:
    /// walking to it is not, and nor is feeding on another body.
    #[test]
    fn feeding_on_a_specimen_is_feeding_at_it() {
        let spot = Vec2::new(10.0, 10.0);
        let mut behaviour = Behaviour::roll(&BehaviourParams::default(), spot, 1);
        behaviour.carcass = Some(spot);
        behaviour.act = Act::Feed;
        assert!(feeding_on(&behaviour, spot + Vec2::X * 3.0, spot));
        assert!(
            !feeding_on(&behaviour, spot + Vec2::X * 30.0, spot),
            "too far"
        );
        behaviour.act = Act::Return;
        assert!(!feeding_on(&behaviour, spot, spot), "on its way");
        behaviour.act = Act::Feed;
        behaviour.carcass = Some(spot + Vec2::Y * 50.0);
        assert!(!feeding_on(&behaviour, spot, spot), "another body");
    }

    /// A ship comes down from on high to its hover over the wait, and is
    /// overhead when the time is up.
    #[test]
    fn a_ship_comes_down_to_its_hover_over_the_wait() {
        let params = SessionParams::default();
        let ground = 50.0;
        let total = params.specimen_seconds;
        assert!((ship_height(ground, &params, total, total) - (ground + SHIP_START)).abs() < 1e-3);
        assert!(
            (ship_height(ground, &params, 0.0, total) - (ground + params.ship_height)).abs() < 1e-3
        );
        let half = ship_height(ground, &params, total * 0.5, total);
        assert!(half < ground + SHIP_START && half > ground + params.ship_height);
    }
}
