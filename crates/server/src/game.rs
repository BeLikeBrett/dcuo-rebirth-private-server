//! The game server: the connection a game keeps for as long as it is in the world. It sends the hero from map to map,
//! tells the game about its own hero, and answers everything that is not about what stands and moves on a map (that is
//! the area servers' part).
use crate::areas::Areas;
use crate::characters::PLACES;
use crate::avatar::{self, Carried, Hero};
use crate::calls::Calls;
use crate::conn::Conn;
use crate::doors::Doors;
use crate::holds;
use crate::interest::Change;
use crate::journal::Journal;
use crate::lookup::{self, Lookup};
use crate::devmenu::Menu;
use crate::story::Stories;
use crate::combat::Combat;
use crate::ability;
use crate::news;
use crate::shops::{self, Shops};
use crate::{bag, clock, hero, knockout, menus};
use crate::replay::Rules;
use crate::store::{Location, Store};
use crate::wire;
use crate::zone::{self, Input, Warp};
use std::rc::Rc;

pub const PORT: u16 = 20800;

/// Kinds the rules of this server make themselves. Made by rules they pass; out of a recording they are another
/// player's and are left out.
const OURS: [u32; 61] = [
    0x100e_0019, 0x100e_00f5, 0x100e_0221, 0x100e_009f, 0x100e_0212, 0x100e_01d4, 0x100e_00e6, 0x100e_00e7, 0x100e_00fd, 0x100e_00fe, 0x100e_01f7, 0x100e_0111, 0x100e_00da, 0x100e_00dc,
    0x100e_0073, 0x100e_00d0, 0x102a_0004, 0x102a_0023, 0x102a_0027, 0x102a_002a, 0x100e_009b, 0x100e_00a0, 0x100e_00a2, 0x100e_00a4, 0x100e_00a6, 0x100e_00dd, 0x100e_0127, 0x100e_012f,
    0x100e_025e, 0x100e_0261, 0x1086_0009, 0x104d_001a, 0x1056_000b, 0x100e_0245, 0x100e_0169, 0x100e_0172, 0x100e_0125, 0x100e_00e1, 0x1055_0018, 0x1055_001d, 0x100e_0165, 0x1036_0012,
    0x100e_00df, 0x100e_0257, 0x100e_022a, 0x100e_0266, 0x100e_009a, 0x104d_0004, 0x104d_002d, 0x100e_0043, 0x100e_014c, 0x100e_0059, 0x100e_005c, 0x100e_0224, 0x100e_00c5, 0x100e_00b6,
    0, 0, 0, 0, 0,
];
/// Recorded answers that are about the game and its maps, not about the player who was recorded.
const CONTENT: [u32; 18] = [
    0x100e_0003, 0x100e_01f5, 0x100e_0105, 0x100e_0102, 0x100e_00ea, 0x100e_010d, 0x100e_00ec, 0x100e_00ee, 0x100e_010b, 0x100e_0081, 0x100e_0082, 0x100e_0086, 0x100e_002a, 0x100e_00fa,
    0x1063_0001, 0x100e_01d3, 0x100e_0172, 0x100e_0125,
];

pub struct Game {
    pub store: Rc<Store>,
    pub areas: Areas,
    lookup: Lookup,
    /// The mission journal.
    book: Journal,
    calls: Calls,
    doors: Doors,
    shops: Shops,
    news: news::Hero,
    pub menu: Menu,
    stories: Stories,
    combat: Combat,
}

/// A map's name as text.
fn text(map: &[u8]) -> String {
    map.iter().map(|byte| *byte as char).collect()
}

impl Game {
    pub fn new(store: Rc<Store>, host: &str) -> Self {
        let stories = Stories::new(store.clone());
        let areas = Areas::load(host);
        let mut combat = Combat::new(store.clone());
        // Fights count on every map there is an area for, and an enemy on the scripted ship is worth this much.
        combat.maps = areas.list.iter().map(|area| area.map.clone()).collect();
        combat.xp = 2;
        Self { book: Journal::new(store.clone(), stories.scenes()), calls: Calls::new(store.clone()), doors: Doors::default(), shops: Shops::new(store.clone()), news: news::Hero::new(PLACES.iter().map(|place| (place.1.to_owned(), place.2.to_owned())).collect()), menu: Menu::new(store.clone()), stories, combat, store, areas, lookup: Lookup::load() }
    }

