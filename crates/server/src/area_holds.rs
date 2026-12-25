//! Holding the use button, as the area shows it: the ring around the icon of whoever or whatever it is held at, the
//! icon going away, a person turning to the hero. The game server writes into the `holds` table what is being held
//! and since when; this side sends what happens there, moment by moment.
use crate::interest::Change;
use crate::store::Store;
use crate::world_script::Script;
use crate::{avatar, clock, entity, holds};

/// What one game was shown of the hold going on.
#[derive(Default)]
pub struct Shown {
    /// When the hold began that this is about.
    began: Option<f64>,
    steps: usize,
}

/// The icon's ring running from one tick to another, and the same icon without a ring.
const RING: &str = "1c1212{start}{full}";
const NO_RING: &str = "1c12100000000000000000";

pub fn ensure(store: &Store) {
    store.tables(&[holds::TABLE]);
}

pub fn tick(store: &Store, script: &Script, shown: &mut Shown, tick: i64) -> Vec<Vec<u8>> {
    let now = clock::now();
    let Some((target, began, broken)) = store.one::<(String, f64, Option<f64>)>("SELECT target, at, broken FROM holds WHERE slot=?", [store.slot()]) else { return Vec::new() };
    let Ok(target) = u64::from_str_radix(&target, 16) else {
        eprintln!("the hold in the player file names nobody");
        return Vec::new();
    };
    let Some(hold) = script.held(target).filter(|hold| hold.zone.last().is_some_and(|last| now - began <= last.at + 5.)) else { return Vec::new() };
    if shown.began != Some(began) {
        *shown = Shown { began: Some(began), steps: 0 };
    }
    let player = avatar::key(&store.character(2));
    let mut out = Vec::new();
    while let Some(step) = hold.zone.get(shown.steps).filter(|step| now >= began + step.at) {
        if broken.is_some_and(|at| at != 0.) && shown.steps > 0 {
            // Broken off: it is over, and the icon is as it was.
            let rings = hold.zone.iter().flat_map(|step| &step.commands).filter(|command| command.contains(RING));
            let mut commands = vec![holds::done(target, player)];
            commands.extend(rings.map(|command| holds::fill(&command.replace(RING, NO_RING), target, player, 0, 0)));
            out.push(entity::frame(&commands));
            shown.steps = hold.zone.len();
            break;
        }
        shown.steps += 1;
        out.push(entity::frame(&step.commands.iter().map(|command| holds::fill(command, target, player, tick, hold.ticks)).collect::<Vec<_>>()));
        let finished = step.commands.iter().any(|command| command.starts_with(&format!("{:08x}", holds::DONE)));
        if let (true, Some(you)) = (hold.who && shown.steps > 1 && finished, holds::standing(store)) {
            // The person turns to the hero.
            out.push(entity::changes(&[Change { key: target, part: holds::LOOK, data: holds::facing(hold.at, you, tick as u32) }]));
        }
    }
    out
}
