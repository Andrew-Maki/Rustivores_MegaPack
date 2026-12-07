//! Tracking a wounded animal: the blood trail.
//!
//! DESIGN.md: "a badly placed shot produces a wounded animal that runs and
//! must be tracked, not an instant kill." Andrew, 2026-12-07, chose how: **a
//! blood trail on the ground**, followed by eye, with nothing on the HUD or
//! the map. So a rifle wound bleeds for a few minutes, and the animal leaves
//! a drop every couple of metres of ground it covers — a splash where it was
//! hit, then a line of drops leading to wherever it ran. The drops shrink
//! away after a few minutes, so a trail goes cold.
//!
//! The numbers are `WeaponParams`' — `bleed_seconds`, `blood_spacing`,
//! `blood_fade_seconds` — beside the shot that starts the bleeding.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use crate::creatures::{Body, Creature};
use crate::util::{hash3, unit};
use crate::weapons::WeaponParams;
use crate::world::WorldEntity;
use crate::world::heightfield::Heightfield;

/// A wounded animal, bleeding.
#[derive(Component, Clone, Copy, Debug)]
pub struct Bleeding {
    /// Seconds of bleeding left. A second hit starts it over.
    pub left: f32,
    /// Where the last drop fell, so the next falls `blood_spacing` on.
    pub last_drop: Vec2,
    /// Whether the splash where it was hit has been laid.
    pub splashed: bool,
}

/// One drop on the ground.
#[derive(Component, Clone, Copy, Debug)]
pub struct BloodDrop {
    pub age: f32,
    /// Its full size, before it fades.
    pub size: Vec2,
}

/// The one mesh and material every drop shares.
#[derive(Resource)]
struct BloodAssets {
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
}

impl FromWorld for BloodAssets {
    fn from_world(world: &mut World) -> Self {
        let mesh = world
            .resource_mut::<Assets<Mesh>>()
            .add(Circle::new(0.5).mesh().resolution(10));
        let material = world
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial {
                // Dark arterial red, a little glossy because it is wet, and a
                // trace of self-light so a drop in shade still reads as red
                // and not as a dark leaf. The trail is the whole mechanic; a
                // trail you cannot see is no trail.
                base_color: Color::srgb(0.55, 0.03, 0.03),
                emissive: LinearRgba::rgb(0.10, 0.0, 0.0),
                perceptual_roughness: 0.25,
                double_sided: true,
                cull_mode: None,
                ..default()
            });
        Self { mesh, material }
    }
}

pub struct TrackingPlugin;

impl Plugin for TrackingPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<BloodAssets>()
            .add_systems(Update, (bleed, fade_blood));
    }
}

/// A drop's place on the ground: lying on the slope, a little above it so it
/// does not flicker into the terrain, turned `yaw` about the ground's normal.
pub fn lay_on_ground(field: &Heightfield, at: Vec2, yaw: f32) -> (Vec3, Quat) {
    let normal = field.normal_at(at.x, at.y);
    let position = Vec3::new(at.x, field.height_at(at.x, at.y) + 0.04, at.y);
    // The circle mesh faces +Z; lay it face-up, spin it, then tilt it onto the
    // slope.
    let rotation = Quat::from_rotation_arc(Vec3::Y, normal)
        * Quat::from_rotation_y(yaw)
        * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    (position, rotation)
}

/// Whether an animal that has come `travelled` metres since its last drop
/// leaves another. Pure, for the test.
pub fn drops_another(travelled: f32, spacing: f32) -> bool {
    travelled >= spacing.max(0.2)
}

/// Living animals that are bleeding.
type Bleeders<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Transform, &'static mut Bleeding),
    (With<Creature>, Without<Body>),
>;

