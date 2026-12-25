//! Fights, on the game server's side: the hero uses a power or its weapon, and the player file learns what that did.
//! Which rules apply is decided by the hero's power, every time, because the player can pick another hero while the
//! server runs. Nothing is answered here: the area's server reads the hits and casts from the player file and shows
//! them, and the game server's own tick tells the game about health, power and experience.
use crate::ability::{Activate, ACTIVATE};
use crate::conn::Conn;
use crate::hits::Everybody;
use crate::hope::Hope;
use crate::powers::Power;
use crate::scene::Actor;
use crate::store::{Location, Store};
use crate::{clock, fire, ice, numbers, rage, wire};
use std::rc::Rc;

/// Brainiac's ship, where a new hero learns to fight.
pub const SHIP: &[u8] = b"PLAYROOMS/MPYR0334/MPYR0334";
/// The weapon moves of the tutorial. Anything else that is not a power does no damage: an ability number somebody made
/// up must not be a free hit.
const WEAPON_MOVES: [u32; 7] = [519868, 519900, 519884, 2259840, 242259, 242278, 242297];
const WEAPON_REACH: f64 = 6.;
/// What a weapon move does when nobody ever measured it.
const WEAPON_DAMAGE: i64 = 100;
/// The pile in front of the ship's first door: the three pieces that count, and how near a swing has to be.
const DEBRIS: [[f64; 3]; 3] = [[-42.90, -109.44, 48.76], [-40.60, -109.56, 48.76], [-38.89, -109.51, 48.76]];
const DEBRIS_REACH: f64 = 2.65;
/// Things that can be broken are numbered from here on the ship; below are people.
const FIRST_PROP: i64 = 5000;

pub fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum::<f64>().sqrt()
}

/// The first of the nearest.
pub fn nearest<'a>(among: &[&'a Actor], from: [f64; 3]) -> Option<&'a Actor> {
    among.iter().copied().min_by(|a, b| distance(from, a.position).total_cmp(&distance(from, b.position)))
}

/// Within sixty degrees of where somebody at `here` looks.
pub fn in_front(here: [f64; 3], facing: [f64; 3], at: [f64; 3]) -> bool {
    let along: f64 = (0..3).map(|i| (at[i] - here[i]) * facing[i]).sum();
    along >= 0.5 * distance(here, at) * distance(facing, [0.; 3])
}

/// An enemy, not a thing that can be broken.
pub fn foe(actor: &Actor) -> bool {
    actor.ordinal < FIRST_PROP
}

/// What every rule of a fight asks about: the hero's place, and who is there to be fought.
pub struct Fight<'a> {
    pub store: &'a Store,
    pub actors: &'a [Actor],
    /// Experience for each one that goes down.
    pub xp: i64,
    pub location: Option<Location>,
    /// The hero is on a map with fights.
    pub fighting_map: bool,
}

impl<'a> Fight<'a> {
    fn new(store: &'a Store, actors: &'a [Actor], maps: &[Vec<u8>], xp: i64) -> Self {
        let location = store.location();
        let fighting_map = location.as_ref().is_some_and(|location| maps.contains(&location.map));
        Self { store, actors, xp, location, fighting_map }
    }

    /// Where the hero stands, wherever that is.
    pub fn at(&self) -> Option<[f64; 3]> {
        self.location.as_ref().map(|location| location.at.map(|bits| f64::from(f32::from_bits(bits))))
    }

    /// Where the hero stands, if there are fights on that map.
    pub fn place(&self) -> Option<[f64; 3]> {
        self.at().filter(|_| self.fighting_map)
    }

    pub fn facing(&self) -> [f64; 3] {
        self.location.as_ref().map_or([0.; 3], |location| location.facing.map(|bits| f64::from(f32::from_bits(bits))))
    }

    /// On the ship nobody fights before the first door is open. Everywhere else there is no such wait.
    pub fn ready(&self) -> bool {
        self.location.as_ref().is_some_and(|location| location.map != SHIP) || self.store.stage() >= 3
    }

