//! The open city. It has no list of who lives there: everybody and everything is taken from the recorded map itself.
//! Who has health can be fought or broken and becomes one of the city's people; several sightings of the same squad
//! at one spot are one squad. The lists of the world folder say what a mission counts (`missions.json`), who fights
//! heroes although on their side (`city-fights.json`), how long a squad stays away (`city-people.json`) and what
//! holding the use button does (`holds.json`, one entry for a kind).
use crate::bake::Bake;
use crate::content::{Content, Facts, HEALTH, HEALTH_NOW};
use crate::holds::{self, Row};
use crate::lists;
use crate::script::{moves, Person, Townsman};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use server::city::{EVERYBODY, HEROES, VILLAINS};
use server::interest::Appear;
use server::part::Part;
use server::world_dist::dist;
use std::collections::{HashMap, HashSet};

pub const MAP: &[u8] = b"METROPOLIS/MMET101/MMET101";
/// The first part of the names of the city's tables in the player file.
pub const PREFIX: &str = "city";
/// Recordings: they turned on the hero from 3 to 24 m, half of them within 18.
pub const AGGRO: f64 = 18.0;
/// A body lies 5.0 s, 27 of 27 times.
pub const LIES: f64 = 5.0;
/// Seconds until a squad is back, if no recording says so.
const RETURN: f64 = 30.0;
/// The recording saw a squad several times, once for every return. Within these metres it is the same one.
const SAME_SPOT: f64 = 3.0;

#[derive(Deserialize)]
struct Task {
    /// What a hero does to what the task counts: "defeat", "use", "protect". None: nothing in the open city.
    how: Option<String>,
    /// The kind of person or thing.
    counts: Option<u32>,
}

#[derive(Deserialize)]
struct Mission {
    tasks: Vec<Task>,
}

#[derive(Deserialize)]
struct Missions {
    missions: Vec<Mission>,
}

#[derive(Deserialize)]
struct Kind {
    name: String,
}

#[derive(Deserialize)]
struct Return {
    seconds: f64,
    /// The names of those the squad is made of.
    squad: Vec<String>,
}

#[derive(Deserialize)]
struct People {
    kinds: HashMap<String, Kind>,
    returns: Vec<Return>,
}

#[derive(Deserialize)]
struct Maps {
    /// By map. Only the open city's entry has all of what `People` names.
    maps: HashMap<String, Value>,
}

pub struct City {
    pub people: Vec<Person>,
    /// Everybody with health, also the further sightings of a squad that are nobody of their own.
    pub taken: HashSet<u64>,
    /// What only stands there: its number, its place, its body as the game is told it.
    pub things: Vec<(u64, [f64; 3], Vec<u8>)>,
    pub held: Vec<(u64, Row)>,
}

/// As new, whatever had happened to it when the recording saw it.
fn healthy(body: &Appear, most: u64) -> Option<Vec<u8>> {
    let (mut body, most) = (body.clone(), most.to_be_bytes());
    for part in body.parts.iter_mut().filter(|part| part.0 == HEALTH) {
        let mut fields = Part::read(HEALTH, &part.1)?;
        fields.0.iter_mut().find(|field| field.0 == HEALTH_NOW)?.1 = &most;
        part.1 = fields.write();
    }
    let mut out = Vec::new();
    body.write(&mut out);
    Some(out)
}

