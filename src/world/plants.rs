//! Procedural plant meshes.
//!
//! Palms, tree ferns and conifers are generated in code rather than authored,
//! which keeps the island free of asset dependencies and lets every plant be
//! reshaped from the dev panel later.
//!
//! All the parts of one plant are merged into a single mesh. A palm crown is
//! eleven fronds, and spawning those as eleven entities per tree would multiply
//! entity and draw counts by an order of magnitude for no visual gain.

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::mesh::{Indices, PrimitiveTopology};

use std::f32::consts::{PI, TAU};

use crate::util::{hash3, unit};

/// Accumulates triangles, then computes smooth normals from the index buffer on
/// build so generators never have to supply normals by hand.
#[derive(Default)]
pub struct MeshBuilder {
    positions: Vec<Vec3>,
    uvs: Vec<Vec2>,
    /// Per-vertex colour, for generators that paint one. Either every vertex
    /// has one or none does — a mesh with a colour attribute on half its
    /// vertices is not a thing the GPU can draw.
    colours: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl MeshBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, p: Vec3, uv: Vec2) -> u32 {
        self.positions.push(p);
        self.uvs.push(uv);
        (self.positions.len() - 1) as u32
    }

    /// [`push`](Self::push) with a vertex colour, which the standard material
    /// multiplies into its base colour and texture.
    pub fn push_painted(&mut self, p: Vec3, uv: Vec2, colour: LinearRgba) -> u32 {
        self.colours.push(colour.to_f32_array());
        self.push(p, uv)
    }

    pub fn tri(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend_from_slice(&[a, b, c]);
    }

    pub fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.tri(a, b, c);
        self.tri(a, c, d);
    }

    pub fn build(self) -> Mesh {
        let normals = self.face_normals(|i| i);
        self.finish(normals)
    }

    /// Build with normals shared between vertices at the **same position**.
    ///
    /// For a textured tube: the seam has to be two vertices — one at the
    /// start of the texture, one at the end — or the last face would squeeze
    /// the whole texture into itself backwards. Two vertices means two normals,
    /// each seeing only its own side, and a visible crease down the seam. This
    /// averages them back into one.
    pub fn build_welded(self) -> Mesh {
        let mut slot: std::collections::HashMap<[u32; 3], usize> = Default::default();
        let key = |p: Vec3| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()];
        let shared: Vec<usize> = self
            .positions
            .iter()
            .enumerate()
            .map(|(i, &p)| *slot.entry(key(p)).or_insert(i))
            .collect();
        let normals = self.face_normals(|i| shared[i]);
        let normals = (0..self.positions.len())
            .map(|i| normals[shared[i]])
            .collect();
        self.finish(normals)
    }

    /// Area-weighted face normals summed onto `slot(vertex)`, normalised.
    fn face_normals(&self, slot: impl Fn(usize) -> usize) -> Vec<[f32; 3]> {
        let mut normals = vec![Vec3::ZERO; self.positions.len()];

        for &[a, b, c] in self.indices.as_chunks::<3>().0 {
            let (a, b, c) = (a as usize, b as usize, c as usize);
            let face = (self.positions[b] - self.positions[a])
                .cross(self.positions[c] - self.positions[a]);
            normals[slot(a)] += face;
            normals[slot(b)] += face;
            normals[slot(c)] += face;
        }

        normals
            .into_iter()
            .map(|n| n.normalize_or(Vec3::Y).to_array())
            .collect()
    }

    fn finish(self, normals: Vec<[f32; 3]>) -> Mesh {
        assert!(
            self.colours.is_empty() || self.colours.len() == self.positions.len(),
            "painted {} of {} vertices",
            self.colours.len(),
            self.positions.len(),
        );
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(
            Mesh::ATTRIBUTE_POSITION,
            self.positions
                .iter()
                .map(|p| p.to_array())
                .collect::<Vec<_>>(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(
            Mesh::ATTRIBUTE_UV_0,
            self.uvs.iter().map(|uv| uv.to_array()).collect::<Vec<_>>(),
        );
        if !self.colours.is_empty() {
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, self.colours);
        }
        mesh.with_inserted_indices(Indices::U32(self.indices))
    }
}

