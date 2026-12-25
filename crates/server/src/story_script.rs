//! The story of a map as the game server tells it, step by step: what the objective says, which doors open, which
//! hints come, and for an instance when a step begins and what it pays. `dcuo-world bake` wrote it down
//! (`story` in `baked/area-PORT.json.gz`).
use crate::world_script::{exact, place_or_none};
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;

fn exact_or_none<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    Option::<u64>::deserialize(d).map(|bits| bits.map(f64::from_bits))
}

/// A hint in the words of other power sets, by the set's name. Nothing: that set does not get the hint.
type Others = HashMap<String, Option<Vec<u8>>>;

fn others<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Others>, D::Error> {
    let texts = Option::<HashMap<String, Option<String>>>::deserialize(d)?;
    Ok(texts.map(|texts| texts.into_iter().map(|(power, text)| (power, text.map(|text| crate::data::hex(&text)))).collect()))
}

/// A hint, a voice or a headline.
#[derive(Deserialize)]
pub struct Line {
    /// Seconds after the step began.
    #[serde(deserialize_with = "exact")]
    pub delay: f64,
    #[serde(with = "crate::data::hexed")]
    pub wire: Vec<u8>,
    /// The recording was made with a Fire hero, and this line names its powers. Other power sets have their own
    /// words here, or nothing: then the line is left out.
    #[serde(default, deserialize_with = "others")]
    pub others: Option<Others>,
}

/// A door that opens or closes.
#[derive(Deserialize)]
pub struct Door {
    #[serde(deserialize_with = "exact")]
    pub delay: f64,
    #[serde(with = "crate::data::hexed")]
    pub wire: Vec<u8>,
}

/// When a step of an instance begins.
#[derive(Deserialize)]
pub struct Rule {
    pub kind: Option<String>,
    #[serde(deserialize_with = "place_or_none")]
    pub at: Option<[f64; 3]>,
    #[serde(deserialize_with = "exact_or_none")]
    pub radius: Option<f64>,
    /// The step whose wave has to be beaten.
    pub group: Option<i64>,
    #[serde(deserialize_with = "place_or_none")]
    pub centre: Option<[f64; 3]>,
    /// Full health of the enemies that have to be beaten.
    pub health: Vec<i64>,
}

#[derive(Deserialize)]
pub struct Step {
    /// The objective as the game is told it when the story gets here.
    #[serde(with = "crate::data::hexed")]
    pub objective: Vec<u8>,
    /// The same, whole, for a game that comes in at this step.
    #[serde(with = "crate::data::hexed")]
    pub snapshot: Vec<u8>,
    pub guidance: Vec<Line>,
    pub doors: Vec<Door>,
    #[serde(default)]
    pub xp: i64,
    /// Where the recorded player stood when the step began.
    #[serde(default, deserialize_with = "place_or_none")]
    pub player: Option<[f64; 3]>,
    pub rule: Option<Rule>,
}

/// The way out of an instance: something used near `at`.
#[derive(Deserialize)]
pub struct Exit {
    pub to: String,
    #[serde(deserialize_with = "crate::world_script::place")]
    pub at: [f64; 3],
    #[serde(deserialize_with = "exact")]
    pub radius: f64,
}

#[derive(Deserialize)]
pub struct Story {
    pub steps: Vec<Step>,
    /// What finishing the instance pays, when no mission of the journal pays for it.
    #[serde(default)]
    pub completion_xp: i64,
    pub exit: Option<Exit>,
}
