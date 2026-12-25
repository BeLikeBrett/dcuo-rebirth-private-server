//! The world folder: everything the server knows about the game, as files anybody can read and change.
use serde::de::DeserializeOwned;
use std::io::Read;
use std::path::PathBuf;
use std::sync::OnceLock;

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Where the files are. Only the first call counts.
pub fn set_folder(folder: PathBuf) {
    let _ = FOLDER.set(folder);
}

fn folder() -> &'static PathBuf {
    FOLDER.get_or_init(|| std::env::var_os("DCUO_WORLD").map_or_else(|| PathBuf::from("world"), PathBuf::from))
}

/// A file, unpacked if its name ends in `.gz`. A missing one stops what is going on, and the player is told.
pub fn bytes(name: &str) -> Vec<u8> {
    let path = folder().join(name);
    let raw = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}. The download is incomplete.", path.display()));
    if !name.ends_with(".gz") {
        return raw;
    }
    let mut out = Vec::new();
    flate2::read::MultiGzDecoder::new(&raw[..]).read_to_end(&mut out).unwrap_or_else(|e| panic!("{name}: {e}"));
    out
}

pub fn json<T: DeserializeOwned>(name: &str) -> T {
    serde_json::from_slice(&bytes(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Bytes written as hex digits.
pub fn hex(text: &str) -> Vec<u8> {
    text.as_bytes().chunks(2).map(|c| c.iter().fold(0, |v, d| v << 4 | (*d as char).to_digit(16).unwrap_or(0) as u8)).collect()
}

/// For fields of data files that hold hex digits: `#[serde(with = "crate::data::hexed")]`.
pub mod hexed {
    use serde::{Deserialize, Deserializer};
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        String::deserialize(d).map(|t| super::hex(&t))
    }
}

/// `world! { static NUMBERS: Vec<Row> = "level-numbers.json"; }` is read when it is first needed.
#[macro_export]
macro_rules! world {
    ($($(#[$about:meta])* $v:vis static $name:ident: $t:ty = $file:literal;)*) => { $(
        $(#[$about])* $v static $name: std::sync::LazyLock<$t> = std::sync::LazyLock::new(|| $crate::data::json($file));
    )* };
}

/// The lists the server reads from the world folder besides `baked/`: what a download needs. The test below keeps
/// this in step with the code.
pub const LISTS: &[&str] = &[
    "avatar-parts.json", "boxes.json", "city-fights.json", "combat-numbers.json", "combat-templates.json", "doors.json",
    "entity-names.json", "fire-numbers.json", "fixed-answers.json", "holds.json", "level-numbers.json", "missions.json",
    "npc-attacks.json", "power-lists.json", "public-menu-library.json", "rally-points.json", "shops.json", "starter-attributes.bin",
    "talks.json", "voice-subtitles.json", "welcome.json",
];

#[cfg(test)]
mod tests {
    /// Every list some file of the server names is in `LISTS`, and nothing else is.
    #[test]
    fn lists_are_the_ones_the_code_reads() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = std::collections::BTreeSet::new();
        for file in std::fs::read_dir(folder).unwrap().flatten() {
            let text = std::fs::read_to_string(file.path()).unwrap();
            // Only the code: this test and the list above name the lists too.
            let code = if file.file_name() == "data.rs" { text.split("pub const LISTS").next().unwrap() } else { &text };
            for word in code.split('"') {
                let plain = word.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
                if plain && [".json", ".bin", ".txt", ".json.gz", ".bin.gz"].iter().any(|end| word.len() > end.len() && word.ends_with(end)) {
                    found.insert(word.to_string());
                }
            }
        }
        assert_eq!(found.into_iter().collect::<Vec<_>>(), super::LISTS);
    }
}