    /// Who is here to be fought: nobody on a map without fights.
    pub fn here(&self) -> &'a [Actor] {
        if self.fighting_map { self.actors } else { &[] }
    }

    pub fn alive(&self, actor: &Actor) -> bool {
        self.store.actor_health(actor.ordinal, actor.maximum).current > 0
    }

    pub fn living(&self) -> Vec<&'a Actor> {
        self.actors.iter().filter(|actor| self.alive(actor)).collect()
    }

    pub fn everybody(&self) -> Everybody {
        self.actors.iter().map(|actor| (actor.ordinal, actor.maximum)).collect()
    }

    pub fn on_bar(&self, ability: u32) -> bool {
        self.store.tray().iter().any(|place| place.1 == ability)
    }

    /// A swing of the weapon. On the ship it first clears the door, later it hits whoever is aimed at or nearest.
    fn swing(&self, request: &Activate) {
        let store = self.store;
        if !WEAPON_MOVES.contains(&request.ability) || store.vitals().current == 0 {
            return;
        }
        let (stage, on_ship) = (store.stage(), self.location.as_ref().is_some_and(|location| location.map == SHIP));
        if let (true, 2, Some(here)) = (on_ship, stage, self.at()) {
            store.hit_debris(DEBRIS.iter().enumerate().filter(|(_, piece)| distance(here, **piece) <= DEBRIS_REACH).fold(0, |pieces, (piece, _)| pieces | 1 << piece));
            return;
        }
        if on_ship && stage < 3 {
            return;
        }
        let Some(here) = self.place() else { return };
        let near: Vec<&Actor> = self.actors.iter().filter(|actor| distance(here, actor.position) <= WEAPON_REACH).collect();
        let Some(actor) = near.iter().copied().find(|actor| actor.key == request.target.0).or_else(|| nearest(&near, here)) else { return };
        let (damage, supercharge) = numbers::weapon(request.ability, store.character(2).level.0).unwrap_or((WEAPON_DAMAGE, 0));
        let damage = fire::weapon_damage(store, damage, clock::now()).min(actor.maximum);
        store.hit(actor.ordinal, damage, &self.everybody(), self.xp, supercharge);
    }
}

pub struct Combat {
    store: Rc<Store>,
    /// The maps with fights. The ship is one; every scene that has enemies adds its own.
    pub maps: Vec<Vec<u8>>,
    /// Experience for each enemy that goes down. The ship's story gives its own, smaller one.
    pub xp: i64,
    hope: Hope,
}

impl Combat {
    pub fn new(store: Rc<Store>) -> Self {
        Self { store, maps: vec![SHIP.to_vec()], xp: 250, hope: Hope::default() }
    }

    fn power(&self) -> Power {
        Power::named(self.store.character(2).power_name())
    }

    /// The game says the hero uses an ability. `Some`: it was one of its power's, and there is nothing to answer.
    /// `None`: it was not, and what the recording answered stands; a weapon move has still done its damage.
    pub fn activate(&mut self, conn: &Conn, request: &[u8], actors: &[Actor]) -> Option<Vec<Vec<u8>>> {
        let Some(request) = wire::open::<Activate>(ACTIVATE, request) else {
            eprintln!("combat: an ability request that can't be read");
            return None;
        };
        let fight = Fight::new(&self.store, actors, &self.maps, self.xp);
        let mine = match self.power() {
            Power::Rage => rage::cast(&fight, &request),
            Power::Fire => fire::cast(&fight, &request),
            Power::Ice => ice::cast(&fight, &request),
            Power::Hope => self.hope.cast(&fight, conn.id, &request),
            Power::Other => false,
        };
        if mine {
            return Some(Vec::new());
        }
        fight.swing(&request);
        None
    }

    /// Every tick, first of all and on every map: Hope's hits that were still in the air, and its combo button that
    /// was pressed early.
    pub fn flush(&mut self, conn: &Conn, actors: &[Actor]) {
        if self.power() != Power::Hope {
            return;
        }
        let fight = Fight::new(&self.store, actors, &self.maps, self.xp);
        if let Some(swing) = self.hope.flush(&fight, conn.id) {
            fight.swing(&swing);
        }
    }

    /// Every tick on a map with fights, before the hero's health comes back by itself: healing over time.
    pub fn heals(&self) {
        fire::heals(&self.store, clock::now());
    }

    /// Every tick on a map with fights, after the hero's health came back: damage over time, and what is over ends.
    pub fn ticks(&self, actors: &[Actor]) {
        rage::tick(&Fight::new(&self.store, actors, &self.maps, self.xp), clock::now());
    }
}
