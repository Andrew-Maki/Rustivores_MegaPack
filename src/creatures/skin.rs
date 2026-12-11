//! Creature skin: a bead-scale texture and two colour patterns for the
//! dinosaurs, and a fur texture for the Ice Age mammals.
//!
//! Andrew, 2026-12-07, with two chameleon close-ups for reference: herbivores
//! and carnivores should wear **two different skin patterns** — "it doesn't
//! need to be perfect". Both are generated here in code, like every other
//! asset in the game, so nothing from the photographs is shipped and there is
//! nothing to credit:
//!
//! * **Carnivores**: burnt orange and red-brown beads, darker along the back,
//!   with a broken **turquoise stripe down each flank** among grey-brown
//!   scales — the first photograph.
//! * **Herbivores**: lime and leaf-green beads of mixed sizes, washed through
//!   with **orange and yellow patches** — the second.
//! * **Fur**, for every mammal, hunter and hunted alike: soft streaks running
//!   along the body instead of beads, and almost no colour of its own. A
//!   mammoth, a bison and a cave lion are told apart by coat colour and
//!   shape, not by a pattern, so the coat is the material's base colour —
//!   set per species by whoever builds the material — and the pattern only
//!   darkens the back and lightens the belly the way a pelt does.
//!
//! Split in two, because the parts work at different scales. The **texture**
//! is the scales themselves: round domed beads with gaps between, tiling, and
//! nearly colourless, so the same picture serves every animal. The **colour**
//! is painted per vertex — the stripe, the patches, the dark back — which is
//! cheap, needs no second texture, and is exactly as coarse as a six-sided
//! tube can carry. The standard material multiplies the two.
//!
//! Readability note: the carnivore palette is the warmer and the more
//! contrasted of the two, and the herbivore's is green on a green island.
//! That is a bonus on top of the stance and the open mouth, not a replacement
//! for them — see `every_species_is_a_playable_animal`.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::util::{hash3, unit};

/// Which skin an animal wears.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Pattern {
    Carnivore,
    Herbivore,
    /// A mammal's coat. Near-neutral: the coat colour is the material's
    /// `base_color`, and this only shades it.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "worn by the Ice Age species, which mod.rs does not build yet; \
                      remove this once it does"
        )
    )]
    Fur,
}

/// Which part of the body a tube is, because the pattern is not the same
/// all over: the flank stripe runs down the body and not the legs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Region {
    Torso,
    Neck,
    Head,
    Jaw,
    Tail(u8),
    Limb,
    Foot,
}

impl Region {
    fn seed(self) -> u32 {
        match self {
            Region::Torso => 1,
            Region::Neck => 2,
            Region::Head => 3,
            Region::Jaw => 4,
            Region::Tail(segment) => 10 + u32::from(segment),
            Region::Limb => 20,
            Region::Foot => 21,
        }
    }

    /// Whether the flank stripe runs along it.
    fn carries_the_stripe(self) -> bool {
        matches!(
            self,
            Region::Torso | Region::Neck | Region::Tail(0) | Region::Tail(1)
        )
    }
}

/// One animal's skin: the pattern, and how many metres of hide one repeat of
/// the scale texture covers.
#[derive(Clone, Copy, Debug)]
pub struct Skin {
    pub pattern: Pattern,
    pub tile: f32,
}

impl Skin {
    pub fn new(pattern: Pattern) -> Self {
        Self {
            pattern,
            tile: match pattern {
                Pattern::Carnivore => 1.4,
                Pattern::Herbivore => 2.0,
                // A little finer than the scales: the streaks are the grain
                // of the hair, not a feature to be counted.
                Pattern::Fur => 1.2,
            },
        }
    }

