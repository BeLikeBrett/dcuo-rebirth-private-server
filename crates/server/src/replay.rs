//! Answers from a recording of the official server. The game asks many things nobody has rules for yet, and it is content
//! with what the official server once said. The rules of each part of the server (`Rules`) get every request first and see
//! every answer before it leaves, so a recording only speaks where the rules have nothing to say.
use crate::codec::Read;
use crate::conn::Conn;
use crate::{clock, data, wire};
use std::collections::HashMap;
use std::rc::Rc;

pub const WORLD_CLOCK: u32 = 0x100e_0029;
pub const WORLD_CLOCK_ANSWER: u32 = 0x100e_002a;
const LOGIN: u32 = 0x1036_0001;
/// The game sends its own log here. Nothing answers it.
const GAME_LOG: u32 = 0x1086;
/// Asking for a shop token. Never answered: there is no shop for real money.
const SHOP_TOKEN: u32 = 0x105a_0006;

/// One request the official server got, and everything it sent because of it.
pub type Exchange = (Vec<u8>, Vec<Vec<u8>>);

/// What one recorded connection answered to each kind of request.
#[derive(Default)]
pub struct Scope {
    kinds: Vec<(u32, Vec<Exchange>)>,
    script: HashMap<u32, Vec<Vec<u8>>>,
}

impl Scope {
    pub fn new(kinds: Vec<(u32, Vec<Exchange>)>) -> Self {
        let script = kinds.iter().map(|(kind, times)| (*kind, times.iter().flat_map(|(_, answers)| answers.iter().cloned()).collect())).collect();
        Self { kinds, script }
    }

    /// Every answer to this kind of request, of every time it was asked, in order.
    pub fn script(&self, kind: u32) -> Option<&[Vec<u8>]> {
        self.script.get(&kind).map(Vec::as_slice)
    }

    pub fn times(&self, kind: u32) -> &[Exchange] {
        self.kinds.iter().find(|k| k.0 == kind).map_or(&[], |k| &k.1)
    }

    pub fn kinds(&self) -> impl Iterator<Item = u32> + '_ {
        self.kinds.iter().map(|k| k.0)
    }
}

/// A recorded connection as `tools/bake_world.py` wrote it: (the session name in it, its answers).
pub fn load(name: &str) -> (Vec<u8>, Scope) {
    read(&data::bytes(name)).unwrap_or_else(|| panic!("The download is incomplete: {name} is cut off."))
}

fn read(bytes: &[u8]) -> Option<(Vec<u8>, Scope)> {
    let mut r = Read::new(bytes);
    let blob = |r: &mut Read| {
        let size = r.u32()? as usize;
        Some(r.raw(size)?.to_vec())
    };
    let session = blob(&mut r)?;
    let mut kinds = Vec::new();
    for _ in 0..r.u32()? {
        let (kind, mut times) = (r.u32()?, Vec::new());
        for _ in 0..r.u32()? {
            let request = blob(&mut r)?;
            times.push((request, (0..r.u32()?).map(|_| blob(&mut r)).collect::<Option<_>>()?));
        }
        kinds.push((kind, times));
    }
    Some((session, Scope::new(kinds)))
}

/// What a request that comes again gets: only its own answer (the next number, or its own), never the rest of what the
/// official server happened to send after it the first time.
fn again<'a>(times: &'a [Exchange], request: &[u8]) -> Option<Vec<&'a Vec<u8>>> {
    let kind = wire::kind(request);
    let pair = [kind & 0xffff_0000 | (kind + 1) & 0xffff, kind];
    let hits = |answers: &'a [Vec<u8>]| {
        let mut out: Vec<&Vec<u8>> = Vec::new();
        for answer in answers.iter().filter(|a| pair.contains(&wire::kind(a))) {
            if !out.contains(&answer) {
                out.push(answer);
            }
        }
        out
    };
    if let Some(found) = times.iter().filter(|(recorded, _)| recorded == request).map(|(_, answers)| hits(answers)).find(|h| !h.is_empty()) {
        return Some(found);
    }
    if request.len() == 4 {
        return times.iter().map(|(_, answers)| hits(answers)).find(|h| !h.is_empty()).map(|mut h| {
            h.truncate(1);
            h
        });
    }
    None
}

/// What one part of the server (login, the game, an area) does by its own rules.
pub trait Rules {
    /// A request. `first`: what the recording answered, when this connection asks this kind for the first time and the
    /// recording knows it. None back: not mine, the recording answers.
    fn handle(&mut self, _conn: &mut Conn, _request: &[u8], _first: Option<&[Vec<u8>]>) -> Option<Vec<Vec<u8>>> {
        None
    }
    /// Every answer before it leaves. `ours`: made by rules, not recorded. None: it is not sent.
    fn answer(&mut self, _conn: &mut Conn, answer: Vec<u8>, _ours: bool) -> Option<Vec<u8>> {
        Some(answer)
    }
    /// Addresses in an answer that have to point at this server.
    fn readdress(&self, answer: Vec<u8>) -> Vec<u8> {
        answer
    }
    fn tick(&mut self, _conn: &mut Conn) -> Vec<Vec<u8>> {
        Vec::new()
    }
    fn joined(&mut self, _conn: &mut Conn) {}
    fn left(&mut self, _conn: &mut Conn) {}
}

/// Answers leaving: (port, which game, message).
pub type Out = Vec<(u16, u32, Vec<u8>)>;

