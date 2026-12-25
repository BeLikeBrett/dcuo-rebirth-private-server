//! Reading the lists of the world folder, and writing numbers and bytes the way the baked files hold them. A list
//! is written by whoever adds content, so a mistake in one is told with the file's name, never a crash.
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::path::Path;

pub fn read<T: DeserializeOwned>(world: &Path, name: &str) -> Result<T, String> {
    let data = std::fs::read(world.join(name)).map_err(|why| format!("{name}: {why}"))?;
    serde_json::from_slice(&data).map_err(|why| format!("{name}: {why}"))
}

/// Bytes that a list holds as hex digits. `name` says where, for the complaint.
pub fn hex(name: &str, text: &str) -> Result<Vec<u8>, String> {
    let digit = |d: u8| (d as char).to_digit(16).map(|d| d as u8);
    let pairs = text.as_bytes().chunks(2).map(|pair| Some(digit(pair[0])? << 4 | digit(*pair.get(1)?)?));
    pairs.collect::<Option<Vec<u8>>>().ok_or_else(|| format!("{name} has hex digits that are none."))
}

pub fn hexed(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Bytes as text, one letter for each byte: map names are written like that in every list.
pub fn text(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| char::from(byte)).collect()
}

pub fn bytes(text: &str) -> Vec<u8> {
    text.chars().map(|letter| letter as u8).collect()
}

/// A number with a fraction as the 64 bits of the float, so the server computes with exactly this one.
pub fn exact(value: f64) -> Value {
    Value::from(value.to_bits())
}

pub fn place(at: [f64; 3]) -> Value {
    Value::from(at.map(f64::to_bits).to_vec())
}

/// Three numbers of a list as a place.
pub fn place_in(name: &str, value: &Value) -> Result<[f64; 3], String> {
    let numbers = value.as_array().filter(|numbers| numbers.len() == 3).ok_or_else(|| format!("{name} has a place that is not three numbers."))?;
    let number = |at: usize| numbers[at].as_f64().ok_or_else(|| format!("{name} has a place that is not three numbers."));
    Ok([number(0)?, number(1)?, number(2)?])
}
