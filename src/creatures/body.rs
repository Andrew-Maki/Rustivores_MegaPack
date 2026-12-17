//! Procedural creature geometry.
//!
//! A creature is built from tapered tubes — torso, neck, head, tail segments
//! and limb bones — each a separate mesh so it can be a separate entity and be
//! rotated at its joint. That is the whole reason these are not merged the way
//! a palm's eleven fronds are: the plant never moves, and an animal is nothing
//! but movement.
//!
//! Dimensions come in as arguments rather than being baked in, so the dev panel
//! can reshape an animal without a recompile, and so a second species is a
//! different set of numbers rather than a different mesh generator.
//!
//! Triangle budget is deliberately small. Twelve sides and a handful of rings
//! puts a whole animal under a thousand triangles — at the ranges this game is
//! played at, the silhouette is what carries, and the sides are there for the
//! skin pattern rather than the shape.
//!
//! Every part grows along local **+Z** and is placed by a `Mat4`, the same
//! convention `plants::add_frond` uses. Limbs are rotated to hang downward at
//! build time so that a joint rotation about X swings them the way a leg
//! swings.

use bevy::prelude::*;

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use crate::creatures::skin::{Region, Skin};
use crate::util::{hash3, unit};
use crate::world::plants::MeshBuilder;

/// Sides around a tube.
///
/// Twelve, not the six the silhouette alone needed: since 2026-12-07 the
/// skin pattern is painted per vertex, and six vertices round a body cannot
/// carry a flank stripe — the first screenshot of one was a blue-grey smear
/// over the whole side. Still under a thousand triangles an animal.
const SIDES: usize = 12;

/// Torso profile, as fractions of `body_radius`: thickness at the hips, at the
/// shoulder, and how much the ribcage swells between them.
const TORSO_HIP: f32 = 0.86;
const TORSO_SHOULDER: f32 = 0.72;
const TORSO_BULGE: f32 = 0.34;

/// Radius of a tapered, bulging tube at `t` along its length.
///
/// Shared by the mesh and by [`torso_radius`] so there is exactly one answer to
/// "how far out is the surface here". Limbs are positioned against it: an arm
/// attached inside that radius is swallowed by the body and simply does not
/// appear, which is how the Allosaurus lost its forelimbs the first time.
fn profile(base: f32, tip: f32, bulge: f32, t: f32) -> f32 {
    (base + (tip - base) * t) * (1.0 + bulge * (t * PI).sin())
}

/// How far the torso's surface sits from its axis, `t` of the way from hips to
/// shoulder.
pub fn torso_radius(body_radius: f32, t: f32) -> f32 {
    body_radius * profile(TORSO_HIP, TORSO_SHOULDER, TORSO_BULGE, t)
}

/// A tapered, capped tube grown along local +Z and placed by `transform`,
/// painted by `skin` as part of `region`.
///
/// `bulge` shapes the profile along its length: 0 is a straight cone, higher
/// values swell the middle, which is what turns a tube into a ribcage.
///
/// Texture coordinates are in **metres of hide over the skin's tile**, so a
/// scale is the same size on a toe as on a flank; around the tube the repeat
/// is rounded to a whole number so the pattern closes on itself. The seam
/// needs its own column of vertices for that — the last face would otherwise
/// run the texture backwards — and [`MeshBuilder::build_welded`] shares their
/// normals so the seam does not show as a crease.
#[allow(clippy::too_many_arguments)]
fn tube(
    builder: &mut MeshBuilder,
    transform: Mat4,
    length: f32,
    base_radius: f32,
    tip_radius: f32,
    bulge: f32,
    rings: usize,
    skin: &Skin,
    region: Region,
) {
    let mean = profile(base_radius, tip_radius, bulge, 0.5);
    let around = (TAU * mean / skin.tile).round().max(1.0);
    let along = length / skin.tile;
    let paint = |angle: f32, ring: usize, side: usize| skin.colour(region, angle, ring, side);

    let mut previous: Option<Vec<u32>> = None;
    let base_cap = builder.push_painted(
        transform.transform_point3(Vec3::ZERO),
        Vec2::new(0.0, 0.0),
        paint(-FRAC_PI_2, 0, 0),
    );

    for ring in 0..=rings {
        let t = ring as f32 / rings as f32;
        // Swell through the middle, so the profile is a spindle rather than a
        // cone. Without this a torso reads as a traffic bollard.
        let radius = profile(base_radius, tip_radius, bulge, t);

        // One more vertex than there are sides: the seam twin.
        let row: Vec<u32> = (0..=SIDES)
            .map(|s| {
                // The twin's angle is the first vertex's, not TAU: sin(TAU)
                // is not quite zero, and the weld matches exact positions.
                let angle = (s % SIDES) as f32 / SIDES as f32 * TAU;
                let local = Vec3::new(angle.cos() * radius, angle.sin() * radius, t * length);
                builder.push_painted(
                    transform.transform_point3(local),
                    Vec2::new(s as f32 / SIDES as f32 * around, t * along),
                    paint(angle, ring, s % SIDES),
                )
            })
            .collect();

        match &previous {
            None => {
                // Clockwise seen from +Z, so the base faces back down -Z.
                // It was wound the other way until 2026-12-11 and faced into
                // the tube; nothing had checked a cap until the hump did.
                for s in 0..SIDES {
                    builder.tri(base_cap, row[s + 1], row[s]);
                }
            }
            Some(prev) => {
                for s in 0..SIDES {
                    builder.quad(prev[s], prev[s + 1], row[s + 1], row[s]);
                }
            }
        }
        previous = Some(row);
    }

    if let Some(last) = previous {
        let tip = builder.push_painted(
            transform.transform_point3(Vec3::new(0.0, 0.0, length)),
            Vec2::new(0.0, along),
            paint(FRAC_PI_2, rings, 0),
        );
        for s in 0..SIDES {
            builder.tri(tip, last[s], last[s + 1]);
        }
    }
}

/// Grows a part downward instead of forward: maps local +Z onto world -Y.
fn hanging() -> Mat4 {
    Mat4::from_rotation_x(FRAC_PI_2)
}

/// The torso, grown forward along +Z from the hips.
///
/// This is the creature's root mesh, so its origin is the pivot the whole
/// animal turns and bobs around.
pub fn torso(length: f32, radius: f32, skin: &Skin) -> Mesh {
    let mut builder = MeshBuilder::new();
    // Tapering from shoulder to hip, with a swollen middle for the ribcage.
    // Eight rings rather than the five the silhouette needs, because the
    // stripe and the patches are painted per ring and five was too coarse
    // to break a stripe up.
    tube(
        &mut builder,
        Mat4::IDENTITY,
        length,
        radius * TORSO_HIP,
        radius * TORSO_SHOULDER,
        TORSO_BULGE,
        8,
        skin,
        Region::Torso,
    );
    builder.build_welded()
}

/// The neck, grown forward from the shoulder.
pub fn neck(length: f32, radius: f32, skin: &Skin) -> Mesh {
    let mut builder = MeshBuilder::new();
    tube(
        &mut builder,
        Mat4::IDENTITY,
        length,
        radius,
        radius * 0.62,
        0.10,
        4,
        skin,
        Region::Neck,
    );
    builder.build_welded()
}

/// Skull profile, as fractions of the head radius: the snout's thickness and
/// how much the skull swells behind the eye.
const SKULL_TIP: f32 = 0.44;
const SKULL_BULGE: f32 = 0.16;
/// The lower jaw: its length as a share of the skull's, and its thickness at
/// the hinge and at the chin, as fractions of the head radius.
const JAW_LENGTH: f32 = 0.86;
const JAW_BASE: f32 = 0.40;
const JAW_TIP: f32 = 0.20;

/// Where the lower jaw hangs, in the head's own space, `gape` radians open.
///
/// One function because two meshes are placed by it — the jaw and the lower
/// row of teeth — and a tooth row that disagreed with its jaw would float in
/// the open mouth, which is the limb-length bug again in a new place.
fn jaw_transform(radius: f32, gape: f32) -> Mat4 {
    // A positive X rotation pitches +Z downward: the mouth opens down.
    Mat4::from_translation(Vec3::new(0.0, -radius * 0.42, 0.0)) * Mat4::from_rotation_x(gape)
}

/// The head: a tapered skull with a lower jaw hung under it, `gape` radians
/// open.
///
/// Two tubes rather than one, because an open mouth is most of what makes a
/// predator read as a predator in silhouette. A carnivore's hangs wide open at
/// all times — DESIGN.md, "a carnivore shows its teeth, always" — and a
/// herbivore's is all but shut, so the difference survives to ranges where
/// the teeth themselves are below a pixel.
pub fn head(length: f32, radius: f32, gape: f32, skin: &Skin) -> Mesh {
    let mut builder = MeshBuilder::new();

    // Skull: deepest behind the eye, tapering to the snout.
    tube(
        &mut builder,
        Mat4::IDENTITY,
        length,
        radius,
        radius * SKULL_TIP,
        SKULL_BULGE,
        3,
        skin,
        Region::Head,
    );

    tube(
        &mut builder,
        jaw_transform(radius, gape),
        length * JAW_LENGTH,
        radius * JAW_BASE,
        radius * JAW_TIP,
        0.0,
        2,
        skin,
        Region::Jaw,
    );

    builder.build_welded()
}

/// Teeth per side, in the upper and the lower jaw.
const UPPER_TEETH: usize = 7;
const LOWER_TEETH: usize = 6;
/// How long a tooth is, as a share of the skull's radius where it grows. Far
/// longer than life on purpose: at 40 m a real tooth is a pixel, and the whole
/// point of these is to be seen.
const TOOTH_LENGTH: f32 = 0.75;

/// One tooth: a three-sided spike from `base` along `direction`, placed by
/// `transform`. Three triangles, so a full mouth is under a hundred.
fn tooth(builder: &mut MeshBuilder, transform: Mat4, base: Vec3, direction: Vec3, length: f32) {
    let width = length * 0.30;
    // Two axes square to the spike, to spread its base on.
    let side = direction.any_orthonormal_vector();
    let across = direction.cross(side);
    let corners: Vec<u32> = (0..3)
        .map(|k| {
            let angle = k as f32 / 3.0 * TAU;
            let at = base + (side * angle.cos() + across * angle.sin()) * width;
            builder.push(
                transform.transform_point3(at),
                Vec2::new(k as f32 / 3.0, 0.0),
            )
        })
        .collect();
    let tip = builder.push(
        transform.transform_point3(base + direction * length),
        Vec2::new(0.5, 1.0),
    );
    for k in 0..3 {
        builder.tri(corners[k], corners[(k + 1) % 3], tip);
    }
}

