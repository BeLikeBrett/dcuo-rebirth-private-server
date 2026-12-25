//! The check of the fighting rules against the Python server they came from. `tools/lockstep/combat_check.py` plays
//! fights into the Python rules and writes down every step and what the player file looked like after it; this plays
//! the same steps into `Combat` and must arrive at the same player file after every one.
#![cfg(test)]
use crate::combat::Combat;
use crate::conn::Conn;
use crate::scene::Actor;
use crate::store::Store;
use crate::world_script::Person;
use crate::{clock, data, entity_hurt, game};
use rusqlite::types::{Value, ValueRef};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

type Tables = BTreeMap<String, Vec<String>>;

#[derive(Deserialize)]
struct Step {
    /// Where the dice start.
    n: u64,
    /// The clock, in thousandths of a second.
    ms: u64,
    #[serde(rename = "do")]
    what: String,
    #[serde(default)]
    conn: u32,
    #[serde(default)]
    request: String,
    #[serde(default)]
    sql: String,
    #[serde(default)]
    with: Vec<serde_json::Value>,
    /// Which of the actors hits the hero, and for how much.
    #[serde(default)]
    actor: usize,
    #[serde(default)]
    amount: i64,
    /// Nothing: not the power's. A list: what was sent. "error": Python gave up, and only the player file counts.
    answer: serde_json::Value,
    /// The tables that are different after this step.
    tables: Tables,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    db: String,
    maps: Vec<String>,
    xp: i64,
    /// (number in the player file, number in the world, place, full health)
    actors: Vec<(i64, u64, [f64; 3], i64)>,
    steps: Vec<Step>,
}

/// Every table that has rows, each row as text: i integer, f the bits of a float, s text, x bytes, n nothing.
fn tables(store: &Store) -> Tables {
    let mut out = Tables::new();
    for (name,) in store.rows::<(String,)>("SELECT name FROM sqlite_master WHERE type='table'", ()) {
        let mut statement = store.db.prepare_cached(&format!("SELECT * FROM \"{name}\"")).expect("a table");
        let columns = statement.column_count();
        let mut found = statement.query(()).expect("rows");
        let mut rows = Vec::new();
        while let Some(row) = found.next().expect("a row") {
            let cells: Vec<String> = (0..columns)
                .map(|column| match row.get_ref(column).expect("a cell") {
                    ValueRef::Null => "n".into(),
                    ValueRef::Integer(value) => format!("i{value}"),
                    ValueRef::Real(value) => format!("f{:016x}", value.to_bits()),
                    ValueRef::Text(text) => format!("s{}", String::from_utf8_lossy(text)),
                    ValueRef::Blob(bytes) => format!("x{}", bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>()),
                })
                .collect();
            rows.push(cells.join("|"));
        }
        rows.sort();
        if !rows.is_empty() {
            out.insert(name, rows);
        }
    }
    out
}

/// A row for people: floats as numbers, long bytes cut.
fn readable(row: &str) -> String {
    let cell = |cell: &str| match (cell.strip_prefix('f').filter(|bits| bits.len() == 16).and_then(|bits| u64::from_str_radix(bits, 16).ok()), cell.len() > 40) {
        (Some(bits), _) => format!("{}", f64::from_bits(bits)),
        (None, true) => format!("{}...", &cell[..40]),
        (None, false) => cell.to_string(),
    };
    row.split('|').map(cell).collect::<Vec<_>>().join(" | ")
}

fn difference(expected: &Tables, got: &Tables) -> String {
    let mut out = String::new();
    let none = Vec::new();
    for name in expected.keys().chain(got.keys().filter(|name| !expected.contains_key(*name))) {
        let (python, rust) = (expected.get(name).unwrap_or(&none), got.get(name).unwrap_or(&none));
        if python == rust {
            continue;
        }
        out += &format!("\n      {name}:");
        for row in python.iter().filter(|row| !rust.contains(row)).take(4) {
            out += &format!("\n        Python  {}", readable(row));
        }
        for row in rust.iter().filter(|row| !python.contains(row)).take(4) {
            out += &format!("\n        Rust    {}", readable(row));
        }
    }
    out
}

fn bound(value: &serde_json::Value) -> Value {
    match value {
        serde_json::Value::Number(number) => number.as_i64().map_or_else(|| Value::Real(number.as_f64().unwrap_or(0.)), Value::Integer),
        serde_json::Value::String(text) => Value::Text(text.clone()),
        other => Value::Blob(data::hex(other["x"].as_str().unwrap_or(""))),
    }
}

