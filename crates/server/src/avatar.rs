//! The player's own hero as the game is told about it when a map has loaded: what it looks like, what it can do, its
//! health, bar, bag and journal. Everything comes from the player file; only the parts that are the same for every hero
//! (`avatar-parts.json`) and a new hero's table of attributes (`starter-attributes.bin`) are files.
use crate::character::{Character, Label};
use crate::fields::{self, Fields};
use crate::interest::Appear;
use crate::item::Item;
use crate::powers::{self, Power};
use crate::store::{Choices, Location, Pool};
use crate::wire::{Key, Text, Wire, S};
use crate::{data, facing, numbers};
use std::collections::BTreeMap;
use std::sync::LazyLock;

pub const JOIN: u32 = 0x100e_0005;
/// A hero or thing comes into sight, with all its parts.
pub const APPEARS: u32 = 0x1005_0003;
/// One part of a hero or thing changes.
pub const CHANGES: u32 = 0x1005_0002;

/// Every part a hero has, in the order the game takes them.
const PARTS: [i32; 39] = [2, 5, 8, 9, 10, 11, 15, 22, 23, 24, 25, 26, 28, 31, 32, 37, 39, 40, 41, 42, 44, 46, 47, 48, 52, 54, 60, 62, 63, 64, 66, 67, 68, 71, 72, 73, 76, 79, 80];
/// What every new hero knows besides its power: weapon moves, movement, the basics.
pub const STARTER_KNOWN: [u32; 40] = [
    0x20ef9, 0x3b253, 0x3b266, 0x3b279, 0x79718, 0x7a892, 0x7eebc, 0x7eecc, 0x7eedc, 0x92bac, 0xb2d41, 0xbf980, 0xd7184, 0xe1a20, 0x227b80, 0x2dfacc, 0x4cba18, 0x4cba39, 0x500ea5, 0x58e9b7,
    0x67bdbb, 0x6858a3, 0x6d238a, 0x74ddda, 0x7505b9, 0x75c531, 0x76435c, 0x76435d, 0x76435e, 0x76435f, 0x764360, 0x7644ed, 0x849580, 0x888625, 0xf58, 0xf59, 0x18030, 0x65e2b, 0x742d0, 0xca265,
];
const SKIN: usize = 19;
pub const BAG_PLACES: usize = 35;
const NO_ABILITY: u32 = u32::MAX;

static EVERYBODYS: LazyLock<BTreeMap<i32, Vec<u8>>> = LazyLock::new(|| data::json::<BTreeMap<String, String>>("avatar-parts.json").into_iter().filter_map(|(part, hex)| Some((part.parse().ok()?, data::hex(&hex)))).collect());
static ATTRIBUTES: LazyLock<Vec<u8>> = LazyLock::new(|| data::bytes("starter-attributes.bin"));
static SETTINGS: LazyLock<Vec<u8>> = LazyLock::new(|| data::bytes("baked/join-settings.bin"));

/// New values in one part of the hero, on the game server's own connection.
pub fn change(key: u64, part: i32, data: Vec<u8>) -> Vec<u8> {
    let mut out = Vec::new();
    crate::interest::Change { key, part, data }.write(&mut out);
    out[..4].copy_from_slice(&CHANGES.to_be_bytes());
    out
}

/// The number a hero has everywhere in the world.
pub fn key(record: &Character) -> u64 {
    record.key()
}

wire! {
    pub struct Proxy { key: Key, i32_08: S, at: [u32; 3], facing: [u32; 3], words_30: [u32; 7], i32_4c: S, u8_50: u8, i32_54: S }
    pub struct ListRecord { word_08: u32, text: Label, flags: [u8; 3], word_64: u32 }
}

/// The answer to joining the world: who the hero is, where it stands, and the game's own switches and limits (without
/// them the game opens a leftover test menu).
pub fn join(record: &Character, location: &Location) -> Vec<u8> {
    let minus_one = (-1f32).to_bits();
    let proxy = Proxy { key: Key(key(record)), i32_08: S(2), at: location.at, facing: location.facing, words_30: [0, minus_one, minus_one, minus_one, minus_one, minus_one, minus_one], i32_4c: S(2), u8_50: 0, i32_54: S(9) };
    let mut out = JOIN.to_be_bytes().to_vec();
    (proxy, Key(key(record)), 0u32).put(&mut out);
    out.extend_from_slice(&SETTINGS);
    (Text::new(), record.world).put(&mut out);
    out
}

