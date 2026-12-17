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
//! A hit throws a puff too, since 2026-12-11 — Andrew's pick: a short burst
//! of blood mist where a rifle round went in, so a hunter knows the shot
//! connected and roughly where. Arrows (2026-12-14) draw blood the same way —
//! they wound like rounds — and a miss throws a smaller puff, `Missed::size`.
//! Darts draw no blood and throw nothing; the animal bolting is the news.
//! Neither puff makes a sound of its own here: the gunshot (if there was one —
//! the bow is silent) already told the island, and the thump a hit sends
//! back is the audio's (`audio::hear_hits`).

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
    /// A share of the usual puff: 1 for a round, less for an arrow.
    pub size: f32,
}

/// A rifle round or an arrow went into an animal here, travelling along `dir`.
#[derive(Message, Clone, Copy, Debug)]
pub struct Struck {
    pub at: Vec3,
    pub from: Vec3,
    /// Unit length.
    pub dir: Vec3,
    /// Where on the animal it went in: for the self-tests, which judge that a
    /// shot aimed at the body was called the body.
    pub region: crate::weapons::Region,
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
    /// Blood mist off a hit animal.
    Blood,
}

/// The colour of the mist off a hit. Brighter than real blood, on purpose:
/// it has to read against a hide at rifle range.
pub const BLOOD_MIST: Color = Color::srgb(0.72, 0.06, 0.05);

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
        // Frost and grit off frozen ground: paler and greyer than the soil
        // of the tropical lowland.
        Surface::Tundra => Color::srgb(0.86, 0.85, 0.80),
        // Red grit off the sandstone, pale ochre off the clay, sand off the
        // dry bed: each lighter than the ground it came from.
        Surface::Redrock => Color::srgb(0.88, 0.62, 0.50),
        Surface::Hardpan => Color::srgb(0.93, 0.80, 0.64),
        Surface::Wash => Color::srgb(0.96, 0.90, 0.78),
    }
}

/// The cloud, as a whole: how old it is and the one material its clods share,
/// which fades as it goes.
#[derive(Component)]
pub struct Puff {
    pub age: f32,
    /// What it is made of.
    pub kick: Kick,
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
            .add_message::<Struck>()
            .add_systems(
                Update,
                (kick_up, drift).chain().after(crate::weapons::Shooting),
            );
    }
}

/// Every miss this frame becomes a puff of dirt or a splash, and every rifle
/// hit a puff of blood.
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
    mut struck: MessageReader<Struck>,
    mut count: Local<u32>,
) {
    for miss in missed.read() {
        *count = count.wrapping_add(1);
        let kick = Kick::at(&field, &terrain, miss.at);
        // On the surface it struck, not half a metre into it — the flight
        // steps in half-metre stages.
        let ground = field.height_at(miss.at.x, miss.at.z).max(SEA_LEVEL);
        let at = Vec3::new(miss.at.x, ground, miss.at.z);
        let size = puff_scale(
            params.puff_size * miss.size.max(0.0),
            miss.at.distance(miss.from),
        );
        let life = match kick {
            // Spray is gone sooner than dust: it falls back.
            Kick::Splash => params.puff_seconds * 0.75,
            _ => params.puff_seconds,
        };
        let dir = (miss.at - miss.from).normalize_or_zero();
        spawn_puff(
            &mut commands,
            &mesh,
            &mut materials,
            (kick, at, dir),
            size,
            life,
            *count,
        );
    }
    for hit in struck.read() {
        *count = count.wrapping_add(1);
        let size = puff_scale(params.blood_puff_size, hit.at.distance(hit.from));
        spawn_puff(
            &mut commands,
            &mesh,
            &mut materials,
            (Kick::Blood, hit.at, hit.dir),
            size,
            params.blood_puff_seconds,
            *count,
        );
    }
}

/// One cloud of `kick`, at `at`, from a round travelling along `dir`.
fn spawn_puff(
    commands: &mut Commands,
    mesh: &PuffMesh,
    materials: &mut Assets<StandardMaterial>,
    (kick, at, dir): (Kick, Vec3, Vec3),
    size: f32,
    life: f32,
    count: u32,
) {
    let (colour, alpha) = match kick {
        Kick::Dust(colour) => (colour, 0.85),
        Kick::Splash => (Color::srgb(1.0, 1.0, 1.0), 0.9),
        Kick::Blood => (BLOOD_MIST, 0.9),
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
    let roll = |salt: u32| unit(hash3(count, salt, 0x9F0F));

    commands
        .spawn((
            Transform::from_translation(at),
            Visibility::default(),
            Puff {
                age: 0.0,
                kick,
                life: life.max(0.1),
                alpha,
                material: material.clone(),
            },
            WorldEntity,
        ))
        .with_children(|cloud| {
            let clods = match kick {
                Kick::Dust(_) => 10,
                Kick::Splash | Kick::Blood => 8,
            };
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
                    // A spray back towards the shooter and out to the
                    // sides, in the air where the round went in: the near
                    // side of the animal is the side the hunter can see,
                    // and a mist straight out of the far side would be
                    // hidden behind the body that made it.
                    Kick::Blood => {
                        let back = -dir * (1.0 + roll(i + 40) * 1.5);
                        let side = out * (0.8 + roll(i + 80) * 1.2);
                        (
                            (back + side + Vec3::Y * (0.4 + roll(i + 200) * 0.8)) * size,
                            (0.14 + roll(i + 120) * 0.06) * size,
                            (0.42 + roll(i + 160) * 0.18) * size,
                            1.5,
                            3.5,
                        )
                    }
                };
                // Ground puffs start sitting on the ground; blood starts
                // where the round went in.
                let lift = if kick == Kick::Blood { 0.0 } else { from };
                cloud.spawn((
                    Mesh3d(mesh.0.clone()),
                    MeshMaterial3d(material.clone()),
                    Transform::from_translation(Vec3::Y * lift).with_scale(Vec3::splat(from)),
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
            Surface::Tundra,
            Surface::Redrock,
            Surface::Hardpan,
            Surface::Wash,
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
