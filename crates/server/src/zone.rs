//! Going to another map: the game is told the map and where the hero starts (`Begin`), loads it, asks for the rest
//! (`Zone`: where the area's own server is, the map's edges) and connects there. Fields named by a number are carried
//! as recorded; nobody needed to know them yet.
use crate::character::Label;
use crate::wire::{Key, Text, S};

pub const WARP: u32 = 0x100e_00f8;
pub const BEGIN: u32 = 0x100e_0081;
pub const ZONE: u32 = 0x100e_0082;
pub const ZONE_REQUEST: u32 = 0x100e_0084;
pub const LOADED: u32 = 0x100e_0085;
pub const LOADED_ANSWER: u32 = 0x100e_0086;
pub const DOORS: u32 = 0x100e_01d3;
pub const USE: u32 = 0x100e_00e2;
pub const EXIT: u32 = 0x100e_01eb;
pub const ACCEPT_INSTANCE: u32 = 0x102a_0021;
/// What the game sends ten times a second: where the hero is.
pub const INPUT: u32 = 0x1005_0001;

wire! {
    pub struct Transform { u8_0: u8, at: [u32; 3], facing: [u32; 3] }

    pub struct Begin { map: Text, str_b8: Text, start: Transform, str_110: Text, str_12c: Text, text_148: Label, str_19c: Text, u32_1b8: u32, u8_1bc: u8 }

    pub struct Zone {
        port: u16,
        host: Text,
        high: [u32; 3],
        low: [u32; 3],
        map: Text,
        start: Transform,
        /// The hero's own number in this area.
        hero: Key,
        u32_138: u32,
        u32_13c: u32,
        i32_140: S,
        u16_144: u16,
        u8_146: u8,
        u8_147: u8,
        map_148: Vec<(u32, S, u8, u8)>,
        u64_170: u64,
        u32_178: u32,
        i32_17c: S,
        u64_180: u64,
        map_188: Vec<(u32, [u32; 3])>,
        str_1b0: Text,
        u32_1cc: u32,
        u32_1d0: u32,
    }

    pub struct Warp { target: u32, u64_a0: u64 }

    /// Pressing the use button on somebody or something.
    pub struct Use { who: Key, what: Key }
    pub struct Exit { u32_9c: u32, who: Key, what: Key }

    pub struct Input {
        /// The game's idea of the area's clock.
        tick: u32,
        at: [u32; 3],
        facing: [u32; 3],
        u32_c0: u32,
        u32x3_d0: [u32; 3],
        i32_e0: S,
        u32_e4: u32,
        u8_e8: u8,
        u8_e9: u8,
        /// 1 while flying, running fast or climbing.
        movement: S,
        i32_f0: S,
        u32_f4: u32,
        u32x3_100: [u32; 3],
    }
}
