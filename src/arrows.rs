//! Arrows, drawn: the bow's rounds in the air, standing in the ground where
//! they missed, and left in the animals they hit.
//!
//! Andrew, 2026-12-14: "arrows fly visibly and drop". The flight is the same
//! ballistics every round has (`weapons::fly_rounds`); this only draws it.
//! Each bow round in [`InFlight`] gets a mesh, found again by the round's id,
//! laid along its velocity every frame — so the arc a 50 m shot needs is
//! there to be watched. When the flight ends ([`ArrowLanded`]) the arrow:
//!
//! * **into the ground** stands in it, tip buried, for
//!   [`WeaponParams::arrow_stays_seconds`] (two minutes), then sinks out of
//!   sight over [`WeaponParams::arrow_fade_seconds`]. It is tipped to at least
//!   15° below level, so a flat shot stands up out of the grass rather than
//!   lying in it. At most [`WeaponParams::arrows_in_the_ground`] stand at once.
//! * **into the water** is gone, with the small splash `impact` throws.
//! * **into an animal** stays in it — a child of the animal, so it moves and
//!   falls with it and goes when the body does — up to
//!   [`WeaponParams::arrows_in_an_animal`], the oldest pulled first.
//! * **past its range** is spent: harmless, it bleeds its speed
//!   ([`WeaponParams::spent_arrow_drag`]), noses over and falls, and stands
//!   where it comes down. "Range 50 m" is where an arrow stops being able to
//!   hurt anything, not where it stops in the air.
//!
//! Primitives, like everything else on the island: a wooden shaft, a steel
//! head and three blaze-orange vanes, which are what make an arrow readable
//! in grass at twenty metres.
//!
//! **The crossbow's bolts** (trophy-unlocked, 2026-12-14) are drawn the same
//! way and live the same life — in flight, in the ground, in an animal,
//! spent past the crossbow's 80 m — only shorter and stouter: a bright alloy shaft
//! of [`BOLT_LENGTH`] with the same orange vanes.

use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, TAU};

use bevy::prelude::*;

use crate::creatures::Species;
use crate::weapons::{ArrowLanded, InFlight, Landing, Weapon, WeaponParams};
use crate::world::WorldEntity;
use crate::world::heightfield::{Heightfield, SEA_LEVEL};

/// Tip to nock, metres: a hunting arrow.
pub const ARROW_LENGTH: f32 = 0.8;
/// And a crossbow bolt: half an arrow, as they are.
pub const BOLT_LENGTH: f32 = 0.42;
/// How far a tip goes into the ground.
const BURIED: f32 = 0.22;
/// The shallowest an arrow stands in the ground, radians below level.
const LEAST_DIP: f32 = 0.26;
/// How far an arrow has to be out before it is drawn: nearer than this it is
/// a stick across the lens.
const DRAWN_FROM: f32 = 1.5;
/// A spent arrow that has found nothing to land in this long is gone.
const SPENT_FOR_AT_MOST: f32 = 12.0;

/// An arrow in the air, drawn for the round with this id.
#[derive(Component)]
pub struct Flying {
    pub id: u32,
}

/// An arrow past its range, falling harmlessly.
#[derive(Component)]
pub struct Spent {
    velocity: Vec3,
    age: f32,
}

/// An arrow that has come to rest — in the ground, or (as a child of it) in
/// an animal.
#[derive(Component, Default)]
pub struct Stuck {
    pub age: f32,
}

/// The shared meshes and materials every arrow and bolt is drawn with.
#[derive(Resource)]
pub struct ArrowLook {
    shaft: Handle<Mesh>,
    head: Handle<Mesh>,
    vane: Handle<Mesh>,
    bolt_shaft: Handle<Mesh>,
    bolt_vane: Handle<Mesh>,
    wood: Handle<StandardMaterial>,
    steel: Handle<StandardMaterial>,
    fletch: Handle<StandardMaterial>,
    /// A bolt's shaft: bright alloy, so it reads against shaded grass.
    alloy: Handle<StandardMaterial>,
}

