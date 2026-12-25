//! Which way a hero looks: three floats, forward. The world keeps them as full floats, things in sight get half floats.

/// Straight along x.
pub const DEFAULT: [u32; 3] = [0x3f80_0000, 0, 0];

/// A direction has length one, give or take what half floats lose.
pub fn valid(bits: [u32; 3]) -> bool {
    let v = bits.map(|word| f32::from_bits(word) as f64);
    v.iter().all(|x| x.is_finite()) && (v.iter().map(|x| x * x).sum::<f64>() - 1.).abs() <= 0.01
}

/// The game's own float to half float: a half that is cut off rounds away from zero, not to even.
fn half(word: u32) -> u16 {
    let sign = (word >> 16) & 0x8000;
    let exponent = ((word >> 23) & 0xff) as i32 - 0x70;
    let fraction = word & 0x7f_ffff;
    if exponent >= 0x1f {
        return (sign | 0x7c00) as u16;
    }
    if exponent <= 0 {
        let shift = 14 - exponent;
        if shift >= 25 {
            return sign as u16;
        }
        let mantissa = fraction | 0x80_0000;
        return (sign | ((mantissa >> shift) + ((mantissa >> (shift - 1)) & 1))) as u16;
    }
    ((sign | ((exponent as u32) << 10) | (fraction >> 13)) + ((fraction >> 12) & 1)) as u16
}

pub fn to_half(bits: [u32; 3]) -> [u16; 3] {
    bits.map(half)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_round_like_the_game() {
        assert_eq!(to_half(DEFAULT), [0x3c00, 0, 0]);
        assert_eq!(half((-0.86f32).to_bits()), 0xbae1);
        assert!(valid([(-0.86f32).to_bits(), (-0.51f32).to_bits(), 0]) && !valid([0, 0, 0]));
    }
}
