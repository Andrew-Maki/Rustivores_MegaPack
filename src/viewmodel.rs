//! The gun in the hunter's hands: a procedural first-person model of the one
//! weapon this hunt carries, with its kick, its reload and its sway.
//!
//! Visual debt until 2026-12-11, when Andrew asked for it. It is also a little
//! readability: which gun the hunt carries is now on screen rather than only
//! in a HUD line, and the tranquiliser shows its orange dart sitting in the
//! breech while it is loaded and an empty breech while it reloads.
//!
//! Built from primitives like everything else on the island — no asset, so
//! nothing to credit. It is a child of the camera, drawn in the same pass as
//! the world, so it is lit by the same sun and sits in the same shade. It
//! casts no shadow: a gun's shadow thrown on the ground in front of the
//! player would be a rifle-shaped hole in every screenshot.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use crate::player::{Climb, Player};
use crate::weapons::{Armoury, Hunt, Weapon};

/// Where the gun is held and how it moves. Presentation only; the shot
/// still leaves from the eye along the crosshair, as it always has.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct ViewmodelParams {
    pub shown: bool,
    /// Right, up, and forward (negative) of the eye, metres.
    pub offset: Vec3,
    /// How hard a shot kicks it back, 0 still to 1 the default.
    pub recoil: f32,
    /// How much it bobs with the hunter's stride.
    pub sway: f32,
}

impl Default for ViewmodelParams {
    fn default() -> Self {
        // The dev vantage flags put the camera somewhere a hunter would not
        // be holding a rifle: an aerial view, a portrait of an animal. A gun
        // across the bottom-right of those is a smudge on the evidence.
        let vantage = [
            "--view-creature",
            "--view-volcano",
            "--view-lake",
            "--aerial",
        ]
        .iter()
        .any(|flag| crate::devtools::has_flag(flag));
        Self {
            shown: !vantage,
            offset: Vec3::new(0.20, -0.19, -0.33),
            recoil: 1.0,
            sway: 1.0,
        }
    }
}

/// The holder every model hangs from: what moves when the gun kicks.
#[derive(Component)]
struct GunRoot;

/// One gun's model, shown only when it is the hunt's weapon.
#[derive(Component)]
struct GunModel(Weapon);

/// The dart in the tranquiliser's breech: there while a dart is loaded.
#[derive(Component)]
struct LoadedDart;

/// What the hold is doing from frame to frame.
#[derive(Resource, Default)]
struct Hold {
    /// The last magazine count seen, and for which gun, to tell a shot.
    last: Option<(Weapon, u32)>,
    /// 1 the frame a round leaves, decaying to 0.
    kick: f32,
    /// 0 shouldered to 1 lowered for a reload.
    lowered: f32,
    /// Stride phase, radians, and how fast the hunter is going.
    stride: f32,
    speed: f32,
    last_at: Option<Vec3>,
}

pub struct ViewmodelPlugin;

impl Plugin for ViewmodelPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ViewmodelParams>()
            .init_resource::<Hold>()
            // Once the player exists, whenever that is: the camera is spawned
            // in `PostStartup`, and the gun hangs from it.
            .add_systems(
                Update,
                (build_guns.run_if(no_gun_yet), hold_the_gun)
                    .chain()
                    .after(crate::weapons::Shooting),
            );
    }
}

fn no_gun_yet(guns: Query<(), With<GunRoot>>, player: Query<(), With<Player>>) -> bool {
    guns.is_empty() && !player.is_empty()
}

/// What a part is made of.
#[derive(Clone, Copy)]
enum Finish {
    Wood,
    Steel,
    Brass,
    /// The tranquiliser's olive paint.
    Paint,
    /// Its gas cylinder.
    Bright,
    /// The dart's fletching.
    Dart,
}

/// A part: a shape, where it sits in the gun's frame (−Z down the barrel),
/// and its finish. Cylinders are given along the barrel.
struct Part {
    shape: Shape,
    at: Vec3,
    finish: Finish,
}

enum Shape {
    Block(Vec3),
    /// Radius and length, lying along the barrel.
    Tube(f32, f32),
}

const fn block(size: Vec3, at: Vec3, finish: Finish) -> Part {
    Part {
        shape: Shape::Block(size),
        at,
        finish,
    }
}

const fn tube(radius: f32, length: f32, at: Vec3, finish: Finish) -> Part {
    Part {
        shape: Shape::Tube(radius, length),
        at,
        finish,
    }
}

