//! The server's side of the in-game developer menu (F9).
//!
//! The menu sends one JSON object per line to a port on this computer only. Commands run on the game's own clock, for
//! the player who is in the world, and every one is answered with the state the menu shows. Nothing here runs unless
//! somebody uses the menu.
//!
//! ```text
//! {"do": "state"}                              only look
//! {"do": "warp", "place": "metropolis"}        one of `characters::PLACES`
//! {"do": "goto", "spot": "name"}               a spot saved with {"do": "save", "spot": "name"}; "forget" drops it
//! {"do": "god" | "power" | "cooldowns", "on": true}
//! {"do": "heal"}
//! {"do": "level", "to": 12}
//! {"do": "scene", "step": 0}                   restart the current scene, or start it from a later step
//! {"do": "normal"}                             everything as it was before the menu first changed this hero
//! ```
use crate::areas::Areas;
use crate::characters::{self, PLACES};
use crate::conn::Conn;
use crate::store::{Location, Pool, Store};
use crate::avatar;
use serde_json::{json, Map, Value as Json};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

pub const PORT: u16 = 20790;
const SHIP: &[u8] = b"PLAYROOMS/MPYR0334/MPYR0334";
const TOGGLES: [&str; 3] = ["god", "power", "cooldowns"];
/// What a hero wouldn't have done by playing.
const CHANGES: [&str; 4] = ["level", "warp", "goto", "scene"];

/// The scripted stories of the maps, as far as the menu moves around in them.
pub trait Stories {
    /// (the step the hero is at, how many there are) on a map with a story.
    fn progress(&self, map: &[u8]) -> Option<(i64, usize)>;
    /// Starts the story of a map over, or from a later step with everything before it done. Answers with where the
    /// player stood when that step began in the recording; None: the map's own start.
    fn restart(&mut self, map: &[u8], step: i64) -> Result<Option<[f64; 3]>, String>;
    /// Drops what was still waiting to be sent to the game.
    fn clear(&mut self);
}

type Listeners = Arc<Mutex<Vec<TcpStream>>>;

pub struct Menu {
    store: Rc<Store>,
    waiting: Receiver<Map<String, Json>>,
    /// Kept so the channel stays open when no port is: then nothing ever waits.
    _commands: Sender<Map<String, Json>>,
    listeners: Listeners,
    on: [bool; 3],
}

fn bits(place: [f64; 3]) -> [u32; 3] {
    place.map(|value| (value as f32).to_bits())
}

fn floats(place: [u32; 3]) -> [f64; 3] {
    place.map(|bits| f64::from(f32::from_bits(bits)))
}

/// One menu that connected: its lines are commands, and from its first one on it hears every answer.
fn serve(client: TcpStream, commands: Sender<Map<String, Json>>, listeners: Listeners) {
    let Ok(lines) = client.try_clone() else { return };
    let mut listening = false;
    for line in BufReader::new(lines).lines() {
        // Anything else, such as a web page trying its luck, is hung up on.
        let Some(command) = line.ok().and_then(|line| serde_json::from_str::<Map<String, Json>>(&line).ok()) else { break };
        if !listening {
            let (Ok(mut all), Ok(copy)) = (listeners.lock(), client.try_clone()) else { break };
            all.push(copy);
            listening = true;
        }
        if commands.send(command).is_err() {
            break;
        }
    }
    let _ = client.shutdown(std::net::Shutdown::Both);
}

impl Menu {
    pub fn new(store: Rc<Store>) -> Self {
        store.tables(&[("dev_spot", "(name TEXT PRIMARY KEY, map BLOB NOT NULL, x REAL, y REAL, z REAL, fx REAL, fy REAL, fz REAL)")]);
        let (commands, waiting) = channel();
        Self { store, waiting, _commands: commands, listeners: Listeners::default(), on: [false; 3] }
    }

    /// Opens the port. Without this the menu has nobody to listen to.
    pub fn open(&mut self) -> std::io::Result<()> {
        let server = TcpListener::bind(("127.0.0.1", PORT))?;
        let (commands, listeners) = (self._commands.clone(), self.listeners.clone());
        std::thread::spawn(move || {
            for client in server.incoming().flatten() {
                let (commands, listeners) = (commands.clone(), listeners.clone());
                std::thread::spawn(move || serve(client, commands, listeners));
            }
        });
        Ok(())
    }

