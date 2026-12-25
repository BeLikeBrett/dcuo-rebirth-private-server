//! The story of Brainiac's ship on the game server: when each step begins, what the steps pay, and the way out. The
//! first three steps are the stages of the first room (the first move, the talk with Superman, the pile in the
//! doorway); from the fourth on the rules here decide.
use crate::store::Store;
use crate::world_dist::{dist, flat};
use crate::world_script::{health, Person, Row, Script, ALIVE, DEAD};
use crate::clock;

pub const MAP: &[u8] = b"PLAYROOMS/MPYR0334/MPYR0334";
/// Where the hero goes from the ship.
pub const SAFEHOUSE: &[u8] = b"PLAYROOMS/MPYR0107/MPYR0107";
/// The step after Brainiac: the way out is open.
pub const EXIT_STEP: i64 = 22;
const EXIT_AT: [f64; 3] = [375.5, 108.5, 9.16];
const EXIT_RADIUS: f64 = 6.;
/// What leaving pays: the rest of the tutorial's experience.
pub const EXIT_XP: i64 = 2167;
/// Seconds the use button counts.
const USED: f64 = 5.;
/// Seconds of standing at the way out that count like using it. The official server wants the use button on a thing
/// there, which this ship does not offer yet.
const DWELL: f64 = 2.;
/// The three power couplings, by their recorded numbers.
const COUPLINGS: [u32; 3] = [0x03_9a4b, 0x03_9a73, 0x03_9a36];

/// When a step begins. The places are where the recorded player stood when the official server went on.
enum Trigger {
    Immediate,
    /// The hero is within so many metres of a place.
    Reach([f64; 3], f64),
    /// The wave of a step is beaten; with a place, only those of it who start within so many metres of it.
    WaveDead(i64, Option<([f64; 2], f64)>),
    /// No living enemy within so many metres of a place, and the hero is about there.
    AreaClear([f64; 3], f64),
    /// So many of the power couplings are broken.
    Couplings(usize),
    /// The use button near a place.
    Interact([f64; 3], f64),
}

fn trigger(step: i64) -> Option<Trigger> {
    use Trigger::*;
    Some(match step {
        // The corridor group; the far ones wait in the big room.
        4 => WaveDead(3, Some(([-40., -90.], 70.))),
        5 => AreaClear([68.7, -55.1, 48.9], 26.),
        6 => Reach([79.3, -83.4, 54.9], 3.5),
        7 => Reach([234.2, -101.5, 22.], 10.),
        8 => AreaClear([242., -104., 22.], 30.),
        // Tight: two seconds after this step a door closes behind the player. With a wide circle it closed in front.
        9 => Reach([307., -19., 22.], 4.),
        10 => AreaClear([328., -21.1, 21.9], 40.),
        11 => Reach([469.5, 38.8, 22.], 12.),
        12 => Immediate,
        13 => WaveDead(12, None),
        14 => Reach([644., 31., 14.], 25.),
        15 => AreaClear([671.3, 29., 6.3], 30.),
        16 => Interact([691.2, 42.7, 6.3], 6.),
        17 => Couplings(1),
        18 => Couplings(2),
        19 => Couplings(3),
        // The AI core.
        20 => Reach([691.3, 82.6, 8.], 10.),
        // Out of the exploding section, to Brainiac.
        21 => Reach([459.7, 98.6, 6.7], 15.),
        // Brainiac came with step 21.
        22 => WaveDead(21, None),
        _ => return None,
    })
}

/// One-time experience for reaching a step.
pub fn pays(step: i64) -> Option<i64> {
    match step {
        3 => Some(500),
        4 => Some(1333),
        _ => None,
    }
}

/// Where the recorded player stood when a step began, as far as its rule says.
pub fn spot(step: i64) -> Option<[f64; 3]> {
    match trigger(step)? {
        Trigger::Reach(at, _) | Trigger::AreaClear(at, _) | Trigger::Interact(at, _) => Some(at),
        _ => None,
    }
}

/// When the use button was last held to the end on this map.
pub fn used_at(store: &Store, prefix: &str) -> Option<f64> {
    store.one::<(f64,)>(&format!("SELECT at FROM {prefix}_interact WHERE slot=?"), [store.slot()]).map(|row| row.0)
}

/// Beaten, or as good as: the area's server takes a moment to see that somebody has no health left.
fn down(store: &Store, person: &Person, rows: &[Row]) -> bool {
    rows.iter().find(|row| row.ordinal == person.ordinal).is_some_and(|row| row.state >= DEAD) || health(store, person) == 0
}

/// Whether the story goes on to `step` now.
pub fn begins(store: &Store, script: &Script, step: i64, player: [f64; 3]) -> bool {
    let Some(rule) = trigger(step) else { return false };
    let rows = script.rows(store);
    match rule {
        Trigger::Immediate => true,
        Trigger::Reach(at, radius) => dist(player, at) <= radius,
        Trigger::WaveDead(group, within) => {
            let near = |person: &Person| within.is_none_or(|(centre, radius)| dist([person.spawn[0], person.spawn[1]], centre) <= radius);
            let mut wave = script.people.iter().filter(|person| person.step == group && person.hostile() && near(person)).peekable();
            wave.peek().is_some() && wave.all(|person| down(store, person, &rows))
        }
        Trigger::AreaClear(centre, radius) => {
            if flat(player, centre) > radius + 10. {
                return false;
            }
            let fights = |row: &Row| script.person(row.ordinal).is_some_and(|person| person.hostile() && row.state == ALIVE && health(store, person) > 0);
            !rows.iter().any(|row| fights(row) && flat(row.at, centre) <= radius)
        }
        Trigger::Couplings(many) => {
            let ours = |low: &u32| script.recorded.iter().find(|recorded| recorded.0 == *low).and_then(|recorded| script.person(recorded.1));
            COUPLINGS.iter().filter_map(ours).filter(|person| down(store, person, &rows)).count() >= many
        }
        Trigger::Interact(at, radius) => used_at(store, &script.prefix).is_some_and(|used| clock::now() - used < USED) && dist(player, at) <= radius,
    }
}

/// Whether the hero leaves the ship now: at the way out, and used something there or stood there a while. `since` is
/// since when it has been standing there.
pub fn leaves(store: &Store, player: [f64; 3], since: &mut Option<f64>) -> bool {
    let now = clock::now();
    if dist(player, EXIT_AT) > EXIT_RADIUS {
        *since = None;
        return false;
    }
    let since = *since.get_or_insert(now);
    used_at(store, "ship").is_some_and(|used| now - used < USED) || now - since >= DWELL
}