/// What the journal, the purse and the bag add to a hero.
#[derive(Default)]
pub struct Carried {
    /// The journal's part (31), when there is one.
    pub journal: Option<Vec<u8>>,
    pub cash: u64,
    /// (place, item)
    pub bag: Vec<(usize, Item)>,
    /// Marks and other things that count but take no place.
    pub tokens: Vec<Item>,
}

pub struct Hero<'a> {
    pub record: &'a Character,
    pub location: &'a Location,
    pub health: Pool,
    pub power: Pool,
    pub choices: Option<Choices>,
    pub tray: &'a [(i64, u32)],
    pub learned: &'a [u32],
    pub xp: i64,
    pub supercharge: (i64, i64),
    /// Skill points: (ever given, not spent yet).
    pub points: (i64, i64),
    pub carried: Carried,
}

struct Build {
    tree: &'static [u8],
    height: f32,
    width: f32,
}
const BUILDS: [Build; 2] = [
    Build { tree: b"DCANIMTREE.ANIMTREEDEF_PLAYERSTRIKERMEDIUM", height: 2.04, width: 0.7 },
    Build { tree: b"DCANIMTREE.ANIMTREEDEF_PLAYERACROBATLARGE", height: 2.0475, width: 0.76 },
];

/// The lists a hero's abilities are in. List 5 is the bar (28 places), 4 what it knows; 3, 7 and 9 are more bars, empty.
pub fn loadout(tray: &[(i64, u32)], known: &[u32]) -> Vec<u8> {
    let empty = vec![NO_ABILITY; 28];
    let mut bar = empty.clone();
    for &(place, ability) in tray {
        if let Some(slot) = bar.get_mut(place as usize) {
            *slot = ability;
        }
    }
    let lists: [&[u32]; 10] = [&[], &[], &[], &empty, known, &bar, &[], &empty, &[], &empty];
    let records: Vec<ListRecord> = (0..10).map(|index| match index {
        4 | 5 => ListRecord { word_08: 18076, text: Label::new(b"Damage"), flags: [1, (index == 5) as u8, 0], word_64: NO_ABILITY },
        _ => ListRecord { word_08: NO_ABILITY, text: Label { i32_04: S(22), ..Label::default() }, flags: [0; 3], word_64: NO_ABILITY },
    }).collect();
    let mut object = Vec::new();
    (lists.map(<[u32]>::to_vec).to_vec(), records, vec![4u32, 5], Text::new()).put(&mut object);
    Fields::new().signed(2, 5).raw(4, &object).done()
}

/// The trait trees, with this hero's points. `own`: (trait, has it) for a power whose traits are this server's.
pub fn traits(points: (i64, i64), own: &[(u32, bool)]) -> Vec<u8> {
    let everybodys = EVERYBODYS.get(&28).map_or(&[0u8, 0][..], Vec::as_slice);
    let (earned, spent) = (points.0 as u32, (points.0 - points.1) as u32);
    let mut list = (u16::from_be_bytes([everybodys[0], everybodys[1]]) + own.len() as u16).to_be_bytes().to_vec();
    list.extend_from_slice(&everybodys[2..]);
    for &(identifier, has) in own {
        (identifier as u64, 49u16, identifier, has as i32, 0u32, crate::wire::U(0)).put(&mut list);
        list.extend_from_slice(&[0, 0, 1]);
    }
    let row = |second| fields::numbers([0, second, 0, 0, 0, 0, 0, 0]);
    Fields::new().all(2, 0, &row(spent)).all(3, 0, &row(0)).all(4, 0, &row(earned)).all(5, 0, &list).done()
}

/// Rage's traits are its powers: one each, had when the power is known.
pub fn rage_traits(learned: &[u32]) -> Vec<(u32, bool)> {
    powers::SETS.rage.powers.iter().enumerate().map(|(n, power)| (0xf2_0001 + n as u32, learned.contains(&power.identifier))).collect()
}

