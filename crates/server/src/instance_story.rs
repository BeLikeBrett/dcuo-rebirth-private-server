//! The story of a recorded instance on the game server: when each step begins. The rules come with the instance
//! (`rule` of every step in the baked story), worked out from the recording they were made from.
use crate::clock;
use crate::ship_story::used_at;
use crate::store::Store;
use crate::story_script::Rule;
use crate::world_dist::{dist, flat};
use crate::world_script::{health, Person, Row, Script, ALIVE};

/// Seconds the use button counts.
const USED: f64 = 5.;
/// Metres, where a rule names none.
const REACH: f64 = 6.;
const USE_REACH: f64 = 4.;
const CLEAR: f64 = 25.;

/// Whether the story goes on to the step with this rule now.
pub fn begins(store: &Store, script: &Script, rule: &Rule, player: [f64; 3]) -> bool {
    let rows = script.rows(store);
    let row = |person: &Person| rows.iter().find(|row| row.ordinal == person.ordinal);
    // Who never came is in nobody's way.
    let alive = |person: &Person, row: Option<&Row>| row.is_some_and(|row| row.state == ALIVE) && health(store, person) > 0;
    // Beaten: it came, and is not alive any more.
    let beaten = |person: &Person| row(person).is_some() && !alive(person, row(person));
    match rule.kind.as_deref() {
        Some("start" | "immediate") => true,
        Some("position") => rule.at.is_none_or(|at| dist(player, at) <= rule.radius.unwrap_or(REACH)),
        Some("interact") => {
            let near = rule.at.is_none_or(|at| dist(player, at) <= rule.radius.unwrap_or(USE_REACH) + 2.);
            near && used_at(store, &script.prefix).is_some_and(|used| clock::now() - used < USED)
        }
        Some(kind @ ("destroy" | "area_clear")) => {
            let radius = rule.radius.unwrap_or(CLEAR);
            let radius = if kind == "destroy" { radius.max(CLEAR) } else { radius };
            let centre = rule.at.unwrap_or(player);
            if flat(player, centre) > radius + 10. {
                return false;
            }
            !script.people.iter().any(|person| person.hostile() && alive(person, row(person)) && row(person).is_some_and(|row| flat(row.at, centre) <= radius))
        }
        Some("defeat" | "wave_dead") => {
            let near = |person: &Person| rule.centre.is_none_or(|centre| rule.radius.is_some_and(|radius| flat(person.spawn, centre) <= radius));
            script.people.iter().filter(|person| Some(person.step) == rule.group && person.hostile() && near(person)).all(beaten)
        }
        Some("hostile_dead") => {
            let mut group = script.people.iter().filter(|person| rule.health.contains(&person.maximum) && person.hostile()).peekable();
            group.peek().is_some() && group.all(beaten)
        }
        _ => false,
    }
}
