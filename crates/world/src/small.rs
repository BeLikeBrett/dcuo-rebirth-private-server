//! Two small things from the first recording: the game's own settings, and the one queue that was recorded.
use crate::bake::{Bake, FIRST, GAME};
use server::codec::{Read, Write};
use server::data;

/// The game's own switches and limits, as the official server sent them when a hero came into the world. Without
/// them the game opens a leftover test menu with a white hero picture. `join-settings.json` holds that whole answer;
/// the server wants only the settings in it, with one list in rising order.
pub fn join_settings(bake: &Bake) -> Result<(), String> {
    let wrong = || "join-settings.json does not hold an answer to coming into the world (100e0005).".to_string();
    let list = std::fs::read(bake.world.join("join-settings.json")).map_err(|why| format!("join-settings.json: {why}"))?;
    let list: serde_json::Value = serde_json::from_slice(&list).map_err(|why| format!("join-settings.json: {why}"))?;
    let answer = data::hex(list["join"].as_str().ok_or_else(wrong)?);
    let body = answer.strip_prefix(&[0x10, 0x0e, 0x00, 0x05]).ok_or_else(wrong)?;
    let found = (|| {
        let mut r = Read::new(body);
        // Who and where the hero is: not settings.
        (r.key()?, r.signed()?, r.raw(4 * 13)?, r.signed()?, r.u8()?, r.signed()?, r.key()?, r.u32()?);
        let start = body.len() - r.rest().len();
        r.raw(4 + 4 + 1 + 4 * 12)?;
        let numbers = |r: &mut Read| {
            let count = r.unsigned()? as usize;
            Some(r.raw(4 * count)?.len())
        };
        (numbers(&mut r)?, r.u8()?, numbers(&mut r)?, r.raw(4 + 4 + 3)?);
        for _ in 0..r.unsigned()? {
            (r.text()?, r.raw(4 + 4 + 8 + 4 + 4)?);
            for _ in 0..r.unsigned()? {
                r.text()?;
            }
        }
        r.raw(1 + 4 + 19)?;
        let triples = r.unsigned()? as usize;
        (r.raw(12 * triples)?, r.u8()?);
        let before = body.len() - r.rest().len();
        let mut set = (0..r.unsigned()?).map(|_| r.u32()).collect::<Option<Vec<_>>>()?;
        let after = body.len() - r.rest().len();
        r.raw(4 + 2 + 2 + 1)?;
        let end = body.len() - r.rest().len();
        (r.text()?, r.unsigned()?);
        set.sort_unstable();
        let mut out = body[start..before].to_vec();
        out.unsigned(set.len() as u32);
        set.iter().for_each(|n| out.extend(n.to_be_bytes()));
        out.extend(&body[after..end]);
        (r.rest().is_empty() && set.windows(2).all(|pair| pair[0] != pair[1])).then_some(out)
    })();
    bake.write("join-settings.bin", &found.ok_or_else(wrong)?)
}

/// Queueing for an instance, as it went the one time it was recorded: the request, the three ticket updates, the
/// group and the question whether to enter. Only that same request can be answered this way.
pub fn queue(bake: &Bake) -> Result<(), String> {
    let messages = bake.connection(FIRST, GAME)?;
    let hex = |data: &Vec<u8>| data.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let of = |from_game: bool, kind: [u8; 4]| messages.iter().filter(move |(game, plain)| *game == from_game && plain.starts_with(&kind)).map(|(_, plain)| plain);
    let (request, tickets) = (of(true, [0x10, 0x2a, 0x00, 0x05]).next(), of(false, [0x10, 0x2a, 0x00, 0x15]).collect::<Vec<_>>());
    let (group, confirm) = (of(false, [0x10, 0x2a, 0x00, 0x1a]).next(), of(false, [0x10, 0x2a, 0x00, 0x20]).next());
    let found = match (request, confirm) {
        (Some(request), Some(confirm)) if tickets.len() >= 3 => {
            let mut one = serde_json::Map::new();
            one.insert("request".into(), hex(request).into());
            one.insert("tickets".into(), tickets[..3].iter().map(|t| hex(t)).collect::<Vec<_>>().into());
            one.insert("group".into(), group.map(hex).into());
            one.insert("confirm".into(), hex(confirm).into());
            serde_json::Value::Object(one)
        }
        _ => serde_json::Value::Null,
    };
    bake.write("queue.json", found.to_string().as_bytes())
}
