//! An instance: a map with a story that a hero enters alone, like Gorilla Grodd's Lab. Its list in the world folder
//! (`instance-MAP.json`, named in `zones.json`) has what the ship's has, and also who fought the recorded player,
//! where the friends walked, when each step begins and where the way out is.
use crate::bake::Bake;
use crate::hints::Hints;
use crate::lists;
use crate::quest::{Message, Timeline};
use crate::script::{File, Script, Step};
use serde_json::{json, Map, Value};

/// The setting in `zones.json` that names an instance's list.
pub const SETTING: &str = "DCUO_INSTANCE_SCRIPT";
/// Metres around the place a step names, where the list gives none.
const RADIUS: f64 = 6.0;
/// A step that shuts a door behind the hero begins only where the recorded player stood, past the door. With the
/// usual radius the door of Grodd's console room shut in front of the hero.
const CLOSING_RADIUS: f64 = 2.0;

/// The instance's story. `standing`: the numbers of everything the recorded map itself holds.
pub fn script(bake: &Bake, name: &str, standing: &[u64]) -> Result<Script, String> {
    let file: Map<String, Value> = lists::read(&bake.world, name)?;
    if let Some(missing) = ["map", "prefix", "npc_base", "prop_base"].iter().find(|field| !file.contains_key(**field)) {
        return Err(format!("{name} has no {missing}."));
    }
    let file: File = serde_json::from_value(Value::Object(file)).map_err(|why| format!("{name}: {why}"))?;
    // The prefix names the instance's tables in the player file, and "ship" is taken.
    let prefix = file.prefix.clone().unwrap_or_default();
    let word = !prefix.is_empty() && prefix.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !prefix.starts_with(|c: char| c.is_ascii_digit());
    if !word || prefix == "ship" {
        return Err(format!("{name}: {prefix:?} can't be the prefix of an instance."));
    }
    let mut steps = Vec::new();
    for step in &file.steps {
        steps.push(Message::from_bytes(&lists::hex(name, &step.objective)?).ok_or_else(|| format!("{name}: the objective of a step can't be read."))?);
    }
    let mut script = Script::new(name, file, standing, Timeline::new(steps))?;
    let first = script.file.first_person();
    let records: Vec<_> = script.file.records().map(|(record, _)| (record.hostile, record.path.clone())).collect();
    for person in script.people.iter_mut().filter(|person| !person.prop) {
        let Some((hostile, path)) = usize::try_from(person.ordinal - first).ok().and_then(|at| records.get(at)) else {
            continue;
        };
        // What the recording saw of this one counts first: it fought, or it never did.
        if let Some(hostile) = hostile {
            person.friendly = !hostile;
        }
        if !path.is_empty() && person.friendly {
            person.path.clone_from(path);
        } else if !script.file.hostile_health.is_empty() {
            // Older lists only say which kinds fought, by how much health a kind has.
            person.friendly = !script.file.hostile_health.contains(&person.maximum);
        }
    }
    Ok(script)
}

fn closes_door(name: &str, step: &Step) -> Result<bool, String> {
    for door in &step.doors {
        if lists::hex(name, &door.wire)?.get(9) == Some(&0) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// When a step begins: what the list says for it, or reaching where the recorded player stood.
fn rule(script: &Script, index: usize, step: &Step) -> Result<Value, String> {
    let name = &script.name;
    let given = script.file.trigger_overrides.get(&index.to_string()).and_then(Value::as_object).filter(|rule| !rule.is_empty());
    let mut rule = given.or(step.trigger.as_ref().filter(|rule| !rule.is_empty())).cloned().unwrap_or_else(|| Map::from_iter([("kind".to_string(), json!("position"))]));
    if rule.get("kind").and_then(Value::as_str) == Some("position") && given.is_none() && closes_door(name, step)? {
        let radius = rule.get("radius").map_or(Some(RADIUS), Value::as_f64).ok_or_else(|| format!("{name}: a step's radius is no number."))?;
        rule.insert("radius".to_string(), json!(radius.min(CLOSING_RADIUS)));
    }
    let place = |field: &str| rule.get(field).filter(|at| !at.is_null()).map(|at| lists::place_in(name, at).map(lists::place)).transpose();
    let radius = rule.get("radius").map(|radius| radius.as_f64().map(lists::exact).ok_or_else(|| format!("{name}: a step's radius is no number."))).transpose()?;
    Ok(json!({"kind": rule.get("kind"), "at": place("at")?, "radius": radius, "group": rule.get("group"), "centre": place("centre")?, "health": rule.get("health").cloned().unwrap_or_else(|| json!([]))}))
}

/// What the game server does for the instance step by step, and at its end.
pub fn story(bake: &Bake, script: &Script, hints: &Hints) -> Result<Value, String> {
    let name = &script.name;
    let mut rows = script.steps(hints)?;
    for (index, (row, step)) in rows.iter_mut().zip(&script.file.steps).enumerate() {
        row.insert("xp".to_string(), json!(step.xp.unwrap_or(0.0) as i64));
        row.insert("player".to_string(), json!(step.player.map(lists::place)));
        row.insert("rule".to_string(), rule(script, index, step)?);
    }
    // What finishing the mission that plays here pays.
    let rewards: Value = lists::read(&bake.world, "mission-rewards.json")?;
    let mission = rewards["missions"].as_array().and_then(|missions| missions.iter().find(|mission| mission["instance"].as_str() == script.file.map.as_deref()));
    let pays = mission.map_or(json!(0), |mission| mission["xp_completion"]["value"].clone());
    let exit = match &script.file.exit {
        Some(exit) => {
            let radius = exit.get("radius").map_or(Some(RADIUS), Value::as_f64).ok_or_else(|| format!("{name}: the exit's radius is no number."))?;
            json!({"to": exit.get("to"), "at": lists::place(lists::place_in(name, exit.get("at").unwrap_or(&Value::Null))?), "radius": lists::exact(radius)})
        }
        None => Value::Null,
    };
    Ok(json!({"steps": rows, "completion_xp": pays, "exit": exit}))
}
