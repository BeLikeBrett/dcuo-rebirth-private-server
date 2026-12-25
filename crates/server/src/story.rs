//! The stories of the maps on the game server: Brainiac's ship, the recorded instances and the open city. The game
//! server owns one `Stories` and asks it at fixed moments of its own work (see `game.rs`); the journal gets a second,
//! small view of the same stories (`scenes`) to ask whether an instance is finished and to make it new again.
use crate::areas::Areas;
use crate::city_story::Town;
use crate::conn::Conn;
use crate::journal::{self, Journal};
use crate::scene::{Actor, Person};
use crate::store::Store;
use crate::story_main::{Main, Scene, Told};
use crate::world_push::Standing;
use crate::world_script::{self, REMOVED};
use crate::{clock, devmenu, holds, roster, ship_story};
use rusqlite::params;
use std::collections::HashMap;
use std::rc::Rc;

/// The part of a number that is somebody's own: above it is the instance, and ours differ from the recorded ones.
const NUMBER: u64 = 0x0fff_ffff;
/// The first of the numbers the ship's breakable things have in the player file. Below: those of its first room.
const SHIP_THINGS: i64 = 5000;

/// The people and things of one map by their own numbers: (kind, where).
type Recorded = HashMap<u64, (Option<u32>, [f64; 3])>;

/// The maps with a story, and what is the same for everybody who plays them.
struct Shared {
    store: Rc<Store>,
    /// The instances in the order of their ports, then the ship.
    scenes: Vec<Scene>,
}

impl Shared {
    fn find(&self, map: &[u8]) -> Option<(usize, &Scene)> {
        self.scenes.iter().enumerate().find(|(_, scene)| scene.map == map)
    }

    /// Forgets how far the selected hero got in a story. Level, experience and what was paid stay, so nothing pays twice.
    fn reset(&self, scene: &Scene) {
        let (store, slot, prefix) = (&*self.store, self.store.slot(), &scene.script.prefix);
        let mut gone: Vec<String> = ["step", "npc", "interact", "guided", "guidance_pending"].iter().map(|table| format!("{prefix}_{table}")).collect();
        if scene.ship {
            gone.extend(["tutorial_progress", "tutorial_stage", "tutorial_burning", "tutorial_cast"].map(String::from));
        }
        let have: Vec<String> = store.rows::<(String,)>("SELECT name FROM sqlite_master WHERE type='table'", ()).into_iter().map(|row| row.0).collect();
        let _ = store.all(|| {
            for table in gone.iter().filter(|table| have.contains(table)) {
                store.run(&format!("DELETE FROM {table} WHERE slot=?"), [slot]);
            }
            for person in &scene.script.people {
                store.run("DELETE FROM tutorial_actor WHERE slot=? AND actor=?", params![slot, person.ordinal]);
            }
            if scene.ship {
                // The first room's sentries come with the map, not with the script.
                store.run("DELETE FROM tutorial_actor WHERE slot=? AND actor<?", params![slot, SHIP_THINGS]);
            }
            Ok(())
        });
    }
}

/// What the journal asks of the stories.
struct Scenes(Rc<Shared>);

impl journal::Scenes for Scenes {
    fn finished(&self, map: &str) -> Option<bool> {
        self.0.find(map.as_bytes()).map(|(_, scene)| scene.step(&self.0.store) >= scene.last())
    }

    fn reset(&self, map: &str) {
        if let Some((_, scene)) = self.0.find(map.as_bytes()) {
            self.0.reset(scene);
        }
    }
}

pub struct Stories {
    shared: Rc<Shared>,
    /// One for every scene, in their order.
    mains: Vec<Main>,
    /// What is used on the ship. It is also asked on every map that has no things of its own to use.
    ship_holds: holds::Main,
    /// Those of the ship's first room, who come with the map.
    standing: Vec<Standing>,
    town: Option<Town>,
    /// Who and what stands on each map as it was recorded.
    people: HashMap<Vec<u8>, Recorded>,
    /// What each game has been told of each scene.
    told: HashMap<u32, Vec<Told>>,
}

