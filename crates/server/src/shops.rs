//! Shops: what is in them, as recorded (`shops.json`). What costs cash can be bought. The machine with real-money
//! things makes the game say "Marketplace unavailable", which is true here.
use crate::character::Label;
use crate::codec::Read;
use crate::conn::Conn;
use crate::item::{Head, Item};
use crate::journal::Journal;
use crate::scene::Person;
use crate::store::Store;
use crate::wire::{self, Key, Map, Wire, S};
use crate::zone::{self, Use};
use crate::{avatar, holds, news};
use serde::Deserialize;
use std::collections::HashMap;
use std::rc::Rc;

pub const CLOSED: u32 = 0x100e_005a;
pub const BUY: u32 = 0x100e_005b;
const BOUGHT: u32 = 0x100e_005c;
const WINDOW: u32 = 0x100e_0059;
/// Metres between where a shop was recorded and who is used.
const NEAR: f64 = 1.5;

#[derive(Deserialize)]
struct Shop {
    map: String,
    at: [f64; 3],
    who: Option<String>,
    /// What the keeper says, the window with the stock, and what ends it.
    say: Option<String>,
    shop: String,
    done: String,
}

world! {
    static SHOPS: Vec<Shop> = "shops.json";
}

wire! {
    /// An item in a shop's window: its first part, then what it costs.
    pub struct Offer {
        head: Head,
        ptr_2c8: u32,
        ptr_2d0: u32,
        /// (cash for one, how many)
        price: (u32, u32),
        words_2e0: [u32; 8],
        time_300: u32,
        words_304: (u32, u32),
        signed_30c: S,
        u8_310: u8,
    }
}

/// The stock in a shop's window.
fn stock(window: &[u8]) -> Option<Vec<Offer>> {
    let mut r = Read::new(window.get(4..).filter(|_| wire::kind(window) == WINDOW)?);
    <(Key, u32, u32, Map<u32, (u32, u32, Label)>)>::take(&mut r)?;
    Wire::take(&mut r)
}

pub struct Shops {
    store: Rc<Store>,
    /// What ends the open window.
    done: Option<Vec<u8>>,
    /// The open shop: whose it is, and its stock by item number.
    key: Option<u64>,
    stock: HashMap<u32, Offer>,
}

impl Shops {
    pub fn new(store: Rc<Store>) -> Self {
        Self { store, done: None, key: None, stock: HashMap::new() }
    }

    /// Messages when the use button was for a shop. `there`: who or what was used.
    pub fn open(&mut self, conn: &Conn, request: &[u8], there: Option<&Person>) -> Option<Vec<Vec<u8>>> {
        let target = wire::open::<Use>(zone::USE, request)?.who.0;
        let (here, there) = (&conn.location.as_ref()?.map, there?);
        let far = |shop: &Shop| shop.at.iter().zip(there.at).map(|(a, b)| (a - b) * (a - b)).sum::<f64>().sqrt();
        let shop = SHOPS.iter().find(|shop| shop.map.as_bytes() == here && far(shop) < NEAR)?;
        eprintln!("    shop: {}", shop.who.clone().unwrap_or_else(|| format!("{:?}", shop.at)));
        let fill = |template: &str| holds::fill(template, target, avatar::key(&self.store.character(2)), 0, 0);
        let window = fill(&shop.shop);
        self.done = Some(fill(&shop.done));
        self.key = Some(target);
        self.stock = stock(&window).unwrap_or_default().into_iter().map(|offer| (offer.head.pile.serial, offer)).collect();
        Some(shop.say.iter().filter(|say| !say.is_empty()).map(|say| fill(say)).chain([window]).collect())
    }

    /// The game says so for every window, and once when a map loads (then the recording has the answer).
    pub fn closed(&mut self) -> Option<Vec<Vec<u8>>> {
        Some(vec![self.done.take()?])
    }

    /// Asked with: the shop, the item's number, its name. No purchase was ever recorded; the answer's first field is 0,
    /// as when something is put on.
    pub fn buy(&mut self, request: &[u8], book: &Journal) -> Vec<Vec<u8>> {
        let mut r = Read::new(request.get(4..).unwrap_or_default());
        let (Some(key), tail) = (r.key(), r.rest()) else { return Vec::new() };
        let (Some(number), Some(name)) = (r.u32(), r.text()) else { return Vec::new() };
        // Something that costs another currency than cash can't be bought yet.
        let Some(offer) = self.stock.get(&number).filter(|offer| self.key == Some(key) && offer.head.coll_b0.is_empty()) else { return Vec::new() };
        let price = i64::from(offer.price.0) * i64::from(offer.price.1);
        let Some(whole) = whole(offer, book) else { return Vec::new() };
        let Some(told) = book.bag.buy(&whole, price) else { return Vec::new() };
        let name = String::from_utf8_lossy(name);
        eprintln!("    bought: {name}, {price} cash");
        news::say(&format!("Bought {name} for ${price}."));
        told.into_iter().chain([[&BOUGHT.to_be_bytes()[..], &[0x10], tail, &(price as u32).to_be_bytes()].concat()]).collect()
    }
}

/// A shop only tells the first part of an item. The rest is a mission reward's: the same thing if there is one, else
/// the first piece of gear's.
fn whole(offer: &Offer, book: &Journal) -> Option<Item> {
    let rewards = || book.kinds.values().flat_map(|kind| kind.rewards());
    let rest = match rewards().find(|reward| reward.head.pile.kind == offer.head.pile.kind) {
        Some(same) => same.clone(),
        None => Item { raw_2f0: Vec::new(), ..rewards().find(|reward| reward.head.pile.alone != 0)?.clone() },
    };
    Some(Item { head: offer.head.clone(), ..rest })
}