/// The three guns. Only the front two-thirds of each is ever on screen — the
/// stock runs back past the camera — so that is where the detail is.
fn parts(weapon: Weapon) -> Vec<Part> {
    use Finish::*;
    let v = Vec3::new;
    match weapon {
        // A scoped bolt-action-looking semi-auto: wooden stock and forend, a
        // blued receiver with a box magazine under it, a long thin barrel.
        Weapon::SemiAuto => vec![
            block(v(0.05, 0.085, 0.36), v(0.0, -0.03, 0.12), Wood),
            block(v(0.052, 0.065, 0.24), v(0.0, 0.0, -0.17), Steel),
            block(v(0.034, 0.11, 0.07), v(0.0, -0.085, -0.15), Steel),
            block(v(0.048, 0.05, 0.30), v(0.0, -0.035, -0.42), Wood),
            tube(0.011, 0.62, v(0.0, 0.008, -0.58), Steel),
            tube(0.016, 0.03, v(0.0, 0.008, -0.885), Steel),
            // The scope, on two rings.
            tube(0.017, 0.30, v(0.0, 0.068, -0.17), Steel),
            tube(0.022, 0.04, v(0.0, 0.068, -0.335), Steel),
            block(v(0.018, 0.03, 0.018), v(0.0, 0.045, -0.10), Steel),
            block(v(0.018, 0.03, 0.018), v(0.0, 0.045, -0.24), Steel),
        ],
        // A side-by-side double: two barrels, a wide action, a long wooden
        // forend, a brass bead at the muzzle.
        Weapon::DoubleRifle => vec![
            block(v(0.055, 0.09, 0.36), v(0.0, -0.035, 0.12), Wood),
            block(v(0.06, 0.07, 0.14), v(0.0, -0.005, -0.12), Steel),
            block(v(0.058, 0.04, 0.34), v(0.0, -0.035, -0.36), Wood),
            tube(0.0135, 0.62, v(-0.0145, 0.008, -0.50), Steel),
            tube(0.0135, 0.62, v(0.0145, 0.008, -0.50), Steel),
            // The rib between them, and the bead.
            block(v(0.01, 0.008, 0.60), v(0.0, 0.024, -0.50), Steel),
            block(v(0.006, 0.006, 0.006), v(0.0, 0.031, -0.795), Brass),
        ],
        // A gas dart rifle: one fat olive barrel, the silver CO2 cylinder
        // slung under it, a dark action with an open breech — and the dart.
        Weapon::Tranquiliser => vec![
            block(v(0.05, 0.08, 0.34), v(0.0, -0.035, 0.12), Paint),
            block(v(0.056, 0.07, 0.20), v(0.0, -0.002, -0.14), Steel),
            tube(0.017, 0.52, v(0.0, 0.01, -0.48), Paint),
            tube(0.02, 0.03, v(0.0, 0.01, -0.745), Steel),
            tube(0.014, 0.30, v(0.0, -0.035, -0.38), Bright),
            block(v(0.01, 0.03, 0.01), v(0.0, -0.022, -0.25), Steel),
            block(v(0.01, 0.03, 0.01), v(0.0, -0.022, -0.50), Steel),
        ],
    }
}

/// The dart sitting in the open breech, for the tranquiliser.
fn dart_in_the_breech() -> [Part; 2] {
    [
        tube(0.007, 0.09, Vec3::new(0.0, 0.036, -0.16), Finish::Dart),
        tube(0.0025, 0.05, Vec3::new(0.0, 0.036, -0.225), Finish::Steel),
    ]
}

