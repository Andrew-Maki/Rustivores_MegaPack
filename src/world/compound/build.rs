//! The compounds as drawn: a timber palisade, a sliding gate between two tall
//! posts, a whitewashed blockhouse with a flat roof and a ladder, and a
//! catwalk along the back wall with its steep stair.
//!
//! Primitive geometry only, merged into a few meshes per compound and painted
//! with vertex colour, the way the plants are: three hundred palisade logs as
//! three hundred entities would be three hundred draws for one wall. Every
//! piece drawn here stands where [`Compound`]'s boxes say it does — the
//! drawing is laid out from the same numbers, never the other way round.

use bevy::prelude::*;

use super::{CompoundParams, Compounds, Gate};
use crate::util::{hash3, unit};
use crate::world::heightfield::{Heightfield, TerrainParams};
use crate::world::plants::MeshBuilder;
use crate::world::terrain::DropZone;

/// Every entity a compound is drawn with. Not a `WorldEntity`: the world
/// builder's sweep would take them on every rebuild, including the ones that
/// leave the compounds exactly where they were. [`build_compounds`] clears
/// its own, whenever what they were built from changes.
#[derive(Component)]
pub struct CompoundPart;

/// The sliding half of a gate, moved by [`slide_doors`].
#[derive(Component)]
pub struct GateDoor {
    pub site: usize,
}

/// Lay the compounds out from the heightfield's pads and draw them — once,
/// and again whenever the pads, the shape or the drop zone the gates face
/// change.
#[expect(
    clippy::too_many_arguments,
    reason = "a build reads the pads, the shape and the drop zone the gates \
              face, and needs asset storage and its own old parts to clear"
)]
pub fn build_compounds(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    field: Res<Heightfield>,
    terrain: Res<TerrainParams>,
    drop_zone: Res<DropZone>,
    params: Res<CompoundParams>,
    mut compounds: ResMut<Compounds>,
    parts: Query<Entity, With<CompoundPart>>,
) {
    let key = (
        field.pads().to_vec(),
        params.shape.clone(),
        drop_zone.0.xz(),
    );
    if compounds.built_from.as_ref() == Some(&key) {
        return;
    }
    for entity in &parts {
        commands.entity(entity).despawn();
    }
    *compounds = Compounds::lay_out(
        field.pads(),
        &params.shape,
        drop_zone.0.xz(),
        terrain.compounds.side,
    );

    let material = materials.add(StandardMaterial {
        // White: every piece paints its own colour.
        base_color: Color::WHITE,
        perceptual_roughness: 0.88,
        ..default()
    });

    for (index, site) in compounds.sites.iter().enumerate() {
        let mut stockade = MeshBuilder::new();
        palisade(&mut stockade, site);
        let mut works = MeshBuilder::new();
        blockhouse(&mut works, site);
        catwalk(&mut works, site);
        ladder(&mut works, site);

        for (mesh, name) in [(stockade, "Compound palisade"), (works, "Compound works")] {
            commands.spawn((
                Mesh3d(meshes.add(mesh.build())),
                MeshMaterial3d(material.clone()),
                Transform::IDENTITY,
                CompoundPart,
                Name::new(name),
            ));
        }

        // The door, built round its own centre so sliding it is a
        // translation.
        let mut door = MeshBuilder::new();
        gate_door(&mut door, &site.gate);
        let centre = site.gate.closed_centre();
        commands.spawn((
            Mesh3d(meshes.add(door.build())),
            MeshMaterial3d(material.clone()),
            Transform::from_xyz(centre.x, site.level, centre.y),
            GateDoor { site: index },
            CompoundPart,
            Name::new("Compound gate"),
        ));
    }
    if !compounds.sites.is_empty() {
        info!(
            "Compounds: {} built, gates facing the drop zone",
            compounds.sites.len()
        );
    }
}

/// Put each gate's door where its cycle has it.
pub fn slide_doors(compounds: Res<Compounds>, mut doors: Query<(&GateDoor, &mut Transform)>) {
    for (door, mut transform) in &mut doors {
        let Some(site) = compounds.sites.get(door.site) else {
            continue;
        };
        let gate = &site.gate;
        let at = gate.closed_centre() + gate.across * gate.slid();
        transform.translation = Vec3::new(at.x, site.level, at.y);
    }
}

fn srgb(r: f32, g: f32, b: f32) -> LinearRgba {
    Color::srgb(r, g, b).to_linear()
}

