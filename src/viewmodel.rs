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
            // `--demo` is the exception: it frames an animal *to* show the gun
            // in use.
            shown: !vantage || crate::devtools::has_flag("--demo"),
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

/// The arrow on the bow's string: there while one is nocked, and drawn back
/// with the string.
#[derive(Component)]
struct NockedArrow;

/// One half of the bow's string, from a limb tip to the nock: +1 the upper,
/// −1 the lower.
#[derive(Component)]
struct BowString(f32);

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
    /// The bow: 0 the string at rest to 1 at full draw.
    draw: f32,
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
                (build_guns.run_if(no_gun_yet), hold_the_gun, draw_the_bow)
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
    /// The dart's fletching, and the arrows'.
    Dart,
    /// The bow's leather grip.
    Leather,
    /// Its string.
    Cord,
    /// Its limbs: lighter laminated wood than a stock, so they read against
    /// shaded grass.
    Limb,
    /// An arrow's shaft: pale ash.
    Ash,
    /// The double's barrels: blued steel a shade lighter than the action,
    /// so the pair catch the light apart.
    Blued,
}

/// Every finish, in declaration order: what a part's finish indexes.
const FINISHES: [Finish; 11] = [
    Finish::Wood,
    Finish::Steel,
    Finish::Brass,
    Finish::Paint,
    Finish::Bright,
    Finish::Dart,
    Finish::Leather,
    Finish::Cord,
    Finish::Limb,
    Finish::Ash,
    Finish::Blued,
];

/// A part: a shape, where it sits in the gun's frame (−Z down the barrel),
/// how it is turned there, and its finish. Cylinders are given along the
/// barrel.
struct Part {
    shape: Shape,
    at: Vec3,
    turn: Quat,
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
        turn: Quat::IDENTITY,
        finish,
    }
}

const fn tube(radius: f32, length: f32, at: Vec3, finish: Finish) -> Part {
    Part {
        shape: Shape::Tube(radius, length),
        at,
        turn: Quat::IDENTITY,
        finish,
    }
}

impl Part {
    fn turned(self, turn: Quat) -> Self {
        Self { turn, ..self }
    }
}

/// The bow, in its own frame: the grip at the origin, the limbs up and down
/// +Y and −Y, the arrow along −Z towards the target and the string behind
/// the grip on +Z. A 1.4 m hunting bow, so held at arm's length its limbs
/// run off the top and bottom of the screen, which is how a bow looks from
/// behind it.
pub mod bow {
    use bevy::prelude::Vec3;

    /// Where each limb tip is, the upper one; the lower is its mirror.
    pub const TIP: Vec3 = Vec3::new(0.0, 0.70, 0.17);
    /// How far behind the grip the nock comes at full draw. Short of a real
    /// archer's anchor at the cheek, on purpose: drawn all the way, the nock
    /// and the fletching are behind the eye and the arrow is a pipe across
    /// the bottom of the screen. Here the orange vanes stay in view.
    pub const DRAW: f32 = 0.38;
    /// Where the arrow rides: on the shelf, just left of the riser.
    pub const SHELF: Vec3 = Vec3::new(-0.02, 0.035, 0.0);
    /// Segments per limb.
    pub const SEGMENTS: usize = 6;

    /// A point along the upper limb, `s` 0 at the riser to 1 at the tip.
    /// The limb sweeps back towards the archer as it goes: a braced bow is
    /// a D with the string as its upright.
    pub fn limb(s: f32) -> Vec3 {
        let s = s.clamp(0.0, 1.0);
        Vec3::new(0.0, 0.11 + s * (TIP.y - 0.11), TIP.z * s * s)
    }

    /// Where the nock — the middle of the string — is at `draw`, 0 at rest
    /// to 1 full.
    pub fn nock(draw: f32) -> Vec3 {
        Vec3::new(SHELF.x, SHELF.y, TIP.z + DRAW * draw.clamp(0.0, 1.0))
    }
}

/// The bow's fixed parts: the riser and grip, the shelf, and the limbs as a
/// chain of tapering segments. The string and the nocked arrow move, and are
/// built apart from these.
fn bow_parts() -> Vec<Part> {
    use Finish::*;
    let v = Vec3::new;
    let mut parts = vec![
        block(v(0.030, 0.25, 0.045), v(0.0, 0.0, -0.004), Wood),
        block(v(0.036, 0.10, 0.052), v(0.0, -0.035, -0.004), Leather),
        block(
            v(0.012, 0.008, 0.030),
            v(-0.018, bow::SHELF.y - 0.009, 0.0),
            Wood,
        ),
    ];
    for side in [1.0f32, -1.0] {
        for segment in 0..bow::SEGMENTS {
            let s0 = segment as f32 / bow::SEGMENTS as f32;
            let s1 = (segment + 1) as f32 / bow::SEGMENTS as f32;
            let flip = Vec3::new(1.0, side, 1.0);
            let (a, b) = (bow::limb(s0) * flip, bow::limb(s1) * flip);
            let width = 0.034 - 0.018 * (s0 + s1) * 0.5;
            let along = b - a;
            parts.push(
                block(v(width, along.length() + 0.004, 0.012), (a + b) * 0.5, Limb)
                    .turned(Quat::from_rotation_arc(Vec3::Y, along.normalize())),
            );
        }
    }
    parts
}