/// A carnivore's teeth, in the head's own space, for a head built by [`head`]
/// with the same three numbers.
///
/// A separate mesh rather than part of the head, because they are a separate
/// *colour*: pale against a dark hide is what lets them read at all. The upper
/// row hangs from the skull's underside, the lower stands up from the jaw and
/// is placed by the same [`jaw_transform`], so the two always frame the open
/// mouth whatever the gape slider says.
pub fn teeth(length: f32, radius: f32, gape: f32) -> Mesh {
    let mut builder = MeshBuilder::new();
    let skull = |t: f32| profile(radius, radius * SKULL_TIP, SKULL_BULGE, t);

    // The teeth root inside the tube's surface, so no gap shows at the gum:
    // 0.8 of the radius is inside any tube of six sides or more.
    for row in 0..UPPER_TEETH {
        let t = 0.28 + 0.64 * row as f32 / (UPPER_TEETH - 1) as f32;
        let r = skull(t);
        for sign in [-1.0, 1.0] {
            tooth(
                &mut builder,
                Mat4::IDENTITY,
                Vec3::new(sign * 0.40 * r, -0.80 * r, t * length),
                Vec3::NEG_Y,
                r * TOOTH_LENGTH,
            );
        }
    }

    let jaw = jaw_transform(radius, gape);
    let jaw_length = length * JAW_LENGTH;
    for row in 0..LOWER_TEETH {
        let t = 0.30 + 0.62 * row as f32 / (LOWER_TEETH - 1) as f32;
        let r = profile(radius * JAW_BASE, radius * JAW_TIP, 0.0, t);
        // Sized off the skull above rather than the slender jaw, so the two
        // rows match and the bottom one is not a row of pins.
        let length = skull(t * JAW_LENGTH) * TOOTH_LENGTH * 0.85;
        for sign in [-1.0, 1.0] {
            tooth(
                &mut builder,
                jaw,
                Vec3::new(sign * 0.45 * r, 0.80 * r, t * jaw_length),
                Vec3::Y,
                length,
            );
        }
    }

    builder.build()
}

/// One tail segment, grown backward along -Z.
pub fn tail_segment(length: f32, radius: f32, tip_radius: f32, segment: u8, skin: &Skin) -> Mesh {
    let mut builder = MeshBuilder::new();
    tube(
        &mut builder,
        Mat4::from_rotation_y(PI),
        length,
        radius,
        tip_radius,
        0.0,
        4,
        skin,
        Region::Tail(segment),
    );
    builder.build_welded()
}

/// One limb bone, hanging downward from its joint.
pub fn limb_segment(length: f32, radius: f32, tip_radius: f32, skin: &Skin) -> Mesh {
    let mut builder = MeshBuilder::new();
    tube(
        &mut builder,
        hanging(),
        length,
        radius,
        tip_radius,
        0.12,
        2,
        skin,
        Region::Limb,
    );
    builder.build_welded()
}

/// A foot: a short wedge forward from the ankle, so the animal stands on
/// something that reads as toes rather than a stump.
pub fn foot(length: f32, radius: f32, skin: &Skin) -> Mesh {
    let mut builder = MeshBuilder::new();
    tube(
        &mut builder,
        Mat4::from_translation(Vec3::new(0.0, radius * 0.4, 0.0)),
        length,
        radius,
        radius * 0.55,
        0.0,
        2,
        skin,
        Region::Foot,
    );
    builder.build_welded()
}

/// A distinguishing feature beyond the tube body plan.
///
/// The tube plan gives every animal the same outline — a spindle on legs with
/// a head at one end and a tail at the other — and at 150 m that outline is
/// all a hunter sees. A crest, a frill or a row of plates is what turns "a
/// dinosaur" into *that* dinosaur at a range where the skin is a blur, so each
/// of these is sized for silhouette first and anatomy second.
///
/// Sizes are in metres, as fields rather than constants, so the dev panel can
/// grow a horn without a recompile.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Ornament {
    /// A hollow tube crest swept back from the skull (Parasaurolophus).
    Crest { length: f32 },
    /// One horn on the snout (Ceratosaurus, Triceratops).
    NoseHorn { length: f32 },
    /// A pair of horns over the eyes, pointing forward (Triceratops).
    BrowHorns { length: f32 },
    /// A bony shield rising behind the skull (Triceratops).
    Frill { radius: f32 },
    /// A long shield swept far back over the neck, `length` from the back of
    /// the skull to its rim and `width` across (Chasmosaurus). Where a
    /// Triceratops's frill is a round disc standing up behind the head, this
    /// one lies back along the neck, half again as long as it is wide: the
    /// silhouette that tells the two ceratopsians apart at range.
    LongFrill { length: f32, width: f32 },
    /// A tall thin sail along the back (Spinosaurus); `height` above the back.
    Sail { height: f32 },
    /// A row of upright plates along the back, alternating sides (Stegosaurus;
    /// Ankylosaurus with a low height as armour).
    Plates { count: u32, height: f32 },
    /// A bony club at the tail tip (Ankylosaurus).
    TailClub { radius: f32 },
    /// Spikes at the tail tip (Stegosaurus's thagomizer): two pairs, pointing out and back.
    TailSpikes { length: f32 },
    /// A thick dome on top of the skull (Pachycephalosaurus).
    Dome { radius: f32 },
    /// A pair of long tusks curving out, down and up from the upper jaw
    /// (mammoth; a boar's are short).
    Tusks { length: f32 },
    /// A trunk hanging from the snout and curling forward at the tip (mammoth).
    Trunk { length: f32 },
    /// A pair of antlers, branching up and out from the top of the skull;
    /// `span` is tip-to-tip width.
    Antlers { span: f32 },
    /// A hump over the shoulders, rising `height` above the back (bison,
    /// mammoth, Megaloceros, muskox).
    Hump { height: f32 },
    /// Two long sabre canines hanging from the upper jaw (Smilodon).
    SabreTeeth { length: f32 },
    /// A pair of horns sweeping out sideways from the skull then up (bison; muskox).
    CurvedHorns { length: f32 },
    /// One great horn on the forehead (Elasmotherium; a woolly rhino adds a
    /// small one behind its NoseHorn).
    ForeheadHorn { length: f32 },
    /// A pair of ears standing up at the back of the skull.
    Ears { size: f32 },
    /// A skirt of long shaggy hair hanging under the neck and chest, `length` long.
    Shag { length: f32 },
}

/// Which bone an ornament rides on; its mesh is in that bone's local space.
///
/// An ornament is a separate mesh on the bone rather than part of the bone's
/// own mesh so that a species is a list of extras on the shared body plan —
/// the head, torso and tail generators never learn what a Triceratops is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrnamentOn {
    Head,
    Torso,
    TailTip,
}

/// Which material: the animal's own hide (painted mesh), the ivory used for
/// teeth, or antler (both unpainted meshes).
///
/// Horn is pale for the same reason teeth are: against a dark hide it is what
/// reads at range. And it is unpainted because a mesh is either painted on
/// every vertex or on none — the ivory material would multiply a hide colour
/// into itself and turn a horn green. Antler is bone, grey-brown, and its own
/// material (Andrew, 2026-12-14: ivory antlers looked too pale).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrnamentMaterial {
    Hide,
    Horn,
    Antler,
}

/// The body dimensions an ornament is sized and placed against.
///
/// Passed in rather than recomputed, so there is one answer to "where is the
/// skull's surface" — the one the head mesh was built with. A horn placed
/// against a skull that disagreed with it would float above the snout or sink
/// out of sight, the limb-length bug in a new place.
#[derive(Clone, Copy, Debug)]
pub struct OrnamentFrame {
    pub body_length: f32,
    pub body_radius: f32,
    pub head_length: f32,
    /// The skull radius, = body_radius * 0.40 (what mod.rs passes to `head`).
    pub head_radius: f32,
    /// Length of the last tail segment (tail_length / 3).
    pub tail_piece: f32,
    /// Base radius of the last tail segment (body_radius * 0.30); it tapers to body_radius*0.06.
    pub tail_tip_radius: f32,
}

/// The meshes one ornament needs: where each rides, what it is made of, and
/// the mesh.
///
/// A list rather than one mesh, so an ornament that is part hide and part horn
/// can be added later without changing the caller. Every ornament today is
/// one mesh; `Plates` with a count of zero is none at all.
pub fn ornament_meshes(
    ornament: Ornament,
    frame: &OrnamentFrame,
    skin: &Skin,
) -> Vec<(OrnamentOn, OrnamentMaterial, Mesh)> {
    use OrnamentMaterial::{Antler, Hide, Horn};
    let (on, material, builder) = match ornament {
        Ornament::Crest { length } => (OrnamentOn::Head, Hide, crest(frame, length, skin)),
        Ornament::NoseHorn { length } => (OrnamentOn::Head, Horn, nose_horn(frame, length)),
        Ornament::BrowHorns { length } => (OrnamentOn::Head, Horn, brow_horns(frame, length)),
        Ornament::Frill { radius } => (OrnamentOn::Head, Hide, frill(frame, radius, skin)),
        Ornament::LongFrill { length, width } => (
            OrnamentOn::Head,
            Hide,
            long_frill(frame, length, width, skin),
        ),
        Ornament::Sail { height } => (OrnamentOn::Torso, Hide, sail(frame, height, skin)),
        Ornament::Plates { count: 0, .. } => return Vec::new(),
        Ornament::Plates { count, height } => {
            (OrnamentOn::Torso, Hide, plates(frame, count, height, skin))
        }
        Ornament::TailClub { radius } => {
            (OrnamentOn::TailTip, Hide, tail_club(frame, radius, skin))
        }
        Ornament::TailSpikes { length } => (OrnamentOn::TailTip, Horn, tail_spikes(frame, length)),
        Ornament::Dome { radius } => (OrnamentOn::Head, Hide, dome(frame, radius, skin)),
        Ornament::Tusks { length } => (OrnamentOn::Head, Horn, tusks(frame, length)),
        Ornament::Trunk { length } => (OrnamentOn::Head, Hide, trunk(frame, length, skin)),
        Ornament::Antlers { span } => (OrnamentOn::Head, Antler, antlers(frame, span)),
        Ornament::Hump { height } => (OrnamentOn::Torso, Hide, hump(frame, height, skin)),
        Ornament::SabreTeeth { length } => (OrnamentOn::Head, Horn, sabre_teeth(frame, length)),
        Ornament::CurvedHorns { length } => (OrnamentOn::Head, Horn, curved_horns(frame, length)),
        Ornament::ForeheadHorn { length } => (OrnamentOn::Head, Horn, forehead_horn(frame, length)),
        Ornament::Ears { size } => (OrnamentOn::Head, Hide, ears(frame, size, skin)),
        Ornament::Shag { length } => (OrnamentOn::Torso, Hide, shag(frame, length, skin)),
    };
    let mesh = match material {
        Hide => builder.build_welded(),
        Horn | Antler => builder.build(),
    };
    vec![(on, material, mesh)]
}