pub struct Server<R> {
    pub recorded: Rc<Scope>,
    /// The session name in the recording.
    session: Vec<u8>,
    /// Message groups that are a conversation: the n-th request of a kind gets what the n-th got.
    pub conversations: Vec<u16>,
    pub conns: Vec<Conn>,
    pub rules: R,
}

impl<R: Rules> Server<R> {
    pub fn new(session: Vec<u8>, recorded: Scope, rules: R) -> Self {
        Self { recorded: Rc::new(recorded), session, conversations: Vec::new(), conns: Vec::new(), rules }
    }

    fn find(&self, port: u16, id: u32) -> Option<usize> {
        self.conns.iter().position(|c| (c.port, c.id) == (port, id))
    }

    pub fn join(&mut self, port: u16, id: u32) {
        self.left(port, id);
        let mut conn = Conn::new(port, id, clock::now());
        self.rules.joined(&mut conn);
        self.conns.push(conn);
    }

    pub fn left(&mut self, port: u16, id: u32) {
        if let Some(at) = self.find(port, id) {
            let mut conn = self.conns.remove(at);
            self.rules.left(&mut conn);
        }
    }

    pub fn tick(&mut self, out: &mut Out) {
        for at in 0..self.conns.len() {
            for answer in self.rules.tick(&mut self.conns[at]) {
                self.send(at, answer, true, out);
            }
        }
    }

    pub fn said(&mut self, port: u16, id: u32, request: &[u8], out: &mut Out) {
        let Some(at) = self.find(port, id) else { return };
        if request.len() < 4 {
            return;
        }
        let kind = wire::kind(request);
        if kind == LOGIN && request.len() > 10 {
            self.conns[at].session = request.get(10..10 + request[9] as usize).map(<[u8]>::to_vec);
        }
        if kind >> 16 == GAME_LOG || kind == SHOP_TOKEN {
            return;
        }
        let whole = self.recorded.clone();
        let scope = self.conns[at].scope.clone().unwrap_or_else(|| whole.clone());
        let first = *self.conns[at].served.get(&kind).unwrap_or(&0) == 0;
        let script = scope.script(kind);
        if let Some(answers) = self.rules.handle(&mut self.conns[at], request, script.filter(|_| first)) {
            *self.conns[at].served.entry(kind).or_default() += 1;
            for answer in answers {
                self.send(at, answer, true, out);
            }
            return;
        }
        let said = whole.times(kind);
        if self.conversations.contains(&((kind >> 16) as u16)) && !said.is_empty() {
            let step = self.conns[at].step.entry(kind).or_default();
            let index = (*step).min(said.len() - 1);
            *step += 1;
            for answer in &said[index].1 {
                self.send(at, answer.clone(), false, out);
            }
            return;
        }
        let Some(answers) = script.filter(|_| first) else {
            if let (WORLD_CLOCK, Some((base, since, flag)), true) = (kind, self.conns[at].anchor, script.is_some()) {
                // The world's clock runs thirty frames a second from what the recording said first.
                let frame = (base as i64 + ((clock::now() - since) * 30.) as i64) as i32;
                let mut answer = WORLD_CLOCK_ANSWER.to_be_bytes().to_vec();
                wire::S(frame).put(&mut answer);
                answer.push(flag);
                self.send(at, answer, true, out);
                return;
            }
            let found = again(scope.times(kind), request).or_else(|| if self.conns[at].scope.is_some() { again(said, request) } else { None });
            for answer in found.unwrap_or_default() {
                self.send(at, answer.clone(), false, out);
            }
            return;
        };
        *self.conns[at].served.entry(kind).or_default() += 1;
        for answer in answers {
            self.send(at, answer.clone(), false, out);
        }
    }

    fn send(&mut self, at: usize, answer: Vec<u8>, ours: bool, out: &mut Out) {
        let conn = &mut self.conns[at];
        let Some(mut answer) = self.rules.answer(conn, answer, ours) else { return };
        if let Some(session) = conn.session.as_ref().filter(|s| !self.session.is_empty() && s.len() == self.session.len()) {
            answer = replace(&answer, &self.session, session);
        }
        answer = self.rules.readdress(answer);
        if wire::kind(&answer) == WORLD_CLOCK_ANSWER && !ours {
            let mut r = Read::new(&answer[4..]);
            if let (Some(frame), Some(flag), None) = (r.signed(), r.u8(), r.u8()) {
                conn.anchor = Some((frame, clock::now(), flag));
            }
        }
        out.push((conn.port, conn.id, answer));
    }
}

use wire::Wire;

fn replace(data: &[u8], old: &[u8], new: &[u8]) -> Vec<u8> {
    let (mut out, mut at) = (Vec::with_capacity(data.len()), 0);
    while at < data.len() {
        if data[at..].starts_with(old) {
            out.extend_from_slice(new);
            at += old.len();
        } else {
            out.push(data[at]);
            at += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_request_gets_only_its_own_answer() {
        let times = vec![(vec![0x10, 0x36, 0, 3, 9], vec![vec![0x10, 0x36, 0, 4, 1], vec![0x10, 0x36, 0, 0x10], vec![0x10, 0x36, 0, 4, 1]])];
        assert_eq!(again(&times, &[0x10, 0x36, 0, 3, 9]), Some(vec![&vec![0x10, 0x36, 0, 4, 1]]));
        assert_eq!(again(&times, &[0x10, 0x36, 0, 3, 8]), None, "another request of the kind was never answered");
        assert_eq!(again(&times, &[0x10, 0x36, 0, 3]).map(|h| h.len()), Some(1), "one without a body takes the first");
        assert_eq!(replace(b"abcabc", b"bc", b"X"), b"aXaX");
    }
}
