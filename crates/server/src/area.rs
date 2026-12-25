//! An area's own server: the connection a game keeps to the map its hero is on. It tells the game what stands and
//! moves there. The first time a game asks for the area's clock it gets the clock and everything that stands on the
//! map (`baked/area-PORT.bin.gz`, played by `replay`); after that, ten times a second, whatever the people of the map
//! did (`baked/area-PORT.json.gz` says who they are). The hero itself lives on the game server; the two only meet in
//! the player file.
use crate::conn::Conn;
use crate::replay::{self, Rules, Server};
use crate::ship::Debris;
use crate::store::Store;
use crate::world_push::{asked, tick_of, Push, Seen};
use crate::world_script;
use crate::{area_holds, city, data, entity, entity_cast, holds, instance, ship};
use std::collections::HashMap;
use std::rc::Rc;

/// What lives on the map.
enum Sort {
    /// Nobody of ours: only the hero's own powers are shown.
    Plain,
    Ship(Push, Debris),
    Instance(Push),
    City(Push, Vec<city::Thing>),
}

pub struct Area {
    store: Rc<Store>,
    map: Vec<u8>,
    sort: Sort,
    /// What each game connected here has been told.
    seen: HashMap<u32, Seen>,
}

/// One server for every area of the download, in the order of their ports.
pub fn servers(store: &Rc<Store>) -> Vec<(u16, Server<Area>)> {
    world_script::ports().into_iter().map(|port| {
        let (session, opening) = replay::load(&format!("baked/area-{port}.bin.gz"));
        (port, Server::new(session, opening, Area::new(store.clone(), port)))
    }).collect()
}

impl Area {
    fn new(store: Rc<Store>, port: u16) -> Self {
        let mut file = world_script::area(port);
        area_holds::ensure(&store);
        let script = |file: &mut world_script::Area| file.script.take().unwrap_or_else(|| panic!("The download is incomplete: area {port} has nobody in it."));
        let sort = match file.kind.as_str() {
            "ship" => {
                Sort::Ship(Push::new(store.clone(), script(&mut file), std::mem::take(&mut file.standing), false), Debris { keys: std::mem::take(&mut file.debris), companions: std::mem::take(&mut file.companions) })
            }
            "instance" => Sort::Instance(Push::new(store.clone(), script(&mut file), Vec::new(), false)),
            "city" => {
                let push = Push::new(store.clone(), script(&mut file), Vec::new(), true);
                city::ensure(&store);
                city::empty(&store);
                Sort::City(push, file.things.iter().map(|(key, at, command)| (*key, at.map(f64::from_bits), data::hex(command))).collect())
            }
            _ => Sort::Plain,
        };
        Self { store, map: file.map.into_bytes(), sort, seen: HashMap::new() }
    }
}

/// The hero's powers as everybody sees them, aimed at whoever of this map they were cast at.
fn casts(push: &Push, conn: &Conn, seen: &mut Seen) -> Vec<Vec<u8>> {
    // Somebody who just fell is no target any more, but still stands there on screen.
    let target = |ordinal: i64| push.roster().iter().rev().find(|standing| standing.ordinal == ordinal).map(|standing| standing.key).or_else(|| push.script.person(ordinal).map(|person| person.key));
    entity_cast::frames(&push.store, conn, &mut seen.casts, &target)
}

/// A map with a story, while the hero is on it.
fn scene(push: &mut Push, conn: &Conn, seen: &mut Seen, player: [f64; 3]) -> Vec<Vec<u8>> {
    if !seen.activated {
        // Who is placed on the map is there from the first tick: the game server may not have looked yet.
        seen.activated = true;
        push.script.activate(&push.store, 0);
    }
    let mut out = push.health(seen);
    out.extend(push.tick(conn, seen));
    out.extend(casts(push, conn, seen));
    out.extend(area_holds::tick(&push.store, &push.script, &mut seen.hold, tick_of(conn)));
    if !push.city {
        let walked = instance::escorts(&push.store, &push.script, seen, push.frame(conn));
        if !walked.is_empty() {
            out.push(entity::changes(&walked));
        }
        let objects = instance::objects(&push.store, &push.script, conn, seen, player);
        if !objects.is_empty() {
            out.push(entity::frame(&objects));
        }
    }
    out
}

impl Rules for Area {
    fn joined(&mut self, conn: &mut Conn) {
        self.seen.insert(conn.id, Seen::default());
    }

    fn left(&mut self, conn: &mut Conn) {
        self.seen.remove(&conn.id);
    }

    fn tick(&mut self, conn: &mut Conn) -> Vec<Vec<u8>> {
        let (store, seen) = (&*self.store, self.seen.entry(conn.id).or_default());
        // Where the hero stands, if it is on this map.
        let here = store.location().filter(|location| location.map == self.map).and_then(|_| holds::standing(store));
        match &mut self.sort {
            Sort::Plain => here.map_or_else(Vec::new, |_| entity_cast::frames(store, conn, &mut seen.casts, &|_| None)),
            Sort::Ship(push, debris) => {
                let mut out = Vec::new();
                if asked(conn) {
                    out.extend(area_holds::tick(store, &push.script, &mut seen.hold, tick_of(conn)));
                    out.extend(ship::tick(store, debris, conn, &mut seen.ship));
                    out.extend(push.health(seen));
                    out.extend(casts(push, conn, seen));
                }
                out.extend(push.tick(conn, seen));
                out
            }
            Sort::Instance(push) => here.map_or_else(Vec::new, |player| scene(push, conn, seen, player)),
            Sort::City(push, things) => {
                let Some(player) = here.filter(|_| asked(conn)) else { return Vec::new() };
                // The city brings its people in by who is near, not all at once like a ship.
                (seen.activated, seen.props_ready) = (true, true);
                let mut out = Vec::new();
                if city::look_due(seen) {
                    city::side(&mut push.script, store);
                    let frame = push.frame(conn);
                    out.extend(city::things(things, seen, player, frame));
                    out.extend(city::near(&push.script, store, seen, player, frame));
                }
                out.extend(scene(push, conn, seen, player));
                out
            }
        }
    }
}