    /// The colour of a tube's surface at one vertex.
    ///
    /// `angle` is around the tube in its own frame — 0 and π are the flanks,
    /// π/2 the top, for every part that is not a leg — and `ring` and `side`
    /// are the vertex's integer place on the tube, which is what the hashed
    /// variation keys off so that a vertex and its seam twin agree.
    pub fn colour(&self, region: Region, angle: f32, ring: usize, side: usize) -> LinearRgba {
        let srgb = |r: f32, g: f32, b: f32| Vec3::new(r, g, b);
        let up = angle.sin();
        let flank = angle.cos().abs();
        let roll = |salt: u32| unit(hash3(region.seed() * 7919 + salt, ring as u32, side as u32));

        let rgb = match self.pattern {
            Pattern::Carnivore => {
                // Brighter than life on purpose: the photograph's colours came
                // out maroon under the island light, and Andrew asked on
                // 2026-12-07 for "more orange or brighter red". So the darkest
                // thing on a carnivore is now a strong red, not a brown.
                let orange = srgb(1.0, 0.52, 0.10);
                let rust = srgb(1.0, 0.30, 0.10);
                let belly = srgb(1.0, 0.72, 0.34);
                let teal = srgb(0.30, 0.88, 0.88);
                let ash = srgb(0.62, 0.52, 0.42);
                let mut c = orange.lerp(srgb(1.0, 0.40, 0.08), roll(1));
                if up > 0.5 {
                    c = c.lerp(rust, 0.45);
                } else if up < -0.5 {
                    c = c.lerp(belly, 0.6);
                }
                // The stripe: one vertex row on each flank, which the 12-sided
                // tube blends out over 30° either way into a band. Three rows
                // deep covered half of the side view in teal, and its blend
                // into the orange was the muddy brown that read as maroon.
                // Broken along its length into turquoise runs and grey-brown
                // gaps the way the photograph's is. The gaps are decided per
                // ring and side of the body, not per vertex, so a gap is a gap
                // rather than speckle.
                if region.carries_the_stripe() && flank > 0.95 {
                    let left = u32::from(angle.cos() > 0.0);
                    let gap = unit(hash3(region.seed() * 31 + 7, ring as u32, left)) < 0.25;
                    c = if gap {
                        ash
                    } else {
                        teal.lerp(srgb(0.60, 0.92, 0.90), roll(3))
                    };
                }
                if matches!(region, Region::Limb | Region::Foot) {
                    c = c.lerp(rust, 0.20);
                }
                c
            }
            Pattern::Herbivore => {
                let green = srgb(0.36, 0.66, 0.12);
                let lime = srgb(0.62, 0.80, 0.18);
                let orange = srgb(0.92, 0.56, 0.10);
                let pale = srgb(0.74, 0.84, 0.56);
                // Patches in blocks of two rings by a quarter of the way
                // round, so they read as patches rather than as speckle.
                let quarter = ((angle.rem_euclid(std::f32::consts::TAU))
                    / std::f32::consts::FRAC_PI_2)
                    .floor() as u32;
                let block = unit(hash3(region.seed() * 104_729, (ring / 2) as u32, quarter));
                let mut c = if block > 0.68 {
                    orange.lerp(srgb(0.96, 0.70, 0.18), roll(4))
                } else if block > 0.45 {
                    lime
                } else {
                    green.lerp(srgb(0.28, 0.58, 0.14), roll(5))
                };
                if up < -0.5 {
                    c = c.lerp(pale, 0.55);
                }
                c
            }
            Pattern::Fur => return fur_colour(region, up, ring, side),
        };
        Color::srgb(rgb.x, rgb.y, rgb.z).to_linear()
    }
}

/// A mammal's coat shading at one vertex: a multiplier on the coat colour.
///
/// Near grey on purpose — red, green and blue within a few hundredths of each
/// other — because the colour is the species', in the material, and a
/// pattern with a hue of its own would turn every mammal the same shade of
/// it. Darker along the back and paler under the belly, the way nearly every
/// pelt is countershaded; the head and legs a little darker, the feet more.
/// Streaks are keyed on the side of the tube and only every third ring, so
/// each runs some way along the body like a lie of the hair rather than
/// speckling it.
///
/// Linear values, not sRGB, for the reason the scale texture is linear: these
/// are brightness multipliers, and stored as sRGB the back's 0.72 would
/// decode to under half.
fn fur_colour(region: Region, up: f32, ring: usize, side: usize) -> LinearRgba {
    let mut value = 0.86 - 0.14 * up.max(0.0) + 0.10 * (-up).max(0.0);
    value *= match region {
        Region::Head | Region::Jaw => 0.93,
        Region::Limb => 0.90,
        Region::Foot => 0.85,
        Region::Torso | Region::Neck | Region::Tail(_) => 1.0,
    };
    let streak = unit(hash3(
        region.seed() * 6151 + 11,
        (ring / 3) as u32,
        side as u32,
    ));
    value = (value * (0.94 + 0.08 * streak)).min(1.0);
    // A touch warm, like the scale texture: hair is never a cold grey.
    LinearRgba::rgb((value * 1.02).min(1.0), value, value * 0.97)
}