/// An axis-aligned box, every face its own four vertices so the shading is
/// flat — the look of the rest of the island.
fn cuboid(b: &mut MeshBuilder, min: Vec3, max: Vec3, colour: LinearRgba) {
    let c = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
    let (x0, y0, z0, x1, y1, z1) = (min.x, min.y, min.z, max.x, max.y, max.z);
    // Each face counter-clockwise seen from outside.
    let faces = [
        [c(x0, y0, z1), c(x1, y0, z1), c(x1, y1, z1), c(x0, y1, z1)], // +z
        [c(x1, y0, z0), c(x0, y0, z0), c(x0, y1, z0), c(x1, y1, z0)], // -z
        [c(x1, y0, z1), c(x1, y0, z0), c(x1, y1, z0), c(x1, y1, z1)], // +x
        [c(x0, y0, z0), c(x0, y0, z1), c(x0, y1, z1), c(x0, y1, z0)], // -x
        [c(x0, y1, z1), c(x1, y1, z1), c(x1, y1, z0), c(x0, y1, z0)], // +y
        [c(x0, y0, z0), c(x1, y0, z0), c(x1, y0, z1), c(x0, y0, z1)], // -y
    ];
    for [p, q, r, s] in faces {
        let i = b.push_painted(p, Vec2::ZERO, colour);
        let j = b.push_painted(q, Vec2::X, colour);
        let k = b.push_painted(r, Vec2::ONE, colour);
        let l = b.push_painted(s, Vec2::Y, colour);
        b.quad(i, j, k, l);
    }
}

/// A box between two points, `half` thick either way across it — a beam,
/// a stringer, a brace. `up` picks which way its thickness is measured.
fn beam(b: &mut MeshBuilder, from: Vec3, to: Vec3, half: Vec2, up: Vec3, colour: LinearRgba) {
    let along = (to - from).normalize_or(Vec3::Y);
    let side = along.cross(up).normalize_or(Vec3::X) * half.x;
    let top = side.cross(along).normalize_or(Vec3::Y) * half.y;
    let corners = |p: Vec3| {
        [
            p - side - top,
            p + side - top,
            p + side + top,
            p - side + top,
        ]
    };
    let (a, z) = (corners(from), corners(to));
    // Four sides and two ends, flat, wound to face outward.
    for k in 0..4 {
        let n = (k + 1) % 4;
        let i = b.push_painted(a[k], Vec2::ZERO, colour);
        let j = b.push_painted(z[k], Vec2::X, colour);
        let l = b.push_painted(z[n], Vec2::ONE, colour);
        let m = b.push_painted(a[n], Vec2::Y, colour);
        b.quad(i, j, l, m);
    }
    for (ends, near_end) in [(a, true), (z, false)] {
        let idx: Vec<u32> = ends
            .iter()
            .map(|&p| b.push_painted(p, Vec2::ZERO, colour))
            .collect();
        if near_end {
            b.quad(idx[0], idx[1], idx[2], idx[3]);
        } else {
            b.quad(idx[3], idx[2], idx[1], idx[0]);
        }
    }
}

/// One palisade log: a six-sided post with a pointed top.
fn log(b: &mut MeshBuilder, base: Vec3, radius: f32, height: f32, colour: LinearRgba) {
    const SIDES: usize = 6;
    let ring = |y: f32, r: f32| -> Vec<Vec3> {
        (0..SIDES)
            .map(|s| {
                let a = s as f32 / SIDES as f32 * std::f32::consts::TAU;
                base + Vec3::new(a.cos() * r, y, a.sin() * r)
            })
            .collect()
    };
    let bottom = ring(0.0, radius);
    let shoulder = ring(height - radius * 1.6, radius);
    let tip = base + Vec3::Y * height;
    for s in 0..SIDES {
        let n = (s + 1) % SIDES;
        let i = b.push_painted(bottom[s], Vec2::ZERO, colour);
        let j = b.push_painted(bottom[n], Vec2::X, colour);
        let k = b.push_painted(shoulder[n], Vec2::ONE, colour);
        let l = b.push_painted(shoulder[s], Vec2::Y, colour);
        b.quad(i, l, k, j);
        // The point, a shade lighter where it was cut.
        let cut = colour * 1.25;
        let p = b.push_painted(shoulder[s], Vec2::ZERO, cut);
        let q = b.push_painted(shoulder[n], Vec2::X, cut);
        let t = b.push_painted(tip, Vec2::ONE, cut);
        b.tri(p, t, q);
    }
}

