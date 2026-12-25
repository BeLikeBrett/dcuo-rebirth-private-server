//! Brainiac's ship, where a new hero starts. Its story is `ship-script.json` with the objectives written out readably
//! in `ship-objectives.json`. Besides the story the ship has things only it has: the debris in front of the first
//! door, which is found on the recorded map by where it stands.
use crate::bake::Bake;
use crate::content::{floats, HEALTH, HEALTH_MOST, HEALTH_NOW, PLACE};
use crate::lists;
use crate::quest::{fingerprint, Message, Timeline};
use crate::script::{File, Script};
use serde::Deserialize;
use serde_json::{json, Value};
use server::interest::Appear;
use server::part::Part;
use server::world_dist::dist;

const SCRIPT: &str = "ship-script.json";
const OBJECTIVES: &str = "ship-objectives.json";
/// Where in the place part of a standing thing its place is written.
const PLACE_AT: usize = 176;
/// The back row of the pile at the north door. Breaking these three is the objective "Clear Debris from Door".
const DEBRIS: [[f64; 3]; 3] = [[-42.90, -109.44, 48.76], [-40.60, -109.56, 48.76], [-38.89, -109.51, 48.76]];
/// The front row of the same pile. The official server breaks all six at the same moment.
const COMPANIONS: [[f64; 3]; 3] = [[-41.50, -107.30, 48.76], [-38.30, -107.30, 48.76], [-44.60, -107.30, 48.76]];
/// Metres a thing may stand away from where a piece of the pile is known to be.
const CLOSE: f64 = 0.20;
/// Things that break at the first hit have this much health or less. Who has more can fight.
const BREAKS_AT_ONCE: u64 = 2;

#[derive(Deserialize)]
struct Objectives {
    schema: u32,
    /// The fingerprint of the script's recorded objectives that these were written from.
    source_objectives_sha256: String,
    steps: Vec<Value>,
}

/// The ship's story. `standing`: the numbers of everything the recorded ship itself holds.
pub fn script(bake: &Bake, standing: &[u64]) -> Result<Script, String> {
    let file: File = lists::read(&bake.world, SCRIPT)?;
    let readable: Objectives = lists::read(&bake.world, OBJECTIVES)?;
    let recorded = file.steps.iter().map(|step| lists::hex(SCRIPT, &step.objective)).collect::<Result<Vec<_>, _>>()?;
    if readable.schema != 1 || readable.steps.len() != file.steps.len() || readable.source_objectives_sha256 != fingerprint(&recorded) {
        return Err(format!("{OBJECTIVES} was not written from the objectives in {SCRIPT}."));
    }
    let steps = readable.steps.into_iter().map(Message::from_list).collect::<Result<Vec<_>, _>>().map_err(|why| format!("{OBJECTIVES}: {why}."))?;
    Script::new(SCRIPT, file, standing, Timeline::new(steps))
}

fn place(body: &Appear) -> Option<[f64; 3]> {
    let at = floats(body.part(PLACE)?.get(PLACE_AT..PLACE_AT + 12)?)?;
    at.iter().all(|v| v.is_finite()).then(|| at.map(f64::from))
}

/// How much health it has now and at most.
fn vitals(body: &Appear) -> Option<(u64, u64)> {
    let part = Part::read(HEALTH, body.part(HEALTH)?)?;
    let number = |field: u8| Some(u64::from_be_bytes(part.get(field)?.rest.get(..8)?.try_into().ok()?));
    let (now, most) = (number(HEALTH_NOW)?, number(HEALTH_MOST)?);
    (now <= most && most <= i64::MAX as u64 && most != 0).then_some((now, most))
}

/// The numbers of the three pieces of debris, in the order of `DEBRIS`.
pub fn debris(bodies: &[Appear]) -> Result<[u64; 3], String> {
    let mut found = [None; 3];
    for body in bodies {
        let Some(at) = place(body) else {
            continue;
        };
        let matches: Vec<usize> = (0..DEBRIS.len()).filter(|&piece| dist(at, DEBRIS[piece]) <= CLOSE).collect();
        match matches[..] {
            [] => {}
            [piece] if found[piece].is_none_or(|key| key == body.key) => found[piece] = Some(body.key),
            _ => return Err("the ship's recording has two things where one piece of the debris at the first door should be.".to_string()),
        }
    }
    match found {
        [Some(a), Some(b), Some(c)] if a != b && b != c && a != c => Ok([a, b, c]),
        _ => Err("the ship's recording does not have the three pieces of debris at the first door.".to_string()),
    }
}

/// The numbers of those of the front row that the recording has.
pub fn companions(bodies: &[Appear]) -> Vec<u64> {
    let near = |at: [f64; 3]| COMPANIONS.iter().any(|&piece| dist(at, piece) <= CLOSE + 0.1);
    bodies.iter().filter(|body| place(body).is_some_and(near)).map(|body| body.key).collect()
}

/// Everybody who stands on the recorded ship and can fight, numbered in the order of where they stand.
pub fn standing(bodies: &[Appear]) -> Vec<Value> {
    let mut found: Vec<([f64; 3], u64, u64, u64)> = bodies.iter().filter_map(|body| {
        let (at, (now, most)) = (place(body)?, vitals(body)?);
        (most > BREAKS_AT_ONCE).then_some((at, body.key, now, most))
    }).collect();
    found.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
    found.iter().enumerate().map(|(ordinal, (at, key, now, most))| json!({"ordinal": ordinal, "key": key, "at": lists::place(*at), "current": now, "max": most})).collect()
}
