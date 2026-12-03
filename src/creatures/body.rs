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
//! Triangle budget is deliberately tiny. Six sides and a handful of rings puts
//! a whole animal at roughly 500 triangles, against the ~200 the original games
//! used for the same job — at the ranges this game is played at, the silhouette
//! is what carries, not the surface.
//!
//! Every part grows along local **+Z** and is placed by a `Mat4`, the same
//! convention `plants::add_frond` uses. Limbs are rotated to hang downward at
//! build time so that a joint rotation about X swings them the way a leg
//! swings.

use bevy::prelude::*;

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use crate::world::plants::MeshBuilder;

/// Sides around a tube. Six reads as round enough at any distance a creature is
/// actually seen from, and keeps the whole animal cheap.
const SIDES: usize = 6;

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

/// A tapered, capped tube grown along local +Z and placed by `transform`.
///
/// `bulge` shapes the profile along its length: 0 is a straight cone, higher
/// values swell the middle, which is what turns a tube into a ribcage.
fn tube(
    builder: &mut MeshBuilder,
    transform: Mat4,
    length: f32,
    base_radius: f32,
    tip_radius: f32,
    bulge: f32,
    rings: usize,
) {
    let mut previous: Option<Vec<u32>> = None;
    let base_cap = builder.push(transform.transform_point3(Vec3::ZERO), Vec2::new(0.5, 0.0));

    for ring in 0..=rings {
        let t = ring as f32 / rings as f32;
        // Swell through the middle, so the profile is a spindle rather than a
        // cone. Without this a torso reads as a traffic bollard.
        let radius = profile(base_radius, tip_radius, bulge, t);

        let row: Vec<u32> = (0..SIDES)
            .map(|s| {
                let angle = s as f32 / SIDES as f32 * TAU;
                let local = Vec3::new(angle.cos() * radius, angle.sin() * radius, t * length);
                builder.push(
                    transform.transform_point3(local),
                    Vec2::new(s as f32 / SIDES as f32, t),
                )
            })
            .collect();

        match &previous {
            None => {
                for s in 0..SIDES {
                    builder.tri(base_cap, row[s], row[(s + 1) % SIDES]);
                }
            }
            Some(prev) => {
                for s in 0..SIDES {
                    let next = (s + 1) % SIDES;
                    builder.quad(prev[s], prev[next], row[next], row[s]);
                }
            }
        }
        previous = Some(row);
    }

    if let Some(last) = previous {
        let tip = builder.push(
            transform.transform_point3(Vec3::new(0.0, 0.0, length)),
            Vec2::new(0.5, 1.0),
        );
        for s in 0..SIDES {
            builder.tri(tip, last[(s + 1) % SIDES], last[s]);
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
pub fn torso(length: f32, radius: f32) -> Mesh {
    let mut builder = MeshBuilder::new();
    // Tapering from shoulder to hip, with a swollen middle for the ribcage.
    tube(
        &mut builder,
        Mat4::IDENTITY,
        length,
        radius * TORSO_HIP,
        radius * TORSO_SHOULDER,
        TORSO_BULGE,
        5,
    );
    builder.build()
}

/// The neck, grown forward from the shoulder.
pub fn neck(length: f32, radius: f32) -> Mesh {
    let mut builder = MeshBuilder::new();
    tube(
        &mut builder,
        Mat4::IDENTITY,
        length,
        radius,
        radius * 0.62,
        0.10,
        3,
    );
    builder.build()
}

/// The head: a tapered skull with a lower jaw hung under it.
///
/// Two tubes rather than one, because a slightly open mouth is most of what
/// makes a predator read as a predator in silhouette.
pub fn head(length: f32, radius: f32) -> Mesh {
    let mut builder = MeshBuilder::new();

    // Skull: deepest behind the eye, tapering to the snout.
    tube(
        &mut builder,
        Mat4::IDENTITY,
        length,
        radius,
        radius * 0.44,
        0.16,
        3,
    );

    // Jaw, dropped under the skull and angled down so the mouth is ajar.
    let jaw =
        Mat4::from_translation(Vec3::new(0.0, -radius * 0.42, 0.0)) * Mat4::from_rotation_x(0.16);
    tube(
        &mut builder,
        jaw,
        length * 0.86,
        radius * 0.40,
        radius * 0.20,
        0.0,
        2,
    );

    builder.build()
}

/// One tail segment, grown backward along -Z.
pub fn tail_segment(length: f32, radius: f32, tip_radius: f32) -> Mesh {
    let mut builder = MeshBuilder::new();
    tube(
        &mut builder,
        Mat4::from_rotation_y(PI),
        length,
        radius,
        tip_radius,
        0.0,
        3,
    );
    builder.build()
}

/// One limb bone, hanging downward from its joint.
pub fn limb_segment(length: f32, radius: f32, tip_radius: f32) -> Mesh {
    let mut builder = MeshBuilder::new();
    tube(&mut builder, hanging(), length, radius, tip_radius, 0.12, 2);
    builder.build()
}

/// A foot: a short wedge forward from the ankle, so the animal stands on
/// something that reads as toes rather than a stump.
pub fn foot(length: f32, radius: f32) -> Mesh {
    let mut builder = MeshBuilder::new();
    tube(
        &mut builder,
        Mat4::from_translation(Vec3::new(0.0, radius * 0.4, 0.0)),
        length,
        radius,
        radius * 0.55,
        0.0,
        2,
    );
    builder.build()
}