/// Every bleeding animal drips as it moves.
fn bleed(
    mut commands: Commands,
    time: Res<Time>,
    params: Res<WeaponParams>,
    field: Res<Heightfield>,
    assets: Res<BloodAssets>,
    mut bleeding: Bleeders,
    mut laid: Local<u32>,
) {
    let dt = time.delta_secs();
    for (entity, transform, mut wound) in &mut bleeding {
        let here = transform.translation.xz();
        let mut drop = |at: Vec2, scale: f32, laid: &mut u32| {
            *laid = laid.wrapping_add(1);
            let roll = |salt| unit(hash3(*laid, salt, 0xB100));
            let (position, rotation) = lay_on_ground(&field, at, roll(1) * std::f32::consts::TAU);
            let size = Vec2::new(0.22 + roll(2) * 0.18, 0.14 + roll(3) * 0.10) * scale;
            commands.spawn((
                Mesh3d(assets.mesh.clone()),
                MeshMaterial3d(assets.material.clone()),
                Transform {
                    translation: position,
                    rotation,
                    scale: size.extend(1.0),
                },
                BloodDrop { age: 0.0, size },
                NotShadowCaster,
                WorldEntity,
            ));
        };

        if !wound.splashed {
            // Where it was hit: a spatter, so the place a trail starts is
            // findable from where the shot was taken.
            wound.splashed = true;
            for i in 0..6 {
                let angle = i as f32 * 1.05 + unit(hash3(*laid, i, 0x5B1A)) * 0.8;
                let out = 0.3 + unit(hash3(*laid, i, 0x5B1B)) * 0.9;
                drop(here + Vec2::from_angle(angle) * out, 1.6, &mut laid);
            }
            wound.last_drop = here;
        }

        if drops_another(here.distance(wound.last_drop), params.blood_spacing) {
            // A little either side of the line it walked, as an animal drips.
            let side = (here - wound.last_drop).normalize_or_zero().perp();
            let offset = (unit(hash3(*laid, 4, 0xB101)) - 0.5) * 0.8;
            drop(here + side * offset, 1.0, &mut laid);
            wound.last_drop = here;
        }

        wound.left -= dt;
        if wound.left <= 0.0 {
            commands.entity(entity).remove::<Bleeding>();
        }
    }
}

/// Drops age, shrink over the last third of their life, and go.
fn fade_blood(
    mut commands: Commands,
    time: Res<Time>,
    params: Res<WeaponParams>,
    mut drops: Query<(Entity, &mut Transform, &mut BloodDrop)>,
) {
    let dt = time.delta_secs();
    let life = params.blood_fade_seconds.max(1.0);
    for (entity, mut transform, mut drop) in &mut drops {
        drop.age += dt;
        if drop.age >= life {
            commands.entity(entity).despawn();
            continue;
        }
        let left = ((life - drop.age) / (life / 3.0)).clamp(0.0, 1.0);
        transform.scale = (drop.size * left).extend(1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drop every `spacing` metres of ground covered, not every frame: a
    /// running animal leaves a line to follow, not a smear, and one standing
    /// still leaves nothing new.
    #[test]
    fn a_trail_is_drops_spaced_along_the_ground_covered() {
        let spacing = WeaponParams::default().blood_spacing;
        let mut last = Vec2::ZERO;
        let mut drops = 0;
        // Twenty metres at a run, sampled at 60 fps.
        for frame in 0..200 {
            let here = Vec2::new(frame as f32 * 0.1, 0.0);
            if drops_another(here.distance(last), spacing) {
                drops += 1;
                last = here;
            }
        }
        let expected = (19.9 / spacing).floor() as i32;
        assert_eq!(
            drops, expected,
            "{drops} drops over 20 m at {spacing} m spacing"
        );

        // Standing still for a minute.
        assert!(
            !drops_another(0.0, spacing),
            "an animal standing still drips nothing new"
        );
    }

    /// A drop lies on the ground, face-up along the slope — not standing on
    /// edge, which is what the circle mesh does unrotated.
    #[test]
    fn a_drop_lies_flat_on_the_ground() {
        let field = Heightfield::generate(&crate::world::heightfield::TerrainParams::default());
        let at = Vec2::new(120.0, -80.0);
        let (position, rotation) = lay_on_ground(&field, at, 1.0);
        let facing = rotation * Vec3::Z;
        let normal = field.normal_at(at.x, at.y);
        assert!(
            facing.dot(normal) > 0.99,
            "a drop faces {facing}, the ground {normal}"
        );
        assert!((position.y - field.height_at(at.x, at.y)).abs() < 0.1);
    }
}
