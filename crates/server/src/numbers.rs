//! The numbers of the game: what a hero of each level has, and what every power shares. They are files in the world folder
//! (`level-numbers.json`, `combat-numbers.json`), so changing the game doesn't need a new program.
use serde::Deserialize;
use serde_json::Value;

pub const MAX_LEVEL: u32 = 30;

#[derive(Deserialize)]
struct Number<T> {
    value: T,
}

#[derive(Deserialize)]
struct Starter {
    health: Number<i64>,
    power: Number<i64>,
    might: Number<i64>,
}

#[derive(Deserialize)]
struct Level {
    xp_total: Number<i64>,
    skill_points: Number<i64>,
    starter: Starter,
}

#[derive(Deserialize)]
struct Levels {
    xp_after_30: Number<i64>,
    levels: Vec<Level>,
}

world! {
    static LEVELS: Levels = "level-numbers.json";
    static COMBAT: Value = "combat-numbers.json";
}

/// A hero of this level in the things it starts with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Profile {
    pub level: u32,
    pub health: i64,
    pub power: i64,
    pub skill_points: i64,
    pub might: i64,
}

pub fn profile(level: u32) -> Profile {
    let row = &LEVELS.levels[level.clamp(1, MAX_LEVEL) as usize - 1];
    Profile { level, health: row.starter.health.value, power: row.starter.power.value, skill_points: row.skill_points.value, might: row.starter.might.value }
}

/// The experience at which `level` begins. One past the last level is where its bar is full.
pub fn threshold(level: u32) -> i64 {
    if level <= MAX_LEVEL { LEVELS.levels[level.max(1) as usize - 1].xp_total.value } else { LEVELS.xp_after_30.value }
}

pub fn level_for(xp: i64) -> u32 {
    (1..MAX_LEVEL).find(|&level| xp < threshold(level + 1)).unwrap_or(MAX_LEVEL)
}

/// A pool that got a new size: what was missing stays missing, and an empty one stays empty.
pub fn resize(current: i64, old: i64, new: i64) -> i64 {
    if current == 0 { 0 } else { new.min(current + (new - old).max(0)) }
}

/// One of the shared numbers, by its name in the file.
pub fn combat(name: &str) -> f64 {
    COMBAT[name]["value"].as_f64().unwrap_or_else(|| panic!("combat-numbers.json has no number called {name}"))
}

pub fn might(level: u32) -> i64 {
    profile(level).might
}

/// The part of its damage an area hit does to each of this many targets.
pub fn share(targets: usize) -> f64 {
    (combat("full_damage_targets") / targets.max(1) as f64).min(1.)
}

/// What one weapon hit does and the supercharge it builds, if it was ever measured.
pub fn weapon(ability: u32, level: u32) -> Option<(i64, i64)> {
    let row = COMBAT["weapon_hits"].get(ability.to_string())?;
    let reference = might(combat("weapon_reference_level") as u32);
    Some((round(row["damage"].as_f64()? * might(level) as f64 / reference as f64), row["supercharge"].as_i64()?))
}

/// The supercharge a damaging cast of this power cost builds.
pub fn power_gain(cost: i64) -> i64 {
    let gain = &COMBAT["supercharge_gain"]["value"];
    if cost <= 0 { 0 } else { gain[if cost <= 100 { "up_to_100_power" } else { "more" }].as_i64().unwrap_or(0) }
}

/// Halves go to the even neighbour, as in the Python server this came from. With plain rounding one hit in a few hundred is off by one.
pub fn round(value: f64) -> i64 {
    value.round_ties_even() as i64
}
