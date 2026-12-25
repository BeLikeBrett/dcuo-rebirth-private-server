//! The hero's bag: what they were given and keep. Putting things on doesn't exist yet. An item is the record a mission
//! shows as its reward, with a number of its own, how many, and whose it is.
use crate::item::Item;
use crate::news;
use crate::store::{no, Maybe, Store};
use crate::wire::{self, Wire};
use crate::{avatar, data};
use rusqlite::params;
use serde::Deserialize;
use std::collections::HashMap;
use std::rc::Rc;

/// The part of a hero that holds what it carries.
pub const PART: i32 = 22;
const CASH: u8 = 6;
const PLACES: u8 = 14;
const TOKENS: u8 = 16;
/// Changes to a list: only this place, an empty place at the end.
const ONE_PLACE: u8 = 6;
const ONE_MORE: u8 = 2;
/// Source Marks lie with the tokens, behind the two that are always there.
const MARK: u32 = 2_804_783;
const FIRST_TOKEN: i64 = 2;
const NOBODY: u64 = u64::MAX;
/// Saved places from here on are tokens.
const SHELF: i64 = 100;
/// Numbers below are the official game's for what is worn at the start.
const FIRST: i64 = 20;
const TABLE: (&str, &str) = ("bag", "(slot INTEGER NOT NULL, place INTEGER NOT NULL, serial INTEGER NOT NULL, count INTEGER NOT NULL, item BLOB NOT NULL, PRIMARY KEY (slot, place))");
/// "You got".
const GOT: u32 = 0x100e_0224;
/// Everything in that window has this line.
const KEPT: u32 = 0x3d;
pub const USE: u32 = 0x100e_00b5;
pub const YES: u32 = 0x100e_00c6;
pub const PICK: u32 = 0x100e_0216;
const USING: [u8; 5] = [0x10, 0x0e, 0x00, 0xb6, 0x01];
const CHOICE_SECONDS: u32 = 120;
const WORDS: [(&str, &str); 9] = [
    ("gloves", "gloves"), ("back", "a back piece"), ("belt", "a belt"), ("chest", "a chest piece"), ("badge", "Source Marks"), ("healing", "healing items"),
    ("booster", "an XP booster"), ("reward", "a reward box"), ("weapon", "a weapon"),
];

/// A box: what the game asks before opening it, and what is inside to pick from.
#[derive(Deserialize)]
struct BoxRow {
    #[serde(with = "data::hexed")]
    ask: Vec<u8>,
    items: Vec<String>,
}

world! {
    static BOXES: HashMap<String, BoxRow> = "boxes.json";
}

/// (the part, the change) for the hero's own stream.
pub type Told = (i32, Vec<u8>);

/// For the news. The real name is only in the game.
pub fn what(item: &Item) -> &'static str {
    let model: String = item.raw_2f0.iter().map(|b| *b as char).collect();
    WORDS.iter().find(|(word, _)| model.contains(word)).map_or("an item", |(_, text)| text)
}

fn shown(items: &[Item]) -> Vec<u8> {
    let mut out = vec![0x10 + items.len() as u8];
    for item in items {
        let mut item = item.clone();
        item.head.coll_d8.0.push((KEPT, Vec::new()));
        out.extend_from_slice(&item.bytes());
        out.extend_from_slice(&[0, 0, 0, 0, 0, 0x10]);
    }
    out
}

/// The window that says what you got.
pub fn got(items: &[Item]) -> Vec<u8> {
    [&GOT.to_be_bytes()[..], &[0; 8], &[0x80, 0, 0, 0, 0x10], &shown(items)[..], &[0; 8], &[0x16], &[0xff; 8], &[0x10, 0x10]].concat()
}

