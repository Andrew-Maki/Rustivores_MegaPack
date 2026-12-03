//! First-person player.
//!
//! Ground collision samples the heightfield directly instead of going through a
//! physics engine. For walking on terrain that is exact, allocation-free and
//! cannot jitter, which matters a lot for a game about holding a steady aim.
//! Physics arrives at M3 for projectiles and for the compound's built geometry.

use bevy::camera::Exposure;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use serde::{Deserialize, Serialize};

use crate::world::WorldRebuild;
use crate::world::heightfield::{Heightfield, TerrainParams, WORLD_SIZE};
use crate::world::terrain::DropZone;
use crate::world::volcano::{LavaHazard, LavaParams};

/// Movement and look feel, exposed for the dev panel.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerParams {
    pub walk_speed: f32,
    pub sprint_speed: f32,
    pub crouch_speed: f32,
    pub jump_speed: f32,
    pub gravity: f32,
    pub stand_eye_height: f32,
    pub crouch_eye_height: f32,
    /// Radians of rotation per pixel of mouse movement.
    pub look_sensitivity: f32,
    pub max_health: f32,
}

impl Default for PlayerParams {
    fn default() -> Self {
        Self {
            walk_speed: 4.2,
            sprint_speed: 8.0,
            crouch_speed: 1.6,
            jump_speed: 5.4,
            gravity: 19.0,
            stand_eye_height: 1.75,
            crouch_eye_height: 1.05,
            look_sensitivity: 0.0022,
            max_health: 100.0,
        }
    }
}

/// Runtime condition, as opposed to the tunables in [`PlayerParams`].
///
/// A deliberately thin stand-in for the real vitals system M3 will need for
/// wounding. It exists now because lava is lethal, and "lethal" has to mean
/// something.
#[derive(Resource)]
pub struct PlayerVitals {
    pub health: f32,
    /// Seconds of continuous contact with something harmful, for the HUD.
    pub burning_for: f32,
}

impl Default for PlayerVitals {
    fn default() -> Self {
        Self {
            health: 100.0,
            burning_for: 0.0,
        }
    }
}

/// What the UI has taken from the player this frame.
///
/// Dev tooling and, later, menus write this; the controller reads it. Without
/// it the panel and the first-person controller fight over the mouse: the panel
/// needs a free cursor, the controller needs a locked one, and gating movement
/// on the cursor alone leaves the window looking frozen while the panel is
/// open.
#[derive(Resource, Default)]
pub struct UiFocus {
    /// A widget is taking typed input, so movement keys must be ignored.
    pub keyboard: bool,
    /// The pointer is over, or being used by, the UI.
    pub pointer: bool,
}

#[derive(Component)]
pub struct Player {
    pub yaw: f32,
    pub pitch: f32,
    pub vertical_velocity: f32,
    pub grounded: bool,
    pub eye_height: f32,
    /// Development flight mode: no gravity, no ground collision. Toggled with
    /// `F8`. Invaluable for inspecting terrain generation from above.
    pub noclip: bool,
}

pub struct PlayerPlugin;

impl Plugin for PlayerPlugin {
    fn build(&self, app: &mut App) {
        // An unattended run must not steal the pointer from whatever the human
        // is actually doing.
        let interactive = !crate::devtools::is_automated();

        app.init_resource::<PlayerParams>()
            .init_resource::<UiFocus>()
            .init_resource::<PlayerVitals>()
            // PostStartup so the world builder has run and we can pick a spawn
            // point that is actually on dry land.
            .add_systems(PostStartup, spawn_player)
            .add_systems(PostStartup, grab_cursor.run_if(move || interactive))
            .add_systems(
                Update,
                (
                    toggle_cursor,
                    look,
                    movement,
                    burn_in_lava,
                    reposition_to_drop_zone,
                )
                    .chain(),
            );
    }
}

