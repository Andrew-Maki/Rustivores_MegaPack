//! `--sights-shots`: every weapon photographed with its sights raised.
//!
//! A self-test, unattended (see [`crate::devtools::is_automated`]): the
//! hunter stands on open ground with a Triceratops broadside forty metres
//! off, and for each weapon in turn the sights are raised by setting
//! [`Sighting::pinned`] directly — an unattended run has no captured mouse
//! for the right button to count — and the screen is photographed:
//! `userdata/screenshots/sights-<name>.png`. The semi-auto is also taken
//! unsighted from the same stand (`sights-semi-auto-unsighted.png`), so the
//! scope's magnification can be judged against it, and half-way up
//! (`sights-semi-auto-raising.png`).
//!
//! Each picture is judged against what it should show: the view's field of
//! view is the one the sight's zoom asks for, the scope's view is up and the
//! gun gone at full raise on a scoped rifle (and only there), and the
//! crosshair is hidden while sighting. Exits 0 if all held.

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};

use crate::creatures::behaviour::Behaviour;
use crate::creatures::{Creature, CreatureParams, Population, Species};
use crate::player::{Player, PlayerVitals};
use crate::sights::{SightParams, Sighting, fov_at, scope_shown, sight_of};
use crate::weapons::{Hunt, HuntType, Rifle, Weapon};
use crate::world::heightfield::{Heightfield, TerrainParams};

const SHOT_DIR: &str = "userdata/screenshots";
/// Where the animal stands, off the hunter: east, broadside, far enough that
/// four times its size still fits the scope.
const TARGET: Vec2 = Vec2::new(40.0, 0.0);
/// Seconds for the gun to come up before the sights do, then for the
/// sights to settle, then for the photograph to be written.
const SETTLE: f32 = 1.0;
const SIGHTED: f32 = 0.5;
const WRITTEN: f32 = 0.4;

/// What is photographed: the weapon, its name in the file, and how far the
/// sights are raised.
const ORDER: [(Weapon, &str, f32); 11] = [
    (Weapon::SemiAuto, "semi-auto-unsighted", 0.0),
    (Weapon::SemiAuto, "semi-auto-raising", 0.5),
    (Weapon::SemiAuto, "semi-auto", 1.0),
    (Weapon::HeavySemiAuto, "heavy", 1.0),
    (Weapon::DoubleRifle, "double", 1.0),
    (Weapon::Nitro, "nitro", 1.0),
    (Weapon::LeverAction, "lever", 1.0),
    (Weapon::Shotgun, "shotgun", 1.0),
    (Weapon::Crossbow, "crossbow", 1.0),
    (Weapon::Bow, "bow", 1.0),
    (Weapon::Tranquiliser, "tranquiliser", 1.0),
];

pub struct SightsShotsPlugin;

impl Plugin for SightsShotsPlugin {
    fn build(&self, app: &mut App) {
        // Open ground, as `--gun-shots` stands on: no compound in the frame.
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
                    count: 1,
                }],
                enabled: true,
                roll: false,
            })
            .init_resource::<SightsShots>()
            .add_systems(
                Update,
                sights_shots
                    .after(crate::sights::Sighted)
                    .before(crate::aim::Swaying),
            );
    }
}

#[derive(Resource, Default)]
struct SightsShots {
    /// Index into [`ORDER`].
    next: usize,
    /// 0 choosing the gun, 1 letting it come up, 2 sighted, 3 photographed,
    /// 4 done.
    step: u8,
    started: f32,
    anchor: Option<Vec3>,
    failures: Vec<String>,
}

type Animals<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Transform,
        &'static Species,
        &'static mut Creature,
        Option<&'static mut Behaviour>,
    ),
    Without<Player>,
>;

/// What the pictures are judged by: the lens, the scope's view and the
/// crosshair.
type Judged<'w, 's> = (
    Option<Single<'w, 's, &'static Projection, With<Player>>>,
    Query<'w, 's, (&'static Visibility, &'static Name)>,
    Query<'w, 's, &'static Visibility, With<crate::aim::Crosshair>>,
);

fn photograph(commands: &mut Commands, name: &str) {
    std::fs::create_dir_all(SHOT_DIR).ok();
    let path = format!("{SHOT_DIR}/sights-{name}.png");
    info!("--sights-shots: photographed to {path}");
    commands
        .spawn(Screenshot::primary_window())
        .observe(save_to_disk(path));
}

