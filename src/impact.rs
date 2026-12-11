//! Where a miss lands: a puff of dirt off the ground, a splash off the water.
//!
//! Since 2026-12-07 a round falls and takes time, so it no longer goes where
//! the crosshair is — and a miss left no mark at all, which meant holdover
//! could not be learned by shooting. This is the mark: a short-lived cloud
//! the colour of the ground it came off, big enough to read at rifle range,
//! so a hunter who sees it kick up short holds higher on the next. It is
//! readability, which is inside DESIGN.md's exception to the visuals-are-
//! deferred rule.
//!
//! A hit makes no puff — the blood does that job, and a dart that lands is
//! the animal running. Only rounds that stop in the ground or the water do.
//! The puff makes no sound of its own: the gunshot already told the island.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use crate::util::{hash3, unit};
use crate::weapons::WeaponParams;
use crate::world::WorldEntity;
use crate::world::heightfield::{Heightfield, SEA_LEVEL, Surface, TerrainParams};

/// A round stopped here without hitting anything alive.
#[derive(Message, Clone, Copy, Debug)]
pub struct Missed {
    pub at: Vec3,
    /// Where it was fired from: how far off the hunter is watching it land.
    pub from: Vec3,
}

/// Beyond this a puff grows with distance, so it covers about the same patch
/// of the screen at 300 m as at 100 m.
pub const PUFF_TRUE_SIZE_WITHIN: f32 = 100.0;

/// How big a puff is at `distance` from the shooter: true to size close in,
/// then growing in step with distance. A two-metre cloud is a dozen pixels at
/// 100 m and four at 300, which is no help to a hunter learning a 300 m
/// holdover; a miss exists to be seen, so far ones are exaggerated.
pub fn puff_scale(size: f32, distance: f32) -> f32 {
    size.max(0.05) * (distance / PUFF_TRUE_SIZE_WITHIN).max(1.0)
}

/// What a miss throws up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kick {
    /// Dirt, sand or grit, in this colour.
    Dust(Color),
    /// Water.
    Splash,
}

impl Kick {
    /// What a round landing at `at` throws up. Water wherever the point is at
    /// or below the sea — which is also every lake, dug to sea level by
    /// construction — and otherwise the ground's own dust.
    pub fn at(field: &Heightfield, terrain: &TerrainParams, at: Vec3) -> Self {
        if field.height_at(at.x, at.z) <= SEA_LEVEL + 0.05 {
            Kick::Splash
        } else {
            Kick::Dust(dust_colour(field.surface_at_world(at.x, at.z, terrain)))
        }
    }
}

/// The dust a round kicks out of each ground. Not the ground's albedo: grass
/// and forest floor are green on top and brown an inch down, and a green puff
/// would vanish against the very ground it came from. Lighter than the
/// ground, all of it, so the cloud reads against what is behind it.
pub fn dust_colour(surface: Surface) -> Color {
    match surface {
        Surface::Sand => Color::srgb(0.95, 0.90, 0.78),
        // Wet shoreline mud.
        Surface::Seabed => Color::srgb(0.66, 0.60, 0.50),
        Surface::Grass | Surface::Forest => Color::srgb(0.78, 0.68, 0.52),
        Surface::Rock => Color::srgb(0.72, 0.70, 0.66),
        // Snow and frost.
        Surface::Alpine => Color::srgb(0.97, 0.97, 0.97),
        Surface::Basalt => Color::srgb(0.40, 0.38, 0.37),
        Surface::Lava => Color::srgb(0.55, 0.42, 0.36),
    }
}

/// The cloud, as a whole: how old it is and the one material its clods share,
/// which fades as it goes.
#[derive(Component)]
pub struct Puff {
    pub age: f32,
    /// Water, not dust.
    pub splash: bool,
    life: f32,
    alpha: f32,
    material: Handle<StandardMaterial>,
}

/// One ball of the cloud, thrown out of the impact and slowed by the air.
#[derive(Component)]
struct Clod {
    velocity: Vec3,
    /// Its radius at the start, and what it swells to by the end.
    from: f32,
    to: f32,
    /// Dust hangs; water falls.
    gravity: f32,
    drag: f32,
}

/// The shared sphere every clod is drawn with.
#[derive(Resource)]
struct PuffMesh(Handle<Mesh>);

