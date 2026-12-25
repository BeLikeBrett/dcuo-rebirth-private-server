//! People who talk to you: in person, over the communicator, and in the mission journal. Talk to somebody
//! (`talks.json`): the line, the end of it, and what it brings: a step of a mission, or the offer of a side mission.
//! Calls (`missions.json`, `calls`): Superman and Oracle at the start of a mission, after a step, or when everything
//! is done. Some missions end with a call the player has to take, others when the player collects the reward in the
//! journal. The journal's Follow and Warp buttons are here too.
use crate::areas::Areas;
use crate::conn::Conn;
use crate::doors::{self, DOORS};
use crate::journal::{self, Event, Journal};
use crate::store::{Location, Store};
use crate::wire;
use crate::zone::{self, Use};
use crate::{avatar, clock, data, holds};
use serde::Deserialize;
use std::collections::HashMap;
use std::rc::Rc;

const TAKE: u32 = 0x100e_009c;
const COLLECT: u32 = 0x100e_00a1;
const FOLLOW: u32 = 0x100e_00d4;
const WARP: u32 = 0x100e_00a3;
const ANSWER: u32 = 0x100e_0129;
const ASK: u32 = 0x100e_025d;
const REPLY: u32 = 0x100e_0260;
const WAITING: u32 = 0x100e_00a0;
const COLLECTED: u32 = 0x100e_00a2;
const ACCEPTED: u32 = 0x100e_012f;
const UPDATE: u32 = 0x100e_00a6;
/// The arrow on the map is gone.
const NO_ARROW: [u8; 5] = [0x10, 0x0e, 0x00, 0xa4, 0x10];

/// Somebody who talks when you hold the use button at them.
#[derive(Deserialize)]
struct Talk {
    map: String,
    kind: u32,
    who: String,
    /// The line, and what ends it.
    say: String,
    seconds: f64,
    #[serde(default)]
    done: Option<String>,
}

#[derive(Deserialize)]
struct Call {
    mission: u32,
    /// "start", "end", "ready", "taken", or the number of the step it comes after.
    when: serde_json::Value,
    #[serde(with = "data::hexed")]
    message: Vec<u8>,
}

#[derive(Deserialize)]
struct Arrow {
    step: u32,
    #[serde(with = "data::hexed")]
    message: Vec<u8>,
}

/// A talk over the communicator: what the game asks, the line, what the game answers, and the end.
#[derive(Deserialize)]
struct Radio {
    #[serde(with = "data::hexed")]
    request: Vec<u8>,
    #[serde(with = "data::hexed")]
    message: Vec<u8>,
    #[serde(with = "data::hexed")]
    answer: Vec<u8>,
    #[serde(with = "data::hexed")]
    end: Vec<u8>,
}

#[derive(Deserialize)]
struct File {
    calls: Vec<Call>,
    arrows: Vec<Arrow>,
    talks: Vec<Radio>,
}

world! {
    static TALKS: Vec<Talk> = "talks.json";
    static DATA: File = "missions.json";
}

/// "Update: Destroy Fuel Cells", for a mission that isn't the one on screen.
fn banner(name: &str) -> Vec<u8> {
    let text = format!("Update: {name}");
    [&UPDATE.to_be_bytes()[..], &[0, 0, 0x12, 2, text.len() as u8], text.as_bytes(), &[0, 0x11, 0xff, 0xff, 0xff, 0xff, 0x10, 0, 1, 1]].concat()
}

fn number(request: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(request.get(4..8)?.try_into().ok()?))
}