/// One frond, grown along local +Z from the origin.
///
/// Three vertices per step rather than two: the raised midrib gives the frond a
/// shallow V channel, which is what stops it reading as a flat paper strip from
/// every angle.
fn add_frond(
    builder: &mut MeshBuilder,
    transform: Mat4,
    length: f32,
    half_width: f32,
    droop: f32,
    segments: usize,
) {
    let mut previous: Option<[u32; 3]> = None;

    for step in 0..=segments {
        let t = step as f32 / segments as f32;

        // Quadratic sag, so the frond leaves the trunk straight and only bends
        // over toward the tip.
        let sag = -droop * t * t;
        // Widest at roughly a third of the way out, tapering to a point.
        let serration = 0.86 + 0.14 * (t * segments as f32 * PI).sin().abs();
        let w = half_width * (PI * t.powf(0.7)).sin() * serration;
        let rib = w * 0.30;

        let left = transform.transform_point3(Vec3::new(-w, sag, t * length));
        let mid = transform.transform_point3(Vec3::new(0.0, sag + rib, t * length));
        let right = transform.transform_point3(Vec3::new(w, sag, t * length));

        let row = [
            builder.push(left, Vec2::new(0.0, t)),
            builder.push(mid, Vec2::new(0.5, t)),
            builder.push(right, Vec2::new(1.0, t)),
        ];

        if let Some(prev) = previous {
            builder.quad(prev[0], prev[1], row[1], row[0]);
            builder.quad(prev[1], prev[2], row[2], row[1]);
        }
        previous = Some(row);
    }
}

/// A palm crown: fronds fanned around the trunk top, the lower ones hanging as
/// spent fronds so the silhouette is not a tidy umbrella.
pub fn palm_crown(fronds: usize, length: f32, half_width: f32, droop: f32, seed: u32) -> Mesh {
    let mut builder = MeshBuilder::new();

    for i in 0..fronds {
        let r1 = unit(hash3(seed, i as u32, 0x11));
        let r2 = unit(hash3(seed, i as u32, 0x22));
        let r3 = unit(hash3(seed, i as u32, 0x33));

        let azimuth = i as f32 / fronds as f32 * TAU + (r1 - 0.5) * 0.45;
        // Most fronds arch upward and out; the last couple hang down, dying.
        let dying = i + 2 >= fronds;
        let elevation = if dying {
            -0.75 - r2 * 0.4
        } else {
            0.10 + r2 * 0.55
        };

        let rotation = Quat::from_rotation_y(azimuth) * Quat::from_rotation_x(-elevation);
        let transform = Mat4::from_rotation_translation(rotation, Vec3::ZERO);

        add_frond(
            &mut builder,
            transform,
            length * (0.78 + r3 * 0.42),
            half_width * (0.85 + r1 * 0.3),
            droop * (0.7 + r2 * 0.7),
            9,
        );
    }

    builder.build()
}

/// A low fern: shorter, more upright fronds splaying from a single crown at
/// ground level.
pub fn fern(fronds: usize, length: f32, half_width: f32, seed: u32) -> Mesh {
    let mut builder = MeshBuilder::new();

    for i in 0..fronds {
        let r1 = unit(hash3(seed, i as u32, 0x44));
        let r2 = unit(hash3(seed, i as u32, 0x55));

        let azimuth = i as f32 / fronds as f32 * TAU + (r1 - 0.5) * 0.7;
        let elevation = 0.35 + r2 * 0.55;

        let rotation = Quat::from_rotation_y(azimuth) * Quat::from_rotation_x(-elevation);
        let transform = Mat4::from_rotation_translation(rotation, Vec3::ZERO);

        add_frond(
            &mut builder,
            transform,
            length * (0.7 + r2 * 0.55),
            half_width * (0.8 + r1 * 0.45),
            // Strong droop relative to length, so tips curl over.
            length * 0.55,
            7,
        );
    }

    builder.build()
}