impl Stories {
    pub fn new(store: Rc<Store>) -> Self {
        let (mut scenes, mut mains, mut ship, mut town, mut people) = (Vec::new(), Vec::new(), None, None, HashMap::new());
        for port in world_script::ports() {
            let mut area = world_script::area(port);
            let map = area.map.clone().into_bytes();
            people.insert(map.clone(), area.who.iter().map(|(key, kind, at)| (*key, (*kind, at.map(f64::from_bits)))).collect());
            match (area.script.take(), area.story.take()) {
                (Some(script), Some(story)) => {
                    script.ensure(&store);
                    let spots: Vec<(u64, [f64; 3])> = script.people.iter().map(|person| (person.key, person.spawn)).collect();
                    let holds = holds::Main::new(store.clone(), &map, &spots);
                    let scene = Scene { map, ship: area.kind == "ship", script, story };
                    if scene.ship {
                        ship = Some((scene, holds, std::mem::take(&mut area.standing)));
                    } else {
                        scenes.push(scene);
                        mains.push(Main::new(Some(holds)));
                    }
                }
                (Some(script), None) if area.kind == "city" => town = Some(Town::new(store.clone(), map, script, std::mem::take(&mut area.held))),
                _ => {}
            }
        }
        let Some((scene, ship_holds, standing)) = ship else { panic!("The download is incomplete: Brainiac's ship is not among the areas.") };
        scenes.push(scene);
        mains.push(Main::new(None));
        Self { shared: Rc::new(Shared { store, scenes }), mains, ship_holds, standing, town, people, told: HashMap::new() }
    }

    /// The journal's view of the stories.
    pub fn scenes(&self) -> Box<dyn journal::Scenes> {
        Box::new(Scenes(self.shared.clone()))
    }

    fn ship(&self) -> &Scene {
        // `new` puts the ship last.
        &self.shared.scenes[self.shared.scenes.len() - 1]
    }

    fn here(&self) -> Option<Vec<u8>> {
        self.shared.store.location().map(|location| location.map)
    }

    /// The hero moved: on the ship the first move is the first objective.
    pub fn moved(&self, conn: &Conn) {
        let store = &self.shared.store;
        if conn.ready && self.here().as_deref() == Some(ship_story::MAP) && store.stage() == 0 {
            store.set_stage(1);
            eprintln!("    tutorial objective stage 0->1");
        }
    }

    /// The use button on something that is no door, no shop and nobody who talks: what the map's story makes of it.
    pub fn used(&mut self, conn: &Conn, request: &[u8]) -> Vec<Vec<u8>> {
        let here = self.here();
        if let Some(town) = self.town.as_mut().filter(|town| Some(&town.map) == here.as_ref()) {
            return town.request(request, conn);
        }
        let instance = self.shared.scenes.iter().zip(&mut self.mains).find(|(scene, _)| Some(&scene.map) == here.as_ref()).and_then(|(_, main)| main.holds.as_mut());
        instance.unwrap_or(&mut self.ship_holds).request(request, conn)
    }

    /// What the ship's holds have to say. First of everything the game is told in a tick.
    pub fn held(&mut self, conn: &Conn) -> Vec<Vec<u8>> {
        if !conn.ready {
            return Vec::new();
        }
        let (out, full) = self.ship_holds.tick();
        for _ in full {
            Main::used(&self.shared.store, self.ship());
        }
        out
    }

