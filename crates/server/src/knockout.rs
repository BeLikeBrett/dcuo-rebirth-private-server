//! Getting knocked out, and getting back up at a rally point. One was recorded: health 0, part 37 says you're down
//! and since when, the game shows its own screen, asks when you want back in, and the server stands you up. Where is
//! not from that one recording: it's the closest rally point of the map, or in a mission the last one you reached.
//! `rally-points.json` has the game's own list.
use crate::codec::Write;
use crate::conn::Conn;
use crate::store::{Location, Pool, Store};
use crate::{avatar, data, scene};
use serde::Deserialize;
use std::collections::HashMap;

/// The game wants back up.
pub const UP: u32 = 0x100e_0042;
const PLACE: u32 = 0x100e_0043;
const STAND: u32 = 0x100e_014c;
const ARRIVED: u32 = 0x100e_00a6;
// Parts of the hero. STATE: 7 down since, 9 up since, 10 whether you are down.
const HEALTH: i32 = 8;
const STATE: i32 = 37;
const POINTS: i32 = 40;
/// As recorded: no longer busy with a move (15), the knocked-out state with its picture (25), and who may help you up (41).
const DOWN: [(i32, &str); 3] = [
    (15, "010000"),
    (25, "02023d00530420255f03000200000000004102001c151000000000000000000000091a0000008f0000ffffffff000059f411021e4454455354554949434f4e533737362f54455354554949434f4e53373736000000004102001c151000000000000000000000091b0000008f0000ffffffff000059f411021e4454455354554949434f4e533737362f54455354554949434f4e5337373600"),
    (41, "010100020000000000350300000000000000010025000000040000000000020000007c00000000008f0000101261ffffffff00101010616100000000000000000000350300000000000000020025000000040000000000020000007d00000000008f0000101261ffffffff00101010616100000000000000"),
];
const BACK: [(i32, &str); 3] = [(15, "010000"), (25, "0103000200000000000304000000000003040000"), (41, "0101000200000000000904000000000000000100000009040000000000000002")];

#[derive(Deserialize)]
struct Point {
    id: String,
    at: [f64; 3],
    name: Option<String>,
    /// The step of the map's story that unlocks it.
    step: Option<i64>,
}

#[derive(Deserialize)]
struct File {
    maps: HashMap<String, Vec<Point>>,
}

world! {
    static RALLY: File = "rally-points.json";
}

fn floats(place: [f64; 3]) -> Vec<u8> {
    place.iter().flat_map(|part| (*part as f32).to_be_bytes()).collect()
}

fn tell(store: &Store, part: i32, data: Vec<u8>) -> Vec<u8> {
    avatar::change(avatar::key(&store.character(2)), part, data)
}

/// The name of where you are now, across the screen.
fn arrived(name: &str) -> Vec<u8> {
    let mut out = ARRIVED.to_be_bytes().to_vec();
    out.extend_from_slice(&[0, 0, 0x12]);
    out.unsigned(name.len() as u32);
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(&[0, 0x11, 0, 0, 0, 5, 0x10, 0, 0, 0]);
    out
}

/// The rally points that count now: all of a city's, in a mission the last one reached. `prefix` names the tables of
/// the map's scene.
fn open(store: &Store, location: &Location, prefix: Option<&str>) -> Vec<&'static Point> {
    let map: String = location.map.iter().map(|byte| *byte as char).collect();
    let points: Vec<&Point> = RALLY.maps.get(&map).into_iter().flatten().collect();
    if points.iter().all(|point| point.step.is_none()) {
        return points;
    }
    let step = scene::current_step(store, prefix.unwrap_or("ship"));
    points.into_iter().rfind(|point| point.step.unwrap_or(0) <= step).into_iter().collect()
}

/// Every tick: the map's rally points when they changed, and going down when the health is gone.
pub fn tick(store: &Store, conn: &mut Conn, prefix: Option<&str>) -> Vec<Vec<u8>> {
    let Some(location) = conn.location.clone() else { return Vec::new() };
    let (points, mut out) = (open(store, &location, prefix), Vec::new());
    let told = (location.map.clone(), points.iter().map(|point| point.id.clone()).collect::<Vec<_>>());
    if !points.is_empty() && conn.rally.as_ref() != Some(&told) {
        conn.rally = Some(told);
        let mut list = vec![1, 0];
        list.extend_from_slice(&(points.len() as u16).to_be_bytes());
        list.extend_from_slice(&[0, 0]);
        for point in &points {
            list.extend(data::hex(&format!("0000002c0300000000{}002c0000121b", point.id)));
            list.extend_from_slice(b"Rally Point\0");
            list.extend(floats(point.at));
            list.extend(data::hex(&point.id));
            list.push(1);
        }
        out.push(tell(store, POINTS, list));
    }
    if store.vitals().current != 0 || conn.down.as_ref() == Some(&location.map) {
        return out;
    }
    conn.down = Some(location.map);
    eprintln!("    knocked out");
    let mut since = vec![2, 7];
    since.signed(conn.input_tick.unwrap_or(0) as i32).raw(&[10, 1]);
    out.extend([tell(store, HEALTH, [&[1, 3][..], &[0; 8]].concat()), tell(store, STATE, since), tell(store, STATE, vec![1, 3, 1])]);
    out.extend(DOWN.iter().map(|(part, hex)| tell(store, *part, data::hex(hex))));
    out
}

/// The game wants back up: at the closest rally point that counts, or right here on a map without any.
pub fn up(store: &Store, conn: &mut Conn, prefix: Option<&str>) -> Vec<Vec<u8>> {
    let (now, Some(location)) = (store.vitals(), conn.location.clone()) else { return Vec::new() };
    if now.current != 0 {
        return Vec::new();
    }
    let here = location.at.map(|bits| f64::from(f32::from_bits(bits)));
    let far = |point: &&Point| point.at.iter().zip(here).map(|(a, b)| (a - b) * (a - b)).sum::<f64>();
    let best = open(store, &location, prefix).into_iter().min_by(|a, b| far(a).total_cmp(&far(b)));
    let (at, name) = best.map_or((here, None), |point| (point.at, point.name.as_deref()));
    let stood = Location { at: at.map(|part| (part as f32).to_bits()), ..location };
    if !stood.valid() {
        return Vec::new();
    }
    let facing: Vec<u8> = stood.facing.iter().flat_map(|part| part.to_be_bytes()).collect();
    store.save_location(&stood);
    store.save_vitals(Pool { current: now.maximum, maximum: now.maximum });
    (conn.location, conn.down, conn.health_sent) = (Some(stood), None, Some((now.maximum, now.maximum)));
    match name {
        Some(name) => eprintln!("    back up at {name}"),
        None => eprintln!("    back up at {at:?}"),
    }
    let mut since = vec![2, 9];
    since.signed(conn.input_tick.unwrap_or(0) as i32).raw(&[10, 0]);
    let mut out = vec![
        [&STAND.to_be_bytes()[..], &floats(at), &facing, &[0; 12], &[0x11, 0x61, 0, 1]].concat(),
        [&PLACE.to_be_bytes()[..], &floats(at), &facing, &[0]].concat(),
        tell(store, HEALTH, avatar::health(Pool { current: now.maximum, maximum: now.maximum })),
        tell(store, STATE, since),
    ];
    out.extend(BACK.iter().map(|(part, hex)| tell(store, *part, data::hex(hex))));
    out.extend(name.map(arrived));
    out
}