/// How far the skull's surface sits from its axis, `t` of the way from the
/// back of the skull to the snout — the profile [`head`] builds the skull with.
fn skull_radius(radius: f32, t: f32) -> f32 {
    profile(radius, radius * SKULL_TIP, SKULL_BULGE, t)
}

/// A rotation taking local +Z onto `direction`, with local +Y kept as near
/// world up as it will go.
///
/// Not `Quat::from_rotation_arc`: the shortest arc from +Z to a direction
/// that points backward flips the part over, and the skin paints its darker
/// back onto whatever local +Y is — a crest swept back that way wears its
/// belly on top. Straight up, where "nearest to up" means nothing, local X is
/// kept as world X, which is what lets a plate be flattened in X.
fn aim(direction: Vec3) -> Mat4 {
    let z = direction.normalize();
    let x = Vec3::Y.cross(z).try_normalize().unwrap_or(Vec3::X);
    let y = z.cross(x);
    Mat4::from_cols(x.extend(0.0), y.extend(0.0), z.extend(0.0), Vec4::W)
}

/// Sides around a horn. Six, not the tube's twelve: a horn carries no
/// pattern, and its silhouette is a spike whatever the count.
const HORN_SIDES: usize = 6;

/// One horn: a six-sided cone from `base` along `direction`, unpainted.
///
/// The base is capped, with its own vertices so the cap is not smoothed into
/// the sides — a horn seen from behind, where it meets the skull, would
/// otherwise be a hollow shell. A bigger cousin of [`tooth`].
fn horn(builder: &mut MeshBuilder, base: Vec3, direction: Vec3, length: f32, radius: f32) {
    let direction = direction.normalize();
    let side = direction.any_orthonormal_vector();
    let across = direction.cross(side);
    let rim_at = |k: usize| {
        let angle = k as f32 / HORN_SIDES as f32 * TAU;
        base + (side * angle.cos() + across * angle.sin()) * radius
    };

    let rim: Vec<u32> = (0..HORN_SIDES)
        .map(|k| builder.push(rim_at(k), Vec2::new(k as f32 / HORN_SIDES as f32, 0.0)))
        .collect();
    let tip = builder.push(base + direction * length, Vec2::new(0.5, 1.0));
    for k in 0..HORN_SIDES {
        builder.tri(rim[k], rim[(k + 1) % HORN_SIDES], tip);
    }

    let cap: Vec<u32> = (0..HORN_SIDES)
        .map(|k| builder.push(rim_at(k), Vec2::new(k as f32 / HORN_SIDES as f32, 0.0)))
        .collect();
    let centre = builder.push(base, Vec2::new(0.5, 0.0));
    for k in 0..HORN_SIDES {
        builder.tri(centre, cap[(k + 1) % HORN_SIDES], cap[k]);
    }
}

/// Rings along a blade. Ten, so a sail's arched top edge reads as a curve
/// rather than a roofline.
const BLADE_RINGS: usize = 10;

/// A thin upright blade along local +Z from `span[0]` to `span[1]`, painted as
/// `region`: `edges(z)` gives its foot and its top edge at `z`.
///
/// Not a flattened [`tube`]: a tube's cross-section is symmetric about its
/// axis, so a sail tall enough to read would push as far out of the belly as
/// it stands above the back. A blade's foot can follow the body round inside
/// it while the top does whatever the silhouette needs.
///
/// Four vertices a ring — a slab, slightly narrower along the top edge —
/// painted as the upper flank of the body, clear of the carnivore's flank
/// stripe, which over a whole sail was a single teal sheet.
fn blade(
    builder: &mut MeshBuilder,
    span: [f32; 2],
    thickness: f32,
    edges: impl Fn(f32) -> (f32, f32),
    skin: &Skin,
    region: Region,
) {
    const ANGLES: [f32; 4] = [0.6, 1.2, PI - 1.2, PI - 0.6];
    let half = thickness * 0.5;

    let mut first: Option<[u32; 4]> = None;
    let mut previous: Option<[u32; 4]> = None;
    for ring in 0..=BLADE_RINGS {
        let t = ring as f32 / BLADE_RINGS as f32;
        let z = span[0] + (span[1] - span[0]) * t;
        let (foot, top) = edges(z);
        // Round the slab anticlockwise seen from +Z, the way `tube` goes, so
        // the faces' normals point outward.
        let corners = [
            Vec3::new(half, foot, z),
            Vec3::new(half * 0.5, top, z),
            Vec3::new(-half * 0.5, top, z),
            Vec3::new(-half, foot, z),
        ];
        let row: [u32; 4] = std::array::from_fn(|k| {
            builder.push_painted(
                corners[k],
                Vec2::new(corners[k].y, z) / skin.tile,
                skin.colour(region, ANGLES[k], ring, k),
            )
        });
        if let Some(prev) = previous {
            for k in 0..4 {
                builder.quad(prev[k], prev[(k + 1) % 4], row[(k + 1) % 4], row[k]);
            }
        }
        first.get_or_insert(row);
        previous = Some(row);
    }

    if let (Some(start), Some(end)) = (first, previous) {
        builder.quad(start[3], start[2], start[1], start[0]);
        builder.quad(end[0], end[1], end[2], end[3]);
    }
}

/// Parasaurolophus's crest: a tube swept back and up from the top of the
/// skull, rooted inside the skull so no gap shows where it leaves it.
fn crest(frame: &OrnamentFrame, length: f32, skin: &Skin) -> MeshBuilder {
    let h = frame.head_radius;
    let mut builder = MeshBuilder::new();
    let base = Vec3::new(0.0, h * 0.6, frame.head_length * 0.55);
    tube(
        &mut builder,
        Mat4::from_translation(base) * aim(Vec3::new(0.0, 0.45, -1.0)),
        length,
        h * 0.30,
        h * 0.22,
        0.05,
        4,
        skin,
        Region::Head,
    );
    builder
}

/// One horn standing up and a little forward off the snout.
///
/// Its base is held under the snout's own width, so a long horn on a short
/// face does not sprout from a stump wider than the head.
fn nose_horn(frame: &OrnamentFrame, length: f32) -> MeshBuilder {
    let t = 0.8;
    let r = skull_radius(frame.head_radius, t);
    let mut builder = MeshBuilder::new();
    horn(
        &mut builder,
        Vec3::new(0.0, r * 0.75, frame.head_length * t),
        Vec3::new(0.0, 1.0, 0.3),
        length,
        (length * 0.30).min(r * 0.8),
    );
    builder
}

/// Two horns over the eyes, pointing forward and up the way a Triceratops
/// lowers them at whatever it is about to charge.
fn brow_horns(frame: &OrnamentFrame, length: f32) -> MeshBuilder {
    let t = 0.3;
    let r = skull_radius(frame.head_radius, t);
    let x = frame.head_radius * 0.45;
    // Rooted inside the skull's round top at that offset from the midline,
    // so the horn grows out of the brow rather than hovering beside it.
    let y = (r * r - x * x).max(0.0).sqrt() * 0.85;
    let mut builder = MeshBuilder::new();
    for sign in [-1.0, 1.0] {
        horn(
            &mut builder,
            Vec3::new(sign * x, y, frame.head_length * t),
            Vec3::new(sign * 0.15, 0.45, 1.0),
            length,
            (length * 0.18).min(r * 0.4),
        );
    }
    builder
}

/// How far a frill leans back from upright, in radians.
const FRILL_LEAN: f32 = 0.6;

/// A Triceratops frill: a thick disc behind the skull, leaning back over the
/// neck.
///
/// The disc's axis points back and slightly *down*: a disc is square to its
/// axis, so tilting the axis upward would tip the shield's top forward over
/// the eyes. Raised a third of its radius above the skull's centre, so most of
/// it stands above the head where it makes the silhouette, and the lower rim
/// sits about at the cheeks. The neck enters its back face; from in front, the
/// side a hunter mostly sees it from, that does not show.
fn frill(frame: &OrnamentFrame, radius: f32, skin: &Skin) -> MeshBuilder {
    let h = frame.head_radius;
    let back = Vec3::new(0.0, -FRILL_LEAN.sin(), -FRILL_LEAN.cos());
    let up = Vec3::new(0.0, FRILL_LEAN.cos(), -FRILL_LEAN.sin());
    let thickness = radius * 0.15;
    let centre = Vec3::new(0.0, h * 0.5, frame.head_length * 0.05) + up * radius * 0.35;
    let mut builder = MeshBuilder::new();
    tube(
        &mut builder,
        Mat4::from_translation(centre - back * thickness * 0.5) * aim(back),
        thickness,
        radius,
        radius * 0.9,
        0.0,
        1,
        skin,
        Region::Head,
    );
    builder
}

/// How far a Chasmosaurus's shield leans back from upright, in radians:
/// further than a Triceratops's, so it lies back along the neck rather than
/// standing up behind the head.
const LONG_FRILL_LEAN: f32 = 0.9;
/// How far each half of the shield droops at its outer edge, in radians.
const LONG_FRILL_DROOP: f32 = 0.5;

