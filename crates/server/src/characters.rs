//! The heroes as the launcher shows them, and what it can do with them while nobody is playing.
use crate::clock;
use crate::journal::{Journal, Scenes, DONE};
use crate::numbers;
use crate::scene;
use crate::store::{no, Maybe, Store, FIRST_NUMBER};
use rusqlite::types::Value;
use serde::Deserialize;
use serde_json::{json, Value as Json};
use std::collections::HashMap;
use std::rc::Rc;

const SHIP: &str = "PLAYROOMS/MPYR0334/MPYR0334";
/// Lines of a running fight, with their own numbers.
const LOG: [&str; 2] = ["combat_event", "tutorial_cast"];
/// What starting over leaves alone.
const KEPT: [&str; 3] = ["character", "choices", "selected"];
/// Heroes as they were before the dev menu changed them.
const BEFORE: &str = "dev_before";

/// The places with a name: (short name, title, map, where to stand and which way to look; None: the map's own start).
pub type Place = (&'static str, &'static str, &'static str, Option<([f64; 3], [f64; 3])>);
pub const PLACES: [Place; 4] = [
    ("ship", "Brainiac's ship", SHIP, None),
    ("safehouse", "Little Bohemia police station", "PLAYROOMS/MPYR0107/MPYR0107", Some(([114.16, 1.0, 3.15], [-1.0, 0.0, 0.0]))),
    ("lab", "Gorilla Grodd's Lab", "PLAYROOMS/MPYR0208/MPYR0208", Some(([349.64, -76.96, 19.66], [-0.86, -0.51, 0.0]))),
    ("metropolis", "Metropolis", "METROPOLIS/MMET101/MMET101", Some(([-1816.74, 455.28, 0.05], [1.0, 0.05, 0.0]))),
];

#[derive(Deserialize)]
struct Roster {
    /// The names of abilities, by number.
    names: HashMap<String, String>,
    /// How many steps the ship's story has.
    ship_steps: usize,
}

world! {
    static ROSTER: Roster = "baked/roster.json";
}

/// The list asks about stories, it doesn't play them.
struct Nowhere;
impl Scenes for Nowhere {
    fn finished(&self, _map: &str) -> Option<bool> {
        None
    }
    fn reset(&self, _map: &str) {}
}

fn before(store: &Store) {
    store.tables(&[(BEFORE, "(slot INTEGER PRIMARY KEY, saved REAL NOT NULL, rows TEXT NOT NULL)")]);
}

/// Whether the dev menu changed this hero, and it hasn't been put back since.
pub fn is_testing(store: &Store, slot: i64) -> bool {
    before(store);
    store.one::<(i64,)>(&format!("SELECT 1 FROM {BEFORE} WHERE slot=?"), [slot]).is_some()
}

/// What the launcher shows.
pub fn describe(store: &Rc<Store>) -> Json {
    let mut book = Journal::new(store.clone(), Box::new(Nowhere));
    let (last, mut out) = (store.selected(), Vec::new());
    let has_ship = store.one::<(i64,)>("SELECT 1 FROM sqlite_master WHERE type='table' AND name='ship_step'", ()).is_some();
    for (slot, record) in store.characters() {
        // The store answers for the selected hero, so each one is selected for a moment.
        if store.select(slot).is_err() {
            continue;
        }
        let text = |at: usize| record.labels.get(at).map(|label| String::from_utf8_lossy(&label.text).into_owned()).unwrap_or_default();
        let here = store.location().map_or(SHIP.to_owned(), |location| location.map.iter().map(|&byte| byte as char).collect());
        let (level, xp, begins) = (record.level.0, store.rewards().xp, numbers::threshold(record.level.0));
        let (mut mission, mut step) = (String::new(), String::new());
        if here == SHIP {
            let at = if has_ship { scene::current_step(store, "ship") } else { store.stage().min(3) };
            (mission, step) = ("The Awakening".into(), format!("Step {} of {}", at + 1, ROSTER.ship_steps));
        } else if store.one::<(i64,)>("SELECT 1 FROM mission WHERE slot=?", [slot]).is_some() {
            book.open(&here);
            if let (Some(now), Some(kind)) = (book.current(), book.kinds.get(&book.followed)) {
                (mission, step) = (kind.row.title.clone(), now.name.clone());
            }
        }
        let mut finished: Vec<String> = Vec::new();
        for (id,) in store.rows::<(u32,)>("SELECT mission FROM mission WHERE slot=? AND state=? ORDER BY rowid", (slot, DONE)) {
            if let Some(kind) = book.kinds.get(&id).filter(|kind| !finished.contains(&kind.row.title)) {
                finished.push(kind.row.title.clone());
            }
        }
        let abilities: Vec<&String> = store.rows::<(u32,)>("SELECT ability FROM tray WHERE slot=? ORDER BY position", [slot]).iter().filter_map(|row| ROSTER.names.get(&row.0.to_string())).collect();
        out.push(json!({
            "slot": slot, "name": String::from_utf8_lossy(&record.name), "level": level, "team": text(0), "power": text(1), "weapon": text(2), "movement": text(3), "mentor": text(4),
            "place": PLACES.iter().find(|place| place.2 == here).map_or("Somewhere else", |place| place.1),
            "health": store.vitals().maximum, "power_pool": store.power().maximum, "cash": book.cash(), "mission": mission, "step": step, "last": Some(slot) == last,
            "testing": is_testing(store, slot),
            // How far the hero is into this level: [xp so far, xp the level takes].
            "xp": if level < numbers::MAX_LEVEL { [(xp - begins).max(0), numbers::threshold(level + 1) - begins] } else { [1, 1] },
            "skill_points": store.skill_points().1, "abilities": abilities, "finished": finished,
        }));
    }
    if let Some(last) = last {
        let _ = store.select(last);
    }
    Json::Array(out)
}

/// Keeps the hero as it is now, once: only the first change of the dev menu calls it real.
pub fn remember(store: &Store, slot: i64) {
    if is_testing(store, slot) {
        return;
    }
    let mut rows = serde_json::Map::new();
    for table in store.slot_tables().into_iter().filter(|table| !LOG.contains(&table.as_str()) && table != "selected" && table != BEFORE) {
        let found: Vec<Json> = store.whole(&table, slot).into_iter().map(|row| row.into_iter().map(|value| match value {
            Value::Null => Json::Null,
            Value::Integer(number) => json!(number),
            Value::Real(number) => json!(number),
            Value::Text(text) => json!(text),
            Value::Blob(bytes) => json!({"hex": bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>()}),
        }).collect()).collect();
        rows.insert(table.clone(), json!([store.columns(&table), found]));
    }
    store.run(&format!("INSERT INTO {BEFORE} VALUES (?,?,?)"), (slot, clock::now(), Json::Object(rows).to_string()));
}

/// Level, place, missions, abilities and money as they were before the dev menu was used.
pub fn back_to_normal(store: &Store, slot: i64) -> Maybe<()> {
    before(store);
    let Some((kept,)) = store.one::<(String,)>(&format!("SELECT rows FROM {BEFORE} WHERE slot=?"), [slot]) else { return no("the dev menu has not changed this character") };
    let Ok(tables) = serde_json::from_str::<serde_json::Map<String, Json>>(&kept) else { return no("what was kept of this character can't be read") };
    store.all(|| {
        store.forget(slot, &[LOG[0], LOG[1], "selected"]);
        for (table, content) in &tables {
            let Ok((names, rows)) = serde_json::from_value::<(Vec<String>, Vec<Vec<Json>>)>(content.clone()) else { continue };
            // A newer server may have changed the table.
            let now = store.columns(table);
            let kept: Vec<usize> = (0..names.len()).filter(|&at| now.contains(&names[at])).collect();
            let columns: Vec<&str> = kept.iter().map(|&at| names[at].as_str()).collect();
            for row in rows.iter().filter(|_| !kept.is_empty()) {
                store.put_whole(table, &columns, kept.iter().map(|&at| match row.get(at) {
                    Some(Json::Number(number)) => number.as_i64().map_or(Value::Real(number.as_f64().unwrap_or(0.)), Value::Integer),
                    Some(Json::String(text)) => Value::Text(text.clone()),
                    Some(Json::Object(blob)) => Value::Blob(crate::data::hex(blob.get("hex").and_then(Json::as_str).unwrap_or(""))),
                    _ => Value::Null,
                }).collect());
            }
        }
        Ok(())
    })
}

/// Level 1 on Brainiac's ship again. Name, looks and powers stay.
pub fn start_over(store: &Store, slot: i64) -> Maybe<()> {
    let Some(mut record) = store.record(slot) else { return no("there is no such character") };
    record.level.0 = 1;
    store.all(|| {
        store.forget(slot, &KEPT);
        store.put_record(slot, &record);
        store.fill_pools(slot, 1);
        store.run("INSERT OR REPLACE INTO start VALUES (?,1)", [slot]);
        Ok(())
    })
}

/// The same hero again, with everything it has done: to try something and still have the old one.
pub fn copy(store: &Store, slot: i64) -> Maybe<i64> {
    let Some(mut record) = store.record(slot) else { return no("there is no such character") };
    let everyone = store.characters();
    let new = everyone.iter().map(|hero| hero.0).max().unwrap_or(0) + 1;
    let taken: Vec<Vec<u8>> = everyone.iter().map(|hero| hero.1.name.to_ascii_lowercase()).collect();
    let short = record.name[..record.name.len().min(20)].trim_ascii_end().to_vec();
    let names = ["II", "III", "IV", "V", "VI", "VII", "IX", "X"].map(|number| [&short[..], b" ", number.as_bytes()].concat());
    let Some(name) = names.into_iter().find(|name| !taken.contains(&name.to_ascii_lowercase())) else { return no("that character has enough copies") };
    store.all(|| {
        for table in store.slot_tables().into_iter().filter(|table| !LOG.contains(&table.as_str()) && !["character", "selected", BEFORE].contains(&table.as_str())) {
            let both: String = store.columns(&table).iter().filter(|column| *column != "slot").map(|column| format!(",\"{column}\"")).collect();
            store.run(&format!("INSERT INTO \"{table}\" (slot{both}) SELECT ?{both} FROM \"{table}\" WHERE slot=? ORDER BY rowid"), [new, slot]);
        }
        (record.name, record.number) = (name, FIRST_NUMBER + new as u32 - 1);
        store.put_record(new, &record);
        Ok(new)
    })
}
