//! Small shared helpers.

/// Integer hash of three values.
///
/// Used wherever variation has to be reproducible from position alone —
/// foliage placement, plant shape, terrain tinting. Hashing coordinates rather
/// than drawing from a random sequence means any part of the world can be
/// regenerated on its own and still come out identical.
pub fn hash3(a: u32, b: u32, c: u32) -> u32 {
    let mut h =
        a.wrapping_mul(0x8da6_b343) ^ b.wrapping_mul(0xd816_3841) ^ c.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    h
}

/// Hash a grid coordinate, which may be negative.
#[inline]
pub fn hash_grid(i: i32, j: i32, salt: u32) -> u32 {
    hash3(i as u32, j as u32, salt)
}

/// Map a hash onto `0.0..1.0`.
#[inline]
pub fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / 16_777_216.0
}

/// Smooth 0-to-1 ramp between two edges, flat outside them.
///
/// Lives here rather than in each caller because the island outline, the lake
/// basin and the wind field all want the same curve, and a second copy of a
/// three-line function is how two parts of the world end up disagreeing about
/// where a transition is.
#[inline]
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// "a" or "an" before a name, by its first letter: an Allosaurus, an
/// Elasmotherium, a Stegosaurus, a woolly mammoth. Every name the island can
/// hold is said the way it is spelt at the front, so the letter is enough.
/// Before this the death screen read "killed by a Allosaurus", the commonest
/// way to die on a tropical island.
pub fn a_or_an(name: &str) -> &'static str {
    match name.chars().next().map(|c| c.to_ascii_lowercase()) {
        Some('a' | 'e' | 'i' | 'o' | 'u') => "an",
        _ => "a",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_allosaurus_and_a_stegosaurus() {
        for (name, article) in [
            ("Allosaurus", "an"),
            ("Ankylosaurus", "an"),
            ("Elasmotherium", "an"),
            ("Stegosaurus", "a"),
            ("Tyrannosaurus", "a"),
            ("woolly mammoth", "a"),
            ("Yeti", "a"),
            ("Mosasaurus", "a"),
        ] {
            assert_eq!(a_or_an(name), article, "{name}");
        }
    }
}
