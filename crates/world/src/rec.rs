//! Reads a recording made by the recorder (`*.dcuorec.gz`): what the game and the official server said to each other,
//! already cleaned of other players. A recording comes from somebody else's computer, so every size is checked.
use dcuo_net::spawn;
use flate2::read::GzDecoder;
use flate2::{write::GzEncoder, Compression};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;

pub const MAGIC: &str = "dcuo-recording 1";

pub struct Message {
    pub seconds: f64,
    /// Which of the game's connections: login is one, the game server another, every area a third.
    pub connection: u8,
    pub from_game: bool,
    pub data: Vec<u8>,
}

pub struct Recording {
    /// The first line without the magic words: `build=... recorder=...`.
    pub made_with: String,
    pub messages: Vec<Message>,
}

pub fn read(path: &Path) -> Result<Recording, String> {
    let name = path.display();
    let file = std::fs::File::open(path).map_err(|why| format!("{name}: {why}"))?;
    let mut input = BufReader::new(GzDecoder::new(file));
    let mut head = Vec::new();
    input.by_ref().take(300).read_until(b'\n', &mut head).map_err(|_| format!("{name} is not a DCUO Rebirth recording."))?;
    let head = String::from_utf8_lossy(&head);
    let made_with = head.strip_prefix(MAGIC).ok_or_else(|| format!("{name} is not a DCUO Rebirth recording."))?.trim().to_string();
    let mut messages = Vec::new();
    loop {
        let mut row = [0u8; 10];
        match input.read(&mut row[..1]) {
            Ok(0) => break,
            Ok(_) => input.read_exact(&mut row[1..]).map_err(|_| format!("{name} is cut off."))?,
            Err(_) => return Err(format!("{name} is cut off.")),
        }
        let size = u32::from_be_bytes([row[6], row[7], row[8], row[9]]) as usize;
        if size > 1 << 26 || row[5] > 1 {
            return Err(format!("{name} is damaged."));
        }
        let mut data = vec![0; size];
        input.read_exact(&mut data).map_err(|_| format!("{name} is cut off."))?;
        messages.push(Message { seconds: f64::from(u32::from_be_bytes([row[0], row[1], row[2], row[3]])) / 1000.0, connection: row[4], from_game: row[5] == 1, data });
    }
    Ok(Recording { made_with, messages })
}

/// One connection of a recording in the world folder, as (from the game, message). `connections.json` there says
/// which number the connection to each address of the official servers has in each recording.
pub fn connection(world: &Path, recording: &str, address: &str) -> Result<Vec<(bool, Vec<u8>)>, String> {
    let list = std::fs::read(world.join("connections.json")).map_err(|why| format!("connections.json: {why}"))?;
    let list: BTreeMap<String, BTreeMap<String, u8>> = serde_json::from_slice(&list).map_err(|why| format!("connections.json: {why}"))?;
    let short = recording.split('.').next().unwrap_or(recording);
    let number = *list.get(short).and_then(|found| found.get(address)).ok_or_else(|| format!("connections.json has no {address} for {short}."))?;
    Ok(read(&world.join(recording))?.messages.into_iter().filter(|m| m.connection == number).map(|m| (m.from_game, m.data)).collect())
}

/// Applies the recorder's newest privacy rule to a recording made before it: when something goes out of sight, the
/// recording only says so for things it saw arrive. Older recordings could still name a player by number there, one
/// who already stood around when recording began. Returns how many messages were shortened or dropped.
pub fn tidy(from: &Path, to: &Path) -> Result<usize, String> {
    let mut recording = read(from)?;
    let seen: std::collections::HashSet<Vec<u8>> = recording.messages.iter().filter(|m| !m.from_game).flat_map(|m| spawn::arrivals(&m.data)).collect();
    let mut changed = 0;
    recording.messages.retain_mut(|m| match if m.from_game { spawn::Left::Keep } else { spawn::left(&m.data, |id| seen.contains(id)) } {
        spawn::Left::Keep => true,
        spawn::Left::Shorter(data) => {
            (m.data, changed) = (data, changed + 1);
            true
        }
        spawn::Left::Drop => {
            changed += 1;
            false
        }
    });
    let wrong = |why: std::io::Error| format!("{}: {why}", to.display());
    let mut gz = GzEncoder::new(std::fs::File::create(to).map_err(wrong)?, Compression::best());
    writeln!(gz, "{MAGIC} {}", recording.made_with).map_err(wrong)?;
    for m in &recording.messages {
        let head = [&((m.seconds * 1000.0).round() as u32).to_be_bytes()[..], &[m.connection, u8::from(m.from_game)], &(m.data.len() as u32).to_be_bytes()].concat();
        gz.write_all(&head).and_then(|_| gz.write_all(&m.data)).map_err(wrong)?;
    }
    gz.finish().map_err(wrong)?;
    Ok(changed)
}
