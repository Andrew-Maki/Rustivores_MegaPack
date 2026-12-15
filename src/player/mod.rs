//! First-person player.
//!
//! Ground collision samples the heightfield directly instead of going through a
//! physics engine. For walking on terrain that is exact, allocation-free and
//! cannot jitter, which matters a lot for a game about holding a steady aim.
//! The compounds' built geometry turned out not to need one either: it is a
//! few dozen boxes and a ramp, and [`crate::world::compound::Compounds`]
//! answers "what is underfoot" and "push me out of the wall" directly.

use bevy::camera::Exposure;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use serde::{Deserialize, Serialize};

use crate::world::WorldRebuild;
use crate::world::heightfield::{Heightfield, SEA_LEVEL, TerrainParams, WORLD_SIZE};
use crate::world::terrain::DropZone;
use crate::world::volcano::{LavaHazard, LavaParams};

pub mod climb;
pub use climb::{Climb, ClimbParams};

/// Movement and look feel, exposed for the dev panel.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerParams {
    pub walk_speed: f32,
    /// The hurry: between a walk and a run, and the gait where footsteps start
    /// genuinely carrying. **Tap `Shift` to toggle it, hold `Shift` to run** —
    /// Andrew's binding, 2026-12-03. A toggle rather than a hold because it is
    /// a pace you travel at for minutes, where a sprint is something you do
    /// for seconds.
    pub fast_walk_speed: f32,
    pub sprint_speed: f32,
    pub crouch_speed: f32,
    /// How long `Shift` may be held and still count as a tap, in seconds.
    ///
    /// Short enough that deciding to run never accidentally toggles the hurry,
    /// long enough that a deliberate tap is not a timing exercise.
    pub hurry_tap_seconds: f32,
    pub jump_speed: f32,
    pub gravity: f32,
    pub stand_eye_height: f32,
    pub crouch_eye_height: f32,
    /// Radians of rotation per pixel of mouse movement.
    pub look_sensitivity: f32,
    pub max_health: f32,
    /// Swimming pace, in water over the hunter's head. Slow on purpose: the
    /// sea is an escape, not a road.
    pub swim_speed: f32,
}