/// A tuft of grass blades, for near-field ground detail.
///
/// Steeper, narrower and far coarser than a fern: these exist in the tens of
/// thousands within a few metres of the camera and are never seen from a
/// distance, so each blade gets three segments and no more.
pub fn grass_tuft(blades: usize, height: f32, half_width: f32, seed: u32) -> Mesh {
    let mut builder = MeshBuilder::new();

    for i in 0..blades {
        let r1 = unit(hash3(seed, i as u32, 0x66));
        let r2 = unit(hash3(seed, i as u32, 0x77));

        let azimuth = i as f32 / blades as f32 * TAU + (r1 - 0.5) * 1.2;
        // Near vertical. Splayed blades like a fern's would read as a flat
        // star from standing eye height, which is the only angle that matters
        // for something this small.
        let elevation = 1.12 + r2 * 0.34;

        let rotation = Quat::from_rotation_y(azimuth) * Quat::from_rotation_x(-elevation);
        let transform = Mat4::from_rotation_translation(rotation, Vec3::ZERO);

        add_frond(
            &mut builder,
            transform,
            height * (0.6 + r2 * 0.7),
            half_width * (0.7 + r1 * 0.6),
            // Enough droop that the tips bend over instead of standing as
            // spikes.
            height * 0.4,
            3,
        );
    }

    builder.build()
}

/// How far the top of a trunk is displaced from its base by its lean. The
/// caller needs this to seat the crown, so the lean is a parameter rather than
/// something the generator invents internally.
pub fn palm_top_offset(height: f32, lean_dir: Vec2) -> Vec3 {
    let offset = lean_dir * height * 0.11;
    Vec3::new(offset.x, height, offset.y)
}

/// A palm trunk: a leaning, ringed, tapering column.
pub fn palm_trunk(height: f32, base_radius: f32, tip_radius: f32, lean_dir: Vec2) -> Mesh {
    const RINGS: usize = 9;
    const SIDES: usize = 7;

    let mut builder = MeshBuilder::new();
    let mut previous: Option<Vec<u32>> = None;

    for ring in 0..=RINGS {
        let t = ring as f32 / RINGS as f32;

        // Leans more the higher it goes, as a palm does under its own crown.
        let offset = lean_dir * t * t * height * 0.11;
        let centre = Vec3::new(offset.x, t * height, offset.y);

        // Taper, a swollen base, and the characteristic leaf-scar rings.
        let taper = base_radius + (tip_radius - base_radius) * t;
        let swell = 1.0 + 0.30 * (-t * 7.0).exp();
        let rings = 1.0 + 0.045 * (t * height * 2.2).sin();
        let radius = taper * swell * rings;

        let row: Vec<u32> = (0..SIDES)
            .map(|side| {
                let angle = side as f32 / SIDES as f32 * TAU;
                let p = centre + Vec3::new(angle.cos() * radius, 0.0, angle.sin() * radius);
                builder.push(p, Vec2::new(side as f32 / SIDES as f32, t * height * 0.3))
            })
            .collect();

        if let Some(prev) = &previous {
            for side in 0..SIDES {
                let next = (side + 1) % SIDES;
                builder.quad(prev[side], prev[next], row[next], row[side]);
            }
        }
        previous = Some(row);
    }

    builder.build()
}

/// A layered conifer, in the shape of the araucarias that actually shared the
/// landscape with these animals. Reads far better than a single cone.
///
/// Painted per vertex — needles and bark in one mesh, drawn with a white
/// material — so the trunk costs no extra entity across five thousand trees.
/// The trunk exists since 2026-12-07, when trees started hiding the hunter:
/// before it the lowest skirt hung over nothing, and "hide behind the tree"
/// would have meant crouching under a floating cone.
pub fn conifer(height: f32, radius: f32, layers: usize) -> Mesh {
    conifer_painted(height, radius, layers, None)
}

/// The glacier's conifer: the same tree with snow lying on the upper part of
/// every skirt, so a stand reads as dark-under-white from across the tundra
/// rather than as a tropical tree standing in the snow.
pub fn snowy_conifer(height: f32, radius: f32, layers: usize) -> Mesh {
    conifer_painted(height, radius, layers, Some(SNOW_ON_NEEDLES))
}

/// Snow lying on needles: a touch blue, a touch below the snowfield's white
/// so the tree still separates from the ground behind it.
const SNOW_ON_NEEDLES: [f32; 3] = [0.84, 0.87, 0.92];

/// Share of each skirt's slope, from its apex down, that holds snow.
const SNOW_CAP: f32 = 0.62;

