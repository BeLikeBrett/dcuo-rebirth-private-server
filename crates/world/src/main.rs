//! Turns recordings of the game into the world the server runs.
//!
//! ```text
//! dcuo-world look RECORDING.dcuorec.gz      what is in a recording
//! dcuo-world bake WORLD [--out DIR] [PART]  write WORLD/baked (or DIR) from the recordings and lists in WORLD
//! dcuo-world pack WORLD OUT                 a world folder for a download: baked, plus only the lists the server reads
//! dcuo-world instance NOTE.json RECORDING.dcuorec.gz OUT.json
//!                                           an instance's list from a recorded playthrough and a short note
//! dcuo-world tidy RECORDING OUT             an older recording under the recorder's newest privacy rules
//! dcuo-world same DIR OTHER                 whether two baked folders say the same (packed files are unpacked first)
//! ```
mod area;
mod bake;
mod casts;
mod city;
mod content;
mod creator;
mod cut;
mod definitions;
mod exchanges;
mod frames;
mod hints;
mod holds;
mod instance;
mod lists;
mod lookups;
mod quest;
mod rec;
mod rows;
mod script;
mod sets;
mod ship;
mod small;
mod zones;

use flate2::read::GzDecoder;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

/// `dcuo-world look FILE | head` should end quietly when `head` has seen enough, not with a crash report.
#[cfg(unix)]
fn quiet_pipe() {
    extern "C" {
        fn signal(signal: i32, handler: usize) -> usize;
    }
    // 13 is the signal for writing into a closed pipe, 0 the system's own way of handling it: end the program.
    unsafe { signal(13, 0) };
}

#[cfg(not(unix))]
fn quiet_pipe() {}

fn main() -> ExitCode {
    quiet_pipe();
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let done = match words.as_slice() {
        ["look", recording] => look(Path::new(recording)),
        ["bake", world, rest @ ..] => baked(Path::new(world), rest),
        ["same", one, other] => same(Path::new(one), Path::new(other)),
        ["instance", note, recording, out] => cut::instance(Path::new(note), Path::new(recording), Path::new(out)),
        ["pack", world, out] => pack(Path::new(world), Path::new(out)),
        ["tidy", from, to] => rec::tidy(Path::new(from), Path::new(to)).map(|changed| println!("{changed} messages shortened or dropped")),
        _ => Err("dcuo-world look RECORDING | bake WORLD [--out DIR] [PART] | pack WORLD OUT | tidy RECORDING OUT | instance NOTE RECORDING OUT | same DIR OTHER".to_string()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn look(path: &Path) -> Result<(), String> {
    let recording = rec::read(path)?;
    let minutes = recording.messages.last().map_or(0.0, |m| m.seconds / 60.0);
    println!("{minutes:.1} minutes, {} messages, made with {}", recording.messages.len(), recording.made_with);
    let mut connections: BTreeMap<u8, (usize, BTreeMap<(bool, Vec<u8>), usize>)> = BTreeMap::new();
    for m in &recording.messages {
        let found = connections.entry(m.connection).or_default();
        found.0 += 1;
        *found.1.entry((m.from_game, m.data[..m.data.len().min(4)].to_vec())).or_default() += 1;
    }
    for (number, (count, kinds)) in connections {
        println!("connection {number}: {count} messages");
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        for ((from_game, kind), count) in kinds.into_iter().take(8) {
            let hex: String = kind.iter().map(|b| format!("{b:02x}")).collect();
            println!("  {} {hex} x{count}", if from_game { "game  " } else { "server" });
        }
    }
    Ok(())
}

fn baked(world: &Path, rest: &[&str]) -> Result<(), String> {
    let (out, only) = match rest {
        ["--out", out, only @ ..] => (Some(Path::new(out)), only.first()),
        only => (None, only.first()),
    };
    let bake = bake::Bake::new(world, out);
    for (name, part) in bake::PARTS.iter().filter(|(name, _)| only.is_none_or(|only| only == name)) {
        part(&bake).map_err(|why| format!("{name}: {why}"))?;
    }
    Ok(())
}

/// What goes into a download: recordings and the lists only the bake reads stay behind.
fn pack(world: &Path, out: &Path) -> Result<(), String> {
    baked(world, &["--out", &out.join("baked").to_string_lossy()])?;
    for name in server::data::LISTS {
        std::fs::copy(world.join(name), out.join(name)).map_err(|why| format!("{name}: {why}"))?;
    }
    println!("{} lists", server::data::LISTS.len());
    Ok(())
}

fn unpacked(path: &Path) -> Result<Vec<u8>, String> {
    let data = std::fs::read(path).map_err(|why| format!("{}: {why}", path.display()))?;
    if !data.starts_with(&[0x1f, 0x8b]) {
        return Ok(data);
    }
    let mut out = Vec::new();
    GzDecoder::new(&data[..]).read_to_end(&mut out).map_err(|why| format!("{}: {why}", path.display()))?;
    Ok(out)
}

fn same(one: &Path, other: &Path) -> Result<(), String> {
    let names = |folder: &Path| -> Result<Vec<String>, String> {
        let found = std::fs::read_dir(folder).map_err(|why| format!("{}: {why}", folder.display()))?;
        let mut names: Vec<String> = found.flatten().filter(|f| f.path().is_file()).map(|f| f.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        Ok(names)
    };
    let (mine, theirs) = (names(one)?, names(other)?);
    let mut wrong = 0;
    for name in &mine {
        if !theirs.contains(name) {
            println!("{name:28} only in {}", one.display());
            continue;
        }
        let (a, b) = (unpacked(&one.join(name))?, unpacked(&other.join(name))?);
        // A list may be written with its names in another order, or a number in another way, and say the same.
        let value = |data: &[u8]| serde_json::from_slice::<serde_json::Value>(data).ok();
        if a == b {
            println!("{name:28} the same");
        } else if name.contains(".json") && value(&a).is_some() && value(&a) == value(&b) {
            println!("{name:28} says the same");
        } else {
            wrong += 1;
            let at = a.iter().zip(&b).position(|(a, b)| a != b).unwrap_or(a.len().min(b.len()));
            println!("{name:28} DIFFERENT from byte {at} ({} and {} bytes)", a.len(), b.len());
        }
    }
    if wrong == 0 { Ok(()) } else { Err(format!("{wrong} files differ.")) }
}