/// The walls as a row of logs on each side, with two rails along the inside
/// and the gate posts and lintel. Logs are placed from the same boxes the
/// collision uses, so the palisade is exactly as thick and as tall as the
/// wall a hunter bumps into.
fn palisade(b: &mut MeshBuilder, site: &super::Compound) {
    let t = site.wall_thickness;
    let radius = t * 0.5;
    let spacing = radius * 1.85;
    let height = site.wall_height;
    let gate_half = site.gate.width * 0.5;
    let half = site.half;
    let mut index = 0u32;
    // Each wall run in the compound's frame: from, to (along the wall), and
    // which wall it is.
    let runs: [(Vec2, Vec2); 5] = [
        (Vec2::new(-half, half), Vec2::new(half, half)),
        (Vec2::new(-half, -half), Vec2::new(-half, half)),
        (Vec2::new(half, -half), Vec2::new(half, half)),
        (Vec2::new(-half, -half), Vec2::new(-gate_half, -half)),
        (Vec2::new(gate_half, -half), Vec2::new(half, -half)),
    ];
    let world = |a: f32, n: f32, y: f32| {
        let p = site.centre + site.across * a + site.inward * n;
        Vec3::new(p.x, site.level + y, p.y)
    };
    for (from, to) in runs {
        let length = from.distance(to);
        let count = (length / spacing).round().max(1.0) as usize;
        for k in 0..=count {
            let p = from.lerp(to, k as f32 / count as f32);
            // A little wander in height and tone, so it reads as timber.
            let wander = unit(hash3(index, 0xC0A1_1001, 3));
            let tone = 0.85 + 0.3 * unit(hash3(index, 0xC0A1_1002, 5));
            index += 1;
            log(
                b,
                world(p.x, p.y, -1.0),
                radius * 1.02,
                height + 1.0 + (wander - 0.5) * 0.35,
                srgb(0.40 * tone, 0.30 * tone, 0.20 * tone),
            );
        }
    }
    // Rails, inside, along each full side and the two gate-side runs.
    let rail = srgb(0.30, 0.22, 0.15);
    let inner = half - t * 0.5 - 0.06;
    for y in [1.0, height - 0.6] {
        let rails = [
            ((-inner, inner), (inner, inner)),
            ((-inner, -inner), (-inner, inner)),
            ((inner, -inner), (inner, inner)),
            ((-inner, -inner), (-gate_half - 0.6, -inner)),
            ((gate_half + 0.6, -inner), (inner, -inner)),
        ];
        for ((a0, n0), (a1, n1)) in rails {
            beam(
                b,
                world(a0, n0, y),
                world(a1, n1, y),
                Vec2::new(0.06, 0.1),
                Vec3::Y,
                rail,
            );
        }
    }
    // The gate posts and the lintel over them: taller, darker, squared.
    let post = srgb(0.24, 0.18, 0.12);
    for side in [-1.0, 1.0] {
        let a = side * (gate_half + 0.3);
        let lo = world(a - 0.3, -half - t * 0.5 - 0.1, -1.0);
        let hi = world(a + 0.3, -half + t * 0.5 + 0.1, height + 0.8);
        cuboid(b, lo.min(hi), lo.max(hi), post);
    }
    let lo = world(-gate_half - 0.6, -half - 0.25, height + 0.35);
    let hi = world(gate_half + 0.6, -half + 0.25, height + 0.65);
    cuboid(b, lo.min(hi), lo.max(hi), post);
}

