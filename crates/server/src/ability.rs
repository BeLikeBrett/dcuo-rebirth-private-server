//! A hero uses an ability: what the game says when a button of the bar or the weapon is pressed. Every power and every
//! weapon move is such a request; the rules of the hero's power decide what comes of it.
use crate::wire::{Key, S};

pub const ACTIVATE: u32 = 0x100e_000f;
/// "Nobody": what the game puts where it has no target.
const NOBODY: u64 = u64::MAX;

wire! {
    pub struct Activate {
        ability: u32,
        /// Who the hero has in its sights; 0 or `NOBODY` when nobody.
        target: Key,
        u32x3_b0: [u32; 3],
        /// Three floats that go on to whoever shows the cast.
        vector: [u32; 3],
        u32x3_d0: [u32; 3],
        u32_e0: u32,
        /// The game's own count of frames when the button was pressed.
        frame: S,
        i32_e8: S,
    }
}

impl Activate {
    /// Somebody in particular was meant.
    pub fn aimed(&self) -> bool {
        self.target.0 != 0 && self.target.0 != NOBODY
    }
}