fn conifer_painted(height: f32, radius: f32, layers: usize, snow: Option<[f32; 3]>) -> Mesh {
    const SIDES: usize = 9;
    let mut builder = MeshBuilder::new();
    let needles = Color::srgb(0.13, 0.27, 0.15).to_linear();
    let bark = Color::srgb(0.34, 0.27, 0.20).to_linear();

    // The trunk, up into the first skirt.
    let trunk_radius = radius * CONIFER_TRUNK;
    let trunk_top = height * 0.40;
    let rows: Vec<Vec<u32>> = [(0.0, trunk_radius), (trunk_top, trunk_radius * 0.6)]
        .iter()
        .map(|&(y, r)| {
            (0..SIDES)
                .map(|side| {
                    let angle = side as f32 / SIDES as f32 * TAU;
                    builder.push_painted(
                        Vec3::new(angle.cos() * r, y, angle.sin() * r),
                        Vec2::new(side as f32 / SIDES as f32, y),
                        bark,
                    )
                })
                .collect()
        })
        .collect();
    for side in 0..SIDES {
        let next = (side + 1) % SIDES;
        builder.quad(rows[0][side], rows[0][next], rows[1][next], rows[1][side]);
    }

    for layer in 0..layers {
        let f = layer as f32 / layers as f32;
        let base_y = height * (0.22 + f * 0.58);
        let layer_height = height * 0.34 * (1.0 - f * 0.45);
        let layer_radius = radius * (1.0 - f * 0.62);

        let apex_at = Vec3::new(0.0, base_y + layer_height, 0.0);
        let rim_at = |side: usize| {
            let angle = side as f32 / SIDES as f32 * TAU;
            // Droop the skirt slightly for a softer silhouette.
            Vec3::new(
                angle.cos() * layer_radius,
                base_y - layer_height * 0.12,
                angle.sin() * layer_radius,
            )
        };

        let Some(snow) = snow else {
            let apex = builder.push_painted(apex_at, Vec2::new(0.5, 1.0), needles);
            let rim: Vec<u32> = (0..SIDES)
                .map(|side| {
                    builder.push_painted(
                        rim_at(side),
                        Vec2::new(side as f32 / SIDES as f32, 0.0),
                        needles,
                    )
                })
                .collect();

            for side in 0..SIDES {
                let next = (side + 1) % SIDES;
                builder.tri(apex, rim[next], rim[side]);
            }
            continue;
        };

        // Snowy: a white cap down to a ragged line, then needles below it.
        // The line is drawn twice — once white for the cap, once green for
        // the skirt — so the edge of the snow is crisp rather than a
        // gradient smeared down the whole cone.
        let white = Color::srgb(snow[0], snow[1], snow[2]).to_linear();
        let apex = builder.push_painted(apex_at, Vec2::new(0.5, 1.0), white);
        let line_at = |side: usize| {
            let ragged = SNOW_CAP + (unit(hash3(layer as u32, side as u32, 0x5_70E5)) - 0.5) * 0.2;
            apex_at.lerp(rim_at(side), ragged)
        };
        let cap: Vec<u32> = (0..SIDES)
            .map(|side| {
                builder.push_painted(
                    line_at(side),
                    Vec2::new(side as f32 / SIDES as f32, 0.5),
                    white,
                )
            })
            .collect();
        let under: Vec<u32> = (0..SIDES)
            .map(|side| {
                builder.push_painted(
                    line_at(side),
                    Vec2::new(side as f32 / SIDES as f32, 0.5),
                    needles,
                )
            })
            .collect();
        let rim: Vec<u32> = (0..SIDES)
            .map(|side| {
                builder.push_painted(
                    rim_at(side),
                    Vec2::new(side as f32 / SIDES as f32, 0.0),
                    needles,
                )
            })
            .collect();
        for side in 0..SIDES {
            let next = (side + 1) % SIDES;
            builder.tri(apex, cap[next], cap[side]);
            builder.quad(under[side], under[next], rim[next], rim[side]);
        }
    }

    builder.build()
}

/// A conifer's trunk radius at the ground, as a share of its foliage radius.
/// Shared with `foliage::TreeSpot::radius_at`, which hides the hunter behind
/// exactly the trunk that is drawn.
pub const CONIFER_TRUNK: f32 = 0.12;