/// The actors as the area's server knows people. Its rules for a hero that is hit only ask who hit and what health it has,
/// so the rest of each is somebody's from the first area.
fn people(actors: &[Actor]) -> Vec<Person> {
    let somebody = data::json::<serde_json::Value>("baked/area-20900.json.gz")["script"]["people"][0].clone();
    let person = |actor: &Actor| {
        let mut person = somebody.clone();
        (person["ordinal"], person["max"]) = (actor.ordinal.into(), actor.maximum.into());
        serde_json::from_value(person).expect("a person of the first area")
    };
    actors.iter().map(person).collect()
}

/// The number of steps that were the same, or where it went wrong.
fn play(folder: &Path, case: &Case) -> Result<usize, String> {
    // Its copy of the player file is written many thousand times: in memory, so a busy disk does not slow the check.
    let path = std::env::temp_dir().join(format!("combat-check-{}-{}.sqlite3", std::process::id(), case.name));
    std::fs::copy(folder.join(&case.db), &path).map_err(|e| format!("{}: {e}", case.db))?;
    let result = replay(&path, case);
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{end}", path.display()));
    }
    result
}

fn replay(path: &Path, case: &Case) -> Result<usize, String> {
    let store = Rc::new(Store::open(path).map_err(|e| format!("{}: {e}", case.name))?);
    let mut combat = Combat::new(store.clone());
    (combat.maps, combat.xp) = (case.maps.iter().map(|map| map.clone().into_bytes()).collect(), case.xp);
    let actors: Vec<Actor> = case.actors.iter().map(|&(ordinal, key, position, maximum)| Actor { ordinal, maximum, position, key }).collect();
    let people = people(&actors);
    let mut conns: HashMap<u32, Conn> = HashMap::new();
    let mut expected = tables(&store);
    for (at, step) in case.steps.iter().enumerate() {
        let now = step.ms as f64 / 1000.;
        clock::fix(now, step.n);
        let conn = conns.entry(step.conn).or_insert_with(|| Conn::new(game::PORT, step.conn, now));
        let mut answer = None;
        match step.what.as_str() {
            "cast" => answer = Some(combat.activate(conn, &data::hex(&step.request), &actors)),
            "tick" => {
                combat.flush(conn, &actors);
                if store.location().is_some_and(|location| combat.maps.contains(&location.map)) {
                    combat.heals();
                    store.regenerate_health(now);
                    combat.ticks(&actors);
                }
                store.regenerate_power(now);
            }
            "hurt" => {
                // As the area's server does it when an enemy's hit lands.
                if let Some(enemy) = people.get(step.actor).filter(|_| store.vitals().current > 0) {
                    entity_hurt::receive(&store, step.amount, now);
                    entity_hurt::struck(&store, enemy, now);
                    entity_hurt::reflect(&store, enemy, now);
                }
            }
            _ => drop(store.db.execute(&step.sql, rusqlite::params_from_iter(step.with.iter().map(bound))).map_err(|e| format!("{}: {e}", step.sql))?),
        }
        let said = |what: &str| format!("    {} step {} ({} {}{}{}): {what}", case.name, at + 1, step.what, step.request, step.sql, if step.amount != 0 { step.amount.to_string() } else { String::new() });
        if let (Some(answer), false) = (answer, step.answer.is_string()) {
            let python = step.answer.as_array().map(|messages| messages.iter().map(|message| data::hex(message.as_str().unwrap_or(""))).collect::<Vec<_>>());
            if answer != python {
                return Err(said(&format!("Python answered {python:?}, Rust {answer:?}")));
            }
        }
        for (name, rows) in &step.tables {
            if rows.is_empty() {
                expected.remove(name);
            } else {
                expected.insert(name.clone(), rows.clone());
            }
        }
        let got = tables(&store);
        if got != expected {
            return Err(said("the player files differ") + &difference(&expected, &got));
        }
    }
    Ok(case.steps.len())
}

#[test]
fn combat_check() {
    let Some(folder) = std::env::var_os("COMBAT_CHECK").map(PathBuf::from) else {
        println!("combat check: no cases given (tools/lockstep/combat_check.py makes them and runs this)");
        return;
    };
    let cases = std::fs::read_to_string(folder.join("cases.jsonl")).expect("cases.jsonl");
    let (mut fights, mut steps, mut wrong) = (0, 0, Vec::new());
    for line in cases.lines() {
        let case: Case = serde_json::from_str(line).expect("a case");
        fights += 1;
        match play(&folder, &case) {
            Ok(same) => steps += same,
            Err(why) => wrong.push(why),
        }
    }
    println!("combat check: {fights} fights, {} of them differ; {steps} steps the same in the others", wrong.len());
    for why in &wrong {
        println!("{why}");
    }
    assert!(wrong.is_empty(), "the fighting rules differ from the Python server's");
}