/// The window with what is in a box, to pick one.
fn offer(number: u64, items: &[Item], kind: u32) -> Vec<u8> {
    [&GOT.to_be_bytes()[..], &number.to_be_bytes(), &CHOICE_SECONDS.to_be_bytes(), &shown(items)[..], &[0x10], &[0; 8], &[0x10], &kind.to_be_bytes(), &[0xff, 0xff, 0xff, 0xff, 0x10, 0x10]].concat()
}

fn list_change(list: u8, changes: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![1, list];
    out.extend_from_slice(&(changes.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    for change in changes {
        out.extend_from_slice(&(change.len() as u32).to_be_bytes());
        out.extend_from_slice(change);
    }
    out
}

pub struct Bag {
    store: Rc<Store>,
    /// The box the game asked about.
    asked: Option<u32>,
    /// The box that lies open, waiting for a pick.
    opened: Option<u32>,
}

type Row = (i64, i64, i64, Vec<u8>);

impl Bag {
    pub fn new(store: Rc<Store>) -> Self {
        store.tables(&[TABLE]);
        Self { store, asked: None, opened: None }
    }

    fn rows(&self) -> Vec<Row> {
        self.store.rows("SELECT place,serial,count,item FROM bag WHERE slot=? ORDER BY place", [self.store.slot()])
    }

    fn mine(&self, serial: i64, count: i64, blob: &[u8]) -> Option<Item> {
        let mut item = Item::read(blob)?;
        (item.head.pile.serial, item.head.pile.count) = (serial as u32, count as u32);
        item.head.pile.owner = if item.head.pile.kind == MARK { NOBODY } else { avatar::key(&self.store.character(2)) };
        Some(item)
    }

    /// (place, item) for the bag as the hero arrives.
    pub fn items(&self) -> Vec<(usize, Item)> {
        self.rows().iter().filter(|row| row.0 < SHELF).filter_map(|row| Some((row.0 as usize, self.mine(row.1, row.2, &row.3)?))).collect()
    }

    pub fn tokens(&self) -> Vec<Item> {
        self.rows().iter().filter(|row| row.0 >= SHELF).filter_map(|row| self.mine(row.1, row.2, &row.3)).collect()
    }

    /// Into a free place, or `instead` of what lies in one. Call inside `store.all`. What the hero's game is told, or
    /// nothing when the bag is full.
    pub fn give(&self, item: &Item, instead: Option<i64>) -> Option<Told> {
        let (rows, blob) = (self.rows(), item.bytes());
        let token = item.head.pile.kind == MARK;
        let pile = rows.iter().find(|row| item.head.pile.alone == 0 && Item::read(&row.3).is_some_and(|other| other.head.pile.kind == item.head.pile.kind));
        let mut places = if token { SHELF..2 * SHELF } else { 0..avatar::BAG_PLACES as i64 };
        let free = instead.or_else(|| places.find(|place| rows.iter().all(|row| row.0 != *place)));
        let (place, serial, count) = match (pile, free) {
            (Some(pile), _) => (pile.0, pile.1, pile.2 + i64::from(item.head.pile.count.max(1))),
            (None, Some(free)) => (free, rows.iter().map(|row| row.1).fold(FIRST, i64::max) + 1, i64::from(item.head.pile.count.max(1))),
            (None, None) => return None,
        };
        self.store.run("INSERT OR REPLACE INTO bag VALUES (?,?,?,?,?)", params![self.store.slot(), place, serial, count, blob]);
        let mut changes = Vec::new();
        if token && pile.is_none() {
            changes.push(vec![ONE_MORE, 0, 0]);
        }
        let shown_at = (if token { place - SHELF + FIRST_TOKEN } else { place }) as u16;
        changes.push([&[ONE_PLACE][..], &shown_at.to_be_bytes(), &25u16.to_be_bytes(), &self.mine(serial, count, &blob)?.bytes()].concat());
        Some((PART, list_change(if token { TOKENS } else { PLACES }, &changes)))
    }

    /// How much cash the hero has, as its game is told.
    pub fn cash_change(cash: u64) -> Vec<u8> {
        [&[1, CASH][..], &cash.to_be_bytes()].concat()
    }

    /// The messages for the hero, or nothing without the cash or a free place.
    pub fn buy(&self, item: &Item, price: i64) -> Option<Vec<Vec<u8>>> {
        let slot = self.store.slot();
        let mut item = item.clone();
        (item.head.pile.serial, item.head.pile.owner) = (u32::MAX, NOBODY);
        item.head.coll_d8.0.retain(|line| !(line.0 == KEPT && line.1.is_empty()));
        let bought: Maybe<(i64, Told)> = self.store.all(|| {
            if self.store.run("UPDATE purse SET cash=cash-? WHERE slot=? AND cash>=?", params![price, slot, price]) == 0 {
                return no("not enough cash");
            }
            let Some(told) = self.give(&item, None) else { return no("the bag is full") };
            let cash = self.store.one::<(i64,)>("SELECT cash FROM purse WHERE slot=?", [slot]).map_or(0, |row| row.0);
            Ok((cash, told))
        });
        let (cash, told) = bought.ok()?;
        Some(vec![self.told((PART, Self::cash_change(cash as u64))), self.told(told)])
    }

    // ---- a box: use it, say yes, pick one. It is only gone for good once you have picked.

    /// (place, kind) of a box that is still in the bag.
    fn find(&self, serial: Option<u32>) -> Option<(i64, u32)> {
        let serial = i64::from(serial?);
        let row = self.rows().into_iter().find(|row| row.1 == serial)?;
        let kind = Item::read(&row.3)?.head.pile.kind;
        BOXES.contains_key(&kind.to_string()).then_some((row.0, kind))
    }

    fn inside(kind: u32) -> Vec<Item> {
        BOXES.get(&kind.to_string()).map(|row| row.items.iter().filter_map(|item| Item::read(&data::hex(item))).collect()).unwrap_or_default()
    }

    pub fn handle(&mut self, request: &[u8]) -> Option<Vec<Vec<u8>>> {
        match wire::kind(request) {
            USE => {
                let serial = u32::from_be_bytes(request.get(4..8)?.try_into().ok()?);
                self.asked = Some(serial);
                let Some((_, kind)) = self.find(self.asked) else { return Some(Vec::new()) };
                Some(vec![BOXES.get(&kind.to_string())?.ask.clone(), [&USING[..], &request[4..8]].concat()])
            }
            YES => {
                let serial = self.asked.take();
                let Some((place, kind)) = self.find(serial).filter(|_| request.get(4) == Some(&1)) else { return Some(Vec::new()) };
                self.opened = serial;
                let gone = [&[ONE_PLACE][..], &(place as u16).to_be_bytes(), &[0, 0]].concat();
                Some(vec![offer(u64::from(serial?), &Self::inside(kind), kind), self.told((PART, list_change(PLACES, &[gone])))])
            }
            PICK => {
                let serial = u64::from_be_bytes(request.get(4..12)?.try_into().ok()?);
                let index = u32::from_be_bytes(request.get(12..16)?.try_into().ok()?) as usize;
                let found = self.opened.filter(|opened| u64::from(*opened) == serial).and_then(|opened| self.find(Some(opened)));
                let items = found.map(|(_, kind)| Self::inside(kind)).unwrap_or_default();
                let (Some(item), Some((place, _))) = (items.get(index), found) else { return Some(Vec::new()) };
                self.opened = None;
                let told: Maybe<Option<Told>> = self.store.all(|| Ok(self.give(item, Some(place))));
                news::say(&format!("Got {}.", what(item)));
                Some(told.ok().flatten().map(|told| self.told(told)).into_iter().collect())
            }
            _ => None,
        }
    }

    pub fn told(&self, (part, data): Told) -> Vec<u8> {
        avatar::change(avatar::key(&self.store.character(2)), part, data)
    }
}