/// Somebody finished their line: (when, who, their kind, the talk, the side mission they offer).
type Said = (f64, u64, u32, &'static Talk, Option<u32>);

pub struct Calls {
    store: Rc<Store>,
    lines: HashMap<(u32, String), &'static [u8]>,
    waiting: Option<Said>,
    out: Vec<Vec<u8>>,
    /// The side mission on offer, and who offers it.
    offered: Option<(u32, u64)>,
    visit: Option<u64>,
    arrow: Option<&'static [u8]>,
}

impl Calls {
    pub fn new(store: Rc<Store>) -> Self {
        let when = |call: &Call| call.when.as_str().map_or_else(|| call.when.to_string(), str::to_string);
        Self { store, lines: DATA.calls.iter().map(|call| ((call.mission, when(call)), &call.message[..])).collect(), waiting: None, out: Vec::new(), offered: None, visit: None, arrow: None }
    }

    // ---- calls

    fn call(&mut self, mission: u32, when: &str) {
        if let Some(line) = self.lines.get(&(mission, when.to_string())) {
            self.out.push(line.to_vec());
        }
    }

    /// What happened in the journal since the last time, as calls.
    fn hear(&mut self, book: &mut Journal) {
        for event in std::mem::take(&mut book.events) {
            match event {
                Event::Started(mission) => self.call(mission, "start"),
                Event::Ended(mission) => self.call(mission, "end"),
                Event::Calling(mission) => {
                    self.call(mission, "ready");
                    if self.lines.contains_key(&(mission, "taken".to_string())) {
                        self.out.push([&WAITING.to_be_bytes()[..], &mission.to_be_bytes()].concat());
                    }
                }
                Event::Stepped(mission, step, full, other) => {
                    if other && step.kind == journal::COUNT {
                        self.out.push(banner(&step.name));
                    }
                    if full {
                        self.call(mission, &step.id.to_string());
                    }
                }
            }
        }
    }

    fn flush(&mut self, book: &mut Journal) -> Vec<Vec<u8>> {
        self.hear(book);
        std::mem::take(&mut self.out)
    }

    fn over(&self, target: u64) -> Vec<u8> {
        holds::done(target, avatar::key(&self.store.character(2)))
    }

    /// The journal's buttons, the answer to an offer, and the communicator.
    pub fn handle(&mut self, conn: &mut Conn, request: &[u8], book: &mut Journal, areas: &Areas) -> Option<Vec<Vec<u8>>> {
        let kind = wire::kind(request);
        if ![TAKE, COLLECT, FOLLOW, WARP, ANSWER, ASK, REPLY].contains(&kind) {
            return None;
        }
        self.hear(book);
        Some(match kind {
            TAKE => {
                self.call(number(request)?, "taken");
                self.flush(book)
            }
            COLLECT => {
                let mission = number(request)?;
                if !book.called.contains(&mission) || !book.finish(mission) {
                    return Some(Vec::new());
                }
                std::iter::once([&COLLECTED.to_be_bytes()[..], &mission.to_be_bytes(), &[0x10, 0x61]].concat()).chain(self.flush(book)).collect()
            }
            FOLLOW => {
                let mission = number(request)?;
                if book.follow(mission) {
                    self.call(mission, "start");
                }
                self.flush(book)
            }
            WARP => {
                let mission = number(request)?;
                if !book.active.iter().any(|active| active.0 == mission) {
                    return Some(Vec::new());
                }
                book.warped(mission);
                self.hear(book);
                // An instance is entered on foot, so Warp goes to its door: where the hero stands on coming out of it.
                let Some((map, at, facing)) = book.next_place(mission).map(|(map, at)| (map, at, [1., 0., 0.])).or_else(|| {
                    let instance = book.next_instance(mission)?;
                    let out = DOORS.arrivals.iter().find(|arrival| arrival.from == instance)?;
                    Some((out.to.clone(), out.at, out.facing.map(|part| -part)))
                }) else { return Some(Vec::new()) };
                eprintln!("    warp to {map} {at:?}");
                areas.travel(&self.store, conn, map.as_bytes(), Some(Location { map: map.as_bytes().to_vec(), at: doors::bits(at), facing: doors::bits(facing) }))
            }
            ANSWER => {
                let Some((mission, target)) = self.offered.take() else { return Some(Vec::new()) };
                if request.get(4) != Some(&1) {
                    return Some(vec![self.over(target)]);
                }
                book.start(mission, false);
                [[&ACCEPTED.to_be_bytes()[..], &[0x11, 0x00, 0x1e, 0xd8, 0xed, 0x7f, 0xff, 0xff, 0xff]].concat(), self.over(target)].into_iter().chain(self.flush(book)).collect()
            }
            ASK => DATA.talks.iter().find(|talk| request.get(..8) == Some(&talk.request[..])).map(|talk| talk.message.clone()).into_iter().collect(),
            _ => {
                let Some(talk) = DATA.talks.iter().find(|talk| request.get(..8) == Some(&talk.answer[..])) else { return Some(Vec::new()) };
                book.called_back();
                std::iter::once(talk.end.clone()).chain(self.flush(book)).collect()
            }
        })
    }

    // ---- in person

    /// Messages when the use button was for somebody who talks. `kind`: what kind of person the target is.
    pub fn talk(&mut self, conn: &Conn, request: &[u8], kind: Option<u32>, book: &Journal) -> Option<Vec<Vec<u8>>> {
        let target = wire::open::<Use>(zone::USE, request)?.who.0;
        let here: String = conn.location.as_ref()?.map.iter().map(|byte| *byte as char).collect();
        let talk = TALKS.iter().rev().find(|talk| talk.map == here && Some(talk.kind) == kind)?;
        eprintln!("    talk: {}", talk.who);
        let gives = book.kinds.values().find(|mission| mission.row.giver.as_ref().is_some_and(|giver| giver.map == here && Some(giver.kind) == kind)).map(|mission| mission.row.id);
        let offer = gives.filter(|mission| !book.done.contains(mission) && !book.active.iter().any(|active| active.0 == *mission));
        self.waiting = Some((clock::now() + talk.seconds, target, talk.kind, talk, offer));
        Some(vec![holds::fill(&talk.say, target, avatar::key(&self.store.character(2)), 0, 0)])
    }

    fn said(&mut self, (_, target, kind, talk, offer): Said, book: &mut Journal) {
        book.talked(kind);
        self.hear(book);
        let giver = offer.and_then(|mission| Some((mission, book.kinds.get(&mission)?.row.giver.as_ref()?)));
        match (giver, talk.done.as_deref().filter(|done| !done.is_empty())) {
            (Some((mission, giver)), _) => {
                self.offered = Some((mission, target));
                self.out.push(giver.offer.clone());
            }
            (None, Some(done)) => self.out.push(holds::fill(done, target, avatar::key(&self.store.character(2)), 0, 0)),
            (None, None) => self.out.push(self.over(target)),
        }
    }

    // ---- every tick

    pub fn tick(&mut self, conn: &Conn, book: &mut Journal) -> Vec<Vec<u8>> {
        self.hear(book);
        if let Some(said) = self.waiting.take_if(|said| said.0 <= clock::now()) {
            self.said(said, book);
        }
        let arrow = book.current().and_then(|step| DATA.arrows.iter().rev().find(|arrow| arrow.step == step.id)).map(|arrow| &arrow.message[..]);
        if self.visit != Some(conn.visit) {
            (self.visit, self.arrow) = (Some(conn.visit), None);
        }
        if arrow != self.arrow {
            self.out.push(arrow.unwrap_or(&NO_ARROW).to_vec());
            self.arrow = arrow;
        }
        self.flush(book)
    }
}
