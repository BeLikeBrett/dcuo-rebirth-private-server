//! Ice: the five abilities the recorded Ice player used. Cost, cooldown and effects are the game's own; the damage is
//! what the live server did for that player; reach and the size of the area hits are ours (`baked/combat-ice.json`).
//! One ability hits the enemy aimed at or the nearest, an area one everybody around the hero, and Reflection hurts
//! nobody: while it is up, whoever hits the hero gets some of it back (the area's server does that).
use crate::ability::Activate;
use crate::combat::{distance, nearest, Fight};
use crate::hits::{Blow, With};
use crate::scene::Actor;
use crate::store::Cast;
use crate::clock;
use rusqlite::params;
use serde::Deserialize;

#[derive(Deserialize)]
struct Reflection {
    id: u32,
    seconds: f64,
}

#[derive(Deserialize)]
struct Row {
    id: u32,
    cost: i64,
    cooldown_ms: i64,
    damage: i64,
    /// How far around the hero it hits everybody; without one it hits one enemy.
    area: Option<f64>,
    primary: String,
    secondary: String,
}

#[derive(Deserialize)]
struct Ice {
    /// How far away the one enemy may be.
    range: f64,
    reflection: Reflection,
    powers: Vec<Row>,
}

world! {
    static ICE: Ice = "baked/combat-ice.json";
}

/// A button of the bar. False: not one of the Ice abilities with rules.
pub fn cast(fight: &Fight, request: &Activate) -> bool {
    let Some(power) = ICE.powers.iter().find(|power| power.id == request.ability) else { return false };
    let (store, ability) = (fight.store, power.id);
    if !fight.on_bar(ability) || !fight.ready() {
        return true;
    }
    let Some(here) = fight.place() else { return true };
    let reflection = ability == ICE.reflection.id;
    let within = |reach: f64| -> Vec<&Actor> { fight.living().into_iter().filter(|actor| distance(here, actor.position) <= reach).collect() };
    let targets = match power.area {
        Some(area) => within(area),
        None if reflection => Vec::new(),
        None => {
            let near = within(ICE.range);
            near.iter().copied().find(|actor| actor.key == request.target.0).or_else(|| nearest(&near, here)).into_iter().collect()
        }
    };
    if targets.is_empty() && power.area.is_none() && !reflection {
        return true;
    }
    let now = clock::now();
    let hits: Vec<(i64, i64)> = targets.iter().filter(|_| power.damage != 0).map(|actor| (actor.ordinal, power.damage)).collect();
    let cast = Cast { ability, actor: targets.first().map_or(-1, |actor| actor.ordinal), vector: request.vector, primary: power.primary.clone().into_bytes(), secondary: power.secondary.clone().into_bytes() };
    let done = store.hits(&Blow { hits: &hits, everybody: &fight.everybody(), xp: fight.xp, cost: power.cost, cooldown: Some((ability, now + power.cooldown_ms as f64 / 1000.)), cast: Some(cast), now, with: With::Nothing });
    if done && reflection {
        store.run("INSERT OR REPLACE INTO ice_reflection(slot, until) VALUES (?, ?)", params![store.slot(), now + ICE.reflection.seconds]);
    }
    true
}
