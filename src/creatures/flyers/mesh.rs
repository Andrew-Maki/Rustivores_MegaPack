//! A flyer's meshes, built in code like every other body in the game: a
//! spindle of a body, a head on a neck with its beak and any crest, a tail,
//! and four wing halves jointed at the shoulder and the wrist.
//!
//! The wings are thin, so each is drawn as two sheets back to back, one
//! facing up in the wing's colour above and one facing down in its colour
//! below: a single sheet would show one colour on both faces, or vanish from
//! one side.
//!
//! Every part grows in the body's frame: +Z forward, +Y the back, +X out
//! along the left wing.

use bevy::prelude::*;

use std::f32::consts::{PI, TAU};

use super::{FlyerBody, Wing, WingSide};
use crate::world::plants::MeshBuilder;

/// Sides round the body, the neck and the head. Eight: a flyer is never seen
/// close, and its silhouette is the wings.
const SIDES: usize = 8;

/// One kind's meshes, shared by every flyer of it.
pub struct FlyerMeshes {
    pub body: Handle<Mesh>,
    pub head: Handle<Mesh>,
    pub tail: Option<Handle<Mesh>>,
    /// The wings from shoulder to wrist, left then right.
    pub inner: [Handle<Mesh>; 2],
    /// From wrist to tip, left then right.
    pub outer: [Handle<Mesh>; 2],
}

/// Where the joints are: in the body's space for the shoulder (the left
/// one; the right is its mirror in X), the neck and the tail, and along the
/// wing for the wrist.
pub struct Rig {
    pub shoulder: Vec3,
    pub wrist: f32,
    pub neck: Vec3,
    pub tail: Vec3,
}

pub fn rig(body: &FlyerBody) -> Rig {
    Rig {
        shoulder: Vec3::new(
            body.body_radius * 0.8,
            body.body_radius * 0.35,
            body.body_length * 0.18,
        ),
        wrist: span(body).0,
        neck: Vec3::new(0.0, body.body_radius * 0.25, body.body_length * 0.5),
        tail: Vec3::new(0.0, 0.0, -body.body_length * 0.5),
    }
}

/// One wing's span out from the shoulder, as the arm to the wrist and the
/// hand from there to the tip. A pterosaur's hand — one great finger — is
/// the longer part of its wing.
pub fn span(body: &FlyerBody) -> (f32, f32) {
    let semi = (body.wingspan * 0.5 - body.body_radius * 0.8).max(0.05);
    let arm = match body.wing {
        Wing::Membrane => 0.42,
        Wing::Feathered { .. } => 0.45,
    };
    (semi * arm, semi * (1.0 - arm))
}

/// How deep the wing is where it meets the body.
pub fn root_chord(body: &FlyerBody) -> f32 {
    let (arm, hand) = span(body);
    body.chord * (arm + hand)
}

pub fn build(meshes: &mut Assets<Mesh>, body: &FlyerBody) -> FlyerMeshes {
    FlyerMeshes {
        body: meshes.add(torso(body)),
        head: meshes.add(head(body)),
        tail: tail(body).map(|it| meshes.add(it)),
        inner: [WingSide::Left, WingSide::Right].map(|side| meshes.add(inner_wing(body, side))),
        outer: [WingSide::Left, WingSide::Right].map(|side| meshes.add(outer_wing(body, side))),
    }
}

/// An sRGB colour as the linear vertex colour the material multiplies in.
fn linear([r, g, b]: [f32; 3]) -> LinearRgba {
    Color::srgb(r, g, b).to_linear()
}

/// A closed tube along local +Z, `length` long, `radius(t)` thick `t` of the
/// way along, placed by `transform` and painted by `colour(up)`, where `up`
/// is how far round towards the tube's +Y a vertex is, −1 to 1.
fn spindle(
    builder: &mut MeshBuilder,
    transform: Mat4,
    length: f32,
    rings: usize,
    radius: impl Fn(f32) -> f32,
    colour: impl Fn(f32) -> LinearRgba,
) {
    let rings = rings.max(1);
    let mut rows: Vec<Vec<u32>> = Vec::with_capacity(rings + 1);
    for ring in 0..=rings {
        let t = ring as f32 / rings as f32;
        let r = radius(t).max(0.001);
        rows.push(
            (0..SIDES)
                .map(|s| {
                    let angle = s as f32 / SIDES as f32 * TAU;
                    let local = Vec3::new(angle.cos() * r, angle.sin() * r, t * length);
                    builder.push_painted(
                        transform.transform_point3(local),
                        Vec2::new(s as f32 / SIDES as f32, t),
                        colour(angle.sin()),
                    )
                })
                .collect(),
        );
    }
    for pair in rows.windows(2) {
        let (near, far) = (&pair[0], &pair[1]);
        for s in 0..SIDES {
            let next = (s + 1) % SIDES;
            builder.quad(near[s], near[next], far[next], far[s]);
        }
    }
    // Capped at both ends, facing out along the axis.
    let base = builder.push_painted(
        transform.transform_point3(Vec3::ZERO),
        Vec2::ZERO,
        colour(0.0),
    );
    let tip = builder.push_painted(
        transform.transform_point3(Vec3::Z * length),
        Vec2::Y,
        colour(0.0),
    );
    let (first, last) = (&rows[0], &rows[rings]);
    for s in 0..SIDES {
        let next = (s + 1) % SIDES;
        builder.tri(base, first[next], first[s]);
        builder.tri(tip, last[s], last[next]);
    }
}