/// The scale texture's brightness at `uv`, in tile units, before it is
/// rasterised: domed beads on a jittered grid with darker gaps between, or
/// for fur the streaks of [`fur_at`].
///
/// Periodic in both directions with period 1 — every bead is found by its
/// cell index *wrapped* — which is what makes the texture tile.
fn scale_at(pattern: Pattern, uv: Vec2) -> f32 {
    // The carnivore's beads are small and even; the herbivore's are larger
    // and mixed, big ones among small, like the second photograph.
    let (cells, small, large, gap, salt) = match pattern {
        Pattern::Carnivore => (12i32, 0.44, 0.56, 0.42, 0x5CA1_E001),
        Pattern::Herbivore => (9i32, 0.30, 0.66, 0.58, 0x5CA1_E002),
        Pattern::Fur => return fur_at(uv),
    };
    let p = uv * cells as f32;
    let (ci, cj) = (p.x.floor() as i32, p.y.floor() as i32);
    let mut value = gap;
    for dj in -1..=1 {
        for di in -1..=1 {
            let (i, j) = (ci + di, cj + dj);
            // The cell's own random draws come from its wrapped index, so a
            // bead straddling the texture's edge is the same bead both sides.
            let (wi, wj) = (i.rem_euclid(cells) as u32, j.rem_euclid(cells) as u32);
            let centre = Vec2::new(
                i as f32 + 0.5 + (unit(hash3(salt, wi, wj)) - 0.5) * 0.4,
                j as f32 + 0.5 + (unit(hash3(salt ^ 1, wi, wj)) - 0.5) * 0.4,
            );
            let radius = small + (large - small) * unit(hash3(salt ^ 2, wi, wj));
            let tone = 0.90 + 0.10 * unit(hash3(salt ^ 3, wi, wj));
            let d = p.distance(centre) / radius;
            if d < 1.0 {
                // A dome, lit from up and to the left, with a soft rim where
                // it meets the gap.
                let dome = (1.0 - d * d).sqrt();
                let lit = (p - centre).dot(Vec2::new(-0.6, -0.6)) / radius;
                let shade = tone * (0.86 + 0.10 * dome + 0.08 * lit.clamp(-1.0, 1.0));
                let rim = ((1.0 - d) / 0.12).clamp(0.0, 1.0);
                value = f32::max(value, gap + (shade - gap) * rim);
            }
        }
    }
    value
}

/// Octaves of the fur's streaks: cells across `u` and along `v`, and weight.
///
/// Eight times as many cells across as along, so every feature is a streak
/// eight times longer than it is wide, lying along `v` — which on every tube
/// is along the body, the way hair lies. Each octave is half the size of the
/// last, so there are broad locks and fine hairs among them.
const FUR_OCTAVES: [(i32, i32, f32); 3] = [(16, 2, 0.5), (32, 4, 0.3), (64, 8, 0.2)];

/// The fur texture's brightness at `uv`, in tile units: soft streaks, no
/// beads and no gaps, averaging about 0.8.
///
/// Value noise on a lattice whose cell indices are wrapped like the beads',
/// so it is periodic with period 1 and the texture tiles. Kept between about
/// 0.62 and 0.98, so the coat is never cut through to black the way the gaps
/// between scales are — a pelt is soft, and at range it should be a colour,
/// not a texture.
fn fur_at(uv: Vec2) -> f32 {
    let mut sum = 0.0;
    for (octave, &(across, along, weight)) in FUR_OCTAVES.iter().enumerate() {
        let salt = 0xF0F0_0001 + octave as u32;
        let p = uv * Vec2::new(across as f32, along as f32);
        let (i, j) = (p.x.floor() as i32, p.y.floor() as i32);
        let corner = |di: i32, dj: i32| {
            let (wi, wj) = ((i + di).rem_euclid(across), (j + dj).rem_euclid(along));
            unit(hash3(salt, wi as u32, wj as u32))
        };
        // Smoothstepped, so the streaks are soft-edged rather than blocks.
        let f = p - p.floor();
        let (sx, sy) = (f.x * f.x * (3.0 - 2.0 * f.x), f.y * f.y * (3.0 - 2.0 * f.y));
        let bottom = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * sx;
        let top = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * sx;
        sum += weight * (bottom + (top - bottom) * sy);
    }
    0.8 + 0.36 * (sum - 0.5)
}