/// A Chasmosaurus frill: a long oval shield from the back of the skull,
/// swept back and up over the neck, saddled — its two sides drooping from a
/// ridge down the middle.
///
/// Drawn the way the Triceratops's disc is — thick, capped tubes — but as two
/// halves stretched to `length` along the lean, tipped down at their outer
/// edges and meeting along the midline. Flat, it was edge-on from the side
/// and read as a rod behind the head (the first screenshot); the droop puts
/// some of its face into a side view. Its near rim is buried in the top of
/// the skull, so it grows out of the head rather than hanging behind it; its
/// far rim stands over the shoulders.
fn long_frill(frame: &OrnamentFrame, length: f32, width: f32, skin: &Skin) -> MeshBuilder {
    let h = frame.head_radius;
    let back = Vec3::new(0.0, -LONG_FRILL_LEAN.sin(), -LONG_FRILL_LEAN.cos());
    let up = Vec3::new(0.0, LONG_FRILL_LEAN.cos(), -LONG_FRILL_LEAN.sin());
    let thickness = width * 0.07;
    let root = Vec3::new(0.0, h * 0.55, frame.head_length * 0.12);
    let centre = root + up * length * 0.45;
    let mut builder = MeshBuilder::new();
    for side in [-1.0f32, 1.0] {
        // A unit disc stretched in its own plane, `aim(back)` turning its
        // local X across the head and its local Y up the lean, then rolled
        // about that long axis so its outer edge drops (local X is the
        // head's −X, hence the sign).
        tube(
            &mut builder,
            Mat4::from_translation(centre + Vec3::X * side * width * 0.24 - back * thickness * 0.5)
                * aim(back)
                * Mat4::from_rotation_y(side * LONG_FRILL_DROOP)
                * Mat4::from_scale(Vec3::new(width * 0.30, length * 0.5, 1.0)),
            thickness,
            1.0,
            0.92,
            0.0,
            1,
            skin,
            Region::Head,
        );
    }
    builder
}

/// Spinosaurus's sail: a blade along the back, its top arched to stand
/// `height` above the back at mid-torso, its foot well inside the body.
///
/// The ends drop to just under the torso's surface so the sail grows out of
/// the back rather than starting as a cliff. A little fuller than a plain
/// arch, the way the real one is squarer at the shoulders.
fn sail(frame: &OrnamentFrame, height: f32, skin: &Skin) -> MeshBuilder {
    let (length, r) = (frame.body_length, frame.body_radius);
    let span = [length * 0.05, length * 0.95];
    let mut builder = MeshBuilder::new();
    blade(
        &mut builder,
        span,
        height * 0.07,
        |z| {
            let surface = torso_radius(r, z / length);
            let u = (z - span[0]) / (span[1] - span[0]);
            // sin(π) in f32 is a hair below zero, and a negative to a
            // fractional power is NaN.
            let arch = (u * PI).sin().max(0.0).powf(0.7);
            (surface * 0.55, surface * 0.96 + height * arch)
        },
        skin,
        Region::Torso,
    );
    builder
}

/// A row of upright plates along the back, alternating either side of the
/// spine, tallest over the middle of the back.
///
/// Each is a tube stood upright and squashed flat in X, tapering to a point
/// with a swollen middle — a rounded diamond, the Stegosaurus plate. One mesh
/// for the whole row: they never move independently of the back.
fn plates(frame: &OrnamentFrame, count: u32, height: f32, skin: &Skin) -> MeshBuilder {
    let r = frame.body_radius;
    let flat = Mat4::from_scale(Vec3::new(0.15, 1.0, 1.0));
    let mut builder = MeshBuilder::new();
    for i in 0..count {
        let t = if count == 1 {
            0.5
        } else {
            0.08 + 0.87 * i as f32 / (count - 1) as f32
        };
        let surface = torso_radius(r, t);
        let tall = height * ((t * PI).sin() * 0.6 + 0.4);
        let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
        // Rooted just inside the back, and that much longer, so the plate
        // stands its full height clear of it with no gap at the root.
        let root = Vec3::new(sign * r * 0.12, surface * 0.92, t * frame.body_length);
        let length = tall + surface * 0.08;
        tube(
            &mut builder,
            Mat4::from_translation(root) * flat * aim(Vec3::Y),
            length,
            length * 0.2,
            0.0,
            1.5,
            3,
            skin,
            Region::Torso,
        );
    }
    builder
}

/// Fraction of a swollen ornament's widest radius left at its two ends: small,
/// so a club or a dome closes to a rounded end rather than a flat one.
const ROUNDED_END: f32 = 0.3;

/// Ankylosaurus's club: a swollen ellipsoid at the tail tip, wider than it is
/// deep, the way the real one is a pair of bony lobes either side.
fn tail_club(frame: &OrnamentFrame, radius: f32, skin: &Skin) -> MeshBuilder {
    let length = radius * 2.2;
    let centre = Vec3::new(0.0, 0.0, -frame.tail_piece * 0.9);
    let mut builder = MeshBuilder::new();
    tube(
        &mut builder,
        Mat4::from_translation(centre + Vec3::Z * length * 0.5)
            * Mat4::from_scale(Vec3::new(1.3, 1.0, 1.0))
            * aim(Vec3::NEG_Z),
        length,
        radius * ROUNDED_END,
        radius * ROUNDED_END,
        1.0 / ROUNDED_END - 1.0,
        4,
        skin,
        Region::Tail(2),
    );
    builder
}

/// Stegosaurus's thagomizer: two pairs of spikes near the tail tip, splayed
/// out, up and back.
fn tail_spikes(frame: &OrnamentFrame, length: f32) -> MeshBuilder {
    let tail_radius = |s: f32| {
        let tip = frame.body_radius * 0.06;
        frame.tail_tip_radius + (tip - frame.tail_tip_radius) * s
    };
    let mut builder = MeshBuilder::new();
    for along in [0.75, 0.95] {
        let r = tail_radius(along);
        for sign in [-1.0, 1.0] {
            horn(
                &mut builder,
                Vec3::new(sign * r * 0.5, r * 0.3, -frame.tail_piece * along),
                Vec3::new(sign, 0.35, -0.6),
                length,
                length * 0.12,
            );
        }
    }
    builder
}

/// Pachycephalosaurus's dome: a thick round boss on the top of the skull,
/// a little flattened so it reads as part of the head rather than a ball
/// balanced on it.
fn dome(frame: &OrnamentFrame, radius: f32, skin: &Skin) -> MeshBuilder {
    let length = radius * 1.9;
    let centre = Vec3::new(0.0, frame.head_radius * 0.55, frame.head_length * 0.3);
    let mut builder = MeshBuilder::new();
    tube(
        &mut builder,
        Mat4::from_translation(centre - Vec3::Z * length * 0.5)
            * Mat4::from_scale(Vec3::new(1.0, 0.85, 1.0)),
        length,
        radius * ROUNDED_END,
        radius * ROUNDED_END,
        1.0 / ROUNDED_END - 1.0,
        4,
        skin,
        Region::Head,
    );
    builder
}

/// Hermite smoothstep: 0 below `from`, 1 above `to`, an S between.
fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A tapered tube swept along a curved `path`, capped at both ends.
///
/// [`tube`] is straight, and a mammoth is mostly curves: a tusk that is a
/// straight spike reads as a rhino horn stuck in the wrong place. `radius`
/// gives the radius `s` of the way along the path by length; `flat` squashes
/// the cross-section across the path's side axis, which for a part hanging
/// down or standing up is the animal's left-right, so a sabre is a blade
/// rather than a rod.
///
/// The cross-section is carried along by parallel transport — each ring's
/// side axis is the last one's with the new tangent taken out — rather than
/// re-aimed at every ring the way [`aim`] would, because aiming flips the
/// frame over wherever the path passes straight up or down, and a trunk does
/// exactly that. A flipped frame twists the tube into a bow tie.
///
/// Painted with `skin` it is welded hide with a seam twin, like [`tube`];
/// without, it is plain horn.
fn sweep(
    builder: &mut MeshBuilder,
    path: &[Vec3],
    sides: usize,
    radius: impl Fn(f32) -> f32,
    flat: f32,
    paint: Option<(&Skin, Region)>,
) {
    fn put(builder: &mut MeshBuilder, p: Vec3, uv: Vec2, colour: Option<LinearRgba>) -> u32 {
        match colour {
            Some(colour) => builder.push_painted(p, uv, colour),
            None => builder.push(p, uv),
        }
    }

    let n = path.len();
    assert!(n >= 2, "a sweep needs a path of two points or more");
    let mut along = vec![0.0; n];
    for i in 1..n {
        along[i] = along[i - 1] + path[i].distance(path[i - 1]);
    }
    let total = along[n - 1].max(f32::EPSILON);
    let tangent = |i: usize| (path[(i + 1).min(n - 1)] - path[i.saturating_sub(1)]).normalize();
    let colour = |angle: f32, ring: usize, side: usize| {
        paint.map(|(skin, region)| skin.colour(region, angle, ring, side))
    };
    // Painted, the seam needs its own column so the texture closes; plain
    // horn has no texture to close and shares the first column instead.
    let columns = if paint.is_some() { sides + 1 } else { sides };
    let next = |s: usize| {
        if paint.is_some() {
            s + 1
        } else {
            (s + 1) % sides
        }
    };
    let (around, tile) = match paint {
        Some((skin, _)) => {
            let mean = radius(0.5);
            ((TAU * mean / skin.tile).round().max(1.0), skin.tile)
        }
        None => (1.0, total),
    };

    let mut side_axis = aim(tangent(0)).x_axis.truncate();
    let mut rows: Vec<Vec<u32>> = Vec::with_capacity(n);
    for (ring, &centre) in path.iter().enumerate() {
        let forward = tangent(ring);
        side_axis = (side_axis - forward * side_axis.dot(forward))
            .try_normalize()
            .unwrap_or_else(|| forward.any_orthonormal_vector());
        let up_axis = forward.cross(side_axis);
        let r = radius(along[ring] / total);
        let row = (0..columns)
            .map(|s| {
                let angle = (s % sides) as f32 / sides as f32 * TAU;
                let at = centre + (side_axis * angle.cos() * flat + up_axis * angle.sin()) * r;
                let uv = Vec2::new(s as f32 / sides as f32 * around, along[ring] / tile);
                put(builder, at, uv, colour(angle, ring, s % sides))
            })
            .collect();
        rows.push(row);
    }

    // Wound like `horn`'s base cap and point, so both ends face outward.
    let base = put(builder, path[0], Vec2::ZERO, colour(-FRAC_PI_2, 0, 0));
    let tip = put(
        builder,
        path[n - 1],
        Vec2::new(0.0, along[n - 1] / tile),
        colour(FRAC_PI_2, n - 1, 0),
    );
    for s in 0..sides {
        builder.tri(base, rows[0][next(s)], rows[0][s]);
        builder.tri(tip, rows[n - 1][s], rows[n - 1][next(s)]);
    }
    for pair in rows.windows(2) {
        let (prev, row) = (&pair[0], &pair[1]);
        for s in 0..sides {
            builder.quad(prev[s], prev[next(s)], row[next(s)], row[s]);
        }
    }
}

