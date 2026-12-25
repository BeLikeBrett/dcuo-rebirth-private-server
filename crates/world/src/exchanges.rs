//! What one recorded connection answered to each kind of request, every time it was asked. This is what the server
//! replays where it has no rules of its own yet.
use server::codec::{Read, Write};

/// A request and what came back for it.
pub type Time = (Vec<u8>, Vec<Vec<u8>>);
/// By kind of request (the message's first four bytes), in the order the kinds first came up.
pub type Exchanges = Vec<(Vec<u8>, Vec<Time>)>;

const GAME_LOG: [u8; 2] = [0x10, 0x86];
const WORLD_LIST: [u8; 4] = [0x10, 0x36, 0x00, 0x0c];
const CONNECTED: [u8; 4] = [0x10, 0x0e, 0x00, 0x03];
/// The recorded session ending (three kinds), other players' chat, and the official voice service (two kinds): none
/// of that is about a game on this server.
const NOT_REPLAYED: [[u8; 4]; 6] =
    [[0x10, 0x0e, 0x01, 0x65], [0x10, 0x36, 0x00, 0x11], [0x10, 0x36, 0x00, 0x12], [0x10, 0x55, 0x00, 0x12], [0x10, 0x56, 0x00, 0x01], [0x10, 0x56, 0x00, 0x04]];

/// An answer whose kind is a request's kind plus one (or the same kind) belongs to the last request of that kind, even
/// when the game said other things before it came. Everything else the server sent on its own; it goes with the last
/// thing the game said.
pub fn from(messages: &[(bool, Vec<u8>)]) -> Exchanges {
    let mut out: Exchanges = Vec::new();
    let mut by_kind: Vec<(Vec<u8>, (usize, usize))> = Vec::new();
    let mut latest = None;
    for (from_game, plain) in messages {
        let head = &plain[..plain.len().min(4)];
        if *from_game {
            if plain.starts_with(&GAME_LOG) {
                continue;
            }
            let kind = out.iter().position(|(kind, _)| kind == head).unwrap_or_else(|| {
                out.push((head.to_vec(), Vec::new()));
                out.len() - 1
            });
            out[kind].1.push((plain.clone(), Vec::new()));
            let place = (kind, out[kind].1.len() - 1);
            match by_kind.iter_mut().find(|(kind, _)| kind == head) {
                Some(found) => found.1 = place,
                None => by_kind.push((head.to_vec(), place)),
            }
            latest = Some(place);
        } else if let Some(latest) = latest {
            if NOT_REPLAYED.iter().any(|kind| kind == head) {
                continue;
            }
            let number = head.get(2..).unwrap_or(&[]).iter().fold(0u32, |n, &b| n << 8 | u32::from(b));
            let mut request = head[..head.len().min(2)].to_vec();
            request.extend((number.wrapping_sub(1) as u16).to_be_bytes());
            let find = |wanted: &[u8]| by_kind.iter().find(|(kind, _)| kind == wanted).map(|found| found.1);
            let (kind, time) = find(&request).or_else(|| find(head)).unwrap_or(latest);
            // Two answers are written new: only that they came, and when, is taken from the recording.
            let answer = if head == WORLD_LIST {
                world_list(plain)
            } else if head == CONNECTED {
                [&CONNECTED[..], &1u32.to_be_bytes()].concat()
            } else {
                plain.clone()
            };
            out[kind].1[time].1.push(answer);
        }
    }
    out
}

/// The list of worlds with one world on it, named "Local". A hero belongs to a world of the official list (US and EU
/// have their own numbers) and the game shows "WORLD DOWN" when that one is missing, so everything but the name is
/// the recording's first world.
fn world_list(recorded: &[u8]) -> Vec<u8> {
    let own = |recorded: &[u8]| -> Option<Vec<u8>> {
        let mut r = Read::new(recorded.get(4..)?);
        if r.unsigned()? == 0 {
            return None;
        }
        // The game reads these as text in one alphabet and we write them in another, as the Python server did.
        let wide = |text: &[u8]| text.iter().map(|&b| char::from(b)).collect::<String>().into_bytes();
        let (number, region, fixed) = (r.unsigned()?, wide(r.text()?), r.raw(7)?);
        let (_name, u32_44, i32_48, u8_4c) = (r.text()?, r.u32()?, r.signed()?, r.u8()?);
        let mut values = (0..r.unsigned()?).map(|_| r.u32()).collect::<Option<Vec<_>>>()?;
        let i32_78 = r.signed()?;
        values.sort_unstable();
        if values.windows(2).any(|pair| pair[0] == pair[1]) || region.len() > 0x1000 {
            return None;
        }
        let mut out = WORLD_LIST.to_vec();
        out.unsigned(1).unsigned(number).text(&region).raw(fixed).text(b"Local").raw(&u32_44.to_be_bytes()).signed(i32_48).raw(&[u8_4c]).unsigned(values.len() as u32);
        values.iter().for_each(|value| out.extend(value.to_be_bytes()));
        out.signed(i32_78).raw(&[1]).raw(&3u32.to_be_bytes());
        Some(out)
    };
    own(recorded).unwrap_or_else(|| {
        let mut out = WORLD_LIST.to_vec();
        out.unsigned(1).unsigned(2).text(b"US").raw(&[0x89, 0x18, 0x87, 0x4f, 0, 1, 0x20]).text(b"Local").raw(&620_263u32.to_be_bytes()).signed(2).raw(&[0]).unsigned(0).signed(2);
        out.raw(&[1]).raw(&3u32.to_be_bytes());
        out
    })
}

/// The session id in a recording's own login request: the server gives the same one to a game it replays to.
pub fn session(messages: &[(bool, Vec<u8>)]) -> Vec<u8> {
    let found = messages.iter().find(|(from_game, plain)| *from_game && plain.starts_with(&[0x10, 0x36, 0x00, 0x01]) && plain.len() > 10);
    found.map(|(_, plain)| plain[10..(10 + usize::from(plain[9])).min(plain.len())].to_vec()).unwrap_or_default()
}

/// The file the server reads (`server::replay`): the session id, then for each kind: kind, how often, and for each
/// time the request and its answers.
pub fn bytes(session: &[u8], found: &Exchanges) -> Vec<u8> {
    let mut out = Vec::new();
    out.blob(session).raw(&(found.len() as u32).to_be_bytes());
    for (kind, times) in found {
        out.raw(kind).raw(&(times.len() as u32).to_be_bytes());
        for (request, answers) in times {
            out.blob(request).raw(&(answers.len() as u32).to_be_bytes());
            answers.iter().for_each(|answer| {
                out.blob(answer);
            });
        }
    }
    out
}