/// The back's colour above and the belly's below, blended round the flank.
fn countershaded(back: [f32; 3], belly: [f32; 3]) -> impl Fn(f32) -> LinearRgba {
    move |up| {
        let t = crate::util::smoothstep(-0.4, 0.4, up);
        let mix = |i: usize| belly[i] + (back[i] - belly[i]) * t;
        linear([mix(0), mix(1), mix(2)])
    }
}

/// The body: a spindle from the tail end to the neck, deepest at the chest.
pub fn torso(body: &FlyerBody) -> Mesh {
    let mut builder = MeshBuilder::new();
    let r = body.body_radius;
    spindle(
        &mut builder,
        Mat4::from_translation(Vec3::Z * -body.body_length * 0.5),
        body.body_length,
        6,
        |t| r * (0.2 + 0.8 * (PI * t.powf(0.8)).sin().max(0.0).powf(0.6)),
        countershaded(body.plumage.back, body.plumage.belly),
    );
    builder.build()
}

/// The head, from the base of the neck: the neck, the skull, the beak bent
/// down by its droop, and a crest swept back and up off the skull, flattened
/// side to side.
pub fn head(body: &FlyerBody) -> Mesh {
    let mut builder = MeshBuilder::new();
    let colours = body.plumage;
    let h = body.head_radius;
    let neck_root = body.body_radius * 0.45;
    spindle(
        &mut builder,
        Mat4::IDENTITY,
        body.neck_length.max(0.01),
        2,
        |t| neck_root + (h * 0.85 - neck_root) * t,
        countershaded(colours.back, colours.belly),
    );
    let skull_at = body.neck_length;
    spindle(
        &mut builder,
        Mat4::from_translation(Vec3::Z * skull_at),
        body.head_length.max(0.01),
        3,
        |t| h * (1.0 - 0.35 * t) * (1.0 + 0.15 * (PI * t).sin()),
        |_| linear(colours.head),
    );
    let beak_at = skull_at + body.head_length;
    spindle(
        &mut builder,
        Mat4::from_translation(Vec3::Z * beak_at) * Mat4::from_rotation_x(body.beak_droop),
        body.beak_length.max(0.01),
        3,
        |t| h * 0.6 * (1.0 - t).powf(0.8) + 0.002,
        |_| linear(colours.beak),
    );
    if body.crest_length > 0.0 {
        // Pointing back and a little up: a rotation about X turns +Z to
        // (0, −sin, cos), so this is the angle that gives (0, 0.33, −0.94).
        let back_and_up = -(PI - 0.336);
        spindle(
            &mut builder,
            Mat4::from_translation(Vec3::new(0.0, h * 0.55, skull_at + body.head_length * 0.35))
                * Mat4::from_scale(Vec3::new(0.3, 1.0, 1.0))
                * Mat4::from_rotation_x(back_and_up),
            body.crest_length,
            3,
            |t| h * 0.9 * (1.0 - t).powf(0.7) + 0.002,
            |_| linear(colours.crest),
        );
    }
    builder.build()
}

/// A triangle facing `facing`, whichever way round its corners come, with
/// vertices of its own so the sheet it is part of is flat-shaded.
fn facing_tri(builder: &mut MeshBuilder, corners: [Vec3; 3], colour: LinearRgba, facing: Vec3) {
    let [a, b, c] = corners;
    let order = if (b - a).cross(c - a).dot(facing) >= 0.0 {
        [a, b, c]
    } else {
        [a, c, b]
    };
    let ids = order.map(|p| builder.push_painted(p, Vec2::ZERO, colour));
    builder.tri(ids[0], ids[1], ids[2]);
}

