//! Works out once what the server needs from the recordings and writes it into `baked/` in the world folder, so the
//! server starts at once and has no code that reads recordings.
//!
//! Every part writes its own files; `PARTS` names them.
use crate::{exchanges, rec};
use flate2::{write::GzEncoder, Compression};
use std::io::Write;
use std::path::{Path, PathBuf};

/// The recording the login and the first steps in the game are taken from, and its two connections.
pub const FIRST: &str = "ship.dcuorec.gz";
pub const LOGIN: &str = "69.174.192.125:7778";
pub const GAME: &str = "69.174.192.132:11014";

pub struct Bake {
    pub world: PathBuf,
    pub out: PathBuf,
}

pub type Part = (&'static str, fn(&Bake) -> Result<(), String>);

pub const PARTS: &[Part] = &[("login", login), ("game", game), ("join-settings", crate::small::join_settings), ("queue", crate::small::queue), ("areas", crate::zones::areas), ("area", crate::area::areas), ("lookups", crate::lookups::library), ("definitions", crate::definitions::bake), ("powers", crate::sets::bake), ("casts", crate::casts::bake), ("creator", crate::creator::bake)];


impl Bake {
    pub fn new(world: &Path, out: Option<&Path>) -> Self {
        Self { world: world.to_path_buf(), out: out.map_or_else(|| world.join("baked"), Path::to_path_buf) }
    }

    /// Always the same bytes for the same content, so the download list only changes when the world does.
    pub fn write(&self, name: &str, data: &[u8]) -> Result<(), String> {
        let packed = if name.ends_with(".gz") {
            let mut gz = GzEncoder::new(Vec::new(), Compression::best());
            gz.write_all(data).and_then(|_| gz.finish()).map_err(|why| format!("{name}: {why}"))?
        } else {
            data.to_vec()
        };
        std::fs::create_dir_all(&self.out).and_then(|_| std::fs::write(self.out.join(name), &packed)).map_err(|why| format!("{name}: {why}"))?;
        println!("{name:28} {:>10} bytes", packed.len());
        Ok(())
    }

    pub fn connection(&self, recording: &str, address: &str) -> Result<Vec<(bool, Vec<u8>)>, String> {
        rec::connection(&self.world, recording, address)
    }
}

fn login(bake: &Bake) -> Result<(), String> {
    let messages = bake.connection(FIRST, LOGIN)?;
    bake.write("login.bin.gz", &exchanges::bytes(&exchanges::session(&messages), &exchanges::from(&messages)))
}

fn game(bake: &Bake) -> Result<(), String> {
    let messages = bake.connection(FIRST, GAME)?;
    bake.write("game.bin.gz", &exchanges::bytes(&exchanges::session(&messages), &exchanges::from(&messages)))
}
