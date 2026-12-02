//! Small shared helpers.

/// Integer hash of three values.
///
/// Used wherever variation has to be reproducible from position alone —
/// foliage placement, plant shape, terrain tinting. Hashing coordinates rather
/// than drawing from a random sequence means any part of the world can be
/// regenerated on its own and still come out identical.
pub fn hash3(a: u32, b: u32, c: u32) -> u32 {
    let mut h = a
        .wrapping_mul(0x8da6_b343)
        ^ b.wrapping_mul(0xd816_3841)
        ^ c.wrapping_mul(0xcb1a_b31f);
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
