//! Brainiac's ship, the part only it has: the pile of debris in the first doorway. The hero's hits on it are counted
//! on the game server (`tutorial_progress`); this side breaks the pieces on screen and takes them away.
use crate::conn::Conn;
use crate::interest::Change;
use crate::store::Store;
use crate::world_push::tick_of;
use crate::{clock, entity};

/// What the official server sends for every piece of the barricade when it breaks, all six at once.
const BROKEN: [(i32, &str); 2] = [
    (25, "01030002000000000001050000004502001c11100000000000000000000476d3ffffffffffffffff007ef9201102244454455354554947414d454e434b4f3130312f54455354554947414d454e434b4f31303100"),
    (59, "010200"),
];
/// Seconds from breaking to gone: after the effect. For pieces that were broken before this game connected: after
/// the map has loaded, or a game still loading drops the message and they stand there for good.
const GONE_AFTER: f64 = 3.;
const GONE_AFTER_CONNECT: f64 = 10.;

pub struct Debris {
    /// The three pieces the hero has to break.
    pub keys: Vec<u64>,
    /// The row behind them, which goes with the last of the three.
    pub companions: Vec<u64>,
}

#[derive(Default)]
pub struct Shown {
    /// Which of the three the game has seen break, one bit each.
    broken: i64,
    /// (when, which) still to be taken away.
    removals: Vec<(f64, u64)>,
}

fn breaking(keys: impl Iterator<Item = u64>) -> Vec<u8> {
    let changes: Vec<Change> = keys.flat_map(|key| BROKEN.map(|(part, data)| Change { key, part, data: crate::data::hex(data) })).collect();
    entity::changes(&changes)
}

pub fn tick(store: &Store, debris: &Debris, conn: &Conn, shown: &mut Shown) -> Vec<Vec<u8>> {
    let (now, mut out) = (clock::now(), Vec::new());
    let current = store.debris();
    let pending = current & !shown.broken;
    if pending != 0 {
        let hit = |at: &usize| pending & (1 << at) != 0;
        let later = now + if shown.broken != 0 { GONE_AFTER } else { GONE_AFTER_CONNECT };
        shown.broken |= pending;
        let pieces: Vec<u64> = (0..debris.keys.len()).filter(hit).map(|at| debris.keys[at]).collect();
        if !pieces.is_empty() {
            out.push(breaking(pieces.iter().copied()));
        }
        shown.removals.extend(pieces.iter().filter(|&&key| key != 0).map(|&key| (later, key)));
        let all = (1 << debris.keys.len()) - 1;
        if !debris.companions.is_empty() && current & all == all {
            out.push(breaking(debris.companions.iter().copied()));
            shown.removals.extend(debris.companions.iter().map(|&key| (later, key)));
        }
    }
    let due: Vec<u64> = shown.removals.iter().filter(|removal| removal.0 <= now).map(|removal| removal.1).collect();
    if !due.is_empty() {
        shown.removals.retain(|removal| removal.0 > now);
        // For each piece: no health, the sign that it is dying, and then it is gone.
        let dying = due.iter().flat_map(|&key| entity::DYING.map(|(part, data)| entity::change(&Change { key, part, data: data.to_vec() })));
        let gone = due.iter().map(|&key| entity::gone(key, tick_of(conn)));
        out.push(entity::frame(&dying.chain(gone).collect::<Vec<_>>()));
    }
    out
}
