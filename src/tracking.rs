//! Tracking a wounded animal: the blood trail, and what else follows it.
//!
//! DESIGN.md: "a badly placed shot produces a wounded animal that runs and
//! must be tracked, not an instant kill." Andrew, 2026-12-07, chose how: **a
//! blood trail on the ground**, followed by eye, with nothing on the HUD or
//! the map. So a rifle wound bleeds, and the animal leaves a drop every
//! couple of metres of ground it covers — a splash where it was hit, then a
//! line of drops leading to wherever it ran. The drops shrink away after a
//! few minutes, so a trail goes cold.
//!
//! And two rules from Andrew the same day:
//!
//! * **"Animals will bleed to death if wounded more than 75% of life.
//!   Otherwise, they stop bleeding."** So a wound that leaves an animal below
//!   a quarter of its health bleeds until it dies, over `bleed_out_seconds`;
//!   any other stops after `bleed_seconds`.
//! * **"Predators might follow blood trail if they haven't fed in the past 30
//!   minutes."** A hungry predator downwind of a drop picks the trail up and
//!   walks it towards the freshest blood — to the animal, or to where it fell.
//!
//! The numbers are `WeaponParams`' (the wound) and `BehaviourParams`' (the
//! predator).

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use crate::creatures::behaviour::{Act, Behaviour, BehaviourParams, Errand, Temperament};
use crate::creatures::{Body, Creature, Health, Species};
use crate::perception::{PerceptionParams, scent_reaches};
use crate::util::{hash3, unit};
use crate::weapons::{Armoury, WeaponParams};
use crate::world::WorldEntity;
use crate::world::heightfield::Heightfield;
use crate::world::wind::Wind;

/// A wounded animal, bleeding.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Bleeding {
    /// Seconds of bleeding left, for a wound it will survive. A second hit
    /// starts it over.
    pub left: f32,
    /// Where the last drop fell, so the next falls `blood_spacing` on.
    pub last_drop: Vec2,
    /// Whether the splash where it was hit has been laid.
    pub splashed: bool,
    /// Health lost per second once the wound is mortal; zero until then.
    pub drain: f32,
}

/// One drop on the ground.
#[derive(Component, Clone, Copy, Debug)]
pub struct BloodDrop {
    pub age: f32,
    /// Its full size, before it fades.
    pub size: Vec2,
    /// The animal it came from — so a predator does not follow its own.
    pub source: Entity,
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
            .add_systems(Update, (bleed, fade_blood))
            // With the other things that hand an animal an errand: after the
            // senses, before the decision.
            .add_systems(
                Update,
                follow_blood
                    .after(crate::perception::Sensing)
                    .before(crate::creatures::Deciding),
            );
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

/// Andrew's line: a wound that has taken **more than** `fraction` of the
/// animal's life is mortal. 0.75 by default.
pub fn bleeds_out(health: &Health, fraction: f32) -> bool {
    health.current < health.max * (1.0 - fraction.clamp(0.0, 1.0))
}

/// Living animals that are bleeding.
type Bleeders<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Transform,
        &'static mut Bleeding,
        &'static mut Health,
        &'static Species,
    ),
    (With<Creature>, Without<Body>),
>;

