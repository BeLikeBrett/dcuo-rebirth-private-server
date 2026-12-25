//! What the server remembers about one connection of one game. A game has one to the login server, one to the game server
//! and one to the area it is in.
use crate::replay::Scope;
use crate::store::Location;
use std::collections::HashMap;
use std::rc::Rc;

pub struct Conn {
    pub port: u16,
    /// Which game: the port it sends from.
    pub id: u32,
    pub started: f64,
    /// How often each kind of request was answered from the recording.
    pub served: HashMap<u32, u32>,
    /// How far each recorded conversation has come.
    pub step: HashMap<u32, usize>,
    /// The recorded world clock answer this connection got, and when: later answers count on from it.
    pub anchor: Option<(i32, f64, u8)>,
    /// The part of the recording that answers while the hero is in one area.
    pub scope: Option<Rc<Scope>>,
    /// The session name the game gave itself: recorded answers carry the recorded one.
    pub session: Option<Vec<u8>>,

    // ---- on the game server
    /// Which area the hero is in or on its way to.
    pub area: Option<usize>,
    /// Counts the maps entered: what was sent for one visit is not owed to the next.
    pub visit: u64,
    pub location: Option<Location>,
    /// The map has finished loading. Before that the game still reports from the map it left.
    pub ready: bool,
    /// The game has been told about its own hero on this map.
    pub hero_sent: bool,
    pub moving: bool,
    /// The game's idea of the area's clock, from its last report.
    pub input_tick: Option<u32>,
    pub queue_step: u32,
    /// What the news last said about this hero.
    pub news: Option<crate::news::Seen>,
    /// The welcome messages went out for the hero that is on screen.
    pub welcomed: bool,
    /// The events page was told once.
    pub events_sent: bool,
    /// The rally points the game was told: (map, their numbers).
    pub rally: Option<(Vec<u8>, Vec<String>)>,
    /// The map the hero went down on, while it is down.
    pub down: Option<Vec<u8>>,
    /// The health the game was last told: (now, full).
    pub health_sent: Option<(i64, i64)>,
    pub power_sent: Option<(i64, i64)>,
    pub supercharge_sent: Option<(i64, i64)>,
    pub xp_sent: Option<i64>,
    /// What the game was last told the hero knows, and has on its bar.
    pub known_sent: Option<Vec<u32>>,
    pub tray_sent: Option<Vec<(i64, u32)>>,
}

impl Conn {
    pub fn new(port: u16, id: u32, now: f64) -> Self {
        Self { port, id, started: now, served: HashMap::new(), step: HashMap::new(), anchor: None, scope: None, session: None, area: None, visit: 0, location: None, ready: false, hero_sent: false, moving: false, input_tick: None, queue_step: 0, news: None, welcomed: false, events_sent: false, rally: None, down: None, health_sent: None, power_sent: None, supercharge_sent: None, xp_sent: None, known_sent: None, tray_sent: None }
    }
}