/// The blockhouse: whitewashed walls, a dark door facing the gate, two dark
/// windows, and a flat roof slab overhanging a little.
fn blockhouse(b: &mut MeshBuilder, site: &super::Compound) {
    let roof = site.building;
    let walls = Vec3::new(0.3, 0.0, 0.3);
    let wall_min = Vec3::new(roof.min.x, site.level - 0.5, roof.min.z) + walls;
    let wall_max = Vec3::new(roof.max.x, roof.min.y, roof.max.z) - walls;
    cuboid(b, wall_min, wall_max, srgb(0.66, 0.63, 0.56));
    cuboid(b, roof.min, roof.max, srgb(0.27, 0.26, 0.25));
    // A low parapet lip so the roof edge reads as an edge.
    let lip = srgb(0.36, 0.35, 0.33);
    let (lo, hi) = (roof.min, roof.max);
    let y = (hi.y, hi.y + 0.15);
    cuboid(
        b,
        Vec3::new(lo.x, y.0, lo.z),
        Vec3::new(hi.x, y.1, lo.z + 0.12),
        lip,
    );
    cuboid(
        b,
        Vec3::new(lo.x, y.0, hi.z - 0.12),
        Vec3::new(hi.x, y.1, hi.z),
        lip,
    );
    cuboid(
        b,
        Vec3::new(lo.x, y.0, lo.z),
        Vec3::new(lo.x + 0.12, y.1, hi.z),
        lip,
    );
    cuboid(
        b,
        Vec3::new(hi.x - 0.12, y.0, lo.z),
        Vec3::new(hi.x, y.1, hi.z),
        lip,
    );

    // The door, on the face towards the gate, proud of the wall by a few
    // centimetres so it never fights the wall for the same pixels.
    let dark = srgb(0.13, 0.10, 0.08);
    let front = -site.inward;
    let face_centre = {
        let mid = (wall_min + wall_max) * 0.5;
        let extent = (wall_max - wall_min) * 0.5;
        mid + Vec3::new(front.x * extent.x, 0.0, front.y * extent.z)
    };
    let across = Vec3::new(site.across.x, 0.0, site.across.y);
    let out = Vec3::new(front.x, 0.0, front.y);
    let slab = |centre: Vec3, half_along: f32, y0: f32, y1: f32| {
        let p = centre - across * half_along + Vec3::Y * (y0 - centre.y);
        let q = centre + across * half_along + out * 0.06 + Vec3::Y * (y1 - centre.y);
        (p.min(q), p.max(q))
    };
    let (p, q) = slab(face_centre, 0.6, site.level, site.level + 2.1);
    cuboid(b, p, q, dark);
    for offset in [-2.6, 2.6] {
        let (p, q) = slab(
            face_centre + across * offset,
            0.5,
            site.level + 1.3,
            site.level + 2.2,
        );
        cuboid(b, p, q, srgb(0.10, 0.12, 0.14));
    }
}

/// The catwalk: a planked deck on posts, its handrail, and the steep stair
/// with treads between two stringers.
fn catwalk(b: &mut MeshBuilder, site: &super::Compound) {
    let deck = site.deck;
    let plank = srgb(0.50, 0.38, 0.25);
    let timber = srgb(0.33, 0.25, 0.17);
    cuboid(b, deck.min, deck.max, plank);
    let thin = |solid: &super::Solid| {
        let size = solid.max - solid.min;
        size.x.min(size.z) < 0.2 && *solid != site.building
    };
    // The posts under the deck, drawn as their boxes.
    for solid in site.solids.iter().filter(|it| thin(it)) {
        if solid.min.y < site.level - 0.1 && solid.max.y < deck.max.y {
            cuboid(b, solid.min, solid.max, timber);
        }
    }
    // The handrails: collision is a solid metre-high strip, so nothing
    // walks off the deck through a gap; drawn as a top rail on balusters, so
    // the deck reads as a walkway and not a wall.
    for solid in site.solids.iter().filter(|it| thin(it)) {
        if (solid.min.y - deck.max.y).abs() > 0.01 {
            continue;
        }
        let (lo, hi) = (solid.min, solid.max);
        cuboid(
            b,
            Vec3::new(lo.x, hi.y - 0.08, lo.z),
            Vec3::new(hi.x, hi.y, hi.z),
            timber,
        );
        let long = if hi.x - lo.x > hi.z - lo.z { 0 } else { 2 };
        let length = hi[long] - lo[long];
        let count = (length / 1.5).ceil().max(1.0) as usize;
        for k in 0..=count {
            let mut a = lo;
            let mut z = hi;
            let at = lo[long] + (length - 0.06) * k as f32 / count as f32;
            a[long] = at;
            z[long] = at + 0.06;
            cuboid(b, a, Vec3::new(z.x, hi.y - 0.08, z.z), timber);
        }
    }
    // The stair's stringers as the sloped beams they are (their collision
    // boxes are full height, to keep a body off the stair's sides).
    let stair = &site.stair;
    let axis = if stair.rise.x != 0.0 { 0 } else { 1 };
    let sign = stair.rise[axis].signum();
    let (foot_at, head_at) = if sign > 0.0 {
        (stair.min[axis], stair.max[axis])
    } else {
        (stair.max[axis], stair.min[axis])
    };
    let across = 1 - axis;
    for side in [stair.min[across] - 0.04, stair.max[across] + 0.04] {
        let point = |along: f32, y: f32| {
            let mut p = Vec2::ZERO;
            p[axis] = along;
            p[across] = side;
            Vec3::new(p.x, y, p.y)
        };
        let up = Vec3::Y;
        beam(
            b,
            point(foot_at, stair.low),
            point(head_at, stair.high),
            Vec2::new(0.04, 0.12),
            up,
            timber,
        );
        // And a handrail up it, a metre above the treads.
        beam(
            b,
            point(foot_at, stair.low + 0.95),
            point(head_at, stair.high + 0.95),
            Vec2::splat(0.035),
            up,
            timber,
        );
        beam(
            b,
            point(foot_at, stair.low),
            point(foot_at, stair.low + 0.95),
            Vec2::splat(0.035),
            up,
            timber,
        );
    }
    // Treads up the stair, a rise apart, the stair's whole width.
    let stair = &site.stair;
    let rise = 0.24;
    let steps = ((stair.high - stair.low) / rise).ceil() as usize;
    let axis = if stair.rise.x != 0.0 { 0 } else { 1 };
    let sign = stair.rise[axis].signum();
    let foot = if sign > 0.0 {
        stair.min[axis]
    } else {
        stair.max[axis]
    };
    let run = stair.max[axis] - stair.min[axis];
    for k in 1..=steps {
        let f = k as f32 / steps as f32;
        let y = stair.low + (stair.high - stair.low) * f;
        let (c0, c1) = (foot + sign * (run * f - 0.22), foot + sign * run * f);
        let (mut lo, mut hi) = (stair.min, stair.max);
        lo[axis] = c0.min(c1);
        hi[axis] = c0.max(c1);
        cuboid(
            b,
            Vec3::new(lo.x, y - 0.05, lo.y),
            Vec3::new(hi.x, y, hi.y),
            plank,
        );
    }
}