impl FromWorld for PuffMesh {
    fn from_world(world: &mut World) -> Self {
        Self(
            world
                .resource_mut::<Assets<Mesh>>()
                .add(Sphere::new(1.0).mesh().uv(10, 7)),
        )
    }
}

pub struct ImpactPlugin;

impl Plugin for ImpactPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PuffMesh>()
            .add_message::<Missed>()
            .add_systems(
                Update,
                (kick_up, drift).chain().after(crate::weapons::Shooting),
            );
    }
}

/// Every miss this frame becomes a puff.
#[expect(
    clippy::too_many_arguments,
    reason = "a puff reads the ground it came off and the size it should be, \
              and makes a mesh's worth of entities and a material"
)]
fn kick_up(
    mut commands: Commands,
    field: Res<Heightfield>,
    terrain: Res<TerrainParams>,
    params: Res<WeaponParams>,
    mesh: Res<PuffMesh>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut missed: MessageReader<Missed>,
    mut count: Local<u32>,
) {
    for miss in missed.read() {
        *count = count.wrapping_add(1);
        let kick = Kick::at(&field, &terrain, miss.at);
        let (colour, alpha, life) = match kick {
            Kick::Dust(colour) => (colour, 0.85, params.puff_seconds.max(0.1)),
            // Spray is gone sooner than dust: it falls back.
            Kick::Splash => (
                Color::srgb(1.0, 1.0, 1.0),
                0.9,
                (params.puff_seconds * 0.75).max(0.1),
            ),
        };
        let material = materials.add(StandardMaterial {
            base_color: colour.with_alpha(alpha),
            alpha_mode: AlphaMode::Blend,
            // Unlit, so a puff reads the same whichever side the sun is on.
            // Lit, the first version was a dark smudge against the light
            // whenever the hunter faced the sun — which is most shots half
            // the day — and the splash came out slate grey. Dust and spray
            // lit from behind glow, if anything; they do not go black.
            unlit: true,
            ..default()
        });
        let size = puff_scale(params.puff_size, miss.at.distance(miss.from));
        // On the surface it struck, not half a metre into it — the flight
        // steps in half-metre stages.
        let ground = field.height_at(miss.at.x, miss.at.z).max(SEA_LEVEL);
        let at = Vec3::new(miss.at.x, ground, miss.at.z);
        let roll = |salt: u32| unit(hash3(*count, salt, 0x9F0F));

        commands
            .spawn((
                Transform::from_translation(at),
                Visibility::default(),
                Puff {
                    age: 0.0,
                    splash: kick == Kick::Splash,
                    life,
                    alpha,
                    material: material.clone(),
                },
                WorldEntity,
            ))
            .with_children(|cloud| {
                let clods = if kick == Kick::Splash { 8 } else { 10 };
                for i in 0..clods {
                    let around = i as f32 / clods as f32 * std::f32::consts::TAU + roll(i) * 0.6;
                    let out = Vec3::new(around.cos(), 0.0, around.sin());
                    let (velocity, from, to, gravity, drag) = match kick {
                        // A low burst out and a column up, the way dirt
                        // leaves a strike: the middle clods climb highest.
                        Kick::Dust(_) => {
                            let up = if i % 3 == 0 { 4.5 } else { 2.2 } + roll(i + 40) * 1.5;
                            let side = 1.2 + roll(i + 80) * 2.0;
                            (
                                (out * side + Vec3::Y * up) * size,
                                (0.22 + roll(i + 120) * 0.12) * size,
                                (0.65 + roll(i + 160) * 0.35) * size,
                                0.4,
                                2.4,
                            )
                        }
                        // A narrow column thrown straight up, falling back.
                        Kick::Splash => {
                            let up = 5.0 + roll(i + 40) * 3.0;
                            (
                                (out * (0.5 + roll(i + 80) * 0.6) + Vec3::Y * up) * size,
                                (0.18 + roll(i + 120) * 0.08) * size,
                                (0.40 + roll(i + 160) * 0.15) * size,
                                9.81,
                                0.6,
                            )
                        }
                    };
                    cloud.spawn((
                        Mesh3d(mesh.0.clone()),
                        MeshMaterial3d(material.clone()),
                        Transform::from_translation(Vec3::Y * from).with_scale(Vec3::splat(from)),
                        Clod {
                            velocity,
                            from,
                            to,
                            gravity,
                            drag,
                        },
                        NotShadowCaster,
                    ));
                }
            });
    }
}