fn build_guns(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    player: Single<Entity, With<Player>>,
) {
    let mut finish = |finish: Finish| {
        let (colour, metallic, roughness) = match finish {
            Finish::Wood => (Color::srgb(0.38, 0.21, 0.10), 0.0, 0.55),
            Finish::Steel => (Color::srgb(0.10, 0.10, 0.11), 0.85, 0.38),
            Finish::Brass => (Color::srgb(0.85, 0.66, 0.30), 1.0, 0.3),
            Finish::Paint => (Color::srgb(0.24, 0.29, 0.17), 0.0, 0.7),
            Finish::Bright => (Color::srgb(0.75, 0.76, 0.78), 1.0, 0.22),
            Finish::Dart => (Color::srgb(1.0, 0.42, 0.04), 0.0, 0.6),
        };
        materials.add(StandardMaterial {
            base_color: colour,
            metallic,
            perceptual_roughness: roughness,
            ..default()
        })
    };
    let finishes = [
        Finish::Wood,
        Finish::Steel,
        Finish::Brass,
        Finish::Paint,
        Finish::Bright,
        Finish::Dart,
    ]
    .map(&mut finish);
    let material = |finish: Finish| finishes[finish as usize].clone();
    let mut mesh = |shape: &Shape| match *shape {
        Shape::Block(size) => meshes.add(Cuboid::from_size(size)),
        Shape::Tube(radius, length) => {
            meshes.add(Cylinder::new(radius, length).mesh().resolution(12))
        }
    };
    // Cylinders stand on Y; the barrel runs along Z.
    let along = |shape: &Shape| match shape {
        Shape::Block(_) => Quat::IDENTITY,
        Shape::Tube(..) => Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
    };

    let root = commands
        .spawn((
            GunRoot,
            Transform::default(),
            Visibility::default(),
            Name::new("Gun"),
        ))
        .id();
    commands.entity(*player).add_child(root);
    for weapon in [Weapon::SemiAuto, Weapon::DoubleRifle, Weapon::Tranquiliser] {
        let model = commands
            .spawn((
                GunModel(weapon),
                Transform::default(),
                Visibility::Hidden,
                Name::new(weapon.name()),
            ))
            .id();
        commands.entity(root).add_child(model);
        for part in parts(weapon) {
            let piece = commands
                .spawn((
                    Mesh3d(mesh(&part.shape)),
                    MeshMaterial3d(material(part.finish)),
                    Transform::from_translation(part.at).with_rotation(along(&part.shape)),
                    NotShadowCaster,
                ))
                .id();
            commands.entity(model).add_child(piece);
        }
        if weapon == Weapon::Tranquiliser {
            let dart = commands
                .spawn((LoadedDart, Transform::default(), Visibility::default()))
                .id();
            commands.entity(model).add_child(dart);
            for part in dart_in_the_breech() {
                let piece = commands
                    .spawn((
                        Mesh3d(mesh(&part.shape)),
                        MeshMaterial3d(material(part.finish)),
                        Transform::from_translation(part.at).with_rotation(along(&part.shape)),
                        NotShadowCaster,
                    ))
                    .id();
                commands.entity(dart).add_child(piece);
            }
        }
    }
}

/// How the gun sits this frame: shouldered, kicked back by a shot, lowered
/// and canted for a reload, swaying with the stride. Pure, for the test.
pub fn hold(
    params: &ViewmodelParams,
    kick: f32,
    lowered: f32,
    stride: f32,
    pace: f32,
) -> Transform {
    let kick = kick * params.recoil.max(0.0);
    let bob = pace * params.sway.max(0.0);
    let translation = params.offset
        + Vec3::new(0.0, 0.012, 0.07) * kick
        + Vec3::new(-0.03, -0.07, 0.05) * lowered
        + Vec3::new(stride.sin() * 0.010, -stride.cos().abs() * 0.012, 0.0) * bob;
    // A sliver of yaw so the barrel points in towards the crosshair rather
    // than parallel to the line of sight, the way a shouldered gun looks.
    let rotation = Quat::from_rotation_y(0.035)
        * Quat::from_rotation_x(0.16 * kick - 0.40 * lowered)
        * Quat::from_rotation_z(0.45 * lowered + stride.sin() * 0.01 * bob);
    Transform {
        translation,
        rotation,
        ..default()
    }
}

/// The holder, which moves.
type HeldGun<'w, 's> = Single<
    'w,
    's,
    (&'static mut Transform, &'static mut Visibility),
    (With<GunRoot>, Without<Player>),
>;
/// The three models, one shown.
type GunModels<'w, 's> = Query<
    'w,
    's,
    (&'static GunModel, &'static mut Visibility),
    (Without<GunRoot>, Without<LoadedDart>),
>;
/// The dart in the breech.
type Breech<'w, 's> =
    Query<'w, 's, &'static mut Visibility, (With<LoadedDart>, Without<GunRoot>, Without<GunModel>)>;

