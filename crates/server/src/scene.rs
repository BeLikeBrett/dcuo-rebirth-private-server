//! What the rest of the server needs to know about a map with a story of its own (the ship, the lab): how far the
//! hero got in it. The scenes keep that in the player file, one table per scene.
use crate::store::Store;

/// The step of a scene's story the selected hero is at. `prefix` names the scene's tables ("ship", "inst_mpyr0208").
pub fn current_step(store: &Store, prefix: &str) -> i64 {
    let step = store.one::<(i64,)>(&format!("SELECT step FROM {prefix}_step WHERE slot=?"), [store.slot()]).map_or(0, |row| row.0);
    if prefix != "ship" {
        return step;
    }
    // The ship's first three steps are the objective stages of its first room.
    step.max(store.stage().min(3))
}

/// Somebody or something that stands on a map.
pub struct Person {
    /// What kind of thing it is, for missions that count kinds.
    pub kind: Option<u32>,
    pub at: [f64; 3],
}

/// Somebody the hero can fight, as the scene of the map knows it right now.
#[derive(Clone, Debug, PartialEq)]
pub struct Actor {
    /// Its number in the player file's tables (`tutorial_actor.actor`).
    pub ordinal: i64,
    /// Full health.
    pub maximum: i64,
    pub position: [f64; 3],
    /// Its number in the world.
    pub key: u64,
}