/// A thin sheet in a wing's plane (local XZ) between a run of leading and
/// trailing edge points: two layers `thickness` apart, the top one facing up
/// in `top` and the bottom one facing down in `under`.
fn sheet(
    builder: &mut MeshBuilder,
    edges: &[(Vec3, Vec3)],
    top: LinearRgba,
    under: LinearRgba,
    thickness: f32,
) {
    for (layer, colour) in [(1.0f32, top), (-1.0, under)] {
        let lift = Vec3::Y * layer * thickness * 0.5;
        for pair in edges.windows(2) {
            let ((le0, te0), (le1, te1)) = (pair[0], pair[1]);
            let facing = Vec3::Y * layer;
            facing_tri(
                builder,
                [le0 + lift, le1 + lift, te1 + lift],
                colour,
                facing,
            );
            facing_tri(
                builder,
                [le0 + lift, te1 + lift, te0 + lift],
                colour,
                facing,
            );
        }
    }
}

/// How far apart a wing's two sheets are.
fn wing_thickness(body: &FlyerBody) -> f32 {
    (root_chord(body) * 0.02).max(0.004)
}

/// The leading and trailing edge, `s` of the way from the shoulder to the
/// wrist, as (forward, back) in the wing's own Z. The same at the wrist as
/// [`hand_edges`] at its start, so the two halves meet.
fn arm_edges(body: &FlyerBody, s: f32) -> (f32, f32) {
    let c0 = root_chord(body);
    match body.wing {
        Wing::Membrane => {
            let lead = c0 * (0.25 + 0.05 * s);
            (lead, lead - c0 * (1.0 - 0.35 * s))
        }
        Wing::Feathered { .. } => (c0 * 0.3, c0 * 0.3 - c0),
    }
}

/// A pterosaur's hand, `s` of the way from the wrist to the tip: swept back
/// and narrowing to a point.
fn hand_edges(body: &FlyerBody, s: f32) -> (f32, f32) {
    let c0 = root_chord(body);
    let wrist = c0 * 0.65;
    let lead = c0 * 0.3 - s * s * wrist * 0.9;
    // A sliver left at the very tip, so the last face is not a line; none
    // at the wrist, where it has to meet the arm exactly.
    let chord = wrist * (1.0 - s).max(0.0).powf(0.75) + 0.01 * c0 * s;
    (lead, lead - chord)
}

/// The wing from shoulder to wrist.
pub fn inner_wing(body: &FlyerBody, side: WingSide) -> Mesh {
    let (arm, _) = span(body);
    let steps = 4;
    let edges: Vec<(Vec3, Vec3)> = (0..=steps)
        .map(|k| {
            let s = k as f32 / steps as f32;
            let x = side.sign() * s * arm;
            let (lead, trail) = arm_edges(body, s);
            (Vec3::new(x, 0.0, lead), Vec3::new(x, 0.0, trail))
        })
        .collect();
    let mut builder = MeshBuilder::new();
    sheet(
        &mut builder,
        &edges,
        linear(body.plumage.wing_top),
        linear(body.plumage.wing_under),
        wing_thickness(body),
    );
    builder.build()
}

/// How much of a bird's hand is the solid part before the flight feathers
/// part into fingers.
const PALM: f32 = 0.35;

/// The wing from wrist to tip: a pterosaur's swept point, or a bird's palm
/// and its spread flight feathers.
pub fn outer_wing(body: &FlyerBody, side: WingSide) -> Mesh {
    let (_, hand) = span(body);
    let x = |s: f32| side.sign() * s * hand;
    let top = linear(body.plumage.wing_top);
    let under = linear(body.plumage.wing_under);
    let thickness = wing_thickness(body);
    let mut builder = MeshBuilder::new();
    match body.wing {
        Wing::Membrane => {
            let steps = 6;
            let edges: Vec<(Vec3, Vec3)> = (0..=steps)
                .map(|k| {
                    let s = k as f32 / steps as f32;
                    let (lead, trail) = hand_edges(body, s);
                    (Vec3::new(x(s), 0.0, lead), Vec3::new(x(s), 0.0, trail))
                })
                .collect();
            sheet(&mut builder, &edges, top, under, thickness);
        }
        Wing::Feathered { fingers } => {
            let c0 = root_chord(body);
            let lead = c0 * 0.3;
            let chord_at = |s: f32| c0 * (1.0 - 0.15 * s / PALM);
            let edges: Vec<(Vec3, Vec3)> = (0..=2)
                .map(|k| {
                    let s = PALM * k as f32 / 2.0;
                    (
                        Vec3::new(x(s), 0.0, lead),
                        Vec3::new(x(s), 0.0, lead - chord_at(s)),
                    )
                })
                .collect();
            sheet(&mut builder, &edges, top, under, thickness);
            // The flight feathers, fanned from the palm's outer edge: the
            // leading ones straight out, the trailing ones swept back, and
            // gaps between them — the fingers.
            let fingers = fingers.max(1);
            let palm = chord_at(PALM);
            let width = palm / fingers as f32 * 0.9;
            for k in 0..fingers {
                let along = if fingers == 1 {
                    0.0
                } else {
                    k as f32 / (fingers - 1) as f32
                };
                let root = Vec3::new(
                    x(PALM),
                    0.0,
                    lead - (k as f32 + 0.5) / fingers as f32 * palm,
                );
                let angle = 0.05 + (-0.6 - 0.05) * along;
                let out = Vec3::new(side.sign() * angle.cos(), 0.0, angle.sin());
                let length = (1.0 - PALM) * hand * (1.0 - 0.45 * along);
                let across = Vec3::new(-out.z, 0.0, out.x).normalize() * side.sign();
                let tip = root + out * length;
                sheet(
                    &mut builder,
                    &[
                        (root + across * width * 0.5, root - across * width * 0.5),
                        (tip + across * width * 0.22, tip - across * width * 0.22),
                    ],
                    top,
                    under,
                    thickness,
                );
            }
        }
    }
    builder.build()
}

