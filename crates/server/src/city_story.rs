//! The open city on the game server: what the hero holds the use button at, and what counts for the journal (who was
//! beaten, what was used, who was protected).
use crate::conn::Conn;
use crate::holds::{self, Hold};
use crate::journal::Journal;
use crate::store::Store;
use crate::world_script::{health, Person, Script, ALIVE, DEAD, REMOVED};
use crate::zone::{self, Use};
use crate::{city, clock, wire};
use rusqlite::params;
use std::collections::HashMap;
use std::rc::Rc;

/// Seconds a used thing stays. The recordings show 6 to 26.
const USED: f64 = 6.;

pub struct Town {
    store: Rc<Store>,
    pub map: Vec<u8>,
    pub script: Script,
    holds: holds::Main,
    by_key: HashMap<u64, i64>,
}

impl Town {
    pub fn new(store: Rc<Store>, map: Vec<u8>, script: Script, held: Vec<Hold>) -> Self {
        script.ensure(&store);
        city::ensure(&store);
        let table = held.into_iter().filter_map(|hold| Some((hold.key?, hold))).collect();
        let by_key = script.people.iter().map(|person| (person.key, person.ordinal)).collect();
        Self { holds: holds::Main::with(store.clone(), table), store, map, script, by_key }
    }

    pub fn here(&self) -> bool {
        self.store.location().is_some_and(|location| location.map == self.map)
    }

    pub fn person(&self, key: u64) -> Option<&Person> {
        self.by_key.get(&key).and_then(|&ordinal| self.script.person(ordinal))
    }

    /// Still there, and down if it has to be beaten first.
    fn ready(&self, target: u64) -> bool {
        let Some(person) = self.person(target) else { return false };
        let state = self.store.one::<(i64,)>("SELECT state FROM city_npc WHERE slot=? AND npc=?", params![self.store.slot(), person.ordinal]).map_or(REMOVED, |row| row.0);
        let beaten_first = self.script.holds.iter().any(|hold| hold.key == target && !hold.down.is_empty());
        state == ALIVE && (!beaten_first || health(&self.store, person) == 0)
    }

    /// The use button in the city.
    pub fn request(&mut self, message: &[u8], conn: &Conn) -> Vec<Vec<u8>> {
        let Some(target) = wire::open::<Use>(zone::USE, message).map(|used| used.who.0) else { return Vec::new() };
        if self.script.holds.iter().any(|hold| hold.key == target) && !self.ready(target) {
            return Vec::new();
        }
        self.holds.request(message, conn)
    }

    /// Who fell since the last look, for the journal; and what the holds have to say.
    pub fn tick(&mut self, book: &mut Journal) -> Vec<Vec<u8>> {
        let slot = self.store.slot();
        let fallen = self.store.rows::<(i64, i64)>("SELECT id,npc FROM city_defeat WHERE slot=? ORDER BY id", [slot]);
        if let Some(last) = fallen.last() {
            self.store.run("DELETE FROM city_defeat WHERE slot=? AND id<=?", params![slot, last.0]);
        }
        for (_, ordinal) in fallen {
            self.defeated(ordinal, book);
        }
        let (out, full) = self.holds.tick();
        for target in full.into_iter().flatten().filter_map(|hold| hold.key) {
            self.used(target, book);
        }
        out
    }

    /// The ring got full at something: it is used up, and stays a moment.
    fn used(&self, target: u64, book: &mut Journal) {
        let Some(person) = self.person(target).filter(|_| self.ready(target)) else { return };
        self.store.run("UPDATE city_npc SET state=?, died=? WHERE slot=? AND npc=?", params![DEAD, clock::now() + USED, self.store.slot(), person.ordinal]);
        if let Some(kind) = person.kind {
            book.count(kind, "use");
        }
    }

    fn defeated(&self, ordinal: i64, book: &mut Journal) {
        let Some(fallen) = self.script.person(ordinal) else { return };
        let hero = city::hero(&self.store);
        let hostile = |person: &Person| person.fights(city::friendly(person, hero));
        if let Some(kind) = fallen.kind {
            book.count(kind, "defeat");
        }
        // Whoever stood with the enemies of a squad without being one was protected when the last of them is down.
        let squad = || self.script.people.iter().filter(|person| person.squad == fallen.squad);
        let friends: Vec<&Person> = squad().filter(|person| !hostile(person) && !person.prop).collect();
        if hostile(fallen) && !friends.is_empty() && squad().filter(|person| hostile(person)).all(|person| health(&self.store, person) == 0) {
            friends.iter().filter_map(|friend| friend.kind).for_each(|kind| book.count(kind, "protect"));
        }
    }
}