/// What the hero carries (part 22): items, the places they can go, and cash. The game calls the bag full without the sizes.
pub fn carried(items: &[Item], cash: u64, bag: &[(usize, Item)]) -> Vec<u8> {
    const KINDS: [u16; 42] = [0, 11, 6, 5, 3, 7, 4, 9, 15, 1, 2, 8, 12, 12, 10, 14, 15, 13, 16, 16, 16, 16, 18, 18, 19, 19, 19, 19, 20, 20, 18, 21, 21, 21, 18, 18, 18, 22, 22, 22, 22, 22];
    let nothing = |count: u16| [&count.to_be_bytes()[..], &vec![0; count as usize * 2]].concat();
    let item = |item: &Item| [&[0, 25][..], &item.bytes()].concat();
    let all: Vec<u8> = (items.len() as u16).to_be_bytes().into_iter().chain(items.iter().flat_map(item)).collect();
    let kinds: Vec<u8> = (KINDS.len() as u16).to_be_bytes().into_iter().chain(KINDS.iter().flat_map(|kind| [0, 4, (kind >> 8) as u8, *kind as u8])).collect();
    let places: Vec<u8> = (BAG_PLACES as u16).to_be_bytes().into_iter().chain((0..BAG_PLACES).flat_map(|place| bag.iter().find(|b| b.0 == place).map_or(vec![0, 0], |b| item(&b.1)))).collect();
    let emptied = fields::changes(0, &[(5, &[])]);
    Fields::new().u8(0, 0).u16(1, 12).u16(2, BAG_PLACES as u16).u16(3, 9).u64(4, 0).u64(5, 0).u64(6, cash)
        .raw(7, &emptied).raw(8, &emptied).all(9, 24, &nothing(12)).all(10, 10, &nothing(10)).all(11, 20, &nothing(20)).all(12, 7, &nothing(42)).raw(13, &emptied)
        .all(14, 0, &places).all(15, 18, &nothing(9)).all(16, 0, &all).all(17, 84, &kinds).all(18, 84, &kinds).raw(19, &emptied).done()
}

/// Level, experience, and where this level starts and ends, for the bar under the health.
pub fn experience(xp: i64) -> Vec<u8> {
    let level = numbers::level_for(xp);
    let ceiling = numbers::threshold(level + 1).max(xp + 1).min(u32::MAX as i64);
    Fields::new().u16(0, level as u16).unsigned(4, xp as u32).unsigned(5, numbers::threshold(level) as u32).unsigned(6, ceiling as u32).done()
}

pub fn supercharge(now: i64, full: i64) -> Vec<u8> {
    Fields::new().signed(1, now as i32).signed(2, full as i32).done()
}

pub fn health(pool: Pool) -> Vec<u8> {
    Fields::new().u64(3, pool.current as u64).u64(4, pool.maximum as u64).done()
}

pub fn power(pool: Pool) -> Vec<u8> {
    Fields::new().u64(5, pool.current as u64).u64(6, pool.maximum as u64).done()
}

pub fn level(level: u32) -> Vec<u8> {
    Fields::new().u16(20, level as u16).done()
}

/// What the hero knows (part 9): every ability it can use, bar included.
pub fn knows(abilities: impl IntoIterator<Item = u32>) -> Vec<u8> {
    let mut sorted: Vec<u32> = abilities.into_iter().collect();
    sorted.sort_unstable();
    sorted.dedup();
    Fields::new().all(0, 0, &fields::numbers(sorted)).done()
}

/// Everything a hero knows: the basics first, then what it learned.
pub fn known(learned: &[u32]) -> Vec<u32> {
    let mut known = STARTER_KNOWN.to_vec();
    for ability in learned {
        if !known.contains(ability) {
            known.push(*ability);
        }
    }
    known
}

