//! The maps a hero can be sent to, and what was recorded on the way into each: `areas.json` and one `scope-N.bin.gz`
//! for each map. A recording of the game connection holds, for every map its player went to, the message that names
//! the map and the start (`Begin`) and the one that names the area's own server and the map's edges (`Zone`). The
//! first recording gives the first map; `zones.json` in the world folder adds maps out of other recordings.
use crate::bake::{Bake, FIRST, GAME};
use crate::exchanges::{self, Exchanges};
use crate::lists;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use server::codec::Read;
use server::interest::Appear;
use server::part::Part;
use server::wire;
use server::zone::{self, Begin, Zone};

/// The first area's own port. Every further area gets the next one, in the order of `zones.json`.
pub const FIRST_PORT: u16 = 20900;
/// Where a new hero starts: Brainiac's ship.
pub const TUTORIAL: &[u8] = server::ship_story::MAP;
/// The answer that lists the teleporter's destinations.
const WARP_TARGETS: u32 = 0x100e_00fa;
/// The hero's own body, as the game connection sends it.
const OWN_BODY: u32 = 0x1005_0003;
const MOVEMENT: i32 = 2;
const PLACE: u8 = 22;

/// One line of `zones.json`: a map taken from another recording.
#[derive(Deserialize)]
pub struct Extra {
    /// The recording, and in it the game server the map was entered on.
    pub capture: String,
    pub game_peer: String,
    pub map: String,
    /// Another map name to serve it under.
    #[serde(rename = "as")]
    pub served_as: Option<String>,
    pub spawn: Option<[f32; 3]>,
    pub facing: Option<[f32; 3]>,
    /// The map's lowest and highest corner.
    pub bounds: Option<[[f32; 3]; 2]>,
    /// The official area server whose recorded connection says who and what is there.
    pub interest_peer: Option<String>,
    pub interest_capture: Option<String>,
    /// Settings for the area, as `DCUO_INSTANCE_SCRIPT`: the file with the instance's story.
    #[serde(default)]
    pub world_env: Map<String, Value>,
}

pub fn extras(bake: &Bake) -> Result<Vec<Extra>, String> {
    lists::read(&bake.world, "zones.json")
}

pub struct Area {
    pub map: Vec<u8>,
    begin: Begin,
    zone: Option<Zone>,
    /// The official area server it was recorded from.
    peer: Option<String>,
    port: u16,
    /// Its number for the teleporter, when known.
    target: Option<u32>,
    /// Which of the scopes was recorded while the player was in it.
    scope: Option<usize>,
    /// The recording its area server is made from. None: the first one.
    capture: Option<String>,
    env: Map<String, Value>,
}

/// The map a door or teleporter was used on, and the request that named it.
type Used = (Vec<u8>, Vec<u8>);
/// A door or teleporter that was used on a map, as the game named it, and the area it led to.
type Ways = Vec<(Vec<u8>, Vec<(Vec<u8>, usize)>)>;

#[derive(Default)]
struct Director {
    areas: Vec<Area>,
    scopes: Vec<Exchanges>,
    /// Teleporter destinations by the name the game shows.
    names: Vec<(String, u32)>,
    exits: Ways,
    accepts: Ways,
}

fn way<'a>(ways: &'a mut Ways, map: &[u8], request: &[u8]) -> Option<&'a mut usize> {
    let at = ways.iter().position(|(from, _)| from == map).unwrap_or_else(|| {
        ways.push((map.to_vec(), Vec::new()));
        ways.len() - 1
    });
    ways[at].1.iter_mut().find(|(known, _)| known == request).map(|found| &mut found.1)
}

fn add(ways: &mut Ways, map: &[u8], request: Vec<u8>, area: usize) {
    if let Some((_, list)) = ways.iter_mut().find(|(from, _)| from == map) {
        list.push((request, area));
    }
}

/// The strings in a message that are readable text: where each length starts, and the text.
fn strings(message: &[u8]) -> Vec<(usize, &[u8])> {
    let (mut out, mut at) = (Vec::new(), 4);
    while at < message.len() {
        let mut r = Read::new(&message[at..]);
        let found = r.text().filter(|text| text.len() >= 2 && text.iter().all(|b| (32..127).contains(b)));
        match found {
            Some(text) => {
                out.push((at, text));
                at = message.len() - r.rest.len();
            }
            None => at += 1,
        }
    }
    out
}

