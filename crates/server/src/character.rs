//! A hero as the character list shows it. Field names with a number are places in the game's own record whose meaning nobody
//! has needed yet: they are carried, not understood.
use crate::codec::Read;
use crate::wire::{Map, Text, Wire, S, U};

pub const LIST: u32 = 0x1036_0004;
pub const PLAY: u32 = 0x1036_0017;

wire! {
    pub struct Parameter { key: Text, value: Text, u8_5d: u8, u32_50: u32, i32_54: S, i32_58: S, u8_5c: u8 }

    /// One piece of what a hero looks like: which style, its colours, and the mesh the game loads.
    pub struct Piece { style: u32, words_10: [u32; 3], words_20: [u32; 3], words_30: [u32; 3], slot: S, mesh: Text, flags: [u8; 4], u32_64: u32, i32_68: S }

    #[derive(Default)]
    pub struct Appearance {
        pieces: Vec<Piece>,
        /// The colours, and for every piece which three of them it uses.
        palette: Vec<[u32; 3]>,
        colours: Vec<[S; 3]>,
        bytes_60: Vec<u8>,
        bytes_80: Vec<u8>,
        integers_a0: Vec<S>,
        strings_c0: Vec<(u32, Text)>,
        words_e0: Map<u16, [u32; 9]>,
    }

    pub struct Character {
        /// Which world it belongs to, and its number there. Together they are who it is in the game world.
        world: U,
        number: u32,
        u32_08: U,
        name: Text,
        /// The texts under the name: side, power, weapon, movement, mentor.
        labels: [Label; 5],
        u8_1cc: u8,
        u8_1cd: u8,
        level: U,
        u64_1d4: u64,
        u32_1dc: u32,
        height: u32,
        /// The animations of its build.
        tree: Text,
        appearance: Appearance,
        i32_308: S,
        idle: Text,
        raw_328: Text,
        /// Both set once it has been played.
        u8_344: u8,
        u8_345: u8,
        power: u32,
        u8_34c: u8,
        u8_34d: u8,
        u64_350: u64,
        u32_358: U,
        u32_35c: U,
        i32_360: S,
    }

    pub struct List {
        u64_9c: u64,
        raw_a4: Text,
        u32_c0: U,
        i32_c4: S,
        slots: u32,
        u32_cc: u32,
        u32_d0: u32,
        u64_d4: u64,
        u32_dc: u32,
        u32_e0: u32,
        map_e4: Map<u32, u32>,
        characters: Vec<Character>,
        u32s_12c: Vec<u32>,
        u32s_14c: Vec<u32>,
    }

    /// What the game sends when you press Play on one.
    pub struct Play { u64_9c: u64, raw_a4: Text, u32_c0: U, world: U, number: u32, u32_cc: U, name: Text, tutorial: S }
}

/// A text the game shows, or the name of something it loads.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub u8_00: u8,
    pub u8_01: u8,
    pub i32_04: S,
    pub text: Text,
    /// Words to fill into the text. Never seen from us, sometimes from the official server.
    pub more: Option<(u8, u64, Vec<Parameter>)>,
}

impl Label {
    pub fn new(text: &[u8]) -> Self {
        Self { text: text.to_vec(), ..Self::default() }
    }
}

impl Default for Label {
    fn default() -> Self {
        Self { u8_00: 0, u8_01: 1, i32_04: S(2), text: Vec::new(), more: None }
    }
}

impl Wire for Label {
    fn put(&self, out: &mut Vec<u8>) {
        (self.u8_00, self.u8_01, self.i32_04, &self.text).put_all(out);
        match &self.more {
            None => out.push(0),
            Some((flag, number, parameters)) => {
                let mut sorted = parameters.clone();
                sorted.sort_by(|a, b| a.key.cmp(&b.key));
                (*flag, *number, &sorted).put_all(out);
            }
        }
    }
    fn take(r: &mut Read) -> Option<Self> {
        let (u8_00, u8_01, i32_04, text, flag) = <(u8, u8, S, Text, u8)>::take(r)?;
        let more = if flag == 0 { None } else { Some((flag, u64::take(r)?, Vec::take(r).filter(|p: &Vec<Parameter>| p.len() <= 256)?)) };
        Some(Self { u8_00, u8_01, i32_04, text, more })
    }
}

