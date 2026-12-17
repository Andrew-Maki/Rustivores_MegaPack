//! Aim sway: the shot's direction wanders a little with the hunter's breath,
//! more on the move and most after a run.
//!
//! Added 2026-12-14 so the "steadier aim" perk has something to steady —
//! before it there was no sway or spread at all: a shot left exactly along
//! the camera's forward. Kept small; Andrew reviewed it and kept it as built
//! on 2026-12-17 (DESIGN.md, the trophy-progression entry):
//!
//! * **Rested and standing, barely anything** — 0.05°, a tenth of a metre at
//!   100 m. A hunter who stalks in and settles is not robbed of the shot.
//! * **On the move,** up to 0.3° more at a sprint's pace.
//! * **Winded,** up to 0.8° more: running fills it over ~4 s and it drains
//!   over ~6 s once the hunter stops running. So sprinting up to an animal
//!   and firing at once costs accuracy, which is the island's rule (move
//!   fast, pay for it) carried into the aim.
//! * **Crouched,** braced: 0.6 of it.
//! * **Sighting** (the right mouse button, [`crate::sights`]): half of it at
//!   the eye, stacked with the crouch and the perk.
//!
//! **What you see is where it goes.** The same offset turns the shot
//! ([`crate::weapons`]'s `pull_trigger`), the gun in hand and the crosshair,
//! so the crosshair is always true: the skill is timing the shot as the
//! drift crosses the target, not guessing at an invisible spread. There is
//! no random component.
//!
//! The self-tests are untouched by it: they write `Fire` directly, which is
//! the path that does not read the sway, and an unattended run has no
//! profile and so no perks.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::perception::HunterSignals;
use crate::perks::ActivePerks;
use crate::player::{Gait, Player, PlayerParams};

/// The sway's numbers. Every one a slider.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AimParams {
    /// Standing still and rested: the breath alone, degrees.
    pub rested_degrees: f32,
    /// Added at a sprint's pace, in proportion below it.
    pub moving_degrees: f32,
    /// Added when fully winded.
    pub winded_degrees: f32,
    /// Seconds of running to be fully winded.
    pub winded_build_seconds: f32,
    /// Seconds, not running, to get the breath back from fully winded.
    pub winded_recover_seconds: f32,
    /// Multiplier while crouched on the ground: braced.
    pub crouched: f32,
    /// The breath's rate at rest, and fully winded.
    pub breath_hz: f32,
    pub winded_breath_hz: f32,
    /// How quickly the sway's size follows a change of gait, per second.
    pub ease: f32,
}

impl Default for AimParams {
    fn default() -> Self {
        Self {
            rested_degrees: 0.05,
            moving_degrees: 0.3,
            winded_degrees: 0.8,
            winded_build_seconds: 4.0,
            winded_recover_seconds: 6.0,
            crouched: 0.6,
            breath_hz: 0.25,
            winded_breath_hz: 0.6,
            ease: 3.0,
        }
    }
}

/// This frame's sway.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct AimSway {
    /// Radians, left-right and up-down, in the camera's frame.
    pub yaw: f32,
    pub pitch: f32,
    /// The current amplitude, radians.
    pub amplitude: f32,
    /// 0 rested to 1 fully winded.
    pub winded: f32,
    /// The breath's phase, radians.
    phase: f32,
}

impl AimSway {
    /// The offset as a turn in the camera's frame.
    pub fn rotation(&self) -> Quat {
        Quat::from_euler(EulerRot::YXZ, self.yaw, self.pitch, 0.0)
    }

    /// Where a shot from a camera turned `look` goes: its forward, swayed.
    pub fn aim(&self, look: Quat) -> Vec3 {
        (look * self.rotation() * Vec3::NEG_Z).normalize_or_zero()
    }
}

/// The sway's amplitude in radians. `pace` is the speed as a share of a
/// sprint, `winded` 0 to 1, and `steadiness` the perk's multiplier (1 without
/// it). Pure, for the tests.
pub fn amplitude(
    params: &AimParams,
    pace: f32,
    winded: f32,
    crouched: bool,
    steadiness: f32,
) -> f32 {
    let degrees = params.rested_degrees.max(0.0)
        + params.moving_degrees.max(0.0) * pace.clamp(0.0, 1.0)
        + params.winded_degrees.max(0.0) * winded.clamp(0.0, 1.0);
    let braced = if crouched {
        params.crouched.clamp(0.0, 1.0)
    } else {
        1.0
    };
    degrees.to_radians() * braced * steadiness.max(0.0)
}

/// Where the breath puts the aim at a phase: a slow figure of eight, wider
/// than it is tall, as a rifle's muzzle drifts.
pub fn offset(amplitude: f32, phase: f32) -> (f32, f32) {
    (
        amplitude * phase.sin(),
        amplitude * 0.6 * (2.0 * phase + 0.7).sin(),
    )
}

/// The crosshair, which follows the sway so it always marks the shot.
#[derive(Component)]
pub struct Crosshair;

/// Running the sway, and the crosshair after it.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Swaying;

pub struct AimPlugin;

impl Plugin for AimPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AimParams>()
            .init_resource::<AimSway>()
            .add_systems(
                Update,
                (update_sway, follow_the_sway)
                    .chain()
                    .in_set(Swaying)
                    .after(crate::perception::Sensing)
                    .before(crate::weapons::Shooting),
            );
    }
}