impl FromWorld for ArrowLook {
    fn from_world(world: &mut World) -> Self {
        let mut meshes = world.resource_mut::<Assets<Mesh>>();
        let shaft = meshes.add(
            Cylinder::new(0.0045, ARROW_LENGTH - 0.05)
                .mesh()
                .resolution(6),
        );
        let head = meshes.add(Cone::new(0.011, 0.06).mesh().resolution(8));
        let vane = meshes.add(Cuboid::new(0.0018, 0.022, 0.11));
        let bolt_shaft = meshes.add(
            Cylinder::new(0.0065, BOLT_LENGTH - 0.05)
                .mesh()
                .resolution(6),
        );
        let bolt_vane = meshes.add(Cuboid::new(0.0018, 0.02, 0.07));
        let mut materials = world.resource_mut::<Assets<StandardMaterial>>();
        let mut add = |colour: Color, metallic: f32, roughness: f32| {
            materials.add(StandardMaterial {
                base_color: colour,
                metallic,
                perceptual_roughness: roughness,
                ..default()
            })
        };
        let wood = add(Color::srgb(0.72, 0.58, 0.38), 0.0, 0.6);
        let steel = add(Color::srgb(0.55, 0.56, 0.58), 0.9, 0.35);
        let alloy = add(Color::srgb(0.70, 0.71, 0.74), 0.5, 0.35);
        let fletch = materials.add(StandardMaterial {
            base_color: Color::srgb(1.0, 0.36, 0.02),
            // Fluorescent, as hunting vanes are, so they are found again:
            // unlit, the orange reads in shade, against rock and grass, at
            // twenty metres — which is the arrow's whole mark on the ground.
            unlit: true,
            ..default()
        });
        Self {
            shaft,
            head,
            vane,
            bolt_shaft,
            bolt_vane,
            wood,
            steel,
            fletch,
            alloy,
        }
    }
}

pub struct ArrowsPlugin;

impl Plugin for ArrowsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ArrowLook>().add_systems(
            Update,
            (draw_arrows, age_arrows)
                .chain()
                .after(crate::weapons::Shooting),
        );
    }
}

/// An arrow with its tip at `tip`, pointing along `dir`. The arrow's own
/// frame has the tip at the origin and the shaft running back along +Z, so
/// −Z — Bevy's forward — is the way it is going.
pub fn pose_along(tip: Vec3, dir: Vec3) -> Transform {
    let dir = dir.normalize_or(Vec3::NEG_Z);
    let up = if dir.y.abs() > 0.98 { Vec3::Z } else { Vec3::Y };
    Transform::from_translation(tip).looking_to(dir, up)
}

/// Where a path along `dir` that has reached `at` (at or under the ground)
/// first met the ground. `terrain_stops` works in half-metre steps; this
/// closes in on the surface itself.
fn surface_along(field: &Heightfield, at: Vec3, dir: Vec3) -> Vec3 {
    let below = |p: Vec3| p.y < field.height_at(p.x, p.z);
    if !below(at) {
        return Vec3::new(at.x, field.height_at(at.x, at.z), at.z);
    }
    let mut over = at - dir * 1.0;
    if below(over) {
        return Vec3::new(at.x, field.height_at(at.x, at.z), at.z);
    }
    let mut under = at;
    for _ in 0..14 {
        let middle = (over + under) * 0.5;
        if below(middle) {
            under = middle;
        } else {
            over = middle;
        }
    }
    (over + under) * 0.5
}

/// An arrow come down along `dir` and reaching `at`, standing in the ground:
/// tip buried where it went in, never flatter than [`LEAST_DIP`], and
/// steeper still on a slope that rises behind it, so the nock always stands
/// clear of the ground — an arrow lying in the grass is an arrow not seen.
pub fn standing_in_ground(field: &Heightfield, at: Vec3, dir: Vec3) -> Transform {
    let dir = dir.normalize_or(Vec3::NEG_Y);
    let surface = surface_along(field, at, dir);
    let flat = dir.with_y(0.0).normalize_or(Vec3::X);
    let mut dip = (-dir.y).clamp(-1.0, 1.0).asin().max(LEAST_DIP);
    let lie = loop {
        let lie = flat * dip.cos() - Vec3::Y * dip.sin();
        let nock = surface + lie * BURIED - lie * ARROW_LENGTH;
        if nock.y > field.height_at(nock.x, nock.z) + 0.2 || dip >= 1.3 {
            break lie;
        }
        dip += 0.08;
    };
    pose_along(surface + lie * BURIED, lie)
}

