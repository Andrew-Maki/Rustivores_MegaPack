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
                for s in 0..SIDES {
                    builder.tri(base_cap, row[s], row[s + 1]);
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
            builder.tri(tip, last[s + 1], last[s]);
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