impl Default for PlayerParams {
    fn default() -> Self {
        Self {
            walk_speed: 4.2,
            // Halfway between the walk and the sprint, which is where the
            // noise curve's third tier sits: ~21 m through forest against the
            // walk's ~6 and the sprint's 50.
            fast_walk_speed: 6.1,
            sprint_speed: 8.0,
            crouch_speed: 1.6,
            hurry_tap_seconds: 0.25,
            jump_speed: 5.4,
            gravity: 19.0,
            stand_eye_height: 1.75,
            crouch_eye_height: 1.05,
            look_sensitivity: 0.0022,
            max_health: 100.0,
            swim_speed: 1.6,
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
    /// Seconds since the last bite landed, for the HUD. `f32::MAX` until
    /// something has bitten.
    ///
    /// **Health does not regenerate**, by Andrew's rule of 2026-12-03 — the
    /// same logic as the island not refilling. So this is not a heal timer; it
    /// is how the HUD knows to say something just happened.
    pub last_bite_for: f32,
    /// What killed the hunter, for the hunt-over screen. Set by whatever took
    /// the last of their health: a bite, lava, the sea.
    pub killed_by: Option<String>,
}

impl Default for PlayerVitals {
    fn default() -> Self {
        Self {
            health: 100.0,
            burning_for: 0.0,
            last_bite_for: f32::MAX,
            killed_by: None,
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

/// Which pace the player is moving at, and therefore how far their footsteps
/// carry.
///
/// Four tiers, from Andrew's rule of 2026-12-03: "crouch/crawl silent. walk,
/// mostly quiet. fast walk footsteps and rustling, run/sprint oh they can hear
/// you if the sound reaches them." Named rather than inferred from the speed
/// because the HUD has to tell the player which one they are in — `Hurrying`
/// is a mode they toggled and may have forgotten, and an invisible mode is a
/// bug report waiting to happen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gait {
    Crouching,
    Walking,
    Hurrying,
    Running,
}

impl Gait {
    pub fn name(self) -> &'static str {
        match self {
            Gait::Crouching => "crouch",
            Gait::Walking => "walk",
            Gait::Hurrying => "hurry",
            Gait::Running => "run",
        }
    }

    /// Resolve the pace from what is held down and what has been toggled.
    ///
    /// Pulled out of the controller so the tap-versus-hold rule can be tested
    /// without synthesising keyboard input, which is the one part of this
    /// likely to be subtly wrong — a threshold off by a frame turns every
    /// attempt to run into a toggled hurry, and the only symptom is the player
    /// being mysteriously loud.
    pub fn resolve(
        crouching: bool,
        shift_held: bool,
        shift_held_for: f32,
        hurrying: bool,
        tap_seconds: f32,
    ) -> Self {
        // Crouching wins outright: it is the silent gait, and a player who has
        // crouched has asked to be quiet whatever else they are holding.
        if crouching {
            Gait::Crouching
        } else if shift_held && shift_held_for >= tap_seconds {
            Gait::Running
        } else if hurrying {
            Gait::Hurrying
        } else {
            Gait::Walking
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
    /// The hurry toggle, set by tapping `Shift`.
    pub hurrying: bool,
    /// How long `Shift` has been held this press, for telling a tap from a
    /// hold.
    pub shift_held_for: f32,
    /// The pace resolved this frame, for the HUD to read back.
    pub gait: Gait,
    /// Development flight mode: no gravity, no ground collision. Toggled with
    /// `F8`. Invaluable for inspecting terrain generation from above.
    pub noclip: bool,
    /// In water over their head: swimming at the surface, slowly, and unable
    /// to shoot. Andrew, 2026-12-04.
    pub swimming: bool,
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
            .init_resource::<ClimbParams>()
            .init_resource::<Climb>()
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
                    climb::climb_trees,
                    climb::sway_the_tree,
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
            hurrying: false,
            shift_held_for: 0.0,
            gait: Gait::Walking,
            noclip: false,
            swimming: false,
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
    sighting: Res<crate::sights::Sighting>,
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

    // Slower through the sights, so a 4× scope can be held on an animal
    // (`crate::sights::look_scale`).
    let sensitivity = params.look_sensitivity * sighting.look_scale;
    let (mut player, mut transform) = player.into_inner();
    player.yaw -= delta.x * sensitivity;
    player.pitch = (player.pitch - delta.y * sensitivity).clamp(-1.54, 1.54);

    transform.rotation = Quat::from_rotation_y(player.yaw) * Quat::from_rotation_x(player.pitch);
}

#[expect(
    clippy::too_many_arguments,
    reason = "the controller reads the keys, the clock, its numbers, the \
              ground and what is built on it, the UI's claim on the keyboard \
              and whether a climb has the player, and moves them"
)]
fn movement(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    params: Res<PlayerParams>,
    terrain: Res<TerrainParams>,
    field: Res<Heightfield>,
    focus: Res<UiFocus>,
    climbs: (Res<Climb>, Res<crate::world::compound::LadderClimb>),
    compounds: Res<crate::world::compound::Compounds>,
    sights: (
        Res<crate::sights::SightParams>,
        Res<crate::sights::Sighting>,
        Option<Res<crate::gear::Binoculars>>,
    ),
    player: Single<(&mut Player, &mut Transform)>,
) {
    let (mut player, mut transform) = player.into_inner();
    let dt = time.delta_secs();
    let (climb, ladder) = climbs;
    let (sight_params, sighting, binoculars) = sights;
    // Glassing is the sighted walk too.
    let slowed = sighting.up || binoculars.is_some_and(|it| it.up);

    // Up a tree, or lying stunned at the foot of one, or on a ladder: the
    // climb owns the player's position. Noclip still works, as an escape
    // hatch for testing.
    if (climb.holds_the_player() || ladder.holds_the_player()) && !player.noclip {
        return;
    }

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

    // `Shift` is two inputs on one key: **tap to toggle the hurry, hold to
    // run.** A tap is the whole press being shorter than `hurry_tap_seconds`,
    // which is decided on release — so the key does nothing surprising while
    // it is down, and the decision to run never accidentally leaves the hurry
    // toggled behind it.
    //
    // A toggle for the hurry and a hold for the run because of how long each
    // is used: a hurry is a travelling pace held for minutes, a sprint is
    // seconds. Holding a key for the former is an ache; toggling the latter
    // would get the player killed by a mode they forgot they were in.
    if controlling && keys.just_pressed(KeyCode::ShiftLeft) {
        player.shift_held_for = 0.0;
    }
    if held(KeyCode::ShiftLeft) {
        player.shift_held_for += dt;
    }
    if controlling
        && keys.just_released(KeyCode::ShiftLeft)
        && player.shift_held_for < params.hurry_tap_seconds
    {
        player.hurrying = !player.hurrying;
    }

    let crouching = held(KeyCode::ControlLeft);
    player.gait = Gait::resolve(
        crouching,
        held(KeyCode::ShiftLeft),
        player.shift_held_for,
        player.hurrying,
        params.hurry_tap_seconds,
    );

    let speed = match player.gait {
        Gait::Crouching => params.crouch_speed,
        Gait::Walking => params.walk_speed,
        Gait::Hurrying => params.fast_walk_speed,
        Gait::Running => params.sprint_speed,
    };
    // With the sights up, a slow walk at most. Holding Shift to run drops
    // the sights (`crate::sights`) and runs, so the run is not capped.
    let speed = if player.gait == Gait::Running {
        speed
    } else {
        crate::sights::speed_cap(&sight_params, speed, slowed)
    };
    // Over their head: swimming. Depth is read where they are, from the one
    // heightfield, so the shoreline where wading turns into swimming is the
    // same line everything else agrees on.
    let here = transform.translation;
    player.swimming = SEA_LEVEL - field.height_at(here.x, here.z) > params.stand_eye_height;
    let speed = if player.swimming {
        params.swim_speed
    } else {
        speed
    };

    // Horizontal movement is yaw-relative only: looking at the sky must not
    // slow you down or lift you off the ground.
    let (sin_yaw, cos_yaw) = player.yaw.sin_cos();
    let forward = Vec3::new(-sin_yaw, 0.0, -cos_yaw);
    let right = Vec3::new(cos_yaw, 0.0, -sin_yaw);

    let wish = wish.normalize_or_zero();
    let horizontal = (forward * wish.y + right * wish.x) * speed;

    if tapped(KeyCode::Space) && player.grounded && !player.swimming {
        player.vertical_velocity = params.jump_speed;
        player.grounded = false;
    }
    player.vertical_velocity -= params.gravity * dt;

    // Where the feet were, before this frame's move: what is built is
    // stepped onto, or walked into, from there.
    let feet = transform.translation.y - player.eye_height;
    let mut position = transform.translation + horizontal * dt;
    position.y += player.vertical_velocity * dt;

    // Stay on the island rather than wandering out over open ocean.
    let limit = WORLD_SIZE * 0.5 - 8.0;
    position.x = position.x.clamp(-limit, limit);
    position.z = position.z.clamp(-limit, limit);

    // The compounds' walls stop the hunter; their roofs, catwalk and stair
    // hold them up. One authority for both (`world::compound`), so what the
    // hunter bumps into is what an animal bumps into and a round stops at.
    let body = crate::world::compound::Body::hunter(&params);
    let pushed = compounds.push_out(position.xz(), feet, &body, 0.0);
    position.x = pushed.x;
    position.z = pushed.y;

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
    let built = compounds.floor_under(position.xz(), feet, &body, 0.0);
    let ground = built.map_or(ground, |built| built.max(ground));
    let floor = ground + player.eye_height;
    // Walking down a stair or off a deck's step, keep the feet on it rather
    // than hopping down each tread on gravity.
    if built.is_some()
        && player.grounded
        && player.vertical_velocity <= 0.0
        && position.y > floor
        && position.y - floor < body.step
    {
        position.y = floor;
    }

    if player.swimming {
        // Head just above the surface, bobbing nowhere.
        position.y = SEA_LEVEL + 0.3;
        player.vertical_velocity = 0.0;
        player.grounded = false;
    } else if position.y <= floor {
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
/// walking the rim is safe and `F8` flight is immune. Death ends the hunt,
/// like any other; the session puts up the summary.
fn burn_in_lava(
    time: Res<Time>,
    lava: Res<LavaParams>,
    hazard: Res<LavaHazard>,
    mut vitals: ResMut<PlayerVitals>,
    player: Option<Single<(&Transform, &Player)>>,
) {
    let Some(player) = player else {
        return;
    };
    let (transform, player) = *player;

    let touching = lava.lethal
        && !player.noclip
        && player.grounded
        && vitals.health > 0.0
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

    warn!("Burned to death in lava after {:.1} s", vitals.burning_for);
    vitals.killed_by = Some("burned to death in lava".into());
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

#[cfg(test)]
mod tests {
    use super::*;

    /// `Shift` carries two meanings and the threshold between them decides
    /// which. Off by a frame and every attempt to run silently toggles the
    /// hurry instead, whose only symptom is the player being mysteriously
    /// loud — there is nothing on screen that says "you meant to run".
    #[test]
    fn shift_taps_to_hurry_and_holds_to_run() {
        let tap = PlayerParams::default().hurry_tap_seconds;
        let resolve = |crouching, held, for_seconds, hurrying| {
            Gait::resolve(crouching, held, for_seconds, hurrying, tap)
        };

        // Nothing held, nothing toggled.
        assert_eq!(resolve(false, false, 0.0, false), Gait::Walking);

        // Shift down but not yet long enough to be a hold: still walking, so
        // the key does nothing surprising while it is down.
        assert_eq!(resolve(false, true, tap * 0.5, false), Gait::Walking);
        // Past the threshold it is a run.
        assert_eq!(resolve(false, true, tap, false), Gait::Running);
        assert_eq!(resolve(false, true, tap * 4.0, false), Gait::Running);

        // Hurry toggled on, Shift released: the travelling pace.
        assert_eq!(resolve(false, false, 0.0, true), Gait::Hurrying);
        // And holding Shift from a hurry still runs, returning to the hurry
        // on release rather than to a walk.
        assert_eq!(resolve(false, true, tap, true), Gait::Running);
        assert_eq!(resolve(false, false, 0.0, true), Gait::Hurrying);
    }

    /// Crouching is the silent gait, so it has to beat everything else. A
    /// player holding Shift out of habit while crouching to stalk must not be
    /// sprinting, and a player with the hurry toggled on must not be audible
    /// the moment they crouch to close the last twenty metres.
    #[test]
    fn crouching_beats_every_other_gait() {
        let tap = PlayerParams::default().hurry_tap_seconds;

        for (held, for_seconds, hurrying) in [
            (false, 0.0, false),
            (true, tap * 4.0, false),
            (false, 0.0, true),
            (true, tap * 4.0, true),
        ] {
            assert_eq!(
                Gait::resolve(true, held, for_seconds, hurrying, tap),
                Gait::Crouching,
                "crouching with shift {held} for {for_seconds}s and hurry {hurrying}",
            );
        }
    }

    /// Andrew, 2026-12-14: "when walking you continue walking in the same
    /// direction and can not use the mouse to change the direction". This
    /// drives the real `look` and `movement` systems through Bevy's own input
    /// plugin — `W` held, mouse motion arriving as raw messages, every frame —
    /// and checks the view turns *and* the walk follows it. If it passes, the
    /// game is not what swallows the mouse: Windows' touchpad
    /// "accidental activation prevention" suppresses touchpad input while a
    /// key is held, and a held `W` is a key held for as long as you walk.
    #[test]
    fn the_mouse_turns_the_hunter_while_they_walk() {
        use bevy::input::InputPlugin;
        use bevy::input::mouse::MouseMotion;

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, InputPlugin))
            .init_resource::<PlayerParams>()
            .init_resource::<TerrainParams>()
            .init_resource::<Heightfield>()
            .init_resource::<UiFocus>()
            .init_resource::<Climb>()
            .init_resource::<crate::world::compound::LadderClimb>()
            .init_resource::<crate::world::compound::Compounds>()
            .init_resource::<crate::sights::SightParams>()
            .init_resource::<crate::sights::Sighting>()
            .add_systems(Update, (look, movement).chain());
        app.world_mut().spawn((
            CursorOptions {
                grab_mode: CursorGrabMode::Locked,
                ..default()
            },
            PrimaryWindow,
        ));
        let hunter = app
            .world_mut()
            .spawn((
                Transform::from_xyz(0.0, 1.75, 0.0),
                Player {
                    yaw: 0.0,
                    pitch: 0.0,
                    vertical_velocity: 0.0,
                    grounded: true,
                    eye_height: 1.75,
                    hurrying: false,
                    shift_held_for: 0.0,
                    gait: Gait::Walking,
                    noclip: false,
                    swimming: false,
                },
            ))
            .id();

        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyW);

        let mut headings = Vec::new();
        for _ in 0..60 {
            app.world_mut().write_message(MouseMotion {
                delta: Vec2::new(-12.0, 0.0),
            });
            let before = app.world().get::<Transform>(hunter).unwrap().translation;
            std::thread::sleep(std::time::Duration::from_millis(2));
            app.update();
            let after = app.world().get::<Transform>(hunter).unwrap().translation;
            let step = (after - before).xz();
            if step.length() > 1e-5 {
                headings.push(step.normalize());
            }
        }

        let player = app.world().get::<Player>(hunter).unwrap();
        let expected = 60.0 * 12.0 * PlayerParams::default().look_sensitivity;
        assert!(
            (player.yaw - expected).abs() < 1e-3,
            "60 frames of mouse while walking turned {:.3} rad, wanted {expected:.3}",
            player.yaw,
        );
        let (first, last) = (headings[0], *headings.last().unwrap());
        assert!(
            first.angle_to(last).abs() > 1.0,
            "the walk did not follow the view: {first} then {last}",
        );
    }

    /// With the sights up the real controller walks no faster than the
    /// sighted walk, even hurrying, and the mouse turns the view by the
    /// sights' look scale; holding Shift to run is not capped (it drops the
    /// sights instead, in `crate::sights`).
    #[test]
    fn sighted_the_hunter_walks_slowly_and_turns_finely() {
        use bevy::input::InputPlugin;
        use bevy::input::mouse::MouseMotion;

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, InputPlugin))
            .init_resource::<PlayerParams>()
            .init_resource::<TerrainParams>()
            .init_resource::<Heightfield>()
            .init_resource::<UiFocus>()
            .init_resource::<Climb>()
            .init_resource::<crate::world::compound::LadderClimb>()
            .init_resource::<crate::world::compound::Compounds>()
            .init_resource::<crate::sights::SightParams>()
            .insert_resource(crate::sights::Sighting {
                up: true,
                raised: 1.0,
                look_scale: 0.25,
                ..default()
            })
            .add_systems(Update, (look, movement).chain());
        app.world_mut().spawn((
            CursorOptions {
                grab_mode: CursorGrabMode::Locked,
                ..default()
            },
            PrimaryWindow,
        ));
        let hunter = app
            .world_mut()
            .spawn((
                Transform::from_xyz(0.0, 1.75, 0.0),
                Player {
                    yaw: 0.0,
                    pitch: 0.0,
                    vertical_velocity: 0.0,
                    grounded: true,
                    eye_height: 1.75,
                    hurrying: true,
                    shift_held_for: 0.0,
                    gait: Gait::Walking,
                    noclip: false,
                    swimming: false,
                },
            ))
            .id();
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyW);
        let mut fastest = 0.0f32;
        for _ in 0..30 {
            app.world_mut().write_message(MouseMotion {
                delta: Vec2::new(-10.0, 0.0),
            });
            let before = app.world().get::<Transform>(hunter).unwrap().translation;
            std::thread::sleep(std::time::Duration::from_millis(5));
            app.update();
            let dt = app.world().resource::<Time>().delta_secs().max(1e-4);
            let after = app.world().get::<Transform>(hunter).unwrap().translation;
            fastest = fastest.max((after - before).xz().length() / dt);
        }
        let cap = crate::sights::SightParams::default().walk_speed;
        assert!(fastest > 0.1, "it walked: {fastest}");
        assert!(fastest <= cap * 1.05, "{fastest} m/s with the sights up");
        let player = app.world().get::<Player>(hunter).unwrap();
        assert_eq!(player.gait, Gait::Hurrying, "the hurry is allowed, capped");
        let expected = 30.0 * 10.0 * PlayerParams::default().look_sensitivity * 0.25;
        assert!(
            (player.yaw - expected).abs() < 1e-4,
            "turned {} rad, wanted {expected}",
            player.yaw
        );
    }

    /// The four gaits have to be four speeds in the right order, or the noise
    /// tiers they feed are four names for the same thing.
    #[test]
    fn the_four_gaits_are_four_increasing_speeds() {
        let params = PlayerParams::default();
        let speeds = [
            params.crouch_speed,
            params.walk_speed,
            params.fast_walk_speed,
            params.sprint_speed,
        ];

        for pair in speeds.windows(2) {
            assert!(
                pair[1] > pair[0],
                "gait speeds must increase, found {} then {}",
                pair[0],
                pair[1],
            );
        }
    }
}
