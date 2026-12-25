//! The recorded answers to the game's lookups (`10630000`: "tell me about these numbers"), kept by the numbers that
//! were asked for together. Most of what the answers hold isn't understood yet, so they can't be written new; the
//! server sends the recorded ones again for the numbers a game asks about.
use crate::bake::Bake;
use flate2::read::GzDecoder;
use server::codec::Write;
use server::data;
use std::collections::HashSet;
use std::io::Read;

/// `static-pairs.json.gz`: {"1,2,3": [answers as hex]}. The server's file has, with each number, whether any answer
/// of its group really says something about it: a group answers a number only then.
pub fn library(bake: &Bake) -> Result<(), String> {
    let name = "static-pairs.json.gz";
    let wrong = |why: String| format!("{name}: {why}");
    let packed = std::fs::read(bake.world.join(name)).map_err(|why| wrong(why.to_string()))?;
    let mut text = Vec::new();
    GzDecoder::new(&packed[..]).read_to_end(&mut text).map_err(|why| wrong(why.to_string()))?;
    let pairs: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(&text).map_err(|why| wrong(why.to_string()))?;
    let mut out = (pairs.len() as u32).to_be_bytes().to_vec();
    for (key, bodies) in &pairs {
        let ids = key.split(',').map(str::parse::<u32>).collect::<Result<Vec<_>, _>>().map_err(|_| wrong(format!("{key:.40} is not a list of numbers.")))?;
        let bodies: Vec<Vec<u8>> = bodies.as_array().into_iter().flatten().map(|body| data::hex(body.as_str().unwrap_or_default())).collect();
        let wanted: HashSet<[u8; 4]> = ids.iter().map(|id| id.to_be_bytes()).collect();
        let mut held = HashSet::new();
        for body in &bodies {
            held.extend(body.windows(4).filter(|window| wanted.contains(*window)).map(|window| [window[0], window[1], window[2], window[3]]));
        }
        out.extend((ids.len() as u32).to_be_bytes());
        ids.iter().for_each(|id| out.extend(id.to_be_bytes()));
        out.extend(ids.iter().map(|id| u8::from(held.contains(&id.to_be_bytes()))));
        out.extend((bodies.len() as u32).to_be_bytes());
        bodies.iter().for_each(|body| {
            out.blob(body);
        });
    }
    bake.write("lookups.bin.gz", &out)
}
