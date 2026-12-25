//! Holding the use button at somebody or something: `holds.json` in the world folder says for each recorded one
//! where it stood and what happened around it, moment by moment. Here each is given to whoever stands there on our
//! copy of the map.
use crate::bake::Bake;
use crate::lists;
use serde_json::{json, Map, Value};
use server::world_dist::dist;

pub type Row = Map<String, Value>;
/// Metres within which somebody of ours is the one the recording held the button at.
const SAME_PLACE: f64 = 1.0;
const FILE: &str = "holds.json";

/// The holds recorded on one map.
pub fn rows(bake: &Bake, map: &[u8]) -> Result<Vec<Row>, String> {
    let all: Vec<Row> = lists::read(&bake.world, FILE)?;
    let here = lists::text(map);
    Ok(all.into_iter().filter(|row| row.get("map").and_then(Value::as_str) == Some(&here)).collect())
}

/// Sets a hold for a number. A later one for the same number replaces the earlier.
pub fn set(table: &mut Vec<(u64, Row)>, key: u64, row: Row) {
    match table.iter_mut().find(|known| known.0 == key) {
        Some(known) => known.1 = row,
        None => table.push((key, row)),
    }
}

/// The holds of a map by who or what is used. In our copy of an instance everything has a new number, so a hold
/// belongs to whoever of `people` (number, where it stands) is nearest to where the recorded one stood. What stands
/// on the map as it was recorded kept its number, and is found by that.
pub fn placed(bake: &Bake, map: &[u8], people: &[(u64, [f64; 3])]) -> Result<Vec<(u64, Row)>, String> {
    let mut table = Vec::new();
    for mut row in rows(bake, map)? {
        let at = lists::place_in(FILE, row.get("at").unwrap_or(&Value::Null))?;
        let near = people.iter().filter(|person| dist(person.1, at) < SAME_PLACE).min_by(|a, b| dist(a.1, at).total_cmp(&dist(b.1, at)));
        let key = match near {
            Some(person) => person.0,
            None => row.get("key").and_then(Value::as_u64).ok_or_else(|| format!("{FILE}: nobody stands where a hold on {} was recorded, and it names no key.", lists::text(map)))?,
        };
        row.insert("key".to_string(), json!(near.map(|person| person.0)));
        set(&mut table, key, row);
    }
    Ok(table)
}

/// Whether a list says "yes" by naming something.
fn named(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(yes)) => *yes,
        Some(Value::Number(number)) => number.as_f64() != Some(0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(list)) => !list.is_empty(),
        Some(Value::Object(fields)) => !fields.is_empty(),
    }
}

/// What the area's server needs of each hold: where, how long the ring takes to fill, whether it is a person (who
/// turns to the hero afterwards), and what is shown when.
pub fn held(table: &[(u64, Row)]) -> Result<Vec<Value>, String> {
    let missing = |what: &str| format!("{FILE}: a hold has no {what}.");
    let mut out = Vec::new();
    for (key, row) in table {
        let mut moments = Vec::new();
        for moment in row.get("zone").and_then(Value::as_array).ok_or_else(|| missing("zone"))? {
            let at = moment.get("at").and_then(Value::as_f64).ok_or_else(|| missing("time in its zone"))?;
            moments.push(json!({"at": lists::exact(at), "commands": moment.get("commands").ok_or_else(|| missing("commands in its zone"))?}));
        }
        out.push(json!({
            "key": key, "at": lists::place(lists::place_in(FILE, row.get("at").unwrap_or(&Value::Null))?), "ticks": row.get("ticks").ok_or_else(|| missing("ticks"))?,
            "who": named(row.get("who")), "down": row.get("down").cloned().unwrap_or_else(|| json!([])), "zone": moments,
        }));
    }
    Ok(out)
}
