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

use crate::world::heightfield::{Heightfield, TerrainParams, WORLD_SIZE};
use crate::world::terrain::DropZone;

/// Movement and look feel, exposed for the dev panel.
#[derive(Resource, Clone, Debug)]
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
        }
    }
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
        app.init_resource::<PlayerParams>()
            // PostStartup so the heightfield exists and we can pick a spawn
            // point that is actually on dry land.
            .add_systems(PostStartup, (spawn_player, grab_cursor))
            .add_systems(Update, (toggle_cursor, look, movement).chain());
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
        Transform::from_translation(spawn + Vec3::Y * params.stand_eye_height)
            .looking_at(spawn + Vec3::new(0.0, params.stand_eye_height, -10.0), Vec3::Y),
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

    info!("Player spawned at {:.0}, {:.0}, {:.0}", spawn.x, spawn.y, spawn.z);
}

fn grab_cursor(cursor: Single<&mut CursorOptions, With<PrimaryWindow>>) {
    let mut cursor = cursor.into_inner();
    cursor.grab_mode = CursorGrabMode::Locked;
    cursor.visible = false;
}

/// Escape releases the mouse so the window can be left without killing it.
fn toggle_cursor(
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

fn look(
    motion: Res<AccumulatedMouseMotion>,
    params: Res<PlayerParams>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    // Ignore look input while the cursor is released.
    if cursor.grab_mode == CursorGrabMode::None {
        return;
    }

    let delta = motion.delta;
    if delta == Vec2::ZERO {
        return;
    }

    let (mut player, mut transform) = player.into_inner();
    player.yaw -= delta.x * params.look_sensitivity;
    player.pitch = (player.pitch - delta.y * params.look_sensitivity).clamp(-1.54, 1.54);

    transform.rotation =
        Quat::from_rotation_y(player.yaw) * Quat::from_rotation_x(player.pitch);
}

fn movement(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    params: Res<PlayerParams>,
    terrain: Res<TerrainParams>,
    field: Res<Heightfield>,
    player: Single<(&mut Player, &mut Transform)>,
) {
    let (mut player, mut transform) = player.into_inner();
    let dt = time.delta_secs();

    let mut wish = Vec2::ZERO;
    if keys.pressed(KeyCode::KeyW) {
        wish.y += 1.0;
    }
    if keys.pressed(KeyCode::KeyS) {
        wish.y -= 1.0;
    }
    if keys.pressed(KeyCode::KeyD) {
        wish.x += 1.0;
    }
    if keys.pressed(KeyCode::KeyA) {
        wish.x -= 1.0;
    }

    if keys.just_pressed(KeyCode::F8) {
        player.noclip = !player.noclip;
        player.vertical_velocity = 0.0;
        info!("noclip {}", if player.noclip { "on" } else { "off" });
    }

    // Flight mode: follow the full look direction, climb with Space, descend
    // with Ctrl, and ignore gravity and terrain entirely.
    if player.noclip {
        let fast = if keys.pressed(KeyCode::ShiftLeft) { 6.0 } else { 2.0 };
        let mut vertical = 0.0;
        if keys.pressed(KeyCode::Space) {
            vertical += 1.0;
        }
        if keys.pressed(KeyCode::ControlLeft) {
            vertical -= 1.0;
        }

        let wish = wish.normalize_or_zero();
        let look = transform.rotation * Vec3::NEG_Z;
        let side = transform.rotation * Vec3::X;
        let velocity = look * wish.y + side * wish.x + Vec3::Y * vertical;

        transform.translation += velocity * params.walk_speed * fast * dt;
        return;
    }

    let crouching = keys.pressed(KeyCode::ControlLeft);
    let sprinting = keys.pressed(KeyCode::ShiftLeft) && !crouching;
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

    if keys.just_pressed(KeyCode::Space) && player.grounded {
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
    let ground = field.height_at(position.x, position.z).max(-terrain.ocean_depth);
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