/// The clouds swell, drift, thin out and go.
fn drift(
    mut commands: Commands,
    time: Res<Time>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut puffs: Query<(Entity, &mut Puff, &Children)>,
    mut clods: Query<(&mut Transform, &mut Clod)>,
) {
    let dt = time.delta_secs();
    for (entity, mut puff, children) in &mut puffs {
        puff.age += dt;
        let t = puff.age / puff.life;
        if t >= 1.0 {
            commands.entity(entity).despawn();
            continue;
        }
        if let Some(mut material) = materials.get_mut(&puff.material) {
            material.base_color.set_alpha(puff_alpha(puff.alpha, t));
        }
        // Swells fast at first, like a burst, then barely.
        let swell = 1.0 - (1.0 - t).powi(3);
        for child in children.iter() {
            let Ok((mut transform, mut clod)) = clods.get_mut(child) else {
                continue;
            };
            let slow = (-clod.drag * dt).exp();
            clod.velocity *= slow;
            clod.velocity.y -= clod.gravity * dt;
            transform.translation += clod.velocity * dt;
            transform.scale = Vec3::splat(clod.from + (clod.to - clod.from) * swell);
        }
    }
}

/// How opaque a puff is `t` (0–1) of the way through its life: solid for the
/// first fifth, so the strike is seen, then thinning to nothing.
pub fn puff_alpha(start: f32, t: f32) -> f32 {
    let fade = ((t - 0.2) / 0.8).clamp(0.0, 1.0);
    start * (1.0 - fade * fade)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A miss in the water splashes and one on land kicks up the ground's
    /// own dust — on the real island, at a point in the open sea and at the
    /// drop zone.
    #[test]
    fn a_miss_kicks_up_whatever_it_landed_in() {
        let terrain = TerrainParams::default();
        let field = Heightfield::generate(&terrain);
        let corner = crate::world::heightfield::WORLD_MIN + 30.0;
        assert_eq!(
            Kick::at(&field, &terrain, Vec3::new(corner, 0.0, corner)),
            Kick::Splash
        );
        let land = field.find_drop_zone();
        let surface = field.surface_at_world(land.x, land.z, &terrain);
        assert_eq!(
            Kick::at(&field, &terrain, land),
            Kick::Dust(dust_colour(surface))
        );
    }

    /// Dust is lighter than the ground it came off, or a puff on that ground
    /// would not be seen — which is the only thing it is for.
    #[test]
    fn dust_is_lighter_than_its_ground() {
        for surface in [
            Surface::Seabed,
            Surface::Sand,
            Surface::Grass,
            Surface::Forest,
            Surface::Rock,
            Surface::Alpine,
            Surface::Basalt,
            Surface::Lava,
        ] {
            let ground = surface.albedo();
            let dust = dust_colour(surface).to_linear();
            let lum = |c: LinearRgba| 0.2126 * c.red + 0.7152 * c.green + 0.0722 * c.blue;
            assert!(
                lum(dust) > lum(ground) * 1.1,
                "{surface:?}: dust {:.3} against ground {:.3}",
                lum(dust),
                lum(ground)
            );
        }
    }

    /// Solid at the strike, gone at the end, never brighter than it started.
    #[test]
    fn a_puff_is_seen_then_thins_away() {
        assert_eq!(puff_alpha(0.8, 0.0), 0.8);
        assert_eq!(puff_alpha(0.8, 0.15), 0.8);
        assert!(puff_alpha(0.8, 0.6) < 0.8);
        assert!(puff_alpha(0.8, 1.0).abs() < 1e-6);
    }

    /// True to size close in; beyond that it grows with distance, so it
    /// takes up the same share of the view at 300 m as at 100.
    #[test]
    fn a_far_puff_is_drawn_big_enough_to_see() {
        assert_eq!(puff_scale(1.0, 20.0), 1.0);
        assert_eq!(puff_scale(1.0, PUFF_TRUE_SIZE_WITHIN), 1.0);
        let near = puff_scale(1.0, PUFF_TRUE_SIZE_WITHIN) / PUFF_TRUE_SIZE_WITHIN;
        let far = puff_scale(1.0, 300.0) / 300.0;
        assert!((near - far).abs() < 1e-6, "same angular size");
    }
}