/// `steps + 1` points along `shape(u)` for `u` in 0..=1, moved to start at
/// `start` and scaled so the whole curve is `length` long.
///
/// So a shape is drawn once in whatever units are convenient, and `length`
/// on the dev panel means the length of the tusk, not the length of the box
/// the tusk fits in.
fn curve(start: Vec3, length: f32, steps: usize, shape: impl Fn(f32) -> Vec3) -> Vec<Vec3> {
    let raw: Vec<Vec3> = (0..=steps)
        .map(|i| shape(i as f32 / steps as f32))
        .collect();
    let drawn: f32 = raw.windows(2).map(|w| w[0].distance(w[1])).sum();
    let scale = length / drawn.max(f32::EPSILON);
    raw.iter().map(|&p| start + (p - raw[0]) * scale).collect()
}

/// Segments along a tusk, a sabre or a curved horn: enough that the curve
/// reads as a curve and not as a jointed pipe.
const CURVE_STEPS: usize = 8;

/// One tusk's centreline, `sign` the side: out of the upper jaw under the
/// snout, forward all the way, sweeping out and down and then up and a
/// little back in at the tip — the mammoth's spiral, flattened to a curve.
fn tusk_path(frame: &OrnamentFrame, length: f32, sign: f32) -> Vec<Vec3> {
    let t = 0.82;
    let r = skull_radius(frame.head_radius, t);
    let root = Vec3::new(sign * r * 0.45, -r * 0.45, frame.head_length * t);
    curve(root, length, CURVE_STEPS, |u| {
        Vec3::new(
            sign * 0.45 * (u * PI * 0.75).sin(),
            -0.40 * (u * PI).sin() + 0.30 * u * u,
            u,
        )
    })
}

/// Two tusks. Thick at the root, held under the snout's width so a short
/// face does not grow tusks from stumps wider than itself; a boar's are the
/// same curve, short.
fn tusks(frame: &OrnamentFrame, length: f32) -> MeshBuilder {
    let base = (length * 0.07).min(skull_radius(frame.head_radius, 0.82) * 0.40);
    let mut builder = MeshBuilder::new();
    for sign in [-1.0, 1.0] {
        sweep(
            &mut builder,
            &tusk_path(frame, length, sign),
            HORN_SIDES,
            |s| base * (1.0 - 0.7 * s),
            1.0,
            None,
        );
    }
    builder
}

/// Rings along a trunk. Twelve, because it bends through more than a right
/// angle and the curl at the tip is the part that says "trunk".
const TRUNK_STEPS: usize = 12;

/// The trunk's centreline: out of the end of the snout, forward and down,
/// hanging just past straight down, then curling forward and up at the tip.
///
/// Drawn by its heading in the up-forward plane rather than by position, so
/// it is one smooth bend whatever the length.
fn trunk_path(frame: &OrnamentFrame, length: f32) -> Vec<Vec3> {
    let mut at = Vec3::new(0.0, -frame.head_radius * 0.10, frame.head_length * 0.92);
    let step = length / TRUNK_STEPS as f32;
    let mut path = vec![at];
    for i in 0..TRUNK_STEPS {
        let u = (i as f32 + 0.5) / TRUNK_STEPS as f32;
        // Radians below forward: 0.5 at the root, just past vertical by the
        // middle, swinging back up to a little above forward at the tip.
        let heading = -0.5 - 1.15 * smooth(0.0, 0.45, u) + 1.9 * smooth(0.6, 1.0, u);
        at += Vec3::new(0.0, heading.sin(), heading.cos()) * step;
        path.push(at);
    }
    path
}

/// A mammoth's trunk, in hide: as thick as the snout it grows from at the
/// root, a third of that at the tip.
fn trunk(frame: &OrnamentFrame, length: f32, skin: &Skin) -> MeshBuilder {
    let base = (frame.head_radius * 0.38).min(length * 0.14);
    let mut builder = MeshBuilder::new();
    sweep(
        &mut builder,
        &trunk_path(frame, length),
        SIDES,
        |s| base * (1.0 - 0.6 * s),
        1.0,
        Some((skin, Region::Head)),
    );
    builder
}

/// Rings along an antler's main beam.
const ANTLER_STEPS: usize = 6;

/// A tine: a straight spike off the beam, as `(base, direction, length)`.
type Tine = (Vec3, Vec3, f32);

/// One antler, `sign` the side: its main beam's centreline, and its tines.
///
/// The beam leaves the top of the skull, swings out sideways fast and rises
/// steadily, swept back and then forward — the shape a reindeer and a
/// Megaloceros share at the range they are seen at. A brow tine points
/// forward over the face; two more stand up off the beam. The beam ends at
/// half `span` out from the midline, so `span` is the tip-to-tip width.
fn antler(frame: &OrnamentFrame, span: f32, sign: f32) -> (Vec<Vec3>, [Tine; 3]) {
    let h = frame.head_radius;
    let t = 0.22;
    let r = skull_radius(h, t);
    let x = h * 0.40;
    let y = (r * r - x * x).max(0.0).sqrt() * 0.85;
    let root = Vec3::new(sign * x, y, frame.head_length * t);
    let reach = (span * 0.5 - x).max(0.0);
    let beam: Vec<Vec3> = (0..=ANTLER_STEPS)
        .map(|i| {
            let u = i as f32 / ANTLER_STEPS as f32;
            root + Vec3::new(
                sign * reach * (1.0 - (1.0 - u) * (1.0 - u)),
                span * 0.38 * u,
                span * (0.06 * u - 0.18 * (u * PI).sin()),
            )
        })
        .collect();
    let [brow, middle, top] = TINES_AT;
    let tines = [
        (beam[brow], Vec3::new(sign * 0.10, 0.45, 1.0), span * 0.22),
        (beam[middle], Vec3::new(sign * 0.15, 1.0, 0.30), span * 0.25),
        (beam[top], Vec3::new(sign * 0.15, 1.0, 0.30), span * 0.20),
    ];
    (beam, tines)
}

/// Which of the beam's points each tine grows from: brow, middle, top.
const TINES_AT: [usize; 3] = [1, 3, 5];

/// A pair of antlers, in horn: two beams and six tines, about 240 triangles.
fn antlers(frame: &OrnamentFrame, span: f32) -> MeshBuilder {
    let base = (span * 0.035).min(frame.head_radius * 0.30);
    let beam_radius = |s: f32| base * (1.0 - 0.6 * s);
    let mut builder = MeshBuilder::new();
    for sign in [-1.0, 1.0] {
        let (beam, tines) = antler(frame, span, sign);
        sweep(&mut builder, &beam, HORN_SIDES, beam_radius, 1.0, None);
        for ((at, direction, length), i) in tines.into_iter().zip(TINES_AT) {
            let s = i as f32 / ANTLER_STEPS as f32;
            horn(&mut builder, at, direction, length, beam_radius(s) * 0.75);
        }
    }
    builder
}

/// Where along the torso a hump is highest, as a share of hips to shoulder.
const HUMP_AT: f32 = 0.78;

/// A hump over the shoulders: a long, rounded ridge standing `height` above
/// the back, its lower half sunk in the body.
///
/// A swollen tube along the spine, squashed taller than it is wide — the
/// same rounded ellipsoid as the club and the dome — so it reads from the
/// side as the bison's high shoulder and from in front as a ridge rather
/// than a ball on its back.
fn hump(frame: &OrnamentFrame, height: f32, skin: &Skin) -> MeshBuilder {
    let back = torso_radius(frame.body_radius, HUMP_AT);
    let long = frame.body_length * 0.44;
    let wide = back * 0.78;
    // Centred halfway up the back and reaching `height` above it.
    let deep = height + back * 0.5;
    let centre = Vec3::new(0.0, back * 0.5, frame.body_length * HUMP_AT);
    let mut builder = MeshBuilder::new();
    tube(
        &mut builder,
        Mat4::from_translation(centre - Vec3::Z * long * 0.5)
            * Mat4::from_scale(Vec3::new(1.0, deep / wide, 1.0)),
        long,
        wide * ROUNDED_END,
        wide * ROUNDED_END,
        1.0 / ROUNDED_END - 1.0,
        6,
        skin,
        Region::Torso,
    );
    builder
}

/// One sabre's centreline, `sign` the side: straight down from the upper
/// jaw, bowing forward a little and then back, the way the real ones curve.
fn sabre_path(frame: &OrnamentFrame, length: f32, sign: f32) -> Vec<Vec3> {
    let t = 0.74;
    let r = skull_radius(frame.head_radius, t);
    let root = Vec3::new(sign * r * 0.42, -r * 0.70, frame.head_length * t);
    curve(root, length, CURVE_STEPS, |u| {
        Vec3::new(0.0, -u, 0.08 * u - 0.22 * u * u)
    })
}

/// Smilodon's sabres: two long canines hanging past the lower jaw, flattened
/// side to side into blades. Pale against the hide for the reason teeth are.
fn sabre_teeth(frame: &OrnamentFrame, length: f32) -> MeshBuilder {
    let base = (length * 0.11).min(skull_radius(frame.head_radius, 0.74) * 0.30);
    let mut builder = MeshBuilder::new();
    for sign in [-1.0, 1.0] {
        sweep(
            &mut builder,
            &sabre_path(frame, length, sign),
            HORN_SIDES,
            |s| base * (1.0 - 0.8 * s),
            0.45,
            None,
        );
    }
    builder
}

/// One curved horn's centreline, `sign` the side: out sideways from the top
/// of the skull, dipping a little, then hooking up and slightly forward —
/// a bison's, and near enough a muskox's.
fn curved_horn_path(frame: &OrnamentFrame, length: f32, sign: f32) -> Vec<Vec3> {
    let t = 0.18;
    let r = skull_radius(frame.head_radius, t);
    let root = Vec3::new(sign * r * 0.55, r * 0.55, frame.head_length * t);
    curve(root, length, CURVE_STEPS, |u| {
        let a = u * 1.6;
        Vec3::new(
            sign * a.sin(),
            0.9 * (1.0 - a.cos()) - 0.2 * (u * PI).sin(),
            0.3 * u,
        )
    })
}

/// A pair of horns sweeping out and up, thick at the root.
fn curved_horns(frame: &OrnamentFrame, length: f32) -> MeshBuilder {
    let base = (length * 0.20).min(skull_radius(frame.head_radius, 0.18) * 0.40);
    let mut builder = MeshBuilder::new();
    for sign in [-1.0, 1.0] {
        sweep(
            &mut builder,
            &curved_horn_path(frame, length, sign),
            HORN_SIDES,
            |s| base * (1.0 - 0.85 * s),
            1.0,
            None,
        );
    }
    builder
}