/// One arrow's meshes under a fresh root — or a bolt's.
fn spawn_arrow(
    commands: &mut Commands,
    look: &ArrowLook,
    pose: Transform,
    visibility: Visibility,
    bolt: bool,
) -> Entity {
    let (length, shaft, vane, body, vane_height, vane_out) = if bolt {
        (
            BOLT_LENGTH,
            &look.bolt_shaft,
            &look.bolt_vane,
            &look.alloy,
            0.02,
            0.016,
        )
    } else {
        (
            ARROW_LENGTH,
            &look.shaft,
            &look.vane,
            &look.wood,
            0.022,
            0.0155,
        )
    };
    commands
        .spawn((
            pose,
            visibility,
            Name::new(if bolt { "Bolt" } else { "Arrow" }),
        ))
        .with_children(|arrow| {
            // A cone stands tip-up on Y; tip it forward onto −Z.
            arrow.spawn((
                Mesh3d(look.head.clone()),
                MeshMaterial3d(look.steel.clone()),
                Transform::from_xyz(0.0, 0.0, 0.03)
                    .with_rotation(Quat::from_rotation_x(-FRAC_PI_2)),
            ));
            arrow.spawn((
                Mesh3d(shaft.clone()),
                MeshMaterial3d(body.clone()),
                Transform::from_xyz(0.0, 0.0, 0.05 + (length - 0.05) * 0.5)
                    .with_rotation(Quat::from_rotation_x(FRAC_PI_2)),
            ));
            for vane_index in 0..3 {
                let turn = Quat::from_rotation_z(vane_index as f32 * TAU / 3.0);
                let back = length - vane_height * 3.5;
                arrow.spawn((
                    Mesh3d(vane.clone()),
                    MeshMaterial3d(look.fletch.clone()),
                    Transform::from_translation(turn * Vec3::new(0.0, vane_out, back))
                        .with_rotation(turn),
                ));
            }
        })
        .id()
}

