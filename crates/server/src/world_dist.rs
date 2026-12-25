//! How far two places are apart, worked out the way Python's `math.dist` and `math.hypot` do it. The plain square root
//! of the squares is sometimes off by the last bit, and then somebody stands a hair beside where the server this was
//! ported from puts them, in the player file and on screen.

/// A product in two parts: what fits in a float and what was lost.
fn product(a: f64, b: f64) -> (f64, f64) {
    let high = a * b;
    (high, a.mul_add(b, -high))
}

/// A sum in two parts. `a` must be the larger one.
fn sum(a: f64, b: f64) -> (f64, f64) {
    let high = a + b;
    (high, (a - high) + b)
}

/// The length of a line with these (never negative) sides, `longest` being the longest.
fn length(sides: &[f64], longest: f64) -> f64 {
    if longest.is_infinite() {
        return longest;
    }
    if sides.iter().any(|side| side.is_nan()) {
        return f64::NAN;
    }
    if longest == 0. || sides.len() <= 1 {
        return longest;
    }
    let exponent = ((longest.to_bits() >> 52) & 0x7ff) as i64 - 1022;
    if !(-1021..=1022).contains(&exponent) {
        // Smaller or larger than anything on a map: no care is needed there.
        return sides.iter().map(|side| side * side).sum::<f64>().sqrt();
    }
    // Everything is brought below one, losing nothing, and the squares are added up from one.
    let scale = f64::from_bits(((1023 - exponent) as u64) << 52);
    let (mut total, mut lost_squaring, mut lost_adding) = (1., 0., 0.);
    for side in sides {
        let square = product(side * scale, side * scale);
        let added = sum(total, square.0);
        total = added.0;
        lost_squaring += square.1;
        lost_adding += added.1;
    }
    let mut root = (total - 1. + (lost_squaring + lost_adding)).sqrt();
    // One step closer, with what the root is still off by.
    let square = product(-root, root);
    let added = sum(total, square.0);
    lost_squaring += square.1;
    lost_adding += added.1;
    root += (added.0 - 1. + (lost_squaring + lost_adding)) / (2. * root);
    root / scale
}

/// From `a` to `b`, in as many directions as both have.
pub fn dist<const N: usize>(a: [f64; N], b: [f64; N]) -> f64 {
    let mut sides = [0.; N];
    let mut longest = 0.;
    for at in 0..N {
        sides[at] = (a[at] - b[at]).abs();
        if sides[at] > longest {
            longest = sides[at];
        }
    }
    length(&sides, longest)
}

/// On the ground only.
pub fn flat(a: [f64; 3], b: [f64; 3]) -> f64 {
    dist([a[0], a[1]], [b[0], b[1]])
}

pub fn hypot(x: f64, y: f64) -> f64 {
    dist([x, y], [0., 0.])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Python 3.14: math.dist of the same numbers, as float.hex().
    #[test]
    fn as_far_as_python_says() {
        assert_eq!(dist([349.64, -76.96, 19.66], [335.17, -68.14, 19.56]).to_bits(), 0x4030_f24c_bca0_8a54);
        assert_eq!(dist([0.1, 0.2], [0.4, 0.7]).to_bits(), 0x3fe2_a8b7_3e29_4fb4);
        assert_eq!(hypot(3., 4.), 5.);
        assert_eq!(hypot(-1816.74, 455.28).to_bits(), 0x409d_43ac_a724_656f);
        assert_eq!((dist([1., 2.], [1., 2.]), flat([0., 0., 9.], [0., 1., 0.])), (0., 1.));
    }
}