    fn answer(&self, reply: &Json) {
        let Ok(mut listeners) = self.listeners.lock() else { return };
        let line = format!("{reply}\n");
        listeners.retain_mut(|client| client.write_all(line.as_bytes()).is_ok());
    }

    /// Runs what is waiting and keeps the switches up. Returns messages for the player.
    pub fn tick(&mut self, conn: &mut Conn, areas: &Areas, stories: &mut dyn Stories) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        while let Ok(command) = self.waiting.try_recv() {
            let error = match self.run(conn, &command, areas, stories) {
                Ok(messages) => {
                    out.extend(messages);
                    Json::Null
                }
                Err(why) => {
                    eprintln!("    dev menu: {:?} refused: {why}", command.get("do"));
                    json!(why)
                }
            };
            let mut state = self.state(conn, stories);
            state.insert("error".into(), error);
            self.answer(&Json::Object(state));
        }
        if self.on[0] {
            self.heal();
        }
        if self.on[1] {
            self.fill();
        }
        if self.on[2] {
            self.store.run("DELETE FROM ability_cooldown WHERE slot=?", [self.store.slot()]);
        }
        out
    }

    fn heal(&self) {
        let now = self.store.vitals();
        if now.current < now.maximum {
            self.store.save_vitals(Pool { current: now.maximum, maximum: now.maximum });
        }
    }

    fn fill(&self) {
        let pool = self.store.power();
        if pool.current < pool.maximum {
            self.store.save_power(Pool { current: pool.maximum, maximum: pool.maximum });
        }
    }

    fn run(&mut self, conn: &mut Conn, command: &Map<String, Json>, areas: &Areas, stories: &mut dyn Stories) -> Result<Vec<Vec<u8>>, String> {
        let what = command.get("do").and_then(Json::as_str).unwrap_or_default();
        if what == "state" {
            return Ok(Vec::new());
        }
        eprintln!("    dev menu: {}", Json::Object(command.clone()));
        let (store, slot) = (self.store.clone(), self.store.slot());
        if CHANGES.contains(&what) && !characters::is_testing(&store, slot) {
            if let Some(location) = &conn.location {
                store.save_location(location);
            }
            characters::remember(&store, slot);
        }
        let text = |name: &str| command.get(name).and_then(Json::as_str).ok_or(format!("the command needs \"{name}\""));
        if let Some(switch) = TOGGLES.iter().position(|toggle| *toggle == what) {
            self.on[switch] = command.get("on").and_then(Json::as_bool).ok_or("the command needs \"on\"")?;
            return Ok(Vec::new());
        }
        match what {
            "heal" => {
                self.heal();
                let pool = store.power();
                store.save_power(Pool { current: pool.maximum, maximum: pool.maximum });
            }
            "level" => {
                let level = command.get("to").and_then(Json::as_u64).filter(|level| (1..=30).contains(level)).ok_or("levels go from 1 to 30")?;
                store.set_level(level as u32).map_err(|why| format!("{why:?}"))?;
                return Ok(self.show_level(conn));
            }
            "warp" => {
                let place = PLACES.iter().find(|place| Some(place.0) == command.get("place").and_then(Json::as_str)).ok_or("there is no such place")?;
                let spot = place.3.map(|(at, facing)| {
                    let length = facing[0].hypot(facing[1]).hypot(facing[2]);
                    Location { map: place.2.as_bytes().to_vec(), at: bits(at), facing: bits(facing.map(|value| value / length)) }
                });
                return self.enter(conn, areas, place.2.as_bytes(), spot);
            }
            "save" => {
                let name: String = text("spot")?.trim().chars().take(40).collect();
                let here = conn.location.as_ref().filter(|_| !name.is_empty()).ok_or("the spot needs a name")?;
                let (at, facing) = (floats(here.at), floats(here.facing));
                store.run("INSERT OR REPLACE INTO dev_spot VALUES (?,?,?,?,?,?,?,?)", (&name, &here.map, at[0], at[1], at[2], facing[0], facing[1], facing[2]));
            }
            "forget" => drop(store.run("DELETE FROM dev_spot WHERE name=?", [text("spot")?])),
            "goto" => {
                let row = store.one::<(Vec<u8>, f64, f64, f64, f64, f64, f64)>("SELECT map,x,y,z,fx,fy,fz FROM dev_spot WHERE name=?", [text("spot")?]).ok_or("that spot is gone")?;
                let spot = Location { map: row.0.clone(), at: bits([row.1, row.2, row.3]), facing: bits([row.4, row.5, row.6]) };
                return self.enter(conn, areas, &row.0, Some(spot));
            }
            "scene" => {
                let here = conn.location.clone().ok_or("nobody is in the world")?;
                let step = command.get("step").map_or(Some(0), Json::as_i64).ok_or("there is no such step")?;
                let spot = stories.restart(&here.map, step)?;
                return self.enter(conn, areas, &here.map, spot.map(|at| Location { map: here.map.clone(), at: bits(at), facing: here.facing }));
            }
            "normal" => {
                characters::back_to_normal(&store, slot).map_err(|_| "the dev menu has not changed this character")?;
                self.on = [false; 3];
                stories.clear();
                let back = store.location();
                return self.enter(conn, areas, &back.as_ref().map_or(SHIP.to_vec(), |location| location.map.clone()), back);
            }
            other => return Err(format!("unknown command '{other}'")),
        }
        Ok(Vec::new())
    }

    /// Tells the game about a new level without opening the map again.
    fn show_level(&self, conn: &mut Conn) -> Vec<Vec<u8>> {
        let (record, xp, health) = (self.store.character(2), self.store.rewards().xp, self.store.vitals());
        (conn.xp_sent, conn.health_sent) = (Some(xp), Some((health.current, health.maximum)));
        let key = avatar::key(&record);
        vec![avatar::change(key, 24, avatar::experience(xp)), avatar::change(key, 46, avatar::level(record.level.0)), avatar::change(key, 8, avatar::health(health))]
    }

    /// Opens a map for the player, standing at `spot`, or at the map's own start.
    fn enter(&self, conn: &mut Conn, areas: &Areas, map: &[u8], spot: Option<Location>) -> Result<Vec<Vec<u8>>, String> {
        if areas.open(map).is_none() {
            return Err("that area is not loaded".into());
        }
        Ok(areas.travel(&self.store, conn, map, spot))
    }

    fn state(&self, conn: &Conn, stories: &dyn Stories) -> Map<String, Json> {
        let (store, here) = (&self.store, conn.location.as_ref());
        let (record, health, power) = (store.character(2), store.vitals(), store.power());
        let map: String = here.map_or(String::new(), |here| here.map.iter().map(|&byte| byte as char).collect());
        let progress = here.and_then(|here| stories.progress(&here.map));
        let state = json!({
            "name": String::from_utf8_lossy(&record.name), "level": record.level.0, "power_name": record.power_name().iter().map(|&byte| byte as char).collect::<String>(),
            "health": [health.current, health.maximum], "power": [power.current, power.maximum],
            "map_title": PLACES.iter().find(|place| here.is_some() && place.2 == map).map_or("Spot", |place| place.1), "map": map,
            "at": here.map(|here| floats(here.at).map(|value| (value * 100.).round() / 100.)),
            "testing": characters::is_testing(store, store.slot()),
            "on": {"god": self.on[0], "power": self.on[1], "cooldowns": self.on[2]},
            "places": PLACES.iter().map(|place| [place.0, place.1]).collect::<Vec<_>>(),
            "spots": store.rows::<(String,)>("SELECT name FROM dev_spot ORDER BY name", ()).into_iter().map(|row| row.0).collect::<Vec<_>>(),
            "step": progress.map(|progress| progress.0), "steps": progress.map_or(0, |progress| progress.1),
        });
        match state {
            Json::Object(state) => state,
            _ => Map::new(),
        }
    }
}