#[expect(
    clippy::too_many_arguments,
    reason = "the test stands the hunter and the animal, chooses each gun, \
              raises its sights, photographs and judges the picture"
)]
fn sights_shots(
    mut commands: Commands,
    time: Res<Time>,
    field: Res<Heightfield>,
    drop_zone: Res<crate::world::terrain::DropZone>,
    mut hunt: ResMut<Hunt>,
    params: Res<SightParams>,
    mut sighting: ResMut<Sighting>,
    mut state: ResMut<SightsShots>,
    mut vitals: ResMut<PlayerVitals>,
    mut animals: Animals,
    player: Single<(&mut Transform, &mut Player), Without<Creature>>,
    judged: Judged,
    mut exit: MessageWriter<AppExit>,
) {
    vitals.health = vitals.health.max(50.0);
    let now = time.elapsed_secs();
    if now < 3.0 || state.step == 4 {
        return;
    }
    let on_the_ground = |xz: Vec2, up: f32| Vec3::new(xz.x, field.height_at(xz.x, xz.y) + up, xz.y);
    let Some(anchor) = state.anchor else {
        // `--gun-shots`' stand's spots as well as this one's, which lands it
        // on the same open meadow rather than in the shade of a wood.
        let (here, rise) = crate::devtools::flattest_near(
            &field,
            drop_zone.0.xz(),
            &[
                Vec2::new(16.0, 0.0),
                Vec2::new(16.0, 6.0),
                Vec2::new(16.0, -6.0),
                TARGET,
            ],
        );
        state.anchor = Some(on_the_ground(here, 1.75));
        info!(
            "--sights-shots: from {:.0}, {:.0}, the Triceratops within {rise:.1} m of level",
            here.x, here.y
        );
        if animals.is_empty() {
            warn!("--sights-shots: FAIL — no animal placed");
            exit.write(AppExit::error());
            state.step = 4;
        }
        return;
    };

    // The animal: broadside, still, paying the hunter no mind.
    let mut body = anchor + Vec3::new(TARGET.x, 0.0, TARGET.y);
    for (mut at, species, mut creature, behaviour) in &mut animals {
        let spot = anchor.xz() + TARGET;
        at.translation = on_the_ground(spot, species.leg_length);
        // Facing across the line from the hunter (`--gun-shots`' rule).
        let to_hunter = -TARGET.normalize_or(Vec2::X);
        creature.heading = to_hunter.x.atan2(to_hunter.y) + std::f32::consts::FRAC_PI_2;
        // Looking at the middle of its body, which runs forward from the
        // hips its root sits at.
        body = crate::weapons::aim_point(
            crate::weapons::Region::Body,
            at.translation,
            creature.heading,
            creature.pitch,
            species,
        );
        if let Some(mut behaviour) = behaviour {
            behaviour.home = spot;
            behaviour.errand = None;
            behaviour.ignoring_hunter_for = 1e6;
            behaviour.since_fed = 0.0;
        }
    }
    let (mut hunter, mut hunter_state) = player.into_inner();
    hunter_state.noclip = false;
    hunter.translation = anchor;
    let look = (body - anchor).normalize_or(Vec3::X);
    hunter_state.yaw = (-look.x).atan2(-look.z);
    hunter_state.pitch = look.y.asin();
    hunter.rotation =
        Quat::from_rotation_y(hunter_state.yaw) * Quat::from_rotation_x(hunter_state.pitch);

    if state.next >= ORDER.len() {
        sighting.pinned = None;
        if state.failures.is_empty() {
            info!("--sights-shots: PASS — every weapon sighted, photographed and judged");
            exit.write(AppExit::Success);
        } else {
            warn!("--sights-shots: FAIL — {}", state.failures.join("; "));
            exit.write(AppExit::error());
        }
        state.step = 4;
        return;
    }
    let (weapon, name, raise) = ORDER[state.next];
    let elapsed = now - state.started;
    match state.step {
        0 => {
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
            sighting.pinned = Some(0.0);
            info!("--sights-shots: the {} ({name})", weapon.name());
            state.step = 1;
            state.started = now;
        }
        1 if elapsed >= SETTLE => {
            sighting.pinned = Some(raise);
            state.step = 2;
            state.started = now;
        }
        2 if elapsed >= SIGHTED => {
            let mut wrong = Vec::new();
            let (camera, named, crosshair) = &judged;
            let want = fov_at(&params, sight_of(weapon), raise);
            match camera.as_deref() {
                Some(Projection::Perspective(lens)) if (lens.fov - want).abs() < 1e-4 => {}
                Some(Projection::Perspective(lens)) => wrong.push(format!(
                    "field of view {:.2} deg, wanted {:.2}",
                    lens.fov.to_degrees(),
                    want.to_degrees()
                )),
                _ => wrong.push("no perspective camera".into()),
            }
            let shown = |label: &str| {
                named
                    .iter()
                    .find(|(_, it)| it.as_str() == label)
                    .map(|(visibility, _)| *visibility != Visibility::Hidden)
            };
            let scoped = scope_shown(&params, weapon, raise);
            if shown("Scope") != Some(scoped) {
                wrong.push(format!("the scope's view shown {:?}", shown("Scope")));
            }
            if shown("Gun") != Some(!scoped) {
                wrong.push(format!("the gun shown {:?}", shown("Gun")));
            }
            let hidden = crosshair
                .iter()
                .all(|visibility| *visibility == Visibility::Hidden);
            if hidden != (raise > 0.25) {
                wrong.push(format!("the crosshair hidden {hidden}"));
            }
            if wrong.is_empty() {
                info!(
                    "--sights-shots: {name} — PASS at {:.0}% raised, {:.1} deg",
                    raise * 100.0,
                    want.to_degrees()
                );
            } else {
                let what = format!("{name}: {}", wrong.join(", "));
                warn!("--sights-shots: FAIL — {what}");
                state.failures.push(what);
            }
            photograph(&mut commands, name);
            state.step = 3;
            state.started = now;
        }
        3 if elapsed >= WRITTEN => {
            state.next += 1;
            state.step = 0;
            state.started = now;
        }
        _ => {}
    }
}