impl City {
    /// `recording` is the file's name, for complaints.
    pub fn read(bake: &Bake, content: &Content, recording: &str) -> Result<Self, String> {
        let map = lists::text(MAP);
        let missions: Missions = lists::read(&bake.world, "missions.json")?;
        let fights: Map<String, Value> = lists::read(&bake.world, "city-fights.json")?;
        let mut maps: Maps = lists::read(&bake.world, "city-people.json")?;
        let lives = maps.maps.remove(&map).ok_or_else(|| format!("city-people.json has no {map}."))?;
        let lives: People = serde_json::from_value(lives).map_err(|why| format!("city-people.json, {map}: {why}"))?;
        // The kinds a mission counts, and whether a hero has to defeat them. A thing says its kind only this way.
        let mut counted: Vec<(u32, bool)> = Vec::new();
        for (how, kind) in missions.missions.iter().flat_map(|mission| &mission.tasks).filter_map(|task| Some((task.how.as_ref().filter(|how| !how.is_empty())?, task.counts.filter(|&kind| kind != 0)?))) {
            match counted.iter_mut().find(|known| known.0 == kind) {
                Some(known) => known.1 |= how == "defeat",
                None => counted.push((kind, how == "defeat")),
            }
        }
        let unreadable = || format!("{recording}: somebody in the city can't be read.");
        let (mut people, mut taken, mut things, mut spots) = (Vec::<Person>::new(), HashSet::new(), Vec::new(), HashMap::<u32, Vec<[f64; 3]>>::new());
        for body in &content.bodies {
            let facts = Facts::read(body).ok_or_else(unreadable)?;
            let at = facts.at.map(|at| at.map(f64::from));
            if let Some(at) = at {
                let mut command = Vec::new();
                body.write(&mut command);
                things.push((body.key, at, command));
            }
            let own = facts.kind.filter(|&kind| kind != 0);
            let kind = own.or_else(|| counted.iter().map(|known| known.0).find(|&kind| facts.is_kind(kind)));
            let (Some(kind), Some(at), Some(most), false) = (kind, at, facts.health.filter(|&most| most != 0), facts.is_player) else {
                continue;
            };
            taken.insert(body.key);
            let seen = spots.entry(kind).or_default();
            if seen.iter().any(|&spot| dist(at, spot) < SAME_SPOT) {
                continue;
            }
            seen.push(at);
            let fighter = fights.contains_key(&kind.to_string()) && facts.side == Some(HEROES);
            let town = Townsman {
                // Things come back one by one.
                kind, side: facts.side, squad: own.and(facts.squad).filter(|&squad| squad != 0).unwrap_or(body.key), returns: RETURN, fighter,
                target: counted.contains(&(kind, true)),
            };
            // Who is an enemy depends on whose side the hero is on, and the server decides it again for every hero.
            // Written down is how a hero of the heroes' side meets them.
            let friendly = !facts.side.is_some_and(|side| [VILLAINS, EVERYBODY].contains(&side)) && !fighter;
            let (boot, most) = (healthy(body, most).ok_or_else(unreadable)?, i64::try_from(most).map_err(|_| unreadable())?);
            people.push(Person { ordinal: server::city::FIRST + people.len() as i64, key: body.key, maximum: most, spawn: at, moves: moves(body), boot, step: -1, prop: own.is_none(), friendly, path: Vec::new(), town: Some(town) });
        }
        things.retain(|thing| !taken.contains(&thing.0));
        // A squad is back after the longest time a recording saw one with any of its kinds stay away.
        let name = |kind: u32| lives.kinds.get(&kind.to_string()).map(|kind| &kind.name);
        let mut squads: HashMap<u64, Vec<&String>> = HashMap::new();
        people.iter().filter_map(|person| person.town.as_ref()).for_each(|town| squads.entry(town.squad).or_default().extend(name(town.kind)));
        let returns: HashMap<u64, f64> = squads.iter().map(|(squad, names)| {
            let times = lives.returns.iter().filter(|back| back.squad.iter().any(|name| names.contains(&name))).map(|back| back.seconds);
            (*squad, times.reduce(f64::max).unwrap_or(RETURN))
        }).collect();
        people.iter_mut().filter_map(|person| person.town.as_mut()).for_each(|town| town.returns = returns.get(&town.squad).copied().unwrap_or(RETURN));
        // Everything here of a kind that somebody held the use button at in a recording.
        let mut rows: HashMap<u64, Row> = HashMap::new();
        for row in holds::rows(bake, MAP)? {
            let kind = row.get("kind").and_then(Value::as_u64).ok_or_else(|| format!("holds.json: a hold in {map} does not say for which kind."))?;
            rows.insert(kind, row);
        }
        let mut held = Vec::new();
        for (person, town) in people.iter().filter_map(|person| Some((person, person.town.as_ref()?))) {
            if let Some(row) = rows.get(&u64::from(town.kind)) {
                let mut row = row.clone();
                row.insert("at".to_string(), json!(person.spawn));
                row.insert("key".to_string(), json!(person.key));
                holds::set(&mut held, person.key, row);
            }
        }
        Ok(Self { people, taken, things, held })
    }
}