/// The arrow on the string, in its own frame: the tip at the origin and the
/// shaft back along +Z, like the arrows in flight.
fn nocked_arrow() -> Vec<Part> {
    use Finish::*;
    let length = crate::arrows::ARROW_LENGTH;
    let mut parts = vec![
        tube(
            0.0035,
            length - 0.05,
            Vec3::new(0.0, 0.0, 0.05 + (length - 0.05) * 0.5),
            Ash,
        ),
        // The broadhead, a flat steel blade either side.
        block(
            Vec3::new(0.022, 0.002, 0.05),
            Vec3::new(0.0, 0.0, 0.025),
            Steel,
        ),
        block(
            Vec3::new(0.002, 0.016, 0.05),
            Vec3::new(0.0, 0.0, 0.025),
            Steel,
        ),
    ];
    for vane in 0..3 {
        let turn = Quat::from_rotation_z(vane as f32 * std::f32::consts::TAU / 3.0);
        parts.push(
            block(
                Vec3::new(0.0015, 0.014, 0.09),
                turn * Vec3::new(0.0, 0.0105, length - 0.07),
                Dart,
            )
            .turned(turn),
        );
    }
    parts
}

/// How the bow model sits in the hands, against the guns' hold: further out
/// and left, at arm's length, with the arrow under the line of sight, and
/// canted so its top leans right, the way a hunter holds one.
fn bow_in_hand() -> Transform {
    Transform::from_xyz(-0.30, 0.09, -0.40).with_rotation(Quat::from_rotation_z(-0.42))
}

/// A unit cylinder along Y, laid from `from` to `to`: a length of string.
fn strand(from: Vec3, to: Vec3) -> Transform {
    let along = to - from;
    Transform {
        translation: (from + to) * 0.5,
        rotation: Quat::from_rotation_arc(Vec3::Y, along.normalize_or(Vec3::Y)),
        scale: Vec3::new(1.0, along.length().max(1e-4), 1.0),
    }
}

