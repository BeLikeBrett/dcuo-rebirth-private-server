//! What each area's own server needs, one area after the other: `area-PORT.bin.gz` is what a game gets when it
//! connects (the clock and everything that stands there), `area-PORT.json.gz` is who lives there and what they do.
//! The second file is also read by the game server: the story of the map (`story`), who stands where (`who`) and
//! the city's holds (`held`).
use crate::bake::Bake;
use crate::city::{self, City};
use crate::content::{Content, Facts};
use crate::hints::Hints;
use crate::holds;
use crate::instance;
use crate::lists;
use crate::script::{self, Scripted};
use crate::ship;
use crate::zones::{self, Served};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// The half of a number that is the person's or thing's own. Above it is the copy of the map and what a script
/// adds, and ours differ there from the recorded ones.
const OWN_NUMBER: u64 = 0x0fff_ffff;

/// Who and what stands on a map as it was recorded, by its own number: its kind and its place.
fn who(content: &Content, recording: &str) -> Result<Vec<Value>, String> {
    let mut out: Vec<(u64, Value, Value)> = Vec::new();
    for body in &content.bodies {
        let facts = Facts::read(body).ok_or_else(|| format!("{recording}: somebody on the map can't be read."))?;
        let Some(at) = facts.at.filter(|_| !facts.is_player) else {
            continue;
        };
        let (key, kind, at) = (facts.key & OWN_NUMBER, json!(facts.kind.filter(|&kind| kind != 0)), lists::place(at.map(f64::from)));
        match out.iter_mut().find(|known| known.0 == key) {
            Some(known) => (known.1, known.2) = (kind, at),
            None => out.push((key, kind, at)),
        }
    }
    Ok(out.into_iter().map(|(key, kind, at)| json!([key, kind, at])).collect())
}

fn area(bake: &Bake, entry: &Served, hints: &Hints) -> Result<(), String> {
    let mut content = Content::read(&bake.connection(&entry.capture, &entry.peer)?, &entry.capture)?;
    let standing: Vec<u64> = content.bodies.iter().map(|body| body.key).collect();
    let mut out = Map::new();
    out.insert("map".to_string(), json!(entry.map));
    out.insert("kind".to_string(), json!("plain"));
    out.insert("who".to_string(), json!(who(&content, &entry.capture)?));
    let instance = entry.env.get(instance::SETTING).and_then(Value::as_str).filter(|name| !name.is_empty());
    if entry.port == zones::FIRST_PORT {
        let script = ship::script(bake, &standing)?;
        let written = Scripted {
            prefix: &script.prefix, aggro: script::AGGRO, uneven: false, lies: script::LIES, people: &script.people, props: script.props(), recorded: &script.recorded,
            changes: &script.changes, objects: &[], holds: holds::held(&holds::placed(bake, zones::TUTORIAL, &script.standing())?)?,
        };
        out.insert("kind".to_string(), json!("ship"));
        out.insert("script".to_string(), written.json());
        out.insert("debris".to_string(), json!(ship::debris(&content.bodies)?));
        out.insert("companions".to_string(), json!(ship::companions(&content.bodies)));
        out.insert("standing".to_string(), json!(ship::standing(&content.bodies)));
        out.insert("story".to_string(), json!({"steps": script.steps(hints)?}));
    } else if let Some(name) = instance {
        let script = instance::script(bake, name, &standing)?;
        let map = lists::bytes(script.file.map.as_deref().unwrap_or_default());
        let written = Scripted {
            prefix: &script.prefix, aggro: script::AGGRO, uneven: false, lies: script::LIES, people: &script.people, props: script.props(), recorded: &script.recorded,
            changes: &script.changes, objects: &script.objects, holds: holds::held(&holds::placed(bake, &map, &script.standing())?)?,
        };
        // The script's own people take the place of the recorded ones, who would stand beside them.
        content.bodies.retain(|body| !script.recorded.contains_key(&(body.key as u32)));
        out.insert("kind".to_string(), json!("instance"));
        out.insert("script".to_string(), written.json());
        out.insert("story".to_string(), instance::story(bake, &script, hints)?);
    } else if entry.map.as_bytes() == city::MAP {
        let city = City::read(bake, &content, &entry.capture)?;
        let written = Scripted {
            prefix: city::PREFIX, aggro: city::AGGRO, uneven: true, lies: city::LIES, people: &city.people, props: Vec::new(), recorded: &BTreeMap::new(), changes: &[], objects: &[],
            holds: holds::held(&city.held)?,
        };
        // In the city only what is near a hero is there at a time, so nothing with a place is in the first answer.
        content.bodies.retain(|body| !city.taken.contains(&body.key) && !city.things.iter().any(|thing| thing.0 == body.key));
        out.insert("kind".to_string(), json!("city"));
        out.insert("script".to_string(), written.json());
        out.insert("things".to_string(), city.things.iter().map(|(key, at, command)| json!([key, lists::place(*at), lists::hexed(command)])).collect());
        // The game server's half of the holds: the whole lines of holds.json.
        out.insert("held".to_string(), city.held.iter().map(|(_, row)| Value::Object(row.clone())).collect());
        out.insert("who".to_string(), json!([]));
    }
    bake.write(&format!("area-{}.bin.gz", entry.port), &content.opening())?;
    bake.write(&format!("area-{}.json.gz", entry.port), Value::Object(out).to_string().as_bytes())
}

pub fn areas(bake: &Bake) -> Result<(), String> {
    let hints = Hints::read(bake)?;
    zones::served(bake)?.iter().try_for_each(|entry| area(bake, entry, &hints))
}