/// Name and number of every destination in the teleporter's list. Each entry is: the number, ten bytes nobody has
/// read yet, the byte 0x12, the name.
fn warp_targets(message: &[u8]) -> Vec<(String, u32)> {
    let named = strings(message).into_iter().filter(|&(at, text)| at >= 19 && message[at - 1] == 0x12 && !text.contains(&b'/'));
    named.map(|(at, text)| (lists::text(text), u32::from_be_bytes([message[at - 15], message[at - 14], message[at - 13], message[at - 12]]))).collect()
}

/// Moves a map's "done loading" answer to the front of the answers to the game's first "done loading". An answer
/// goes with the last thing the game said, so when the game said something else before it came it sits elsewhere,
/// and a later visit to the map would never get it.
fn pair_done_loading(mut found: Exchanges) -> Exchanges {
    let head = |message: &[u8]| wire::kind(message);
    let Some(loaded) = found.iter().position(|(kind, times)| head(kind) == zone::LOADED && !times.is_empty()) else {
        return found;
    };
    if found[loaded].1[0].1.iter().any(|answer| head(answer) == zone::LOADED_ANSWER) {
        return found;
    }
    for kind in 0..found.len() {
        for time in 0..found[kind].1.len() {
            if let Some(at) = found[kind].1[time].1.iter().position(|answer| head(answer) == zone::LOADED_ANSWER) {
                let answer = found[kind].1[time].1.remove(at);
                found[loaded].1[0].1.insert(0, answer);
                return found;
            }
        }
    }
    found
}

impl Director {
    fn by_map(&self, map: &[u8]) -> Option<usize> {
        self.areas.iter().position(|area| area.map == map)
    }