fn spawn_player(mut commands: Commands, drop_zone: Res<DropZone>, params: Res<PlayerParams>) {
    let spawn = drop_zone.0;

    commands.spawn((
        Camera3d::default(),
        // Physically-based exposure. Without this an outdoor-strength sun
        // blows the whole scene out to pastel.
        Exposure::SUNLIGHT,
        Projection::from(PerspectiveProjection {
            fov: 70.0_f32.to_radians(),
            // Far plane must reach past the fog's end or the island would be
            // visibly clipped before the haze swallows it.
            far: 4000.0,
            ..default()
        }),
        Transform::from_translation(spawn + Vec3::Y * params.stand_eye_height).looking_at(
            spawn + Vec3::new(0.0, params.stand_eye_height, -10.0),
            Vec3::Y,
        ),
        Player {
            yaw: 0.0,
            pitch: 0.0,
            vertical_velocity: 0.0,
            grounded: true,
            eye_height: params.stand_eye_height,
            noclip: false,
        },
        Name::new("Player"),
    ));

    info!(
        "Player spawned at {:.0}, {:.0}, {:.0}",
        spawn.x, spawn.y, spawn.z
    );
}

pub fn grab_cursor(cursor: Single<&mut CursorOptions, With<PrimaryWindow>>) {
    let mut cursor = cursor.into_inner();
    cursor.grab_mode = CursorGrabMode::Locked;
    cursor.visible = false;
}

/// Escape releases the mouse so the window can be left without killing it.
pub fn toggle_cursor(
    keys: Res<ButtonInput<KeyCode>>,
    cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
) {
    if !keys.just_pressed(KeyCode::Escape) {
        return;
    }

    let mut cursor = cursor.into_inner();
    let locked = cursor.grab_mode != CursorGrabMode::None;
    cursor.grab_mode = if locked {
        CursorGrabMode::None
    } else {
        CursorGrabMode::Locked
    };
    cursor.visible = locked;
}

/// Mouse look.
///
/// Normally driven by a locked cursor. With the cursor released — the dev panel
/// is open, or Escape was pressed — holding the right mouse button still aims,
/// so the island can be flown around and inspected while sliders are being
/// dragged.
fn look(
    motion: Res<AccumulatedMouseMotion>,
    buttons: Res<ButtonInput<MouseButton>>,
    params: Res<PlayerParams>,
    focus: Res<UiFocus>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    let locked = cursor.grab_mode != CursorGrabMode::None;
    let dragging = buttons.pressed(MouseButton::Right) && !focus.pointer;
    if !locked && !dragging {
        return;
    }

    let delta = motion.delta;
    if delta == Vec2::ZERO {
        return;
    }

    let (mut player, mut transform) = player.into_inner();
    player.yaw -= delta.x * params.look_sensitivity;
    player.pitch = (player.pitch - delta.y * params.look_sensitivity).clamp(-1.54, 1.54);

    transform.rotation = Quat::from_rotation_y(player.yaw) * Quat::from_rotation_x(player.pitch);
}

fn movement(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    params: Res<PlayerParams>,
    terrain: Res<TerrainParams>,
    field: Res<Heightfield>,
    focus: Res<UiFocus>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    let (mut player, mut transform) = player.into_inner();
    let dt = time.delta_secs();

    // Movement keys keep working with the cursor released, so the island can be
    // walked and flown while the dev panel is open. They only stand down when a
    // widget is actually taking typed input.
    let controlling = !focus.keyboard;
    let held = |key: KeyCode| controlling && keys.pressed(key);
    let tapped = |key: KeyCode| controlling && keys.just_pressed(key);

    let mut wish = Vec2::ZERO;
    if held(KeyCode::KeyW) {
        wish.y += 1.0;
    }
    if held(KeyCode::KeyS) {
        wish.y -= 1.0;
    }
    if held(KeyCode::KeyD) {
        wish.x += 1.0;
    }
    if held(KeyCode::KeyA) {
        wish.x -= 1.0;
    }

    if tapped(KeyCode::F8) {
        player.noclip = !player.noclip;
        player.vertical_velocity = 0.0;
        info!("noclip {}", if player.noclip { "on" } else { "off" });
    }

    // Flight mode: follow the full look direction, climb with Space, descend
    // with Ctrl, and ignore gravity and terrain entirely.
    if player.noclip {
        let fast = if held(KeyCode::ShiftLeft) { 6.0 } else { 2.0 };
        let mut vertical = 0.0;
        if held(KeyCode::Space) {
            vertical += 1.0;
        }
        if held(KeyCode::ControlLeft) {
            vertical -= 1.0;
        }

        let wish = wish.normalize_or_zero();
        let look = transform.rotation * Vec3::NEG_Z;
        let side = transform.rotation * Vec3::X;
        let velocity = look * wish.y + side * wish.x + Vec3::Y * vertical;

        transform.translation += velocity * params.walk_speed * fast * dt;
        return;
    }

    let crouching = held(KeyCode::ControlLeft);
    let sprinting = held(KeyCode::ShiftLeft) && !crouching;
    let speed = if crouching {
        params.crouch_speed
    } else if sprinting {
        params.sprint_speed
    } else {
        params.walk_speed
    };

    // Horizontal movement is yaw-relative only: looking at the sky must not
    // slow you down or lift you off the ground.
    let (sin_yaw, cos_yaw) = player.yaw.sin_cos();
    let forward = Vec3::new(-sin_yaw, 0.0, -cos_yaw);
    let right = Vec3::new(cos_yaw, 0.0, -sin_yaw);

    let wish = wish.normalize_or_zero();
    let horizontal = (forward * wish.y + right * wish.x) * speed;

    if tapped(KeyCode::Space) && player.grounded {
        player.vertical_velocity = params.jump_speed;
        player.grounded = false;
    }
    player.vertical_velocity -= params.gravity * dt;

    let mut position = transform.translation + horizontal * dt;
    position.y += player.vertical_velocity * dt;

    // Stay on the island rather than wandering out over open ocean.
    let limit = WORLD_SIZE * 0.5 - 8.0;
    position.x = position.x.clamp(-limit, limit);
    position.z = position.z.clamp(-limit, limit);

    let target_eye = if crouching {
        params.crouch_eye_height
    } else {
        params.stand_eye_height
    };
    // Smoothed so crouching is not an instant camera teleport.
    player.eye_height += (target_eye - player.eye_height) * (12.0 * dt).min(1.0);

    // Wading is allowed, but you cannot sink below the seabed.
    let ground = field
        .height_at(position.x, position.z)
        .max(-terrain.ocean_depth);
    let floor = ground + player.eye_height;

    if position.y <= floor {
        position.y = floor;
        player.vertical_velocity = 0.0;
        player.grounded = true;
    } else {
        player.grounded = false;
    }

    transform.translation = position;
}