/// The ladder: two rails from the ground to a metre above the roof edge, and
/// rungs a hand-span apart.
fn ladder(b: &mut MeshBuilder, site: &super::Compound) {
    let ladder = &site.ladder;
    let metal = srgb(0.36, 0.37, 0.39);
    let side = Vec2::new(-ladder.out.y, ladder.out.x);
    let at = |p: Vec2, y: f32| Vec3::new(p.x, y, p.y);
    for s in [-0.25, 0.25] {
        let p = ladder.on + side * s - ladder.out * 0.1;
        beam(
            b,
            at(p, ladder.bottom - 0.2),
            at(p, ladder.roof + 1.0),
            Vec2::splat(0.03),
            Vec3::new(ladder.out.x, 0.0, ladder.out.y),
            metal,
        );
    }
    let rungs = ((ladder.roof - ladder.bottom) / 0.3).floor() as usize;
    for k in 1..=rungs + 2 {
        let y = ladder.bottom + k as f32 * 0.3;
        let p = ladder.on - ladder.out * 0.1;
        beam(
            b,
            at(p - side * 0.25, y),
            at(p + side * 0.25, y),
            Vec2::splat(0.02),
            Vec3::Y,
            metal,
        );
    }
}

/// The door: vertical planks, two iron bands and a brace, around its own
/// centre at ground level.
fn gate_door(b: &mut MeshBuilder, gate: &Gate) {
    let half_along = gate.width * 0.5 + gate.overlap;
    let across = Vec3::new(gate.across.x, 0.0, gate.across.y);
    let inward = Vec3::new(gate.inward.x, 0.0, gate.inward.y);
    let planks = 9;
    let width = half_along * 2.0 / planks as f32;
    for k in 0..planks {
        let tone = 0.85 + 0.3 * unit(hash3(k, 0xC0A1_2001, 1));
        let a0 = -half_along + k as f32 * width;
        let p = across * (a0 + 0.01) - inward * (gate.door_thickness * 0.5);
        let q = across * (a0 + width - 0.01)
            + inward * (gate.door_thickness * 0.5)
            + Vec3::Y * gate.height;
        cuboid(
            b,
            p.min(q),
            p.max(q),
            srgb(0.46 * tone, 0.34 * tone, 0.21 * tone),
        );
    }
    let iron = srgb(0.16, 0.16, 0.17);
    for y in [0.7, gate.height - 0.7] {
        // On the outside face, proud of the planks.
        let p = across * -half_along - inward * (gate.door_thickness * 0.5 + 0.04) + Vec3::Y * y;
        let q = across * half_along - inward * (gate.door_thickness * 0.5) + Vec3::Y * (y + 0.18);
        cuboid(b, p.min(q), p.max(q), iron);
    }
    beam(
        b,
        across * (-half_along + 0.2) - inward * (gate.door_thickness * 0.5 + 0.03) + Vec3::Y * 0.9,
        across * (half_along - 0.2) - inward * (gate.door_thickness * 0.5 + 0.03)
            + Vec3::Y * (gate.height - 0.9),
        Vec2::new(0.1, 0.02),
        inward,
        iron,
    );
}
