//! Development tooling.
//!
//! `F12` saves a timestamped screenshot. The command-line flags exist so visual
//! changes can be verified without a human watching the window:
//!
//! ```sh
//! cargo run -- --shot                 # capture, then exit
//! cargo run -- --shot --view-volcano   # aerial vantage over the volcano
//! cargo run -- --shot --dev-panel      # with the tuning panel open
//! cargo run -- --regen-test            # regenerate the island repeatedly
//! ```
//!
//! `--shot` exits once the file is on disk. An automated check that waits for a
//! window to be closed by hand is not automated.

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};

use std::time::{SystemTime, UNIX_EPOCH};

use crate::player::{Player, PlayerParams};
use crate::world::WorldRebuild;
use crate::world::heightfield::{Heightfield, TerrainParams};

const SHOT_DIR: &str = "userdata/screenshots";
/// Delay before the automatic capture. Long enough for terrain to mesh, assets
/// to upload and the camera to settle.
const AUTO_SHOT_DELAY: f32 = 2.5;
/// Grace period between asking for a screenshot and quitting. The capture is
/// asynchronous — exiting immediately truncates the file.
const SHOT_WRITE_GRACE: f32 = 1.5;

#[derive(Resource, Default)]
struct AutoShot {
    requested_at: Option<f32>,
}

#[derive(Resource)]
struct FrameVolcano {
    done: bool,
}

/// Drives `--regen-test`: a handful of fresh islands, one screenshot each, to
/// exercise the rebuild path (clearing the old world, regenerating mid-frame,
/// and putting the player back on solid ground) without a human clicking.
#[derive(Resource)]
struct RegenTest {
    remaining: usize,
    next_at: f32,
    shot_pending: bool,
}

pub struct DevToolsPlugin;

impl Plugin for DevToolsPlugin {
    fn build(&self, app: &mut App) {
        let args: Vec<String> = std::env::args().collect();
        let has = |name: &str| args.iter().any(|arg| arg == name);

        if has("--shot") {
            app.init_resource::<AutoShot>()
                .add_systems(Update, auto_screenshot);
        }
        if has("--view-volcano") {
            app.insert_resource(FrameVolcano { done: false })
                .add_systems(Update, frame_volcano);
        }
        if has("--regen-test") {
            app.insert_resource(RegenTest {
                remaining: 3,
                next_at: AUTO_SHOT_DELAY,
                shot_pending: false,
            })
            .add_systems(Update, regen_test);
        }
        app.add_systems(Update, manual_screenshot);
    }
}

/// Move the player to a vantage overlooking the volcano.
///
/// Runs in `Update` rather than `PostStartup` so it is guaranteed to happen
/// after the player has spawned.
fn frame_volcano(
    mut state: ResMut<FrameVolcano>,
    field: Res<Heightfield>,
    params: Res<PlayerParams>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    if state.done {
        return;
    }
    state.done = true;

    let Some(site) = field.volcano().copied() else {
        warn!("--view-volcano: this island has no volcano");
        return;
    };

    // An airborne vantage, because standing on the ground means whatever ridge
    // happens to be in the way fills the frame. Needs noclip or gravity drags
    // the camera out of shot before the capture fires.
    let spot = site.center + Vec2::from_angle(0.9) * site.radius * 2.4;
    let eye = Vec3::new(spot.x, site.rim_height + 95.0, spot.y);
    let target = Vec3::new(site.center.x, site.crater_floor, site.center.y);
    let direction = (target - eye).normalize();

    let (mut player, mut transform) = player.into_inner();
    player.noclip = true;
    let horizontal = Vec2::new(direction.x, direction.z).normalize_or(Vec2::NEG_Y);
    player.yaw = (-horizontal.x).atan2(-horizontal.y);
    player.pitch = direction.y.asin();
    player.eye_height = params.stand_eye_height;

    transform.translation = eye;
    transform.rotation = Quat::from_rotation_y(player.yaw) * Quat::from_rotation_x(player.pitch);

    info!("--view-volcano: watching from {:.0}, {:.0}", spot.x, spot.y);
}

fn manual_screenshot(mut commands: Commands, keys: Res<ButtonInput<KeyCode>>) {
    if !keys.just_pressed(KeyCode::F12) {
        return;
    }

    capture_timestamped(&mut commands);
}

/// Save a screenshot under a timestamped name. Shared by `F12` and the dev
/// panel's button.
pub fn capture_timestamped(commands: &mut Commands) {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    capture(commands, &format!("{SHOT_DIR}/shot-{stamp}.png"));
}

fn auto_screenshot(
    mut commands: Commands,
    time: Res<Time>,
    mut state: ResMut<AutoShot>,
    mut exit: MessageWriter<AppExit>,
) {
    let now = time.elapsed_secs();

    match state.requested_at {
        None if now >= AUTO_SHOT_DELAY => {
            state.requested_at = Some(now);
            capture(&mut commands, &format!("{SHOT_DIR}/auto.png"));
        }
        // Quit once the file has had time to reach disk, so `--shot` is usable
        // from a script.
        Some(at) if now >= at + SHOT_WRITE_GRACE => {
            info!("--shot: capture complete, exiting");
            exit.write(AppExit::Success);
        }
        _ => {}
    }
}

/// Regenerate the island a few times from fresh seeds, screenshotting each one,
/// then exit. Exercises the whole rebuild path end to end.
fn regen_test(
    mut commands: Commands,
    time: Res<Time>,
    mut state: ResMut<RegenTest>,
    mut terrain: ResMut<TerrainParams>,
    mut rebuild: ResMut<WorldRebuild>,
    mut exit: MessageWriter<AppExit>,
) {
    let now = time.elapsed_secs();
    if now < state.next_at {
        return;
    }

    // A frame after asking for the rebuild, capture what it produced.
    if state.shot_pending {
        state.shot_pending = false;
        state.next_at = now + 1.5;
        capture(
            &mut commands,
            &format!("{SHOT_DIR}/regen-{}.png", 3 - state.remaining),
        );
        return;
    }

    if state.remaining == 0 {
        info!("--regen-test: done, exiting");
        exit.write(AppExit::Success);
        return;
    }

    state.remaining -= 1;
    state.shot_pending = true;
    state.next_at = now + 0.75;

    terrain.seed = terrain.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    rebuild.requested = true;
    info!("--regen-test: rebuilding with seed {}", terrain.seed);
}

fn capture(commands: &mut Commands, path: &str) {
    if let Err(err) = std::fs::create_dir_all(SHOT_DIR) {
        error!("could not create {SHOT_DIR}: {err}");
        return;
    }

    info!("saving screenshot to {path}");
    commands
        .spawn(Screenshot::primary_window())
        .observe(save_to_disk(path.to_string()));
}
