//! What PlayStation controllers send, put into the shape of an Xbox controller, the only kind the game reads.

pub const VENDOR: u16 = 0x054c;
/// PS4 (two models, wireless adapter) and PS5 (normal, Edge).
pub const PRODUCTS: [u16; 5] = [0x05c4, 0x09cc, 0x0ba0, 0x0ce6, 0x0df2];
/// The shortest message a real one sends, padded by Windows. Anything shorter is another program's imitation.
pub const SHORTEST: usize = 64;

/// Buttons as XInput numbers them. Up is positive.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct State {
    pub buttons: u16,
    pub triggers: [u8; 2],
    pub left: [i16; 2],
    pub right: [i16; 2],
}

pub fn is_ps5(product: u16) -> bool {
    product == 0x0ce6 || product == 0x0df2
}

/// Reads one message. None for the kinds that are about something else.
pub fn read(product: u16, message: &[u8]) -> Option<State> {
    let ps5 = is_ps5(product);
    // Where the sticks, the three bytes of buttons and the triggers are.
    let (sticks, buttons, triggers) = match (*message.first()?, ps5) {
        (0x01, true) if message.len() == 64 => (1, 8, 5),   // PS5, cable
        (0x31, true) => (2, 9, 6),                          // PS5, Bluetooth, everything
        (0x11, false) => (3, 7, 10),                        // PS4, Bluetooth, everything
        (0x01, _) => (1, 5, 8),                             // PS4, cable; both, Bluetooth, only the basics
        _ => return None,
    };
    let stick = |at: usize| -> Option<[i16; 2]> {
        let wide = |v: u8| i32::from(v) * 257 - 32768;
        Some([wide(*message.get(at)?) as i16, (-1 - wide(*message.get(at + 1)?)) as i16])
    };
    let pressed = message.get(buttons..buttons + 3)?;
    let mut out = match pressed[0] & 15 { 0 => 1, 1 => 9, 2 => 8, 3 => 10, 4 => 2, 5 => 6, 6 => 4, 7 => 5, _ => 0 };
    const FACE: [(u8, u16); 4] = [(0x10, 0x4000), (0x20, 0x1000), (0x40, 0x2000), (0x80, 0x8000)];
    const REST: [(u8, u16); 6] = [(0x01, 0x0100), (0x02, 0x0200), (0x10, 0x0020), (0x20, 0x0010), (0x40, 0x0040), (0x80, 0x0080)];
    for (byte, table) in [(pressed[0], &FACE[..]), (pressed[1], &REST[..]), (pressed[2], &[(0x02, 0x0020)])] {   // last: touchpad = Back
        for &(bit, button) in table {
            out |= if byte & bit != 0 { button } else { 0 };
        }
    }
    Some(State { buttons: out, triggers: [*message.get(triggers)?, *message.get(triggers + 1)?], left: stick(sticks)?, right: stick(sticks + 2)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(first: u8, len: usize, bytes: &[(usize, u8)]) -> Vec<u8> {
        let mut m = vec![0; len];
        m[0] = first;
        bytes.iter().for_each(|&(at, v)| m[at] = v);
        m
    }

    /// Left stick up, right stick right, cross + R1 + d-pad left, R2 half way: the same on every model and connection.
    #[test]
    fn every_model_reads_the_same() {
        let layouts = [(0x0ce6, 0x01, 64, 1, 8, 5), (0x0df2, 0x31, 78, 2, 9, 6), (0x0ce6, 0x01, 78, 1, 5, 8),
                       (0x09cc, 0x01, 64, 1, 5, 8), (0x05c4, 0x11, 547, 3, 7, 10), (0x05c4, 0x01, 547, 1, 5, 8)];
        for (product, first, len, s, b, t) in layouts {
            let m = message(first, len, &[(s, 128), (s + 1, 0), (s + 2, 255), (s + 3, 128), (b, 0x20 | 6), (b + 1, 0x02), (t + 1, 127)]);
            let state = read(product, &m).unwrap();
            assert_eq!((state.buttons, state.triggers), (0x1000 | 0x0200 | 4, [0, 127]), "{product:04x} {first:02x} {len}");
            assert_eq!((state.left[1], state.right[0]), (32767, 32767));
            assert!(state.left[0].abs() < 200 && state.right[1].abs() < 200, "a stick at rest is in the middle");
        }
    }

    #[test]
    fn a_pad_at_rest_presses_nothing() {
        let m = message(0x01, 64, &[(1, 128), (2, 128), (3, 128), (4, 128), (8, 8)]);
        assert_eq!(read(0x0ce6, &m).unwrap().buttons, 0);
        assert_eq!(read(0x0ce6, &message(0x05, 64, &[])), None);
        assert_eq!(read(0x0ce6, &[]), None);
        assert_eq!(read(0x0ce6, &[0x31, 0]), None);
    }
}