/// Where along the skull a forehead horn grows: well behind the snout, so a
/// woolly rhino's pair reads as two horns and not one wide one.
const FOREHEAD_AT: f32 = 0.42;

/// One great horn on the forehead, standing up and a little forward.
fn forehead_horn(frame: &OrnamentFrame, length: f32) -> MeshBuilder {
    let r = skull_radius(frame.head_radius, FOREHEAD_AT);
    let mut builder = MeshBuilder::new();
    horn(
        &mut builder,
        Vec3::new(0.0, r * 0.75, frame.head_length * FOREHEAD_AT),
        Vec3::new(0.0, 1.0, 0.2),
        length,
        (length * 0.25).min(r * 0.75),
    );
    builder
}

/// A pair of ears at the back of the skull, standing up and a little out.
///
/// Each is a swollen tube squashed flat front to back, so it is a leaf seen
/// from in front and a spike from the side. Two ears are a mammal's head
/// against the sky at any range a dinosaur's is a lump — which is why the
/// horse and the wolf need them more than anything else.
fn ears(frame: &OrnamentFrame, size: f32, skin: &Skin) -> MeshBuilder {
    let h = frame.head_radius;
    let t = 0.12;
    let r = skull_radius(h, t);
    let x = h * 0.50;
    let y = (r * r - x * x).max(0.0).sqrt() * 0.90;
    let mut builder = MeshBuilder::new();
    for sign in [-1.0, 1.0] {
        // `aim` keeps local X level, which for a part standing up is front
        // to back: the axis to squash a leaf flat along.
        tube(
            &mut builder,
            Mat4::from_translation(Vec3::new(sign * x, y, frame.head_length * t))
                * aim(Vec3::new(sign * 0.35, 1.0, -0.15))
                * Mat4::from_scale(Vec3::new(0.35, 1.0, 1.0)),
            size,
            size * 0.30,
            size * 0.06,
            0.7,
            3,
            skin,
            Region::Head,
        );
    }
    builder
}

/// Where along the torso the shag starts, as a share of hips to shoulder.
const SHAG_FROM: f32 = 0.55;
/// Rings along the shag, each with its own ragged hem.
const SHAG_RINGS: usize = 12;