impl Hero<'_> {
    pub fn write(&self) -> Vec<u8> {
        let (record, choices) = (self.record, self.choices.filter(|c| *c != Choices::default()));
        let build = BUILDS.iter().find(|b| b.tree == record.tree).unwrap_or(&BUILDS[0]);
        let height = choices.filter(|c| c.height_bits != 0).map_or(build.height, |c| f32::from_bits(c.height_bits));
        let physics = Fields::new().float(5, height).float(6, 16.875).float(7, 7.5).float(8, 3.).float(9, build.width).float(10, 1.)
            .halves(13, facing::to_half(self.location.facing)).u8(15, 9).float(18, 200.).three(22, self.location.at).done();

        // Who it is (part 5): numbers of the creator's choices, then names, then what it wears.
        let mut ids: BTreeMap<u8, u32> = BTreeMap::new();
        let mut movement = None;
        if let Some(c) = choices {
            let shown = if c.power == powers::SETS.hope.creator { powers::SETS.hope.runs_as } else { c.power };
            ids.extend([(8, c.faction), (11, c.movement), (12, c.body), (13, c.weapon), (14, c.weapon), (18, c.movement), (19, c.origin), (21, c.weapon), (22, c.weapon_style), (23, shown)]);
            movement = match c.movement {
                0x2719e2 => Some((0xcf1, &b"FLIGHT"[..])),
                0x2719e7 => Some((0xdc7, &b"ACROBATICS"[..])),
                0x2719e8 => Some((0xcf5, &b"SUPERSPEED"[..])),
                0x2719eb => Some((0xcf1, &b"FLIGHT_DISC"[..])),
                _ => None,
            };
            if let Some((mode, _)) = movement {
                ids.extend([(10, mode), (17, mode), (9, 0x55839f), (16, 0x55839f), (15, u32::MAX), (20, u32::MAX), (64, u32::MAX), (65, 0x898), (66, u32::MAX)]);
            }
        }
        let look = &record.appearance;
        let worn: Vec<_> = look.pieces.iter().enumerate().filter(|(_, piece)| !piece.mesh.is_empty()).collect();
        let mut wears = (worn.len() as u16).to_be_bytes().to_vec();
        for (slot, piece) in worn {
            // A piece takes its colours from the hero's palette when it names three of them.
            let own = [piece.words_10, piece.words_20, piece.words_30];
            let colours = look.colours.get(slot).and_then(|three| Some([*look.palette.get(usize::try_from(three[0].0).ok()?)?, *look.palette.get(usize::try_from(three[1].0).ok()?)?, *look.palette.get(usize::try_from(three[2].0).ok()?)?])).unwrap_or(own);
            (slot as u64, 34u16, piece.style, colours, S(slot as i32), &piece.mesh).put(&mut wears);
            ([0u8, 1, (slot == SKIN) as u8, 1], piece.u32_64, S(-1)).put(&mut wears);
        }
        let mut identity = Fields::new();
        for (&field, &value) in ids.range(..24) {
            identity = identity.u32(field, value);
        }
        identity = identity.text(34, build.tree).text(37, b"DCANIMTREE.ANIMTREE_COMBAT").text(40, &record.name);
        if let Some((_, name)) = movement {
            identity = identity.text(49, &[b"DCANIMTREE.ANIMTREE_", name].concat());
        }
        identity = identity.all(56, 0, &wears);
        if !look.palette.is_empty() {
            let mut palette = (look.palette.len() as u16).to_be_bytes().to_vec();
            for (index, colour) in look.palette.iter().enumerate() {
                (index as u64, 14u16, *colour).put(&mut palette);
            }
            identity = identity.all(58, 0, &palette);
        }
        for (&field, &value) in ids.range(59..) {
            identity = identity.u32(field, value);
        }

        let mut parts = EVERYBODYS.clone();
        parts.insert(2, physics);
        parts.insert(5, identity.done());
        match choices.map(|c| c.faction) {
            Some(0x91a) => drop(parts.insert(39, Fields::new().u32(0, 0x65c2).done())),
            Some(0x91b) => drop(parts.insert(39, Fields::new().u32(0, 0x65c3).done())),
            _ => {}
        }
        let known = known(self.learned);
        parts.insert(9, knows(known.iter().copied().chain(self.tray.iter().map(|t| t.1))));
        let items: Vec<Item> = [Item::default(), Item::default()].into_iter().chain(self.carried.tokens.iter().cloned()).collect();
        parts.insert(22, carried(&items, self.carried.cash, &self.carried.bag));
        parts.insert(46, level(record.level.0));
        parts.insert(24, fields::merge(&Fields::new().raw(7, &ATTRIBUTES).done(), &experience(self.xp)));
        parts.insert(32, loadout(self.tray, &known));
        let own = if Power::named(record.power_name()) == Power::Rage { rage_traits(self.learned) } else { Vec::new() };
        parts.insert(28, traits(self.points, &own));
        let pools = Fields::new().signed(0, 1).u64(3, self.health.current as u64).u64(4, self.health.maximum as u64).u64(5, self.power.current as u64).u64(6, self.power.maximum as u64).done();
        parts.insert(8, fields::merge(&pools, &supercharge(self.supercharge.0, self.supercharge.1)));
        if let Some(journal) = &self.carried.journal {
            let had = parts.remove(&31).unwrap_or_else(|| vec![0]);
            parts.insert(31, fields::merge(&had, journal));
        }
        let appear = Appear { number: 0, key: key(record), parts: PARTS.iter().map(|part| (*part, parts.get(part).cloned().unwrap_or_else(|| vec![0]))).collect(), since: 0 };
        let mut out = Vec::new();
        appear.write(&mut out);
        out[..4].copy_from_slice(&APPEARS.to_be_bytes());
        out
    }
}