/// Lava kills.
///
/// Contact is tested against [`LavaHazard`] — the traced flow centreline and
/// the crater, not the drawn meshes — and only while standing on the ground, so
/// walking the rim is safe and `F8` flight is immune. Death reuses the
/// drop-zone respawn, which is also what a rebuild uses.
fn burn_in_lava(
    time: Res<Time>,
    params: Res<PlayerParams>,
    lava: Res<LavaParams>,
    hazard: Res<LavaHazard>,
    mut vitals: ResMut<PlayerVitals>,
    mut rebuild: ResMut<WorldRebuild>,
    player: Option<Single<(&Transform, &Player)>>,
) {
    let Some(player) = player else {
        return;
    };
    let (transform, player) = *player;

    let touching = lava.lethal
        && !player.noclip
        && player.grounded
        && hazard.touches(transform.translation.xz());

    if !touching {
        vitals.burning_for = 0.0;
        return;
    }

    let dt = time.delta_secs();
    vitals.burning_for += dt;
    vitals.health -= lava.damage_per_second * dt;

    if vitals.health > 0.0 {
        return;
    }

    warn!(
        "Burned to death in lava after {:.1} s — respawning at the drop zone",
        vitals.burning_for
    );
    vitals.health = params.max_health;
    vitals.burning_for = 0.0;
    rebuild.reposition_player = true;
}

/// Drop the player back at the drop zone after the island is regenerated — the
/// ground they were standing on no longer exists, and they would otherwise find
/// themselves inside a mountain or hanging over open sea.
///
/// Also used by the dev panel's "teleport to drop zone" button, which sets the
/// same flag.
fn reposition_to_drop_zone(
    mut rebuild: ResMut<WorldRebuild>,
    drop_zone: Res<DropZone>,
    player: Option<Single<(&mut Player, &mut Transform)>>,
) {
    if !rebuild.reposition_player {
        return;
    }

    // Leave the flag set until there is a player to move, so a rebuild
    // triggered before the player spawns still takes effect.
    let Some(player) = player else {
        return;
    };
    rebuild.reposition_player = false;

    let (mut player, mut transform) = player.into_inner();
    transform.translation = drop_zone.0 + Vec3::Y * player.eye_height;
    player.vertical_velocity = 0.0;
    player.grounded = true;

    info!(
        "Player moved to drop zone {:.0}, {:.0}, {:.0}",
        drop_zone.0.x, drop_zone.0.y, drop_zone.0.z
    );
}