/// Every bleeding animal drips as it moves — and, if the wound is mortal,
/// weakens until it falls.
#[expect(
    clippy::too_many_arguments,
    reason = "a wound drips onto the ground, drains the animal, and may end it, \
              which is a kill to count"
)]
fn bleed(
    mut commands: Commands,
    time: Res<Time>,
    params: Res<WeaponParams>,
    field: Res<Heightfield>,
    assets: Res<BloodAssets>,
    mut armoury: ResMut<Armoury>,
    mut bleeding: Bleeders,
    mut laid: Local<u32>,
) {
    let dt = time.delta_secs();
    for (entity, transform, mut wound, mut health, species) in &mut bleeding {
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
                BloodDrop {
                    age: 0.0,
                    size,
                    source: entity,
                },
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
            // A mortal wound bleeds heavier, which a tracker can read.
            let heavy = if wound.drain > 0.0 { 1.4 } else { 1.0 };
            drop(here + side * offset, heavy, &mut laid);
            wound.last_drop = here;
        }

        // Mortal: below a quarter of its life. It bleeds until it dies, over
        // `bleed_out_seconds` from the moment it crossed the line — measured
        // from what it had left then, so a second wound shortens it.
        if bleeds_out(&health, params.bleed_out_fraction) {
            if wound.drain <= 0.0 {
                wound.drain = health.current / params.bleed_out_seconds.max(1.0);
                info!("A {}'s wound is mortal: it is bleeding out", species.name);
            }
            health.current -= wound.drain * dt;
            if !health.alive() {
                info!("A {} has bled to death", species.name);
                armoury.kills += 1;
                // Unclaimed, as the hunter's kill is: the first predator
                // downwind of it will come and make it its own.
                crate::creatures::fell(
                    &mut commands,
                    entity,
                    Body {
                        captured: false,
                        claimed: false,
                    },
                );
            }
            continue;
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

/// A drop as a nose knows it.
#[derive(Clone, Copy, Debug)]
pub struct Scent {
    pub at: Vec2,
    /// Seconds since it fell: the fresher, the nearer the animal.
    pub age: f32,
    pub source: Entity,
}

/// How close a predator already on a trail must be to the next drop to
/// follow it whatever the wind: nose to the ground, not a scent on the air.
/// Four drops' worth at the default spacing.
pub const NOSE: f32 = 10.0;

/// Where a predator at `here` goes next on a blood trail, or `None`.
///
/// It smells a drop the way it smells the hunter — downwind of it, within
/// `range` — or, within [`NOSE`], regardless of the wind, because once on a
/// trail it is following the ground. Of everything it can smell it heads for
/// the **freshest** drop, which is the direction the animal went; standing
/// on the freshest already, the trail has run out, and it is left to its
/// other senses. Never its own blood.
pub fn next_drop(
    here: Vec2,
    me: Entity,
    scents: &[Scent],
    flow: Vec2,
    plume_cosine: f32,
    range: f32,
) -> Option<Vec2> {
    let freshest = scents
        .iter()
        .filter(|it| it.source != me)
        .filter(|it| {
            here.distance(it.at) <= NOSE || scent_reaches(it.at, here, flow, plume_cosine, range)
        })
        .min_by(|a, b| a.age.total_cmp(&b.age))?;
    (here.distance(freshest.at) > 3.0).then_some(freshest.at)
}

/// The score of following blood: above a gunshot's pull (3.2) — a smell of
/// blood is better news than a noise — and below anything to do with prey or
/// a hunter it can actually sense.
const TRAIL_SCORE: f32 = 3.4;

/// Hungry predators pick up and follow blood.
fn follow_blood(
    params: Res<BehaviourParams>,
    perception: Res<PerceptionParams>,
    wind: Res<Wind>,
    drops: Query<(&Transform, &BloodDrop)>,
    mut predators: Query<(Entity, &Transform, &Species, &mut Behaviour), With<Creature>>,
) {
    let scents: Vec<Scent> = drops
        .iter()
        .map(|(at, drop)| Scent {
            at: at.translation.xz(),
            age: drop.age,
            source: drop.source,
        })
        .collect();
    if scents.is_empty() {
        return;
    }
    let flow = wind.flow();
    let plume_cosine = perception.plume_half_angle.to_radians().cos();

    for (entity, transform, species, mut behaviour) in &mut predators {
        let hungry = species.temperament == Temperament::Dangerous
            && behaviour.since_fed >= params.trail_hunger_seconds
            && behaviour.eating_for <= 0.0;
        // Never over something more pressing it has already been sent to do.
        let free = behaviour.errand.is_none_or(|it| it.act == Act::Trail);
        if !hungry || !free {
            continue;
        }
        let here = transform.translation.xz();
        let range = params.blood_scent_range * species.senses.scent_sensitivity;
        let Some(to) = next_drop(here, entity, &scents, flow, plume_cosine, range) else {
            continue;
        };
        if behaviour.errand.is_none() {
            info!("A hungry {} picks up a blood trail", species.name);
        }
        behaviour.errand = Some(Errand {
            to,
            act: Act::Trail,
            score: TRAIL_SCORE,
            left: 12.0,
        });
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

    /// Andrew: "animals will bleed to death if wounded more than 75% of
    /// life. otherwise, they stop bleeding."
    #[test]
    fn a_wound_past_three_quarters_of_its_life_is_mortal() {
        let fraction = WeaponParams::default().bleed_out_fraction;
        let at = |current| Health {
            current,
            max: 400.0,
            minor: 0.0,
        };
        assert!(!bleeds_out(&at(400.0), fraction), "unhurt");
        assert!(!bleeds_out(&at(150.0), fraction), "62% gone survives");
        assert!(
            !bleeds_out(&at(100.0), fraction),
            "exactly 75% gone survives"
        );
        assert!(
            bleeds_out(&at(99.0), fraction),
            "more than 75% gone bleeds out"
        );
    }

    /// A hungry predator walks a trail towards the freshest blood: it smells
    /// a drop downwind of it from well off, follows the line drop to drop
    /// whatever the wind once on it, ignores blood upwind of it out of nose
    /// range, and never follows its own.
    #[test]
    fn a_predator_follows_the_trail_towards_the_freshest_blood() {
        let plume = 20.0f32.to_radians().cos();
        let flow = Vec2::X; // the wind blows east
        let wounded = Entity::from_raw_u32(7).unwrap();
        let me = Entity::from_raw_u32(9).unwrap();
        // A trail running east from the origin, laid a second a drop, so the
        // east end is freshest.
        let trail: Vec<Scent> = (0..20)
            .map(|i| Scent {
                at: Vec2::new(i as f32 * 2.5, 0.0),
                age: (20 - i) as f32,
                source: wounded,
            })
            .collect();

        // 30 m downwind of the start: it smells its way to the freshest drop
        // it can smell.
        let picked = next_drop(Vec2::new(80.0, 0.0), me, &trail, flow, plume, 40.0);
        assert!(picked.is_some(), "a predator downwind of a trail smells it");

        // Upwind, 30 m off: nothing reaches it.
        let upwind = next_drop(Vec2::new(-30.0, 0.0), me, &trail, flow, plume, 40.0);
        assert_eq!(upwind, None, "blood upwind is not smelled");

        // On the trail at its start: it heads for a fresher drop, east.
        let on = next_drop(Vec2::new(0.5, 0.0), me, &trail, flow, plume, 40.0)
            .expect("a predator on a trail follows it");
        assert!(on.x > 3.0, "it should go up the trail, went to {on}");

        // Its own blood is not a trail.
        let own: Vec<Scent> = trail.iter().map(|it| Scent { source: me, ..*it }).collect();
        assert_eq!(
            next_drop(Vec2::new(0.5, 0.0), me, &own, flow, plume, 40.0),
            None
        );
    }
}