/// The gun's frame: which model shows, and how it is being held.
#[expect(
    clippy::too_many_arguments,
    reason = "the hold reads the hunt's gun and its magazine, how the hunter is \
              moving and whether they can hold a gun at all, and moves three \
              kinds of part"
)]
fn hold_the_gun(
    time: Res<Time>,
    params: Res<ViewmodelParams>,
    hunt: Res<Hunt>,
    armoury: Res<Armoury>,
    climb: Res<Climb>,
    session: Res<crate::session::Session>,
    mut state: ResMut<Hold>,
    player: Single<(&Transform, &Player)>,
    root: HeldGun,
    mut models: GunModels,
    mut dart: Breech,
) {
    let dt = time.delta_secs();
    let (at, hunter) = *player;
    let weapon = hunt.weapon();

    // Hands full or nothing to hold it for: swimming (no shooting, Andrew),
    // on the trunk or lying stunned, flying the dev camera, or the hunt over.
    let holding = params.shown
        && !hunter.noclip
        && !hunter.swimming
        && !climb.on_the_trunk()
        && climb.stunned_for <= 0.0
        && !session.over();
    let (mut transform, mut visibility) = root.into_inner();
    *visibility = if holding {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for (model, mut shown) in &mut models {
        *shown = if model.0 == weapon {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
    for mut shown in &mut dart {
        *shown = if armoury.rounds > 0 && armoury.reloading_for <= 0.0 {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }

    // A shot is the magazine going down by one on the same gun.
    let now = (weapon, armoury.rounds);
    if let Some((was_weapon, was_rounds)) = state.last
        && was_weapon == weapon
        && now.1 < was_rounds
    {
        // A dart is a cough next to a rifle's kick.
        state.kick = if weapon.is_lethal() { 1.0 } else { 0.45 };
    }
    state.last = Some(now);
    state.kick *= (-12.0 * dt).exp();
    let lowered_target = if armoury.reloading_for > 0.0 {
        1.0
    } else {
        0.0
    };
    state.lowered += (lowered_target - state.lowered) * (8.0 * dt).min(1.0);

    // The stride, from how far the eye actually moved: no second opinion on
    // the player's speed.
    let here = at.translation;
    let moved = state
        .last_at
        .map_or(0.0, |was| (here - was).with_y(0.0).length());
    state.last_at = Some(here);
    let speed = if dt > 0.0 { moved / dt } else { 0.0 };
    state.speed += (speed.min(12.0) - state.speed) * (6.0 * dt).min(1.0);
    state.stride += moved * 2.2;
    let pace = (state.speed / 4.0).min(1.5);

    *transform = hold(&params, state.kick, state.lowered, state.stride, pace);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shouldered at rest it sits low and right of the eye, in front of it,
    /// with the muzzle pointing near enough along the line of sight; a shot
    /// kicks it back and up; a reload drops it out of the way.
    #[test]
    fn the_gun_shoulders_kicks_and_drops_for_a_reload() {
        let params = ViewmodelParams {
            shown: true,
            ..ViewmodelParams::default()
        };
        let rest = hold(&params, 0.0, 0.0, 0.0, 0.0);
        assert!(rest.translation.x > 0.05 && rest.translation.y < -0.05);
        assert!(rest.translation.z < -0.1, "in front of the eye");
        let muzzle = rest.rotation * Vec3::NEG_Z;
        assert!(muzzle.dot(Vec3::NEG_Z) > 0.99, "points down the sight line");
        assert!(muzzle.x < 0.0, "and a touch in towards the crosshair");

        let kicked = hold(&params, 1.0, 0.0, 0.0, 0.0);
        assert!(kicked.translation.z > rest.translation.z, "back");
        assert!((kicked.rotation * Vec3::NEG_Z).y > muzzle.y, "muzzle up");

        let reloading = hold(&params, 0.0, 1.0, 0.0, 0.0);
        assert!(reloading.translation.y < rest.translation.y - 0.05, "down");
        assert!((reloading.rotation * Vec3::NEG_Z).y < -0.3, "muzzle down");

        let still = ViewmodelParams {
            recoil: 0.0,
            ..params
        };
        assert_eq!(hold(&still, 1.0, 0.0, 0.0, 0.0), rest, "recoil off");
    }

    /// Every gun has a barrel reaching well out in front of the eye, so it
    /// reads as a gun at all, and nothing reaching back further than a
    /// stock does.
    #[test]
    fn every_gun_has_a_barrel_out_in_front() {
        for weapon in [Weapon::SemiAuto, Weapon::DoubleRifle, Weapon::Tranquiliser] {
            let parts = parts(weapon);
            let front = parts
                .iter()
                .map(|part| match part.shape {
                    Shape::Block(size) => part.at.z - size.z * 0.5,
                    Shape::Tube(_, length) => part.at.z - length * 0.5,
                })
                .fold(0.0, f32::min);
            assert!(front < -0.7, "{}: muzzle at {front}", weapon.name());
        }
    }
}