    fn hero(&mut self, conn: &mut Conn) -> Option<Vec<u8>> {
        let (store, record) = (&self.store, self.store.character(2));
        conn.hero_sent = true;
        hero::sent(store, conn);
        let (tray, learned) = (store.tray(), store.learned());
        self.book.open(&text(&conn.location.as_ref()?.map));
        let carried = Carried { journal: Some(self.book.sheet()), cash: self.book.cash(), bag: self.book.bag.items(), tokens: self.book.bag.tokens() };
        let hero = Hero {
            record: &record, location: conn.location.as_ref()?, health: store.vitals(), power: store.power(), choices: store.choices(), tray: &tray, learned: &learned,
            xp: store.rewards().xp, supercharge: store.supercharge(), points: store.skill_points(), carried,
        };
        Some(hero.write())
    }

    fn loaded(&mut self, conn: &mut Conn, first: Option<&[Vec<u8>]>) -> Option<Vec<Vec<u8>>> {
        conn.ready = true;
        let recorded = first?;
        let has = |kind| recorded.iter().any(|answer| wire::kind(answer) == kind);
        // The hero comes first, then what the recording said about the map, then the doors if it forgot them.
        let before = (self.areas.has_avatar && !conn.hero_sent && !has(avatar::APPEARS)).then(|| avatar::APPEARS.to_be_bytes().to_vec());
        let after = conn.area.and_then(|area| self.areas.doors(area)).filter(|_| !has(zone::DOORS));
        if before.is_none() && after.is_none() {
            return None;
        }
        Some(before.into_iter().chain(recorded.iter().cloned()).chain(after.cloned()).collect())
    }

    fn traveled(&mut self, conn: &Conn, visit: u64) {
        if conn.visit != visit && !conn.hero_sent {
            self.stories.forget(conn);
        }
    }

    fn moved(&mut self, conn: &mut Conn, request: &[u8]) -> Vec<Vec<u8>> {
        // While a new map loads the game still reports from the old one.
        if !conn.ready {
            return Vec::new();
        }
        let (Some(input), Some(area)) = (wire::open::<Input>(zone::INPUT, request), conn.area) else { return Vec::new() };
        let location = Location { map: self.areas.list[area].map.clone(), at: input.at, facing: input.facing };
        if !location.valid() {
            return Vec::new();
        }
        (conn.moving, conn.input_tick) = (input.movement.0 == 1, Some(input.tick));
        self.store.save_location(&location);
        conn.location = Some(location);
        Vec::new()
    }
}

impl Rules for Game {
    fn joined(&mut self, conn: &mut Conn) {
        self.areas.connect(&self.store, conn);
    }

    fn handle(&mut self, conn: &mut Conn, request: &[u8], first: Option<&[Vec<u8>]>) -> Option<Vec<Vec<u8>>> {
        let visit = conn.visit;
        match wire::kind(request) {
            zone::WARP => {
                let target = wire::open::<Warp>(zone::WARP, request)?.target;
                let Some(area) = self.areas.list.iter().position(|a| a.target == Some(target) && a.zone.is_some()) else { return Some(Vec::new()) };
                self.areas.enter(&self.store, conn, area, None);
                Some(vec![wire::message(zone::BEGIN, &self.areas.list[area].begin)])
            }
            zone::ZONE_REQUEST => {
                conn.scope = self.areas.list[conn.area.unwrap_or(0)].scope.clone();
                let Some(details) = self.areas.details(conn, self.store.character(2).key()) else { return Some(Vec::new()) };
                Some(first.unwrap_or_default().iter().filter(|answer| wire::kind(answer) != zone::ZONE).cloned().chain([details]).collect())
            }
            knockout::UP => {
                let map = conn.location.as_ref().map(|location| location.map.clone()).unwrap_or_default();
                Some(knockout::up(&self.store, conn, self.stories.prefix(&map)))
            }
            bag::USE | bag::YES | bag::PICK => self.book.bag.handle(request),
            shops::CLOSED => self.shops.closed(),
            shops::BUY => Some(self.shops.buy(request, &self.book)),
            zone::USE | zone::EXIT | zone::ACCEPT_INSTANCE => {
                // The use button: a door, somebody who talks, or a way out that was recorded.
                if wire::kind(request) == zone::USE {
                    let there = wire::open::<zone::Use>(zone::USE, request).and_then(|used| self.stories.who(used.who.0));
                    let mine = self.doors.used(conn, request, &self.areas, &self.store).or_else(|| self.shops.open(conn, request, there.as_ref())).or_else(|| self.calls.talk(conn, request, there.as_ref().and_then(|there| there.kind), &self.book));
                    self.traveled(conn, visit);
                    return mine.or_else(|| Some(self.stories.used(conn, request)));
                }
                let accept = wire::kind(request) == zone::ACCEPT_INSTANCE;
                if accept && conn.queue_step != 3 {
                    return Some(Vec::new());
                }
                let area = self.areas.exit(conn, request)?;
                self.areas.enter(&self.store, conn, area, None);
                if accept {
                    conn.queue_step = 4;
                }
                Some(vec![wire::message(zone::BEGIN, &self.areas.list[area].begin)])
            }
            zone::INPUT => {
                let out = self.moved(conn, request);
                self.stories.moved(conn);
                Some(out)
            }
            zone::LOADED => self.loaded(conn, first),
            holds::SUBTITLE => Some(holds::subtitle(request)),
            holds::NAME => Some(holds::name(request)),
            lookup::REQUEST => {
                let asked = lookup::asked(request)?;
                // The missions among them are the journal's; what the recording said to this question is then no answer to the rest.
                let (mut texts, rest) = self.book.texts(&asked);
                if texts.is_empty() {
                    return self.lookup.answer(&asked, first);
                }
                if !rest.is_empty() {
                    texts.extend(self.lookup.answer(&lookup::in_order(rest), None).unwrap_or_default());
                }
                Some(texts)
            }
            ability::ACTIVATE => self.combat.activate(conn, request, &self.stories.actors()),
            _ => self.calls.handle(conn, request, &mut self.book, &self.areas).or_else(|| menus::handle(&self.store, conn, request)).or_else(|| holds::fixed(conn, request)).or_else(|| menus::library(request)),
        }
    }