/// Writes several things after each other without building a tuple of copies.
trait PutAll {
    fn put_all(self, out: &mut Vec<u8>);
}
macro_rules! put_all {
    ($(($($t:ident $i:tt)+))*) => { $(impl<$($t: Wire),+> PutAll for ($($t,)+) {
        fn put_all(self, out: &mut Vec<u8>) {
            $(self.$i.put(out);)+
        }
    })* };
}
put_all! { (A 0 B 1 C 2) (A 0 B 1 C 2 D 3) }

impl<T: Wire> Wire for &T {
    fn put(&self, out: &mut Vec<u8>) {
        (**self).put(out);
    }
    fn take(_: &mut Read) -> Option<Self> {
        None
    }
}

impl Default for Piece {
    /// A place with nothing in it.
    fn default() -> Self {
        Self { style: u32::MAX, words_10: [0; 3], words_20: [0; 3], words_30: [0; 3], slot: S(-1), mesh: Vec::new(), flags: [0, 0, 0, 1], u32_64: 0, i32_68: S(0) }
    }
}

impl Default for Character {
    fn default() -> Self {
        Self {
            world: U(0), number: 0, u32_08: U(0), name: Vec::new(), labels: std::array::from_fn(|_| Label::default()), u8_1cc: 0, u8_1cd: 0, level: U(1), u64_1d4: 0,
            u32_1dc: 0, height: 0, tree: Vec::new(), appearance: Appearance::default(), i32_308: S(0), idle: Vec::new(), raw_328: Vec::new(), u8_344: 0, u8_345: 0,
            power: 0, u8_34c: 0, u8_34d: 0, u64_350: 0, u32_358: U(0), u32_35c: U(0), i32_360: S(0),
        }
    }
}

impl Character {
    /// Who this is in the world: the same number in everything the game is told about it.
    pub fn key(&self) -> u64 {
        u64::from(self.world.0) << 32 | u64::from(self.number)
    }

    /// The name of its power, as the creator calls it.
    pub fn power_name(&self) -> &[u8] {
        &self.labels[1].text
    }
}

impl Default for List {
    fn default() -> Self {
        Self { u64_9c: 0, raw_a4: Vec::new(), u32_c0: U(0), i32_c4: S(0), slots: 3, u32_cc: 0, u32_d0: 0, u64_d4: u64::MAX, u32_dc: 0, u32_e0: 0, map_e4: Map(Vec::new()),
               characters: Vec::new(), u32s_12c: Vec::new(), u32s_14c: Vec::new() }
    }
}

/// The player file keeps each hero as a list of one.
pub fn stored(character: &Character) -> Vec<u8> {
    crate::wire::message(LIST, &List { characters: vec![character.clone()], ..List::default() })
}

pub fn from_stored(blob: &[u8]) -> Option<Character> {
    crate::wire::open::<List>(LIST, blob)?.characters.into_iter().next()
}

/// A hero nobody designed: the medium build in plain clothes.
pub fn plain(name: &[u8], world: u32, number: u32) -> Character {
    const WEARS: [(i32, u32, &[u8]); 4] = [
        (1, 22467, b"DUPPERBODYBASEMALESTR.UPPERBODYBASEMALESTR"),
        (2, 22468, b"DLOWERBODYBASEMALESTR.LOWERBODYBASEMALESTR"),
        (3, 0xa28a, b"DHAIRNORMALMALSTR04.HAIRNORMALMALSTR04"),
        (19, 151359, b"DSKINNORMALSTRIKER.SKINNORMALSTRIKER"),
    ];
    let pieces = (0..20).map(|slot| match WEARS.iter().find(|w| w.0 == slot) {
        // Every piece the official server showed has its place twice and these flags; the skin has one more.
        Some(&(_, style, mesh)) => Piece { style, slot: S(slot), mesh: mesh.to_vec(), flags: [0, 1, (slot == 19) as u8, 1], i32_68: S(-1), ..Piece::default() },
        None => Piece { i32_68: S(-1), ..Piece::default() },
    }).collect();
    let labels: [&[u8]; 5] = [b"Hero", b"Fire", b"Dual Wield", b"Flight", b"Batman (Tech Origin)"];
    Character {
        world: U(world), number, name: name.to_vec(), labels: labels.map(Label::new), tree: b"DCANIMTREE.ANIMTREEDEF_PLAYERSTRIKERMEDIUM".to_vec(), i32_308: S(1),
        u8_1cd: 1, u8_344: 1, u8_345: 1, appearance: Appearance { pieces, ..Appearance::default() }, ..Character::default()
    }
}
