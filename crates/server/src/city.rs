//! The open city: people and mission objects that live, fight, fall and come back. It runs on the same rules as the
//! ship and the instances (world_push). Only what is near the hero exists at a time: lines in `city_npc` and people on
//! the screen come and go as the hero moves, and a squad is back some time after the last of it fell.
use crate::codec::Write;
use crate::interest::Change;
use crate::store::Store;
use crate::world_dist::flat;
use crate::world_push::Seen;
use crate::world_script::{Person, Script, ALIVE, DEAD, REMOVED};
use crate::{avatar, clock, entity, holds};
use rusqlite::params;
use std::collections::{HashMap, HashSet};

/// The first number of the city's people in the player file.
pub const FIRST: i64 = 100_000;
/// Metres within which doors, signs and passers-by are shown, and how much further they stay.
const THINGS: f64 = 130.;
const THINGS_STAY: f64 = 20.;
/// Metres at which people come and go. In the recordings half of them came between 80 and 130.
const SHOW: f64 = 90.;
const HIDE: f64 = 110.;
/// Seconds between two looks at who is near.
const LOOK_EVERY: f64 = 0.5;
/// Seconds somebody who is down waits to be helped.
const LEFT_LYING: f64 = 30.;
/// Things in one frame. The game draws nobody at all when it gets the whole city at once.
const PER_FRAME: usize = 24;
pub const HEROES: u32 = 0x91a;
pub const VILLAINS: u32 = 0x91b;
pub const EVERYBODY: u32 = 0x1b85;
/// What the game is told about somebody who falls, besides the health.
const FALLEN: [(i32, &[u8]); 2] = [(15, &[1, 0, 0]), (25, &[1, 3, 0, 1, 0, 0, 0, 0, 0, 3, 4, 0, 0])];
const TABLE: (&str, &str) = ("city_defeat", "(id INTEGER PRIMARY KEY, slot INTEGER NOT NULL, npc INTEGER NOT NULL)");

/// Something that only stands there: a door, a sign, a passer-by. (number, where, what the game is told)
pub type Thing = (u64, [f64; 3], Vec<u8>);

#[derive(Default)]
pub struct Shown {
    /// When to look again.
    look: f64,
    /// The things the game knows of, in the order it got them.
    things: Vec<(u64, [f64; 3])>,
    /// Who is down and waits, since when.
    down: HashMap<i64, f64>,
}

/// The city's own tables.
pub fn ensure(store: &Store) {
    store.tables(&[TABLE]);
    // In the same save as the last hit, whatever made it, so nobody is counted twice or not at all.
    store.run(&format!("CREATE TRIGGER IF NOT EXISTS city_fell AFTER INSERT ON tutorial_actor WHEN NEW.current=0 AND NEW.actor>={FIRST} BEGIN INSERT INTO city_defeat(slot,npc) VALUES (NEW.slot,NEW.actor); END"), ());
}

/// Nobody is in the city when the server starts: who is near comes with the first look.
pub fn empty(store: &Store) {
    let _ = store.all(|| {
        store.run("DELETE FROM city_npc", ());
        store.run("DELETE FROM city_defeat", ());
        store.run("DELETE FROM tutorial_actor WHERE actor>=?", [FIRST]);
        Ok(())
    });
}

/// Whether the selected hero is one of the heroes.
pub fn hero(store: &Store) -> bool {
    store.choices().is_none_or(|choices| choices.faction != VILLAINS)
}

/// Who is an enemy depends on whose side the hero is on.
pub fn friendly(person: &Person, hero: bool) -> bool {
    let enemies = [if hero { VILLAINS } else { HEROES }, EVERYBODY];
    !person.side.is_some_and(|side| enemies.contains(&side)) && !person.fighter
}

pub fn side(script: &mut Script, store: &Store) {
    let hero = hero(store);
    for person in &mut script.people {
        person.friendly = friendly(person, hero);
    }
}

pub fn look_due(seen: &mut Seen) -> bool {
    let now = clock::now();
    let due = now >= seen.city.look;
    if due {
        seen.city.look = now + LOOK_EVERY;
    }
    due
}

/// Somebody to be rescued is not dead without health, only down, and can be used from then on.
pub fn stays(script: &Script, store: &Store, seen: &mut Seen, person: &Person, raw: &mut Vec<Vec<u8>>, frame: i64) -> bool {
    let Some(hold) = script.holds.iter().find(|hold| hold.key == person.key).filter(|hold| !hold.down.is_empty()) else { return false };
    let now = clock::now();
    match seen.city.down.get(&person.ordinal) {
        None => {
            seen.city.down.insert(person.ordinal, now);
            let player = avatar::key(&store.character(2));
            raw.extend(hold.down.iter().map(|command| holds::fill(command, person.key, player, frame, 0)));
            true
        }
        Some(since) => now - since <= LEFT_LYING,
    }
}