    fn tick(&mut self, conn: &mut Conn) -> Vec<Vec<u8>> {
        self.news.look(&self.store, conn, clock::now());
        let visit = conn.visit;
        let mut out = self.menu.tick(conn, &self.areas, &mut self.stories);
        self.traveled(conn, visit);
        self.combat.flush(conn, &self.stories.actors());
        out.extend(self.stories.held(conn));
        // Every map that is loaded has fights.
        if conn.ready && self.store.location().is_some_and(|location| self.areas.by_map(&location.map).is_some()) {
            self.combat.heals();
            self.store.regenerate_health(clock::now());
            self.combat.ticks(&self.stories.actors());
            out.extend(hero::vitals(&self.store, conn));
            out.extend(self.stories.tick(conn, &self.areas, &self.book));
            out.extend(hero::powers(&self.store, conn));
        }
        if conn.hero_sent != conn.welcomed {
            conn.welcomed = conn.hero_sent;
            if conn.hero_sent {
                out.splice(0..0, holds::welcome());
            }
        }
        let Some(location) = conn.location.clone().filter(|_| conn.ready && conn.hero_sent && self.book.slot.is_some()) else { return out };
        if conn.moving {
            self.book.moving();
        }
        self.book.look(&text(&location.map), location.at.map(|bits| f64::from(f32::from_bits(bits))));
        out.extend(self.stories.town(&mut self.book));
        let visit = conn.visit;
        out.extend(self.calls.tick(conn, &mut self.book));
        out.extend(self.doors.tick(conn, &self.areas, &self.book, &self.store));
        self.traveled(conn, visit);
        out.extend(knockout::tick(&self.store, conn, self.stories.prefix(&location.map)));
        out.extend(self.book.flush());
        out
    }

    fn left(&mut self, conn: &mut Conn) {
        self.stories.forget(conn);
        self.news.left(conn);
    }

    fn answer(&mut self, conn: &mut Conn, answer: Vec<u8>, ours: bool) -> Option<Vec<u8>> {
        let kind = wire::kind(&answer);
        if ours && OURS.contains(&kind) {
            return Some(answer);
        }
        match kind {
            avatar::JOIN => return Some(avatar::join(&self.store.character(2), conn.location.as_ref()?)),
            avatar::APPEARS => return self.hero(conn),
            // Changes to the hero itself are ours; anybody else's are the recorded player's.
            avatar::CHANGES => {
                let own = Change::read(&mut crate::codec::Read::new(&answer[4..])).is_some_and(|change| change.key == self.store.character(2).key());
                return own.then_some(answer);
            }
            zone::BEGIN => return self.areas.begin(conn),
            _ => {}
        }
        CONTENT.contains(&kind).then_some(answer)
    }
}
