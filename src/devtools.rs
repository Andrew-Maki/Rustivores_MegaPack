//! Development tooling.
//!
//! `F12` saves a timestamped screenshot. Passing `--shot` captures one
//! automatically a couple of seconds after launch to a fixed path, which is how
//! visual changes get verified without a human having to watch the window.
//! `--view-volcano` walks the player to a vantage overlooking the volcano
//! first, since it spawns too far from the drop zone to be in frame.

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};

use crate::player::{Player, PlayerParams};
use crate::world::heightfield::Heightfield;

const SHOT_DIR: &str = "userdata/screenshots";
/// Delay before the automatic capture. Long enough for terrain to mesh, assets
/// to upload and the camera to settle.
const AUTO_SHOT_DELAY: f32 = 2.5;

#[derive(Resource)]
struct AutoShot {
    taken: bool,
}

#[derive(Resource)]
struct FrameVolcano {
    done: bool,
}

pub struct DevToolsPlugin;

impl Plugin for DevToolsPlugin {
    fn build(&self, app: &mut App) {
        let args: Vec<String> = std::env::args().collect();

        if args.iter().any(|arg| arg == "--shot") {
            app.insert_resource(AutoShot { taken: false })
                .add_systems(Update, auto_screenshot);
        }
        if args.iter().any(|arg| arg == "--view-volcano") {
            app.insert_resource(FrameVolcano { done: false })
                .add_systems(Update, frame_volcano);
        }
        app.add_systems(Update, manual_screenshot);
    }
}

/// Move the player to ground level a little way off the cone, facing the rim.
/// Runs in `Update` rather than `PostStartup` so it is guaranteed to happen
/// after the player has spawned, and places the camera on the ground so
/// gravity does not drag it out of frame before the capture.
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
    transform.rotation =
        Quat::from_rotation_y(player.yaw) * Quat::from_rotation_x(player.pitch);

    info!("--view-volcano: watching from {:.0}, {:.0}", spot.x, spot.y);
}

fn manual_screenshot(mut commands: Commands, keys: Res<ButtonInput<KeyCode>>) {
    if !keys.just_pressed(KeyCode::F12) {
        return;
    }

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    capture(&mut commands, &format!("{SHOT_DIR}/shot-{stamp}.png"));
}

fn auto_screenshot(mut commands: Commands, time: Res<Time>, mut state: ResMut<AutoShot>) {
    if state.taken || time.elapsed_secs() < AUTO_SHOT_DELAY {
        return;
    }
    state.taken = true;
    capture(&mut commands, &format!("{SHOT_DIR}/auto.png"));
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
