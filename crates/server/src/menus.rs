//! Small answers to what the game's menus ask: whether an ability can be used, what the hero looks like in the
//! inventory, which styles it owns, the On Duty lists, and queueing for an instance.
use crate::character::Label;
use crate::codec::{Read, Write};
use crate::conn::Conn;
use crate::item::Item;
use crate::powers::{Power, SETS};
use crate::store::Store;
use crate::wire::{self, Map, Wire};
use crate::data;
use serde::Deserialize;
use std::collections::HashMap;

const STATUS_REQUEST: u32 = 0x100e_0018;
const STATUS: u32 = 0x100e_0019;
const INSPECT: u32 = 0x100e_0072;
const INSPECTED: u32 = 0x100e_0073;
const STYLES: u32 = 0x100e_00cf;
const STYLES_ANSWER: u32 = 0x100e_00d0;
const POWERS: u32 = 0x100e_0220;
const POWERS_ANSWER: u32 = 0x100e_0221;
const QUEUE: u32 = 0x102a_0005;
const TICKET: u32 = 0x102a_0015;
const GROUP: u32 = 0x102a_000b;
const READY: u32 = 0x102a_000f;
/// Menu questions about the whole game, and the kinds of their recorded answers in the order the official server sent them.
const LIBRARY: [(u32, &[&str]); 4] = [(0x102a_0003, &["102a0004"]), (0x102a_0029, &["102a002a"]), (0x102a_0022, &["102a0023"]), (0x102a_0026, &["102a0027"])];

/// The one queue-to-instance conversation of the recordings, when there is one: only that scenario can be queued for.
#[derive(Deserialize)]
struct Queue {
    #[serde(with = "data::hexed")]
    request: Vec<u8>,
    tickets: Vec<String>,
    group: Option<String>,
    #[serde(with = "data::hexed")]
    confirm: Vec<u8>,
}

world! {
    static MENUS: HashMap<String, String> = "public-menu-library.json";
    static QUEUES: Option<Queue> = "baked/queue.json";
    /// What Traits lists for a power we only have recordings of: power -> level -> abilities.
    static LISTS: HashMap<String, serde_json::Value> = "power-lists.json";
}

/// What the Powers screen lists: the abilities by the level that unlocks them.
fn powers(store: &Store, request: &[u8]) -> Option<Vec<Vec<u8>>> {
    let name = store.character(2).power_name().to_vec();
    let by_level: Vec<(u32, Vec<u32>)> = match Power::named(&name) {
        // Hope runs on Rage's number in the game.
        Power::Hope if request.len() != 4 => return Some(Vec::new()),
        Power::Rage if request.len() != 4 => return Some(Vec::new()),
        Power::Hope => SETS.hope.powers.iter().map(|power| (power.level, vec![power.identifier])).collect(),
        Power::Rage => {
            let mut levels: Vec<(u32, Vec<u32>)> = Vec::new();
            for power in &SETS.rage.powers {
                match levels.iter_mut().find(|level| level.0 == power.level) {
                    Some(level) => level.1.push(power.identifier),
                    None => levels.push((power.level, vec![power.identifier])),
                }
            }
            levels
        }
        _ => serde_json::from_value::<HashMap<u32, Vec<u32>>>(LISTS.get(std::str::from_utf8(&name).ok()?)?.clone()).ok()?.into_iter().collect(),
    };
    Some(vec![wire::message(POWERS_ANSWER, &Map(by_level))])
}

/// A ticket for what was asked for, when it is not the recorded scenario. The official server answers a queue request
/// with a ticket only.
fn ticket(request: &[u8]) -> Option<Vec<u8>> {
    let mut r = Read::new(request.get(4..)?);
    r.signed()?;
    let mut lists = Vec::new();
    for _ in 0..2 {
        let count = r.unsigned()?;
        lists.push((0..count).map(|_| r.u32()).collect::<Option<Vec<u32>>>()?);
    }
    if r.rest().len() != 9 {
        return None;
    }
    let mut out = TICKET.to_be_bytes().to_vec();
    out.raw(&1u32.to_be_bytes()).signed(0).key(0);
    for list in lists {
        out.unsigned(list.len() as u32);
        list.iter().for_each(|number| out.extend_from_slice(&number.to_be_bytes()));
    }
    // Seven empty lists, no time, nine flags, one more.
    out.extend_from_slice(&[0x10; 7]);
    out.extend_from_slice(&[0; 18]);
    Some(out)
}

pub fn handle(store: &Store, conn: &mut Conn, request: &[u8]) -> Option<Vec<Vec<u8>>> {
    match wire::kind(request) {
        POWERS => powers(store, request),
        // Abilities the hero has can be used; about the others the recording decides.
        STATUS_REQUEST => {
            let ability = u32::from_be_bytes(request.get(4..8).filter(|_| request.len() == 8)?.try_into().ok()?);
            if !store.learned().contains(&ability) && !store.tray().iter().any(|slot| slot.1 == ability) {
                return None;
            }
            let mut out = STATUS.to_be_bytes().to_vec();
            out.raw(&ability.to_be_bytes()).signed(0);
            Some(vec![out])
        }
        // Only our own hero exists here, so every inspect is of yourself. Nothing is worn yet: no items.
        INSPECT => {
            let mut out = INSPECTED.to_be_bytes().to_vec();
            (store.character(2).appearance, Map::<u16, Item>(Vec::new()), 0u32, 0u32, Vec::<u8>::new(), Label::default()).put(&mut out);
            Some(vec![out])
        }
        // No styles are owned yet: thirteen empty lists end the Style screen's loading without inventing unlocks.
        STYLES => {
            let mut out = STYLES_ANSWER.to_be_bytes().to_vec();
            store.character(2).appearance.put(&mut out);
            out.extend_from_slice(&[0x10; 13]);
            out.extend_from_slice(&[0; 4]);
            Some(vec![out])
        }
        QUEUE => match QUEUES.as_ref().filter(|queue| queue.request == request) {
            Some(queue) => {
                conn.queue_step = 1;
                Some(vec![data::hex(queue.tickets.first()?)])
            }
            None => Some(ticket(request).into_iter().collect()),
        },
        GROUP => {
            let queue = QUEUES.as_ref().filter(|_| conn.queue_step == 1)?;
            conn.queue_step = 2;
            Some(queue.tickets.get(1).into_iter().chain(&queue.group).map(|message| data::hex(message)).collect())
        }
        READY => {
            let queue = QUEUES.as_ref().filter(|_| conn.queue_step == 1 || conn.queue_step == 2)?;
            conn.queue_step = 3;
            Some(vec![data::hex(queue.tickets.get(2)?), queue.confirm.clone()])
        }
        _ => None,
    }
}

/// Answers from a broader recording for menus the recorded player never opened. Only used when nothing else answers.
pub fn library(request: &[u8]) -> Option<Vec<Vec<u8>>> {
    let kinds = LIBRARY.iter().find(|entry| entry.0 == wire::kind(request))?.1;
    kinds.iter().map(|kind| MENUS.get(*kind).map(|answer| data::hex(answer))).collect()
}