/// One frame of the breath.
fn update_sway(
    time: Res<Time>,
    params: Res<AimParams>,
    // What steadies it: the perk, and the sights being up.
    steadying: (
        Res<ActivePerks>,
        Res<crate::sights::SightParams>,
        Res<crate::sights::Sighting>,
    ),
    signals: Res<HunterSignals>,
    player_params: Res<PlayerParams>,
    player: Option<Single<&Player>>,
    mut sway: ResMut<AimSway>,
) {
    let (perks, sight_params, sighting) = steadying;
    let dt = time.delta_secs();
    let running = player
        .as_ref()
        .is_some_and(|it| it.gait == Gait::Running && !it.noclip)
        && signals.speed > player_params.fast_walk_speed;
    sway.winded = if running {
        sway.winded + dt / params.winded_build_seconds.max(0.1)
    } else {
        sway.winded - dt / params.winded_recover_seconds.max(0.1)
    }
    .clamp(0.0, 1.0);

    let pace = signals.speed / player_params.sprint_speed.max(0.1);
    // Steadier with the sights up (`crate::sights`), stacked with the perk
    // and the crouch.
    let steadiness = perks.sway * crate::sights::sway_factor(&sight_params, sighting.raised);
    let target = amplitude(&params, pace, sway.winded, signals.crouched, steadiness);
    sway.amplitude += (target - sway.amplitude) * (params.ease * dt).min(1.0);

    let hz = params.breath_hz + (params.winded_breath_hz - params.breath_hz) * sway.winded;
    sway.phase = (sway.phase + std::f32::consts::TAU * hz.max(0.0) * dt) % std::f32::consts::TAU;
    (sway.yaw, sway.pitch) = offset(sway.amplitude, sway.phase);
}

/// Put the crosshair where the swayed shot will go.
fn follow_the_sway(
    sway: Res<AimSway>,
    camera: Option<Single<&Projection, With<Player>>>,
    crosshair: Option<Single<&mut Node, With<Crosshair>>>,
) {
    let (Some(camera), Some(crosshair)) = (camera, crosshair) else {
        return;
    };
    let Projection::Perspective(lens) = &**camera else {
        return;
    };
    let (x, y) = on_screen(sway.rotation() * Vec3::NEG_Z, lens.fov, lens.aspect_ratio);
    let mut node = crosshair.into_inner();
    let (left, top) = (Val::Percent(50.0 + 50.0 * x), Val::Percent(50.0 - 50.0 * y));
    if node.left != left || node.top != top {
        node.left = left;
        node.top = top;
    }
}

/// A direction in the camera's frame as a point on screen, −1 to 1 across
/// and up from the centre.
pub fn on_screen(dir: Vec3, fov: f32, aspect: f32) -> (f32, f32) {
    let depth = (-dir.z).max(1e-4);
    let half = (fov * 0.5).tan().max(1e-4);
    (
        dir.x / depth / (half * aspect.max(1e-4)),
        dir.y / depth / half,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rested and standing, the sway is a whisker; it grows with pace and
    /// with breath; a crouch braces it.
    #[test]
    fn the_sway_grows_with_effort_and_a_crouch_braces_it() {
        let params = AimParams::default();
        let rested = amplitude(&params, 0.0, 0.0, false, 1.0);
        let sprinting = amplitude(&params, 1.0, 0.0, false, 1.0);
        let winded = amplitude(&params, 0.0, 1.0, false, 1.0);
        assert!(rested.to_degrees() < 0.1, "rested: {}", rested.to_degrees());
        assert!(sprinting > rested * 4.0);
        assert!(winded > sprinting);
        assert!(
            winded.to_degrees() < 1.0,
            "still subtle: {}",
            winded.to_degrees()
        );
        assert!(amplitude(&params, 0.0, 1.0, true, 1.0) < winded);
    }

    /// The swayed shot, the crosshair and the offset agree: a sway to the
    /// right puts the shot and the crosshair right of centre.
    #[test]
    fn the_crosshair_marks_the_swayed_shot() {
        let sway = AimSway {
            yaw: -0.01,
            pitch: 0.005,
            ..default()
        };
        let dir = sway.aim(Quat::IDENTITY);
        assert!(dir.x > 0.0 && dir.y > 0.0, "{dir}");
        assert!((dir.length() - 1.0).abs() < 1e-5);
        let (x, y) = on_screen(
            sway.rotation() * Vec3::NEG_Z,
            70f32.to_radians(),
            16.0 / 9.0,
        );
        assert!(x > 0.0 && y > 0.0);
        // No sway is exactly the old shot: straight down the camera's
        // forward, and the crosshair dead centre.
        let none = AimSway::default();
        let look = Quat::from_rotation_y(0.7) * Quat::from_rotation_x(-0.2);
        assert!(none.aim(look).distance(look * Vec3::NEG_Z) < 1e-6);
        assert_eq!(on_screen(Vec3::NEG_Z, 1.2, 1.7), (0.0, 0.0));
        // And the breath stays inside its amplitude.
        for step in 0..100 {
            let (yaw, pitch) = offset(0.01, step as f32 * 0.1);
            assert!(yaw.abs() <= 0.01 && pitch.abs() <= 0.006 + 1e-6);
        }
    }
}