    /// Reads one recorded game connection. `recording` is its name, for complaints.
    fn read(messages: &[(bool, Vec<u8>)], recording: &str) -> Result<Self, String> {
        let mut out = Self::default();
        // A door or teleporter use names the thing used, so the request as it was recorded tells the exit.
        let (mut trigger, mut accepted) = (None::<Used>, None::<Used>);
        // The teleporter destination asked for, and where in the recording that was.
        let mut pending: Option<(u32, usize)> = None;
        let (mut start, mut current) = (0, None::<usize>);
        let mut epochs = Vec::new();
        for (index, (from_game, plain)) in messages.iter().enumerate() {
            let kind = wire::kind(plain);
            match (*from_game, kind, current) {
                (true, zone::USE, Some(now)) => {
                    let used = wire::open::<zone::Use>(kind, plain).ok_or_else(|| format!("{recording}: a use of a door can't be read."))?;
                    trigger = Some((out.areas[now].map.clone(), wire::message(kind, &used)));
                }
                (true, zone::EXIT, Some(now)) => {
                    let used = wire::open::<zone::Exit>(kind, plain).ok_or_else(|| format!("{recording}: a use of a teleporter can't be read."))?;
                    trigger = Some((out.areas[now].map.clone(), wire::message(kind, &used)));
                }
                // A door used afterwards must not replace this: the official server was preparing the instance.
                (true, zone::ACCEPT_INSTANCE, Some(now)) => accepted = Some((out.areas[now].map.clone(), plain.clone())),
                (true, zone::WARP, _) => {
                    let warp = wire::open::<zone::Warp>(kind, plain).ok_or_else(|| format!("{recording}: a teleporter request can't be read."))?;
                    (pending, trigger, accepted) = (Some((warp.target, index)), None, None);
                }
                (false, zone::BEGIN, _) => {
                    let begin = wire::open::<Begin>(kind, plain).filter(|begin| wire::message(kind, begin) == *plain);
                    let begin = begin.ok_or_else(|| format!("{recording}: the way into a map can't be read and written back the same."))?;
                    let area = out.by_map(&begin.map).unwrap_or_else(|| {
                        let port = FIRST_PORT + out.areas.len() as u16;
                        out.areas.push(Area { map: begin.map.clone(), begin, zone: None, peer: None, port, target: None, scope: None, capture: None, env: Map::new() });
                        out.areas.len() - 1
                    });
                    if let Some(before) = current {
                        // What was recorded in a map starts at the teleporter request that led there.
                        let cut = pending.map_or(index, |(_, asked)| asked);
                        epochs.push((before, start, cut));
                        start = cut;
                    }
                    current = Some(area);
                    if let Some((target, _)) = pending.take() {
                        out.areas[area].target = Some(target);
                    } else if let (Some((from, request)), None) = (&trigger, &accepted) {
                        if way(&mut out.exits, from, request).is_none() {
                            add(&mut out.exits, from, request.clone(), area);
                        }
                    }
                    if let Some((from, request)) = accepted.take() {
                        match way(&mut out.accepts, &from, &request) {
                            Some(known) => *known = area,
                            None => add(&mut out.accepts, &from, request, area),
                        }
                    }
                    trigger = None;
                }
                (false, zone::ZONE, _) => {
                    let details = wire::open::<Zone>(kind, plain).filter(|details| wire::message(kind, details) == *plain);
                    let details = details.ok_or_else(|| format!("{recording}: a map's details can't be read and written back the same."))?;
                    if let Some(area) = out.by_map(&details.map).filter(|&area| out.areas[area].zone.is_none()) {
                        out.areas[area].peer = Some(format!("{}:{}", lists::text(&details.host), details.port));
                        out.areas[area].zone = Some(details);
                    }
                }
                (false, WARP_TARGETS, _) => {
                    for (name, number) in warp_targets(plain) {
                        match out.names.iter_mut().find(|known| known.0 == name) {
                            Some(known) => known.1 = number,
                            None => out.names.push((name, number)),
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(last) = current {
            epochs.push((last, start, messages.len()));
        }
        // Each map is served from what was recorded inside it the first time: what the official server sent there
        // is only right there.
        for (area, start, end) in epochs {
            if out.areas[area].scope.is_none() {
                out.scopes.push(pair_done_loading(exchanges::from(messages.get(start..end).unwrap_or(&[]))));
                out.areas[area].scope = Some(out.scopes.len() - 1);
            }
        }
        Ok(out)
    }

    /// A map entered at login has no recorded teleporter request. Its number is the one of the destination that is
    /// called like the first part of the map's name.
    fn number(&mut self) {
        for area in self.areas.iter_mut().filter(|area| area.target.is_none()) {
            let first = lists::text(area.map.split(|&b| b == b'/').next().unwrap_or(&[])).to_lowercase();
            area.target = self.names.iter().find(|(name, _)| name.to_lowercase() == first).map(|found| found.1);
        }
    }

    /// The maps of `zones.json`, each from the recording it names.
    fn add_extras(&mut self, bake: &Bake) -> Result<(), String> {
        for entry in extras(bake)? {
            let mut source = Self::read(&bake.connection(&entry.capture, &entry.game_peer)?, &entry.capture)?;
            source.number();
            let recorded = source.by_map(&lists::bytes(&entry.map)).filter(|&area| source.areas[area].zone.is_some());
            let template = &source.areas[recorded.ok_or_else(|| format!("zones.json: {} was not entered in {}.", entry.map, entry.capture))?];
            let map = lists::bytes(entry.served_as.as_ref().unwrap_or(&entry.map));
            if self.by_map(&map).is_some() {
                continue;
            }
            let (mut begin, mut zone) = (template.begin.clone(), template.zone.clone());
            begin.map.clone_from(&map);
            if let Some(zone) = &mut zone {
                zone.map.clone_from(&map);
                if let Some(spawn) = entry.spawn {
                    begin.start.at = spawn.map(f32::to_bits);
                    begin.start.facing = entry.facing.unwrap_or([1.0, 0.0, 0.0]).map(f32::to_bits);
                    (zone.start.at, zone.start.facing) = (begin.start.at, begin.start.facing);
                }
                if let Some([low, high]) = entry.bounds {
                    (zone.low, zone.high) = (low.map(f32::to_bits), high.map(f32::to_bits));
                }
            }
            let scope = template.scope.map(|scope| {
                self.scopes.push(std::mem::take(&mut source.scopes[scope]));
                self.scopes.len() - 1
            });
            self.areas.push(Area {
                map, begin, zone, peer: entry.interest_peer.or_else(|| template.peer.clone()), port: FIRST_PORT + self.areas.len() as u16, target: template.target, scope,
                capture: Some(entry.interest_capture.unwrap_or(entry.capture)), env: entry.world_env,
            });
        }
        Ok(())
    }
}

/// Where the recorded player first stood on the ship. The way into that map says "nowhere", but the player's own
/// body, as the official server first sent it, has the place.
fn spawn(messages: &[(bool, Vec<u8>)]) -> Result<[u32; 3], String> {
    for (_, plain) in messages.iter().filter(|(from_game, plain)| !from_game && wire::kind(plain) == OWN_BODY) {
        let mut r = Read::new(&plain[4..]);
        let Some(body) = Appear::read(&mut r).filter(|_| r.rest.is_empty()) else {
            continue;
        };
        let place = body.part(MOVEMENT).and_then(|part| Part::read(MOVEMENT, part)).and_then(|part| part.get(PLACE)).and_then(|mut place| Some([place.u32()?, place.u32()?, place.u32()?]));
        let real = |bits: &[u32; 3]| bits.iter().all(|&v| f32::from_bits(v).is_finite()) && bits.iter().any(|&v| f32::from_bits(v) != 0.0);
        if let Some(bits) = place.filter(real) {
            return Ok(bits);
        }
    }
    Err(format!("{FIRST} does not say where its player started."))
}

/// A connection of a recording: who said it (the game?), and what.
type Messages = Vec<(bool, Vec<u8>)>;

fn director(bake: &Bake) -> Result<(Director, Messages), String> {
    let messages = bake.connection(FIRST, GAME)?;
    let mut director = Director::read(&messages, FIRST)?;
    if !director.areas.is_empty() {
        director.add_extras(bake)?;
    }
    director.number();
    Ok((director, messages))
}

/// Everything the official server was recorded answering on the game's connection: all of the first recording, then
/// what came on the way into each map.
pub fn recorded(bake: &Bake) -> Result<Vec<Exchanges>, String> {
    let (director, messages) = director(bake)?;
    Ok(std::iter::once(exchanges::from(&messages)).chain(director.scopes).collect())
}

pub fn areas(bake: &Bake) -> Result<(), String> {
    let (director, messages) = director(bake)?;
    for (number, scope) in director.scopes.iter().enumerate() {
        bake.write(&format!("scope-{number}.bin.gz"), &exchanges::bytes(&[], scope))?;
    }
    // A body for the hero from any map's "done loading" answers. A map first recorded in the middle of a session
    // has none, and a game that logs in straight into it still needs one.
    let has_avatar = director.scopes.iter().flatten().filter(|(kind, _)| wire::kind(kind) == zone::LOADED).any(|(_, times)| times.iter().any(|(_, answers)| answers.iter().any(|a| wire::kind(a) == OWN_BODY)));
    let areas: Vec<Value> = director.areas.iter().map(|area| json!({
        "map": lists::text(&area.map), "begin": lists::hexed(&wire::message(zone::BEGIN, &area.begin)), "zone": area.zone.as_ref().map(|z| lists::hexed(&wire::message(zone::ZONE, z))),
        "peer": area.peer, "port": area.port, "target": area.target, "scope": area.scope, "capture": area.capture, "env": area.env,
    })).collect();
    let ways = |ways: &Ways| -> Vec<Value> { ways.iter().flat_map(|(from, list)| list.iter().map(|(request, area)| json!([lists::text(from), lists::hexed(request), area]))).collect() };
    let names: Map<String, Value> = director.names.iter().map(|(name, number)| (name.clone(), Value::from(*number))).collect();
    let mut spawns = Map::new();
    spawns.insert(lists::text(TUTORIAL), json!(spawn(&messages)?));
    let file = json!({ "areas": areas, "names": names, "exits": ways(&director.exits), "accepts": ways(&director.accepts), "has_avatar": has_avatar, "spawns": spawns, "tutorial": lists::text(TUTORIAL) });
    bake.write("areas.json", file.to_string().as_bytes())
}

/// One area with a server of its own: the ship first, then every line of `zones.json`.
pub struct Served {
    pub map: String,
    pub capture: String,
    /// The official area server whose recorded connection says who and what is there.
    pub peer: String,
    pub port: u16,
    pub env: Map<String, Value>,
}

pub fn served(bake: &Bake) -> Result<Vec<Served>, String> {
    let connections: Map<String, Value> = lists::read(&bake.world, "connections.json")?;
    let short = FIRST.split('.').next().unwrap_or(FIRST);
    // The recorder numbers connections as they are made: login, the game server, and third the ship's own server.
    let ship = connections.get(short).and_then(Value::as_object).and_then(|peers| peers.iter().find(|(_, number)| number.as_u64() == Some(2)));
    let ship = ship.ok_or_else(|| format!("connections.json has no third connection for {short}."))?.0.clone();
    let mut out = vec![Served { map: lists::text(TUTORIAL), capture: FIRST.to_string(), peer: ship, port: FIRST_PORT, env: Map::new() }];
    for entry in extras(bake)? {
        let peer = entry.interest_peer.ok_or_else(|| format!("zones.json: {} has no interest_peer.", entry.map))?;
        out.push(Served { map: entry.map, capture: entry.capture, peer, port: FIRST_PORT + out.len() as u16, env: entry.world_env });
    }
    Ok(out)
}