/// Arrows that landed this frame come to rest, and every arrow still in the
/// air is drawn where its round is.
#[expect(
    clippy::too_many_arguments,
    reason = "drawing an arrow reads its round, where it landed, the ground it \
              stands in and the animal it is in"
)]
fn draw_arrows(
    mut commands: Commands,
    field: Res<Heightfield>,
    params: Res<WeaponParams>,
    look: Res<ArrowLook>,
    in_flight: Res<InFlight>,
    mut landed: MessageReader<ArrowLanded>,
    mut flying: Query<(Entity, &Flying, &mut Transform, &mut Visibility)>,
    animals: Query<(&Transform, &Species), Without<Flying>>,
) {
    let mut drawn: HashMap<u32, Entity> = flying
        .iter()
        .map(|(entity, arrow, ..)| (arrow.id, entity))
        .collect();

    for landing in landed.read() {
        let arrow = drawn.remove(&landing.id);
        let bolt = landing.weapon == Weapon::Crossbow;
        match landing.into {
            Landing::Water => {
                if let Some(arrow) = arrow {
                    commands.entity(arrow).despawn();
                }
            }
            Landing::Ground => {
                let pose = standing_in_ground(&field, landing.at, landing.dir);
                match arrow {
                    Some(arrow) => {
                        commands.entity(arrow).remove::<Flying>().insert((
                            pose,
                            Visibility::Inherited,
                            Stuck::default(),
                        ));
                    }
                    // Landed before it was ever drawn: a shot at the feet.
                    None => {
                        let arrow =
                            spawn_arrow(&mut commands, &look, pose, Visibility::Inherited, bolt);
                        commands
                            .entity(arrow)
                            .insert((Stuck::default(), WorldEntity));
                    }
                }
            }
            Landing::Spent(velocity) => {
                if let Some(arrow) = arrow {
                    commands
                        .entity(arrow)
                        .remove::<Flying>()
                        .insert((Spent { velocity, age: 0.0 }, Visibility::Inherited));
                }
            }
            Landing::Animal(animal) => {
                if let Some(arrow) = arrow {
                    commands.entity(arrow).despawn();
                }
                let Ok((body, species)) = animals.get(animal) else {
                    continue;
                };
                // In past the hit allowance's margin, which is air, and a
                // quarter of a metre into the hide — a bolt, half an arrow's
                // length, a tenth, so its vanes still stand out of the hide.
                let margin = species.body_radius * (params.hit_allowance - 1.0).max(0.0);
                let depth = if bolt {
                    (0.1 + margin).min(BOLT_LENGTH * 0.6)
                } else {
                    (0.25 + margin).min(0.5)
                };
                let world = pose_along(landing.at + landing.dir * depth, landing.dir);
                // Into the animal's own frame, so it rides along with it.
                let inverse = body.rotation.inverse();
                let scale = body.scale.max(Vec3::splat(1e-3));
                let local = Transform {
                    translation: inverse * (world.translation - body.translation) / scale,
                    rotation: inverse * world.rotation,
                    scale: Vec3::ONE / scale,
                };
                let arrow = spawn_arrow(&mut commands, &look, local, Visibility::Inherited, bolt);
                commands
                    .entity(arrow)
                    .insert((Stuck::default(), ChildOf(animal)));
            }
        }
    }

    for round in in_flight.0.iter().filter(|it| it.weapon.flies_visibly()) {
        let pose = pose_along(round.at, round.velocity);
        let shown = if round.travelled >= DRAWN_FROM {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        match drawn.remove(&round.id) {
            Some(arrow) => {
                if let Ok((_, _, mut transform, mut visibility)) = flying.get_mut(arrow) {
                    *transform = pose;
                    *visibility = shown;
                }
            }
            None => {
                let arrow = spawn_arrow(
                    &mut commands,
                    &look,
                    pose,
                    shown,
                    round.weapon == Weapon::Crossbow,
                );
                commands
                    .entity(arrow)
                    .insert((Flying { id: round.id }, WorldEntity));
            }
        }
    }

    // Drawn, never landed, and no longer in the air: the flight was cleared
    // under it — a new island.
    for (_, arrow) in drawn {
        commands.entity(arrow).despawn();
    }
}

/// Spent arrows fall; arrows at rest age, the oldest over the caps are
/// pulled, and ground arrows past their time sink out of sight.
#[expect(
    clippy::too_many_arguments,
    reason = "the falling arrows read the ground and the air, and the resting \
              ones are counted against two caps"
)]
fn age_arrows(
    mut commands: Commands,
    time: Res<Time>,
    field: Res<Heightfield>,
    params: Res<WeaponParams>,
    mut spent: Query<(Entity, &mut Spent, &mut Transform), Without<Stuck>>,
    mut stuck: Query<(Entity, &mut Stuck, &mut Transform, Option<&ChildOf>), Without<Spent>>,
    mut in_the_ground: Local<Vec<(f32, Entity)>>,
    mut in_animals: Local<HashMap<Entity, Vec<(f32, Entity)>>>,
) {
    let dt = time.delta_secs();
    let gravity = Vec3::NEG_Y * params.gravity;

    for (entity, mut arrow, mut transform) in &mut spent {
        arrow.age += dt;
        arrow.velocity += gravity * dt;
        arrow.velocity *= (-params.spent_arrow_drag.max(0.0) * dt).exp();
        let start = transform.translation;
        let span = arrow.velocity * dt;
        let length = span.length();
        if arrow.age > SPENT_FOR_AT_MOST || length <= f32::EPSILON {
            commands.entity(entity).despawn();
            continue;
        }
        let dir = span / length;
        let stop = crate::weapons::terrain_stops(&field, start, dir, length);
        if stop < length {
            let at = start + dir * stop;
            if field.height_at(at.x, at.z) <= SEA_LEVEL {
                commands.entity(entity).despawn();
            } else {
                *transform = standing_in_ground(&field, at, dir);
                commands
                    .entity(entity)
                    .remove::<Spent>()
                    .insert(Stuck::default());
            }
            continue;
        }
        *transform = pose_along(start + span, dir);
    }

    in_the_ground.clear();
    in_animals.clear();
    let stays = params.arrow_stays_seconds.max(0.0);
    let fade = params.arrow_fade_seconds.max(0.01);
    for (entity, mut arrow, mut transform, parent) in &mut stuck {
        arrow.age += dt;
        if let Some(parent) = parent {
            in_animals
                .entry(parent.parent())
                .or_default()
                .push((arrow.age, entity));
            continue;
        }
        if arrow.age > stays + fade {
            commands.entity(entity).despawn();
            continue;
        }
        if arrow.age > stays {
            // Sinking: on along its own line, into the ground, until the
            // nock is under.
            let forward = transform.forward();
            transform.translation += forward * (ARROW_LENGTH * dt / fade);
        }
        in_the_ground.push((arrow.age, entity));
    }

    let mut over_cap = |arrows: &mut Vec<(f32, Entity)>, cap: u32| {
        let cap = cap as usize;
        if arrows.len() > cap {
            arrows.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (_, entity) in arrows.drain(..arrows.len() - cap) {
                commands.entity(entity).despawn();
            }
        }
    };
    over_cap(&mut in_the_ground, params.arrows_in_the_ground);
    for arrows in in_animals.values_mut() {
        over_cap(arrows, params.arrows_in_an_animal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An arrow is laid along its flight: tip where the round is, the nock
    /// behind it, whichever way it is going — straight down included.
    #[test]
    fn an_arrow_points_the_way_it_flies() {
        for dir in [Vec3::X, Vec3::new(0.3, -0.2, -1.0).normalize(), Vec3::NEG_Y] {
            let tip = Vec3::new(4.0, 2.0, -3.0);
            let pose = pose_along(tip, dir * 65.0);
            let nock = pose.transform_point(Vec3::Z * ARROW_LENGTH);
            assert!(pose.translation.distance(tip) < 1e-4);
            assert!(
                (tip - nock).normalize().dot(dir) > 0.999,
                "{dir}: the nock trails the tip"
            );
        }
    }

    /// An arrow that missed stands in the ground: tip under the surface,
    /// nock in the air, and tipped at least 15° even off a flat shot.
    #[test]
    fn a_miss_stands_in_the_ground() {
        let field = Heightfield::generate(&crate::world::heightfield::TerrainParams::default());
        let land = field.find_drop_zone();
        for dir in [
            Vec3::new(1.0, -0.02, 0.0).normalize(),
            Vec3::new(0.0, -0.6, 1.0).normalize(),
        ] {
            // Flown in the way `fly_rounds` flies it: from a metre and a half
            // up, stopped by the ground in half-metre steps.
            let from = Vec3::new(land.x, field.height_at(land.x, land.z) + 1.5, land.z) - dir * 4.0;
            let stop = crate::weapons::terrain_stops(&field, from, dir, 200.0);
            assert!(stop < 200.0, "{dir}: never reached the ground");
            let at = from + dir * stop;
            let pose = standing_in_ground(&field, at, dir);
            let tip = pose.translation;
            let nock = pose.transform_point(Vec3::Z * ARROW_LENGTH);
            assert!(tip.y < field.height_at(tip.x, tip.z), "{dir}: tip buried");
            assert!(
                nock.y > field.height_at(nock.x, nock.z) + 0.1,
                "{dir}: nock in the air"
            );
            let lie = (tip - nock).normalize();
            assert!(-lie.y >= LEAST_DIP.sin() - 1e-3, "{dir}: at least 15°");
            assert!(tip.xz().distance(at.xz()) < 0.8, "{dir}: where it went in");
        }
    }
}