/// The double rifle's barrels: Andrew's 0.6 m, breech to muzzle.
pub const DOUBLE_BARREL: f32 = 0.60;
/// Their outside radius: a big-bore pair, fat enough to read as two.
const DOUBLE_BORE: f32 = 0.0165;
/// Centre to centre: just apart, so a line of shade runs down between them.
const DOUBLE_SPACING: f32 = 0.036;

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
        // Andrew, 2026-12-14: "two barrels side by side like an old stage
        // coach shotgun but with longer barrels, 0.6 m in length." So the
        // coach gun's silhouette — two fat tubes you can tell apart, twin
        // hammers either side of the action, a short splinter forend, a
        // band holding the muzzles — on [`DOUBLE_BARREL`] of barrel. The
        // first version's barrels touched under a rib laid over the
        // valley between them, and on screen read as one dark slab.
        Weapon::DoubleRifle => {
            let breech = -0.19;
            let middle = breech - DOUBLE_BARREL * 0.5;
            let muzzle = breech - DOUBLE_BARREL;
            let mut parts = vec![
                // Stock, wrist and action.
                block(v(0.05, 0.085, 0.34), v(0.0, -0.04, 0.13), Wood),
                block(v(0.064, 0.066, 0.13), v(0.0, -0.008, -0.125), Steel),
                // The splinter forend under the barrels' back third.
                block(v(0.044, 0.032, 0.20), v(0.0, -0.030, breech - 0.11), Wood),
                // A trigger guard under the action.
                block(v(0.008, 0.03, 0.07), v(0.0, -0.055, -0.10), Steel),
            ];
            for side in [-1.0, 1.0] {
                let x = side * DOUBLE_SPACING * 0.5;
                parts.push(tube(DOUBLE_BORE, DOUBLE_BARREL, v(x, 0.008, middle), Blued));
                // The muzzle face, a touch proud and brighter, so the two
                // ends read as two.
                parts.push(tube(
                    DOUBLE_BORE * 1.06,
                    0.012,
                    v(x, 0.008, muzzle + 0.006),
                    Bright,
                ));
                // An exposed hammer each side, cocked back: the coach gun's
                // signature on screen.
                parts.push(
                    block(v(0.010, 0.040, 0.016), v(x * 1.15, 0.034, -0.085), Steel)
                        .turned(Quat::from_rotation_x(0.5)),
                );
            }
            // The rib sunk into the valley between the barrels rather than
            // laid over it, the band holding the muzzles together, and the
            // bead.
            parts.extend([
                block(
                    v(0.006, 0.006, DOUBLE_BARREL),
                    v(0.0, 0.008 + DOUBLE_BORE * 0.62, middle),
                    Steel,
                ),
                block(
                    v(DOUBLE_SPACING + DOUBLE_BORE * 2.1, DOUBLE_BORE * 2.1, 0.022),
                    v(0.0, 0.008, muzzle + 0.05),
                    Steel,
                ),
                block(
                    v(0.006, 0.006, 0.006),
                    v(0.0, 0.008 + DOUBLE_BORE * 0.62 + 0.006, muzzle + 0.01),
                    Brass,
                ),
            ]);
            parts
        }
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
        Weapon::Bow => bow_parts(),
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
            Finish::Leather => (Color::srgb(0.16, 0.10, 0.06), 0.0, 0.8),
            Finish::Cord => (Color::srgb(0.86, 0.84, 0.76), 0.0, 0.7),
            Finish::Limb => (Color::srgb(0.62, 0.40, 0.18), 0.0, 0.45),
            Finish::Ash => (Color::srgb(0.80, 0.70, 0.52), 0.0, 0.6),
            Finish::Blued => (Color::srgb(0.20, 0.21, 0.24), 0.75, 0.30),
        };
        materials.add(StandardMaterial {
            base_color: colour,
            metallic,
            perceptual_roughness: roughness,
            ..default()
        })
    };
    let finishes = FINISHES.map(&mut finish);
    let material = |finish: Finish| finishes[finish as usize].clone();
    // The bow's string: a unit length, stretched to fit.
    let cord = meshes.add(Cylinder::new(0.0016, 1.0).mesh().resolution(5));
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
    let mut pieces = |commands: &mut Commands, parent: Entity, parts: Vec<Part>| {
        for part in parts {
            let piece = commands
                .spawn((
                    Mesh3d(mesh(&part.shape)),
                    MeshMaterial3d(material(part.finish)),
                    Transform::from_translation(part.at)
                        .with_rotation(part.turn * along(&part.shape)),
                    NotShadowCaster,
                ))
                .id();
            commands.entity(parent).add_child(piece);
        }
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
    for weapon in [
        Weapon::SemiAuto,
        Weapon::DoubleRifle,
        Weapon::Tranquiliser,
        Weapon::Bow,
    ] {
        let model = commands
            .spawn((
                GunModel(weapon),
                if weapon == Weapon::Bow {
                    bow_in_hand()
                } else {
                    Transform::default()
                },
                Visibility::Hidden,
                Name::new(weapon.name()),
            ))
            .id();
        commands.entity(root).add_child(model);
        pieces(&mut commands, model, parts(weapon));
        if weapon == Weapon::Tranquiliser {
            let dart = commands
                .spawn((LoadedDart, Transform::default(), Visibility::default()))
                .id();
            commands.entity(model).add_child(dart);
            pieces(&mut commands, dart, dart_in_the_breech().into());
        }
        if weapon == Weapon::Bow {
            let arrow = commands
                .spawn((NockedArrow, Transform::default(), Visibility::default()))
                .id();
            commands.entity(model).add_child(arrow);
            pieces(&mut commands, arrow, nocked_arrow());
            // The string, in two halves that meet at the nock: laid each
            // frame by `draw_the_bow`.
            for side in [1.0, -1.0] {
                let strand = commands
                    .spawn((
                        BowString(side),
                        Mesh3d(cord.clone()),
                        MeshMaterial3d(material(Finish::Cord)),
                        Transform::default(),
                        NotShadowCaster,
                    ))
                    .id();
                commands.entity(model).add_child(strand);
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
    sway: Res<crate::aim::AimSway>,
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
        // A dart is a cough next to a rifle's kick, and an arrow leaving the
        // string is barely a jolt.
        state.kick = match weapon {
            Weapon::SemiAuto | Weapon::DoubleRifle => 1.0,
            Weapon::Tranquiliser => 0.45,
            Weapon::Bow => 0.3,
        };
    }
    state.last = Some(now);
    state.kick *= (-12.0 * dt).exp();
    // A bow is not lowered to nock the next arrow: it stays up, and the
    // string is drawn again (`draw_the_bow`).
    let lowered_target = if armoury.reloading_for > 0.0 && weapon != Weapon::Bow {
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

    // The aim's sway turns the whole hold about the eye, as it turns the
    // shot, so the barrel points where the round will go.
    *transform = Transform::from_rotation(sway.rotation()).mul_transform(hold(
        &params,
        state.kick,
        state.lowered,
        state.stride,
        pace,
    ));
}

/// How far the string is drawn this frame, from `draw` last frame: back to
/// rest the moment an arrow leaves it, and with the next one nocked, drawn
/// smoothly to full — most of the way in a fifth of a second, inside the
/// 0.3 s an arrow takes to nock. Pure, for the test.
pub fn draw_towards(draw: f32, nocked: bool, dt: f32) -> f32 {
    if nocked {
        draw + (1.0 - draw) * (12.0 * dt).min(1.0)
    } else {
        0.0
    }
}

/// The arrow on the bow's string.
type OnTheString<'w, 's> = Query<
    'w,
    's,
    (&'static mut Transform, &'static mut Visibility),
    (With<NockedArrow>, Without<BowString>),
>;

/// The bow's moving parts: the arrow on the string while one is nocked, and
/// the string drawn back with it.
fn draw_the_bow(
    time: Res<Time>,
    hunt: Res<Hunt>,
    armoury: Res<Armoury>,
    mut state: ResMut<Hold>,
    mut strings: Query<(&BowString, &mut Transform), Without<NockedArrow>>,
    mut arrow: OnTheString,
) {
    let nocked = hunt.weapon() == Weapon::Bow && armoury.rounds > 0 && armoury.reloading_for <= 0.0;
    state.draw = draw_towards(state.draw, nocked, time.delta_secs());
    let nock = bow::nock(state.draw);
    for (side, mut transform) in &mut strings {
        let tip = bow::TIP * Vec3::new(1.0, side.0, 1.0);
        *transform = strand(tip, nock);
    }
    for (mut transform, mut visibility) in &mut arrow {
        // The arrow's own frame has its tip at the origin; its nock, on the
        // string, is an arrow's length behind.
        transform.translation = nock - Vec3::Z * crate::arrows::ARROW_LENGTH;
        *visibility = if nocked {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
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

    /// Andrew, 2026-12-14: the double has "two barrels side by side like an
    /// old stage coach shotgun but with longer barrels, 0.6m in length".
    /// Two tubes of exactly that length, level with each other, apart from
    /// left to right and not merged into one.
    #[test]
    fn the_double_is_a_side_by_side_on_six_tenths_of_a_metre() {
        let barrels: Vec<(f32, Vec3)> = parts(Weapon::DoubleRifle)
            .iter()
            .filter_map(|part| match part.shape {
                Shape::Tube(_, length) if length > 0.3 => Some((length, part.at)),
                _ => None,
            })
            .collect();
        assert_eq!(barrels.len(), 2, "two barrels, got {barrels:?}");
        let ((a_len, a), (b_len, b)) = (barrels[0], barrels[1]);
        assert!((a_len - 0.6).abs() < 1e-4 && (b_len - 0.6).abs() < 1e-4);
        assert!(
            (a.y - b.y).abs() < 1e-4 && (a.z - b.z).abs() < 1e-4,
            "side by side"
        );
        assert!(
            (a.x - b.x).abs() > DOUBLE_BORE * 2.0,
            "two tubes you can tell apart"
        );
    }

    /// The bow reads as a bow: limbs running well above and below the grip
    /// and sweeping back to tips behind it, the string at rest behind the
    /// grip and drawn further back, and the nocked arrow's head out past the
    /// riser at full draw. Held at arm's length, further out than a stock.
    #[test]
    fn the_bow_is_a_bow_and_its_string_draws_back() {
        let limbs = bow_parts();
        let top = limbs.iter().map(|part| part.at.y).fold(f32::MIN, f32::max);
        let bottom = limbs.iter().map(|part| part.at.y).fold(f32::MAX, f32::min);
        assert!(top > 0.6 && bottom < -0.6, "limbs {bottom}..{top}");
        assert!(bow::limb(1.0).z > bow::limb(0.0).z + 0.1, "tips sweep back");

        let rest = bow::nock(0.0);
        let full = bow::nock(1.0);
        assert!(rest.z > 0.1, "a braced string is behind the grip");
        assert!(full.z > rest.z + 0.3, "and draws well back");
        let head = full.z - crate::arrows::ARROW_LENGTH;
        assert!(
            head < -0.05 && head > -0.4,
            "the head out past the riser: {head}"
        );
        assert!(
            bow_in_hand().translation.z < -0.2,
            "out at arm's length, not at the shoulder"
        );

        // Back to rest the moment it is loosed; drawn most of the way
        // within the 0.3 s the next arrow takes.
        assert_eq!(draw_towards(1.0, false, 0.016), 0.0);
        let mut draw = 0.0;
        for _ in 0..12 {
            draw = draw_towards(draw, true, 1.0 / 60.0);
        }
        assert!(draw > 0.85, "drawn to {draw} after 0.2 s");
        assert!(draw <= 1.0);
    }
}