    /// The stories go on: the instances, then the ship. Between the hero's health and experience and its power.
    pub fn tick(&mut self, conn: &mut Conn, areas: &Areas, book: &Journal) -> Vec<Vec<u8>> {
        if !conn.ready {
            return Vec::new();
        }
        let shared = &*self.shared;
        let told = self.told.entry(conn.id).or_insert_with(|| shared.scenes.iter().map(|_| Told::default()).collect());
        let mut out = Vec::new();
        for ((scene, main), told) in shared.scenes.iter().zip(&mut self.mains).zip(told) {
            let paid = book.pays_for(&String::from_utf8_lossy(&scene.map));
            out.extend(main.tick(&shared.store, scene, conn, told, areas, paid));
        }
        out
    }

    /// The city: who fell and what was used, for the journal. After the journal has looked where the hero is.
    pub fn town(&mut self, book: &mut Journal) -> Vec<Vec<u8>> {
        match self.town.as_mut().filter(|town| town.here()) {
            Some(town) => town.tick(book),
            None => Vec::new(),
        }
    }

    /// Somebody or something of the map the hero is on, with its kind and place.
    pub fn who(&self, target: u64) -> Option<Person> {
        let here = self.here()?;
        if let Some(town) = self.town.as_ref().filter(|town| town.map == here) {
            return town.person(target).map(|person| Person { kind: person.kind, at: person.spawn });
        }
        self.people.get(&here)?.get(&(target & NUMBER)).map(|&(kind, at)| Person { kind, at })
    }

    /// Who can be fought on the map the hero is on.
    pub fn actors(&self) -> Vec<Actor> {
        let (store, here) = (&*self.shared.store, self.here());
        let on = |map: &[u8]| here.as_deref().is_none_or(|here| here == map);
        let ship = self.ship();
        let mut out = if on(&ship.map) { roster::scripted(store, &ship.script, &self.standing) } else { Vec::new() };
        for scene in self.shared.scenes.iter().filter(|scene| !scene.ship && on(&scene.map)) {
            out.extend(roster::scripted(store, &scene.script, &[]));
        }
        if let Some(town) = self.town.as_ref().filter(|town| here.as_ref() == Some(&town.map)) {
            out.extend(roster::city(store, &town.script));
        }
        out
    }

    /// The first part of the names of a story's tables in the player file.
    pub fn prefix(&self, map: &[u8]) -> Option<&str> {
        self.shared.find(map).map(|(_, scene)| scene.script.prefix.as_str())
    }

    /// The hero is sent to another map: whatever this game was told of the stories is owed again.
    pub fn forget(&mut self, conn: &Conn) {
        self.told.remove(&conn.id);
    }
}

impl devmenu::Stories for Stories {
    fn progress(&self, map: &[u8]) -> Option<(i64, usize)> {
        self.shared.find(map).map(|(_, scene)| (scene.step(&self.shared.store), scene.story.steps.len()))
    }

    fn restart(&mut self, map: &[u8], step: i64) -> Result<Option<[f64; 3]>, String> {
        let (store, (index, scene)) = (&*self.shared.store, self.shared.find(map).ok_or("nothing is scripted here yet")?);
        let row = usize::try_from(step).ok().and_then(|step| scene.story.steps.get(step)).ok_or("there is no such step")?;
        self.shared.reset(scene);
        self.mains[index].clear();
        if step == 0 {
            return Ok(None);
        }
        if scene.ship {
            store.set_debris(7);
            store.set_stage(step.min(3));
        }
        scene.set_step(store, step);
        (0..step).for_each(|earlier| scene.script.activate(store, earlier));
        // Everybody of the finished steps is gone. The wave of this step is what is left to fight.
        let _ = store.all(|| {
            for person in scene.script.people.iter().filter(|person| person.hostile() && person.step < step) {
                store.run(&format!("UPDATE {}_npc SET state=?, died=? WHERE slot=? AND npc=?", scene.script.prefix), params![REMOVED, clock::now(), store.slot(), person.ordinal]);
            }
            Ok(())
        });
        Ok(if scene.ship { ship_story::spot(step) } else { row.player })
    }

    fn clear(&mut self) {
        self.mains.iter_mut().for_each(Main::clear);
    }
}