/// A skirt of long hair under the chest: a slab whose top is sunk inside the
/// body and whose sides flare out of the lower flanks and hang `length` below
/// the belly, its hem ragged ring by ring.
///
/// Not strands: a dozen hanging tubes costs five times the triangles and at
/// 150 m is the same dark fringe. It grows out of the belly over its first
/// stretch, so it does not start as a cliff, and is full length from the
/// chest forward, where a mammoth's and a bison's hang longest.
///
/// Its texture runs down the hair rather than along the body, so the fur
/// streaks hang.
fn shag(frame: &OrnamentFrame, length: f32, skin: &Skin) -> MeshBuilder {
    // Lower flank, every corner: clear of the carnivore's flank stripe and of
    // the pale belly, and the hem is not a different colour from the rest.
    const ANGLES: [f32; 4] = [-0.45, -0.45, PI + 0.45, PI + 0.45];
    let (body_length, r) = (frame.body_length, frame.body_radius);
    let mut builder = MeshBuilder::new();
    let mut first: Option<[u32; 4]> = None;
    let mut previous: Option<[u32; 4]> = None;
    for ring in 0..=SHAG_RINGS {
        let t = SHAG_FROM + (1.0 - SHAG_FROM) * ring as f32 / SHAG_RINGS as f32;
        let z = t * body_length;
        let surface = torso_radius(r, t);
        let grow = smooth(SHAG_FROM, SHAG_FROM + 0.2, t);
        let hem = |side: u32| {
            let ragged = 0.8 + 0.2 * unit(hash3(0x5BA6_0001, ring as u32, side));
            -surface * (0.70 + 0.30 * grow) - length * grow * ragged
        };
        let wide = surface * (0.55 + 0.50 * grow);
        // Round anticlockwise seen from +Z, like `blade`: up the right side,
        // across the top inside the body, down the left, along the hem.
        let corners = [
            Vec3::new(wide, hem(0), z),
            Vec3::new(surface * 0.75, -surface * 0.10, z),
            Vec3::new(-surface * 0.75, -surface * 0.10, z),
            Vec3::new(-wide, hem(1), z),
        ];
        let row: [u32; 4] = std::array::from_fn(|k| {
            builder.push_painted(
                corners[k],
                Vec2::new(z, corners[k].y) / skin.tile,
                skin.colour(Region::Torso, ANGLES[k], ring, k),
            )
        });
        if let Some(prev) = previous {
            for k in 0..4 {
                builder.quad(prev[k], prev[(k + 1) % 4], row[(k + 1) % 4], row[k]);
            }
        }
        first.get_or_insert(row);
        previous = Some(row);
    }
    if let (Some(start), Some(end)) = (first, previous) {
        builder.quad(start[3], start[2], start[1], start[0]);
        builder.quad(end[0], end[1], end[2], end[3]);
    }
    builder
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::skin::Pattern;
    use bevy::render::mesh::VertexAttributeValues;

    /// A mid-sized herbivore, in the proportions mod.rs builds one with.
    fn frame() -> OrnamentFrame {
        OrnamentFrame {
            body_length: 4.0,
            body_radius: 0.9,
            head_length: 1.0,
            head_radius: 0.36,
            tail_piece: 1.1,
            tail_tip_radius: 0.27,
        }
    }

    /// One of every ornament, at sizes a species might use.
    fn every() -> [Ornament; 19] {
        [
            Ornament::Crest { length: 1.2 },
            Ornament::NoseHorn { length: 0.5 },
            Ornament::BrowHorns { length: 0.6 },
            Ornament::Frill { radius: 0.7 },
            Ornament::Sail { height: 1.4 },
            Ornament::Plates {
                count: 12,
                height: 0.6,
            },
            Ornament::TailClub { radius: 0.35 },
            Ornament::TailSpikes { length: 0.5 },
            Ornament::Dome { radius: 0.3 },
            Ornament::Tusks { length: 1.5 },
            Ornament::Trunk { length: 1.5 },
            Ornament::Antlers { span: 1.6 },
            Ornament::Hump { height: 0.5 },
            Ornament::SabreTeeth { length: 0.5 },
            Ornament::CurvedHorns { length: 0.5 },
            Ornament::ForeheadHorn { length: 0.6 },
            Ornament::Ears { size: 0.3 },
            Ornament::Shag { length: 0.6 },
            // Chasmosaurus, 2026-12-17.
            Ornament::LongFrill {
                length: 1.5,
                width: 1.2,
            },
        ]
    }

    /// The ornaments the Ice Age mammals brought, which are held to a budget.
    fn mammal() -> [Ornament; 9] {
        every()[9..18].try_into().expect("nine mammal ornaments")
    }

    fn points(mesh: &Mesh) -> Vec<Vec3> {
        let Some(VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("an ornament has positions");
        };
        positions.iter().map(|&p| Vec3::from_array(p)).collect()
    }

    /// The one mesh an ornament builds, as its vertex positions.
    fn only(ornament: Ornament) -> Vec<Vec3> {
        let meshes = ornament_meshes(ornament, &frame(), &Skin::new(Pattern::Herbivore));
        assert_eq!(meshes.len(), 1, "{ornament:?} is one mesh");
        points(&meshes[0].2)
    }

    fn highest(points: &[Vec3]) -> Vec3 {
        *points
            .iter()
            .max_by(|a, b| a.y.total_cmp(&b.y))
            .expect("points")
    }

    /// The highest the skull's top surface gets, anywhere along it.
    fn skull_top(f: &OrnamentFrame) -> f32 {
        (0..=20)
            .map(|i| skull_radius(f.head_radius, i as f32 / 20.0))
            .fold(0.0, f32::max)
    }

    #[test]
    fn every_ornament_builds_a_mesh() {
        for ornament in every() {
            let meshes = ornament_meshes(ornament, &frame(), &Skin::new(Pattern::Carnivore));
            assert!(!meshes.is_empty(), "{ornament:?} built nothing");
            for (_, _, mesh) in &meshes {
                assert!(mesh.count_vertices() > 0, "{ornament:?} has no vertices");
                let triangles = mesh.indices().map_or(0, |i| i.len()) / 3;
                assert!(triangles > 0, "{ornament:?} has no triangles");
            }
        }
    }

    #[test]
    fn a_sail_stands_tall_and_thin() {
        let height = 1.4;
        let p = only(Ornament::Sail { height });
        let back = torso_radius(frame().body_radius, 0.5);
        let top = highest(&p).y;
        assert!(
            top - back >= 0.8 * height,
            "sail top {top} over back {back}"
        );
        let (min_x, max_x) = p.iter().fold((f32::MAX, f32::MIN), |(lo, hi), v| {
            (lo.min(v.x), hi.max(v.x))
        });
        assert!(
            max_x - min_x < 0.25 * height,
            "sail is {} thick",
            max_x - min_x
        );
    }

    #[test]
    fn plates_stand_above_the_back_along_its_length() {
        let height = 0.6;
        let f = frame();
        let p = only(Ornament::Plates { count: 12, height });
        let back = torso_radius(f.body_radius, 0.5);
        let top = highest(&p).y;
        assert!(
            top - back >= 0.6 * height,
            "tallest plate {top} over back {back}"
        );
        let (min_z, max_z) = p.iter().fold((f32::MAX, f32::MIN), |(lo, hi), v| {
            (lo.min(v.z), hi.max(v.z))
        });
        assert!(
            max_z - min_z > 0.75 * f.body_length,
            "plates span {min_z}..{max_z}"
        );
    }

    #[test]
    fn no_plates_is_no_mesh() {
        let none = Ornament::Plates {
            count: 0,
            height: 0.6,
        };
        assert!(ornament_meshes(none, &frame(), &Skin::new(Pattern::Herbivore)).is_empty());
    }

    #[test]
    fn a_crest_sweeps_back_and_up() {
        let f = frame();
        let p = only(Ornament::Crest { length: 1.2 });
        let far = *p.iter().min_by(|a, b| a.z.total_cmp(&b.z)).expect("points");
        assert!(
            far.z < f.head_length * 0.55,
            "crest end {far} is not behind its base"
        );
        assert!(
            far.y > skull_top(&f),
            "crest end {far} is not above the skull"
        );
    }

    #[test]
    fn a_nose_horn_stands_above_the_snout() {
        let f = frame();
        let tip = highest(&only(Ornament::NoseHorn { length: 0.5 }));
        let snout = skull_radius(f.head_radius, 0.8);
        assert!(tip.y > snout, "horn tip {tip} under the snout top {snout}");
        assert!(
            tip.z > f.head_length * 0.6,
            "horn tip {tip} is not on the snout"
        );
    }

    #[test]
    fn brow_horns_are_a_pair_pointing_forward() {
        let p = only(Ornament::BrowHorns { length: 0.6 });
        for side in [-1.0f32, 1.0] {
            let horn: Vec<Vec3> = p.iter().copied().filter(|v| v.x * side > 0.0).collect();
            assert!(!horn.is_empty(), "no horn on the {side} side");
            let tip = highest(&horn);
            let root = *horn
                .iter()
                .min_by(|a, b| a.z.total_cmp(&b.z))
                .expect("points");
            assert!(
                tip.z > root.z + 0.3,
                "horn on the {side} side points {root} to {tip}"
            );
        }
    }

    #[test]
    fn a_tail_club_swells_at_the_tip() {
        let f = frame();
        let p = only(Ornament::TailClub { radius: 0.35 });
        let widest = *p
            .iter()
            .max_by(|a, b| a.x.abs().total_cmp(&b.x.abs()))
            .expect("points");
        assert!(widest.z < -0.6 * f.tail_piece, "club widest at {widest}");
        assert!(
            widest.x.abs() * 2.0 > f.tail_tip_radius * 2.0,
            "club is only {} wide",
            widest.x.abs() * 2.0
        );
    }

    #[test]
    fn a_dome_and_a_frill_rise_above_the_skull() {
        let f = frame();
        for ornament in [
            Ornament::Dome { radius: 0.3 },
            Ornament::Frill { radius: 0.7 },
        ] {
            let top = highest(&only(ornament));
            assert!(top.y > skull_top(&f), "{ornament:?} tops out at {top}");
        }
    }

    /// The Chasmosaurus's shield lies back over the neck, where the
    /// Triceratops's stands up behind the head: its far rim well behind the
    /// skull and above it, as wide as asked, saddled — each half lower at its
    /// outer edge than along the ridge — and closed, every face of each half
    /// facing out.
    #[test]
    fn a_long_frill_lies_back_over_the_neck() {
        let f = frame();
        let (length, width) = (1.5, 1.2);
        let shield = Ornament::LongFrill { length, width };
        let p = only(shield);
        let furthest = *p.iter().min_by(|a, b| a.z.total_cmp(&b.z)).expect("points");
        assert!(
            furthest.z < -0.6 * length,
            "the shield reaches back only to {furthest}"
        );
        assert!(
            highest(&p).y > skull_top(&f) + 0.3 * length,
            "the shield tops out at {}",
            highest(&p)
        );
        let across = p.iter().map(|v| v.x.abs()).fold(0.0, f32::max) * 2.0;
        assert!(
            (across - width).abs() < 0.1 * width,
            "{across} across for a width of {width}"
        );
        // Longer along its lean than it is wide: the reach back and up from
        // the nearest point to the furthest.
        let nearest = *p.iter().max_by(|a, b| a.z.total_cmp(&b.z)).expect("points");
        assert!(
            nearest.distance(furthest) > width,
            "the shield is {} long and {width} wide",
            nearest.distance(furthest)
        );
        // Saddled: halfway up the lean, the outer edges sit lower than the
        // ridge, so a side view sees some of each face.
        let mid = (nearest.z + furthest.z) * 0.5;
        let band: Vec<Vec3> = p
            .iter()
            .copied()
            .filter(|v| (v.z - mid).abs() < 0.1 * length)
            .collect();
        let edge = band
            .iter()
            .max_by(|a, b| a.x.abs().total_cmp(&b.x.abs()))
            .expect("points halfway up");
        let ridge = band
            .iter()
            .filter(|v| v.x.abs() < 0.1 * width)
            .map(|v| v.y)
            .fold(f32::MIN, f32::max);
        assert!(
            edge.y < ridge - 0.1 * width,
            "the edge at {edge} is not below the ridge at {ridge}"
        );
        // Each half is a closed, convex slab: checked away from the middle,
        // where the two overlap.
        for side in [-1.0f32, 1.0] {
            faces_away_from_the_middle(shield, |c| c.x * side > 0.12 * width);
        }
        // And it is not the round frill: a Triceratops's never reaches this
        // far back.
        let round = only(Ornament::Frill {
            radius: width * 0.5,
        });
        let round_back = round.iter().map(|v| v.z).fold(f32::MAX, f32::min);
        assert!(
            furthest.z < round_back - 0.3,
            "no further back than a round frill"
        );
    }

    /// Each triangle of an ornament's one mesh, as its corners.
    fn triangles(ornament: Ornament) -> Vec<[Vec3; 3]> {
        let meshes = ornament_meshes(ornament, &frame(), &Skin::new(Pattern::Herbivore));
        let mesh = &meshes[0].2;
        let p = points(mesh);
        let indices: Vec<usize> = mesh.indices().expect("indexed").iter().collect();
        indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&[a, b, c]| [p[a], p[b], p[c]])
            .collect()
    }

    /// Every face of a convex mesh, or of the part of one lying to one side
    /// of `keep`, faces away from that part's middle.
    fn faces_away_from_the_middle(ornament: Ornament, keep: impl Fn(Vec3) -> bool) {
        let faces: Vec<[Vec3; 3]> = triangles(ornament)
            .into_iter()
            .filter(|&[a, b, c]| keep((a + b + c) / 3.0))
            .collect();
        assert!(!faces.is_empty(), "{ornament:?} has no faces to check");
        let middle = faces.iter().flatten().copied().sum::<Vec3>() / (faces.len() * 3) as f32;
        for [a, b, c] in &faces {
            let normal = (*b - *a).cross(*c - *a);
            let out = (*a + *b + *c) / 3.0 - middle;
            assert!(
                normal.dot(out) > 0.0,
                "{ornament:?} face {a} {b} {c} faces inward"
            );
        }
    }

    /// Every segment of `spines` near `p` — within half again the distance of
    /// the nearest — as the point on it nearest `p` and its direction.
    fn near_on(spines: &[Vec<Vec3>], p: Vec3) -> Vec<(Vec3, Vec3)> {
        let mut found: Vec<(f32, Vec3, Vec3)> = Vec::new();
        for spine in spines {
            for pair in spine.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let along = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
                let q = a + (b - a) * along;
                found.push((p.distance(q), q, (b - a).normalize()));
            }
        }
        let nearest = found.iter().map(|f| f.0).fold(f32::MAX, f32::min);
        found
            .into_iter()
            .filter(|f| f.0 <= nearest * 1.5 + 1e-4)
            .map(|(_, q, along)| (q, along))
            .collect()
    }

    /// A curved ornament's faces point away from the centreline they were
    /// swept along. The end caps, whose faces look along the centreline, are
    /// left out. Where one part grows out of another — a tine out of its
    /// beam — the buried root of the one is nearer the other's centreline,
    /// so a face passes if it faces away from any centreline about as near
    /// as the nearest; an inside-out face looks straight back at all of them.
    /// Faces touching a `buried` point — a tine's base cap, which sits on the
    /// beam's centreline and is lost inside it — are not checked.
    fn faces_away_from(ornament: Ornament, spines: &[Vec<Vec3>], buried: &[Vec3]) {
        for [a, b, c] in triangles(ornament) {
            if [a, b, c].iter().any(|v| buried.contains(v)) {
                continue;
            }
            let normal = (b - a).cross(c - a).normalize_or_zero();
            let centre = (a + b + c) / 3.0;
            let outward = near_on(spines, centre).into_iter().any(|(q, along)| {
                normal.dot(along).abs() > 0.8 || normal.dot((centre - q).normalize_or_zero()) > -0.2
            });
            assert!(outward, "{ornament:?} face {a} {b} {c} faces inward");
        }
    }

    /// The same for the mammals' ornaments: the convex ones away from their
    /// middles, the swept ones away from their centrelines, and the shag —
    /// convex ring by ring but not overall, its hem being ragged — away from
    /// the middle of the two rings each face spans.
    #[test]
    fn mammal_ornaments_face_outward() {
        let f = frame();
        faces_away_from_the_middle(Ornament::ForeheadHorn { length: 0.6 }, |_| true);
        faces_away_from_the_middle(Ornament::Hump { height: 0.5 }, |_| true);
        faces_away_from_the_middle(Ornament::Dome { radius: 0.3 }, |_| true);
        // A frill's two broad faces are a tube's end caps, so this is the
        // check that `tube` caps its ends outward.
        faces_away_from_the_middle(Ornament::Frill { radius: 0.7 }, |_| true);
        faces_away_from_the_middle(Ornament::TailClub { radius: 0.35 }, |_| true);
        for side in [-1.0, 1.0] {
            faces_away_from_the_middle(Ornament::Ears { size: 0.3 }, |c| c.x * side > 0.0);
        }

        let pair = |path: fn(&OrnamentFrame, f32, f32) -> Vec<Vec3>, length: f32| {
            vec![path(&f, length, -1.0), path(&f, length, 1.0)]
        };
        faces_away_from(Ornament::Tusks { length: 1.5 }, &pair(tusk_path, 1.5), &[]);
        faces_away_from(
            Ornament::SabreTeeth { length: 0.5 },
            &pair(sabre_path, 0.5),
            &[],
        );
        faces_away_from(
            Ornament::CurvedHorns { length: 0.5 },
            &pair(curved_horn_path, 0.5),
            &[],
        );
        faces_away_from(Ornament::Trunk { length: 1.5 }, &[trunk_path(&f, 1.5)], &[]);
        let (mut antler_spines, mut tine_bases) = (Vec::new(), Vec::new());
        for sign in [-1.0, 1.0] {
            let (beam, tines) = antler(&f, 1.6, sign);
            antler_spines.push(beam);
            for (at, direction, length) in tines {
                antler_spines.push(vec![at, at + direction.normalize() * length]);
                tine_bases.push(at);
            }
        }
        faces_away_from(Ornament::Antlers { span: 1.6 }, &antler_spines, &tine_bases);

        let shag = triangles(Ornament::Shag { length: 0.6 });
        let corners: Vec<Vec3> = shag.iter().flatten().copied().collect();
        let mid_z = corners.iter().map(|v| v.z).sum::<f32>() / corners.len() as f32;
        for [a, b, c] in &shag {
            let normal = (*b - *a).cross(*c - *a);
            let centre = (*a + *b + *c) / 3.0;
            if normal.z.abs() > 0.9 * normal.length() {
                // An end of the skirt: it faces away from the other end.
                assert!(
                    normal.z * (centre.z - mid_z) > 0.0,
                    "shag end {a} {b} {c} faces inward"
                );
                continue;
            }
            let (lo, hi) = (a.z.min(b.z).min(c.z), a.z.max(b.z).max(c.z));
            let span: Vec<Vec3> = corners
                .iter()
                .copied()
                .filter(|v| v.z >= lo - 1e-4 && v.z <= hi + 1e-4)
                .collect();
            let middle = span.iter().sum::<Vec3>() / span.len() as f32;
            assert!(
                normal.dot(centre - middle) > 0.0,
                "shag face {a} {b} {c} faces inward"
            );
        }
    }

    /// The mammals' extras are cheap: under 400 triangles each, so a herd of
    /// mammoths in tusks, trunk, ears, hump and shag is not a herd of
    /// dinosaurs' worth of geometry twice over.
    #[test]
    fn mammal_ornaments_stay_in_budget() {
        for ornament in mammal() {
            for (_, _, mesh) in ornament_meshes(ornament, &frame(), &Skin::new(Pattern::Fur)) {
                let triangles = mesh.indices().map_or(0, |i| i.len()) / 3;
                assert!(
                    triangles > 0 && triangles < 400,
                    "{ornament:?} is {triangles} triangles"
                );
            }
        }
    }

    #[test]
    fn tusks_curve_forward_and_spread_wider_than_the_skull() {
        let f = frame();
        let length = 1.5;
        let p = only(Ornament::Tusks { length });
        let widest = p.iter().map(|v| v.x.abs()).fold(0.0, f32::max);
        assert!(
            widest > skull_top(&f),
            "tusks spread {widest} either side, inside the skull's {}",
            skull_top(&f)
        );
        let reach = p.iter().map(|v| v.z).fold(f32::MIN, f32::max);
        for sign in [-1.0, 1.0] {
            let path = tusk_path(&f, length, sign);
            let (root, tip) = (path[0], path[path.len() - 1]);
            assert!(
                tip.z > root.z + 0.3 * length,
                "tusk on the {sign} side runs {root} to {tip}"
            );
            assert!(tip.x * sign > 0.0, "tusk on the {sign} side crosses over");
            // The mesh really follows the path out to its tip.
            assert!((reach - tip.z).abs() < 0.05, "tusk mesh ends at {reach}");
        }
    }

    #[test]
    fn a_trunk_hangs_below_the_snout_and_curls_forward() {
        let f = frame();
        let length = 1.5;
        let p = only(Ornament::Trunk { length });
        let lowest = *p.iter().min_by(|a, b| a.y.total_cmp(&b.y)).expect("points");
        let snout = -skull_radius(f.head_radius, 1.0);
        assert!(
            lowest.y < snout - 0.5 * length,
            "trunk bottoms out at {lowest}, snout underside {snout}"
        );
        let path = trunk_path(&f, length);
        let bottom = *path
            .iter()
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .expect("path");
        let tip = path[path.len() - 1];
        assert!(
            tip.z > bottom.z && tip.y >= bottom.y,
            "trunk tip {tip} does not curl forward from {bottom}"
        );
    }

    #[test]
    fn antlers_span_their_width_above_the_skull() {
        let f = frame();
        let span = 1.6;
        let p = only(Ornament::Antlers { span });
        let (min_x, max_x) = p.iter().fold((f32::MAX, f32::MIN), |(lo, hi), v| {
            (lo.min(v.x), hi.max(v.x))
        });
        let width = max_x - min_x;
        assert!(
            (width - span).abs() < 0.3 * span,
            "antlers {width} wide for a span of {span}"
        );
        let top = highest(&p);
        assert!(
            top.y > skull_top(&f) + 0.3 * span,
            "antlers top out at {top}"
        );
        // Everything out past the skull's sides is above the skull.
        for v in p.iter().filter(|v| v.x.abs() > 2.0 * f.head_radius) {
            assert!(
                v.y > skull_top(&f),
                "antler point {v} hangs below the skull"
            );
        }
    }

    #[test]
    fn a_hump_rises_over_the_shoulders() {
        let f = frame();
        let height = 0.5;
        let top = highest(&only(Ornament::Hump { height }));
        let t = top.z / f.body_length;
        assert!(
            (0.65..=0.95).contains(&t),
            "hump peaks at {t} along the back"
        );
        let back = torso_radius(f.body_radius, t);
        assert!(
            top.y - back >= 0.8 * height,
            "hump top {top} over back {back}"
        );
    }

    #[test]
    fn sabre_teeth_hang_below_the_skull() {
        let f = frame();
        let p = only(Ornament::SabreTeeth { length: 0.5 });
        for side in [-1.0f32, 1.0] {
            let tooth: Vec<Vec3> = p.iter().copied().filter(|v| v.x * side > 0.0).collect();
            assert!(!tooth.is_empty(), "no sabre on the {side} side");
            let tip = *tooth
                .iter()
                .min_by(|a, b| a.y.total_cmp(&b.y))
                .expect("points");
            assert!(
                tip.y < -skull_top(&f),
                "sabre tip {tip} is not below the skull"
            );
            assert!(
                (0.0..f.head_length).contains(&tip.z),
                "sabre tip {tip} is not under the head"
            );
        }
    }

    #[test]
    fn curved_horns_sweep_out_and_up() {
        let f = frame();
        let length = 0.5;
        for sign in [-1.0, 1.0] {
            let path = curved_horn_path(&f, length, sign);
            let (root, tip) = (path[0], path[path.len() - 1]);
            assert!(
                tip.y > root.y + 0.2 * length,
                "horn {root} to {tip} is not up"
            );
            assert!(
                tip.x * sign > skull_top(&f),
                "horn tip {tip} is not out past the skull"
            );
        }
        let p = only(Ornament::CurvedHorns { length });
        assert!(
            highest(&p).y > skull_top(&f),
            "curved horns under the skull"
        );
    }

    #[test]
    fn a_forehead_horn_stands_behind_the_nose_horn() {
        let f = frame();
        let tip = highest(&only(Ornament::ForeheadHorn { length: 0.6 }));
        assert!(
            tip.y > skull_top(&f),
            "forehead horn tip {tip} under the skull"
        );
        assert!(
            tip.z < f.head_length * 0.8,
            "forehead horn tip {tip} is on the snout, where the nose horn goes"
        );
    }

    #[test]
    fn ears_stand_above_the_skull() {
        let f = frame();
        let size = 0.3;
        let p = only(Ornament::Ears { size });
        for side in [-1.0f32, 1.0] {
            let ear: Vec<Vec3> = p.iter().copied().filter(|v| v.x * side > 0.0).collect();
            let tip = highest(&ear);
            assert!(
                tip.y > skull_top(&f) + 0.4 * size,
                "ear on the {side} side tops out at {tip}"
            );
            assert!(
                tip.z < f.head_length * 0.4,
                "ear on the {side} side is not at the back of the skull"
            );
        }
    }

    #[test]
    fn a_shag_hangs_below_the_belly_under_the_chest() {
        let f = frame();
        let length = 0.6;
        let p = only(Ornament::Shag { length });
        let lowest = *p.iter().min_by(|a, b| a.y.total_cmp(&b.y)).expect("points");
        let belly = torso_radius(f.body_radius, lowest.z / f.body_length);
        assert!(
            lowest.y < -belly - 0.5 * length,
            "shag hangs to {lowest}, belly at {}",
            -belly
        );
        for v in &p {
            let t = v.z / f.body_length;
            assert!(
                (0.5..=1.01).contains(&t),
                "shag point {v} is not under the chest"
            );
        }
    }

    /// Faces wound the wrong way are culled from the outside, and an
    /// inside-out horn simply is not there. The horn and the blade are wound
    /// by hand, so check them: every face of a (convex) horn faces away from
    /// its middle, and every flank of a sail faces away from the spine.
    #[test]
    fn horns_and_sails_face_outward() {
        let horn = triangles(Ornament::NoseHorn { length: 0.5 });
        let middle = horn.iter().flatten().copied().sum::<Vec3>() / (horn.len() * 3) as f32;
        for [a, b, c] in &horn {
            let normal = (*b - *a).cross(*c - *a);
            let out = (*a + *b + *c) / 3.0 - middle;
            assert!(normal.dot(out) > 0.0, "horn face {a} {b} {c} faces inward");
        }

        for [a, b, c] in triangles(Ornament::Sail { height: 1.4 }) {
            let normal = (b - a).cross(c - a);
            if normal.x.abs() > 0.9 * normal.length() {
                let side = (a + b + c).x;
                assert!(normal.x * side > 0.0, "sail flank {a} {b} {c} faces inward");
            }
        }
    }

    #[test]
    fn ornaments_report_their_bone_and_material() {
        use OrnamentMaterial::{Antler, Hide, Horn};
        use OrnamentOn::{Head, TailTip, Torso};
        let expected = [
            (Head, Hide),
            (Head, Horn),
            (Head, Horn),
            (Head, Hide),
            (Torso, Hide),
            (Torso, Hide),
            (TailTip, Hide),
            (TailTip, Horn),
            (Head, Hide),
            // Tusks, Trunk, Antlers, Hump, SabreTeeth.
            (Head, Horn),
            (Head, Hide),
            (Head, Antler),
            (Torso, Hide),
            (Head, Horn),
            // CurvedHorns, ForeheadHorn, Ears, Shag.
            (Head, Horn),
            (Head, Horn),
            (Head, Hide),
            (Torso, Hide),
            // LongFrill.
            (Head, Hide),
        ];
        let skin = Skin::new(Pattern::Herbivore);
        for (ornament, (on, material)) in every().into_iter().zip(expected) {
            for (got_on, got_material, mesh) in ornament_meshes(ornament, &frame(), &skin) {
                assert_eq!((got_on, got_material), (on, material), "{ornament:?}");
                // Hide is painted on every vertex; horn on none.
                let painted = mesh.attribute(Mesh::ATTRIBUTE_COLOR).is_some();
                assert_eq!(painted, material == Hide, "{ornament:?} painted: {painted}");
            }
        }
    }
}