/// Texture resolution, square. 256 is plenty for a pattern that repeats every
/// metre of hide, and keeps the mip chain small.
const SIZE: u32 = 256;

/// The scale texture for a pattern: domed beads with dark gaps, or for fur
/// soft streaks, tiling in both directions, mip-mapped.
///
/// Mip-mapped by hand because `Image::new` makes a single level, and a fine
/// repeating pattern without mips shimmers into moiré on anything further
/// than a few metres off — exactly the range animals are seen at.
pub fn scale_texture(pattern: Pattern) -> Image {
    let mut level: Vec<[f32; 3]> = Vec::with_capacity((SIZE * SIZE) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let value = scale_at(
                pattern,
                Vec2::new(x as f32 + 0.5, y as f32 + 0.5) / SIZE as f32,
            );
            // Slightly warm gaps and a faint per-bead tint, so the multiply
            // with the vertex colour has something to vary.
            level.push([value, value * 0.97, value * 0.94]);
        }
    }

    // The mip chain, box-filtered, concatenated largest first.
    let mut data: Vec<u8> = Vec::new();
    let mut size = SIZE;
    let mut levels = 0u32;
    loop {
        for texel in &level {
            data.extend(
                texel
                    .iter()
                    .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8),
            );
            data.push(255);
        }
        levels += 1;
        if size == 1 {
            break;
        }
        let half = size / 2;
        let mut next = Vec::with_capacity((half * half) as usize);
        for y in 0..half {
            for x in 0..half {
                let at = |dx: u32, dy: u32| level[((y * 2 + dy) * size + x * 2 + dx) as usize];
                let mut sum = [0.0; 3];
                for texel in [at(0, 0), at(1, 0), at(0, 1), at(1, 1)] {
                    for k in 0..3 {
                        sum[k] += texel[k] * 0.25;
                    }
                }
                next.push(sum);
            }
        }
        level = next;
        size = half;
    }

    let mut image = Image::new_uninit(
        Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        // Linear, not sRGB: these are brightness multipliers on the painted
        // colour, not colours. Stored as sRGB, a bead's 0.86 decoded to 0.71
        // and a gap's 0.42 to 0.15, which halved the whole hide and was most
        // of why the carnivore's orange read as maroon.
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = levels;
    let mut sampler = ImageSamplerDescriptor::linear();
    sampler.set_address_mode(ImageAddressMode::Repeat);
    image.sampler = ImageSampler::Descriptor(sampler);
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The texture tiles: the pattern one whole tile over is the same
    /// pattern. A seam in a texture repeated a dozen times down a flank is a
    /// dozen lines. Tested on the function rather than the pixels, because a
    /// pixel statistic cannot tell a broken seam from a column that happens
    /// to cut through a row of bead rims — the first version of this test
    /// could not.
    #[test]
    fn the_scale_texture_tiles_and_carries_its_mips() {
        for pattern in [Pattern::Carnivore, Pattern::Herbivore, Pattern::Fur] {
            for k in 0..400 {
                let uv = Vec2::new(unit(hash3(9, k, 0)), unit(hash3(9, k, 1)));
                let here = scale_at(pattern, uv);
                for shift in [Vec2::X, Vec2::Y, -Vec2::X, Vec2::ONE] {
                    let there = scale_at(pattern, uv + shift);
                    assert!(
                        (here - there).abs() < 1e-3,
                        "{pattern:?}: {here} at {uv} but {there} one tile over",
                    );
                }
            }
            // All nine levels, 256 down to 1, and every byte accounted for.
            let image = scale_texture(pattern);
            let data = image.data.as_ref().expect("pixels");
            assert_eq!(image.texture_descriptor.mip_level_count, 9);
            let expected: u32 = (0..9).map(|l| (SIZE >> l) * (SIZE >> l) * 4).sum();
            assert_eq!(data.len() as u32, expected);
        }
    }

    /// The two skins are told apart by colour where it matters, the flank: a
    /// carnivore's stripe is there to be seen and a herbivore has none.
    #[test]
    fn a_carnivore_wears_a_stripe_and_a_herbivore_does_not() {
        let carnivore = Skin::new(Pattern::Carnivore);
        let herbivore = Skin::new(Pattern::Herbivore);
        let blue = |c: LinearRgba| c.blue > c.red;
        let striped = (0..6)
            .filter(|&ring| blue(carnivore.colour(Region::Torso, 0.0, ring, 0)))
            .count();
        assert!(
            striped >= 3,
            "only {striped} of 6 flank rings carry the stripe"
        );
        assert!(
            !blue(carnivore.colour(Region::Torso, std::f32::consts::FRAC_PI_2, 2, 1)),
            "the stripe has spread onto the back",
        );
        for ring in 0..6 {
            for side in 0..6 {
                let angle = side as f32 / 6.0 * std::f32::consts::TAU;
                let c = herbivore.colour(Region::Torso, angle, ring, side);
                assert!(!blue(c), "a herbivore with a blue scale at {ring}, {side}");
            }
        }
    }

    /// Every region of the body, for the tests that sweep the whole animal.
    const REGIONS: [Region; 9] = [
        Region::Torso,
        Region::Neck,
        Region::Head,
        Region::Jaw,
        Region::Tail(0),
        Region::Tail(1),
        Region::Tail(2),
        Region::Limb,
        Region::Foot,
    ];

    /// Fur is shading, not colour: grey to within a few hundredths wherever
    /// it is sampled, and never dark enough to blacken the coat.
    #[test]
    fn fur_colours_are_near_neutral() {
        let fur = Skin::new(Pattern::Fur);
        for region in REGIONS {
            for ring in 0..9 {
                for side in 0..12 {
                    let angle = side as f32 / 12.0 * std::f32::consts::TAU;
                    let c = fur.colour(region, angle, ring, side);
                    let channels = [c.red, c.green, c.blue];
                    let (lo, hi) = channels
                        .iter()
                        .fold((f32::MAX, f32::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
                    assert!(hi - lo < 0.08, "{region:?} fur tinted: {c:?}");
                    assert!(
                        (0.5..=1.0).contains(&lo) && hi <= 1.0,
                        "{region:?} fur out of range: {c:?}"
                    );
                }
            }
        }
    }

    /// Countershaded: on every part of the body, the back is darker than the
    /// belly, averaged over the streaks.
    #[test]
    fn fur_is_darker_on_the_back_than_the_belly() {
        let fur = Skin::new(Pattern::Fur);
        let brightness = |angle: f32, region: Region| {
            (0..9)
                .map(|ring| {
                    let c = fur.colour(region, angle, ring, 3);
                    c.red + c.green + c.blue
                })
                .sum::<f32>()
        };
        for region in REGIONS {
            let back = brightness(std::f32::consts::FRAC_PI_2, region);
            let belly = brightness(-std::f32::consts::FRAC_PI_2, region);
            assert!(back < belly * 0.9, "{region:?}: back {back}, belly {belly}");
        }
    }

    /// The fur texture is soft streaks lying along `v`: no gaps cut into it,
    /// its mean where the coat colour is meant to sit, and it changes faster
    /// across the hair than along it.
    #[test]
    fn fur_is_soft_streaks_along_the_body() {
        let samples: Vec<Vec2> = (0..2000)
            .map(|k| Vec2::new(unit(hash3(17, k, 0)), unit(hash3(17, k, 1))))
            .collect();
        let values: Vec<f32> = samples
            .iter()
            .map(|&uv| scale_at(Pattern::Fur, uv))
            .collect();
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        assert!((mean - 0.8).abs() < 0.03, "fur averages {mean}");
        let (lo, hi) = values
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        assert!(lo > 0.6 && hi < 1.0, "fur runs {lo}..{hi}");

        let step = 1.0 / 128.0;
        let change = |by: Vec2| {
            samples
                .iter()
                .map(|&uv| (scale_at(Pattern::Fur, uv + by) - scale_at(Pattern::Fur, uv)).abs())
                .sum::<f32>()
        };
        let (across, along) = (change(Vec2::X * step), change(Vec2::Y * step));
        assert!(
            across > 3.0 * along,
            "fur changes {across} across the hair and {along} along it"
        );
    }
}