pub fn fell(key: u64, frame: i64) -> Vec<Vec<u8>> {
    // It lies there.
    let mut lying = vec![2, 7];
    lying.signed(frame as i32).raw(&[10, 1]);
    FALLEN.iter().map(|&(part, data)| (part, data.to_vec())).chain([(37, lying)]).map(|(part, data)| entity::change(&Change { key, part, data })).collect()
}

/// Doors, signs, passers-by: those that came near appear, those left far behind go.
pub fn things(things: &[Thing], seen: &mut Seen, player: [f64; 3], frame: i64) -> Vec<Vec<u8>> {
    let shown = &mut seen.city.things;
    let gone: Vec<u64> = shown.iter().filter(|thing| flat(thing.1, player) > THINGS + THINGS_STAY).map(|thing| thing.0).collect();
    shown.retain(|thing| !gone.contains(&thing.0));
    let known: HashSet<u64> = shown.iter().map(|thing| thing.0).collect();
    let new: Vec<&Thing> = things.iter().filter(|thing| !known.contains(&thing.0) && flat(thing.1, player) < THINGS).collect();
    shown.extend(new.iter().map(|thing| (thing.0, thing.1)));
    let mut out = Vec::new();
    if !gone.is_empty() {
        out.push(entity::frame(&gone.iter().map(|&key| entity::gone(key, frame)).collect::<Vec<_>>()));
    }
    out.extend(new.chunks(PER_FRAME).map(|some| crate::interest::frame(&some.iter().flat_map(|thing| thing.2.iter().copied()).collect::<Vec<u8>>())));
    out
}

/// Whoever comes back is new: full health, on its feet.
fn forget(seen: &mut Seen, ordinal: i64) {
    seen.health_sent.remove(&ordinal);
    seen.city.down.remove(&ordinal);
    seen.spots.remove(&ordinal);
    seen.hit.remove(&ordinal);
    seen.flung.remove(&ordinal);
    seen.moving.remove(&ordinal);
}

/// Who comes, who goes, which squads are back.
pub fn near(script: &Script, store: &Store, seen: &mut Seen, player: [f64; 3], frame: i64) -> Vec<Vec<u8>> {
    let (now, slot, rows) = (clock::now(), store.slot(), script.rows(store));
    // `gone` leave the player file, `away` leave the screen.
    let (mut gone, mut away) = (Vec::new(), Vec::new());
    for row in &rows {
        let Some(person) = script.person(row.ordinal) else { continue };
        if row.state == DEAD && person.prop && now >= row.died {
            script.set(store, row.ordinal, row.at, REMOVED, row.died);
            away.push(person);
        } else if row.state == ALIVE && flat(row.at, player) > HIDE {
            gone.push(row.ordinal);
            away.push(person);
        }
    }
    let out: Vec<Vec<u8>> = away.iter().filter(|person| seen.sent.contains(&person.ordinal)).map(|person| entity::gone(person.key, frame)).collect();
    for person in &away {
        seen.sent.remove(&person.ordinal);
        forget(seen, person.ordinal);
    }
    let removed: HashSet<u64> = rows.iter().filter(|row| row.state == REMOVED).filter_map(|row| script.person(row.ordinal)).map(|person| person.squad).collect();
    for squad in removed {
        // A squad comes back together, when the last of it has been gone long enough.
        let members: Vec<_> = script.people.iter().filter(|person| person.squad == squad).filter_map(|person| Some((person, rows.iter().find(|row| row.ordinal == person.ordinal)?))).collect();
        if members.iter().all(|(person, row)| row.state == REMOVED && now - row.died >= person.returns) {
            for (person, _) in members {
                gone.push(person.ordinal);
                seen.sent.remove(&person.ordinal);
                forget(seen, person.ordinal);
            }
        }
    }
    let here: HashSet<i64> = rows.iter().map(|row| row.ordinal).filter(|ordinal| !gone.contains(ordinal)).collect();
    let new: Vec<&Person> = script.people.iter().filter(|person| !here.contains(&person.ordinal) && (person.spawn[0] - player[0]).abs() < SHOW && flat(person.spawn, player) < SHOW).collect();
    if !gone.is_empty() || !new.is_empty() {
        let _ = store.all(|| {
            for ordinal in &gone {
                store.run("DELETE FROM city_npc WHERE slot=? AND npc=?", params![slot, ordinal]);
            }
            for ordinal in &gone {
                store.run("DELETE FROM tutorial_actor WHERE slot=? AND actor=?", params![slot, ordinal]);
            }
            for person in &new {
                let [x, y, z] = person.spawn;
                store.run("INSERT INTO city_npc(slot,npc,x,y,z,state) VALUES (?,?,?,?,?,?)", params![slot, person.ordinal, x, y, z, ALIVE]);
            }
            Ok(())
        });
    }
    if out.is_empty() { Vec::new() } else { vec![entity::frame(&out)] }
}