/// The tail, from the back of the body: a bird's fan, a Dimorphodon's long
/// tail with its vane, or a Pteranodon's stub. `None` for no tail at all.
pub fn tail(body: &FlyerBody) -> Option<Mesh> {
    if body.tail_length <= 0.01 {
        return None;
    }
    let colours = body.plumage;
    let length = body.tail_length;
    let r = body.body_radius;
    let mut builder = MeshBuilder::new();
    let backwards = Mat4::from_rotation_y(PI);
    match body.wing {
        Wing::Membrane if length >= 0.2 => {
            spindle(
                &mut builder,
                backwards,
                length,
                3,
                |t| r * (0.3 - 0.22 * t),
                countershaded(colours.back, colours.belly),
            );
            // The vane: a diamond stood upright at the tip, two layers.
            let vane = length * 0.25;
            let at = -length;
            let points = [
                Vec3::new(0.0, 0.0, at + vane * 0.1),
                Vec3::new(0.0, vane * 0.45, at - vane * 0.5),
                Vec3::new(0.0, 0.0, at - vane),
                Vec3::new(0.0, -vane * 0.45, at - vane * 0.5),
            ];
            let colour = linear(colours.crest);
            for layer in [1.0f32, -1.0] {
                let side = Vec3::X * layer * 0.002;
                let facing = Vec3::X * layer;
                facing_tri(
                    &mut builder,
                    [points[0] + side, points[1] + side, points[2] + side],
                    colour,
                    facing,
                );
                facing_tri(
                    &mut builder,
                    [points[0] + side, points[2] + side, points[3] + side],
                    colour,
                    facing,
                );
            }
        }
        Wing::Membrane => {
            spindle(
                &mut builder,
                backwards,
                length,
                2,
                |t| r * 0.35 * (1.0 - 0.8 * t),
                countershaded(colours.back, colours.belly),
            );
        }
        Wing::Feathered { .. } => {
            // A fan, flat and level, widening back from the rump. A raven's
            // comes to a wedge; an eagle's is near square.
            let wedge = match body.wing {
                Wing::Feathered { fingers } if fingers <= 5 => 0.25,
                _ => 0.05,
            };
            let (root, end) = (r * 0.7, length * 0.45);
            let rim = [
                Vec3::new(root, 0.0, 0.0),
                Vec3::new(end, 0.0, -length),
                Vec3::new(0.0, 0.0, -length * (1.0 + wedge)),
                Vec3::new(-end, 0.0, -length),
                Vec3::new(-root, 0.0, 0.0),
            ];
            let middle = Vec3::new(0.0, 0.0, -length * 0.5);
            let thickness = (length * 0.02).max(0.003);
            for (layer, colour) in [(1.0f32, colours.back), (-1.0, colours.belly)] {
                let lift = Vec3::Y * layer * thickness * 0.5;
                for k in 0..rim.len() {
                    let next = (k + 1) % rim.len();
                    facing_tri(
                        &mut builder,
                        [middle + lift, rim[k] + lift, rim[next] + lift],
                        linear(colour),
                        Vec3::Y * layer,
                    );
                }
            }
        }
    }
    Some(builder.build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::flyers::FlyerSpecies;
    use bevy::render::mesh::VertexAttributeValues;

    fn points(mesh: &Mesh) -> Vec<Vec3> {
        let Some(VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("a mesh has positions");
        };
        positions.iter().map(|&p| Vec3::from_array(p)).collect()
    }

    fn triangles(mesh: &Mesh) -> Vec<[Vec3; 3]> {
        let p = points(mesh);
        let indices: Vec<usize> = mesh.indices().expect("indexed").iter().collect();
        indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&[a, b, c]| [p[a], p[b], p[c]])
            .collect()
    }

    /// Every kind builds every part, small enough for a flock: under 600
    /// triangles a flyer.
    #[test]
    fn every_flyer_builds_its_parts_in_budget() {
        for species in FlyerSpecies::all() {
            let body = &species.body;
            let mut parts = vec![torso(body), head(body)];
            parts.extend(tail(body));
            for side in [WingSide::Left, WingSide::Right] {
                parts.push(inner_wing(body, side));
                parts.push(outer_wing(body, side));
            }
            let mut total = 0;
            for mesh in &parts {
                let count = triangles(mesh).len();
                assert!(count > 0, "{}: a part with no triangles", species.name);
                assert!(
                    mesh.attribute(Mesh::ATTRIBUTE_COLOR).is_some(),
                    "{}: unpainted",
                    species.name
                );
                total += count;
            }
            assert!(total < 600, "{} is {total} triangles", species.name);
        }
    }

    /// The wings, assembled at rest, span what the species says, each on its
    /// own side; the two halves meet at the wrist; and each wing's top sheet
    /// faces up and its bottom one down.
    #[test]
    fn the_wings_span_the_wingspan_and_face_both_ways() {
        for species in FlyerSpecies::all() {
            let body = &species.body;
            let rig = rig(body);
            let (arm, _) = span(body);
            for side in [WingSide::Left, WingSide::Right] {
                let inner = points(&inner_wing(body, side));
                let outer = points(&outer_wing(body, side));
                assert!(
                    inner
                        .iter()
                        .chain(&outer)
                        .all(|p| p.x * side.sign() >= -1e-4),
                    "{}: a wing crosses to the other side",
                    species.name
                );
                let reach = rig.shoulder.x
                    + rig.wrist
                    + outer.iter().map(|p| p.x * side.sign()).fold(0.0, f32::max);
                let half = body.wingspan * 0.5;
                assert!(
                    (reach - half).abs() < half * 0.1,
                    "{}: the wing reaches {reach:.2} m for a {half:.2} m half span",
                    species.name
                );
                // The arm's edge at the wrist is the hand's at its start.
                let at_wrist = |mesh: &[Vec3], x: f32| -> (f32, f32) {
                    let near: Vec<&Vec3> = mesh.iter().filter(|p| (p.x - x).abs() < 1e-3).collect();
                    let most = near.iter().map(|p| p.z).fold(f32::MIN, f32::max);
                    let least = near.iter().map(|p| p.z).fold(f32::MAX, f32::min);
                    (most, least)
                };
                let (arm_lead, arm_trail) = at_wrist(&inner, side.sign() * arm);
                let (hand_lead, hand_trail) = at_wrist(&outer, 0.0);
                assert!(
                    (arm_lead - hand_lead).abs() < 1e-3 && (arm_trail - hand_trail).abs() < 1e-3,
                    "{}: the wing parts at the wrist",
                    species.name
                );
                for mesh in [inner_wing(body, side), outer_wing(body, side)] {
                    for [a, b, c] in triangles(&mesh) {
                        let normal = (b - a).cross(c - a);
                        if normal.length() < 1e-9 {
                            continue;
                        }
                        let layer = (a.y + b.y + c.y) / 3.0;
                        assert!(
                            normal.y * layer > 0.0,
                            "{}: a wing face at {layer} faces {normal}",
                            species.name
                        );
                    }
                }
            }
        }
    }

    /// The Pteranodon's head is its beak and its crest: the beak runs well
    /// ahead of the skull and the crest well back behind it, above it.
    #[test]
    fn a_pteranodon_has_its_beak_and_crest() {
        let body = FlyerSpecies::pteranodon().body;
        let p = points(&head(&body));
        let front = p.iter().map(|v| v.z).fold(f32::MIN, f32::max);
        let skull_end = body.neck_length + body.head_length;
        assert!(
            front > skull_end + body.beak_length * 0.9,
            "the beak ends at {front}"
        );
        let crest_tip = p
            .iter()
            .filter(|v| v.y > body.head_radius)
            .map(|v| v.z)
            .fold(f32::MAX, f32::min);
        assert!(
            crest_tip < body.neck_length + body.head_length * 0.35 - body.crest_length * 0.8,
            "the crest reaches back only to {crest_tip}"
        );
    }
}
