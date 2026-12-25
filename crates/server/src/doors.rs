//! The doors between the areas (`doors.json`, from recordings): the station, the city, the lab. The game is told which
//! doors there are (part 44 of the hero); each has a number, and holding the use button at one sends that number.
use crate::areas::Areas;
use crate::conn::Conn;
use crate::journal::Journal;
use crate::store::{Location, Store};
use crate::wire;
use crate::zone::{self, Use};
use crate::{avatar, data};
use serde::Deserialize;
use std::collections::HashMap;

/// The part of a hero that lists the doors.
const PART: i32 = 44;
const NOBODY: u64 = u64::MAX;

#[derive(Deserialize)]
struct Door {
    to: String,
    /// The mission that opens it.
    needs: Option<u32>,
    #[serde(with = "data::hexed")]
    before: Vec<u8>,
    #[serde(with = "data::hexed")]
    after: Vec<u8>,
}

/// Where the hero stands after going from one map to another.
#[derive(Deserialize)]
pub struct Arrival {
    pub from: String,
    pub to: String,
    pub at: [f64; 3],
    pub facing: [f64; 3],
}

#[derive(Deserialize)]
pub struct File {
    doors: HashMap<String, Vec<Door>>,
    pub arrivals: Vec<Arrival>,
}

world! {
    pub static DOORS: File = "doors.json";
}

pub fn bits(place: [f64; 3]) -> [u32; 3] {
    place.map(|part| (part as f32).to_bits())
}

#[derive(Default)]
pub struct Doors {
    visit: Option<u64>,
    /// The doors the game was told about on this visit. A door's number is its place here, counted from 1.
    sent: Vec<&'static Door>,
}

impl Doors {
    /// Every tick: the doors that are new. A door that needs a mission is there from the moment that mission has begun.
    pub fn tick(&mut self, conn: &Conn, areas: &Areas, book: &Journal, store: &Store) -> Vec<Vec<u8>> {
        let Some(location) = &conn.location else { return Vec::new() };
        if self.visit != Some(conn.visit) {
            (self.visit, self.sent) = (Some(conn.visit), Vec::new());
        }
        let here: String = location.map.iter().map(|byte| *byte as char).collect();
        let known = |mission: u32| book.done.contains(&mission) || book.active.iter().any(|active| active.0 == mission);
        let mut changes = Vec::new();
        for door in DOORS.doors.get(&here).into_iter().flatten() {
            let open = areas.by_map(door.to.as_bytes()).is_some() && door.needs.is_none_or(known);
            if !open || self.sent.iter().any(|sent| std::ptr::eq(*sent, door)) {
                continue;
            }
            self.sent.push(door);
            let value = [&[2][..], &door.before, &(self.sent.len() as u64).to_be_bytes(), &door.after].concat();
            changes.push([&(value.len() as u32).to_be_bytes()[..], &value].concat());
        }
        if changes.is_empty() {
            return Vec::new();
        }
        let mut data = vec![1, 1];
        data.extend_from_slice(&(changes.len() as u16).to_be_bytes());
        data.extend_from_slice(&[0, 0]);
        data.extend(changes.concat());
        vec![avatar::change(avatar::key(&store.character(2)), PART, data)]
    }

    /// Messages when the use button was for a door: doors are used with their number and nobody's name.
    pub fn used(&mut self, conn: &mut Conn, request: &[u8], areas: &Areas, store: &Store) -> Option<Vec<Vec<u8>>> {
        let asked = wire::open::<Use>(zone::USE, request).filter(|asked| asked.who.0 == NOBODY)?;
        let Some(door) = usize::try_from(asked.what.0).ok().and_then(|number| self.sent.get(number.checked_sub(1)?)) else { return Some(Vec::new()) };
        Some(go(conn, &door.to, areas, store))
    }
}

/// Through a door: to where the recordings came out on the other side.
pub fn go(conn: &mut Conn, to: &str, areas: &Areas, store: &Store) -> Vec<Vec<u8>> {
    let here: String = conn.location.as_ref().map(|location| location.map.iter().map(|byte| *byte as char).collect()).unwrap_or_default();
    let spot = DOORS.arrivals.iter().rev().find(|arrival| arrival.from == here && arrival.to == to);
    eprintln!("    door: {here} -> {to}");
    areas.travel(store, conn, to.as_bytes(), spot.map(|spot| Location { map: to.as_bytes().to_vec(), at: bits(spot.at), facing: bits(spot.facing) }))
}
