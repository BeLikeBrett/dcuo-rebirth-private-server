//! Who the hero can fight right now, for the game server's fights: the enemies and breakable things of the map it is
//! on, as the player file has them. Somebody without health is still listed on the ship and in an instance until the
//! area's server has seen it fall; in the city it is not.
use crate::scene::Actor;
use crate::store::Store;
use crate::world_push::Standing;
use crate::world_script::{Script, ALIVE};
use crate::city;

/// The ship's and an instance's: those who came with the map, then everybody alive who is an enemy or can be broken.
pub fn scripted(store: &Store, script: &Script, standing: &[Standing]) -> Vec<Actor> {
    let fixed = standing.iter().map(|s| Actor { ordinal: s.ordinal, maximum: s.maximum, position: s.at, key: s.key });
    let alive = script.rows(store).into_iter().filter(|row| row.state == ALIVE).filter_map(|row| {
        let person = script.person(row.ordinal).filter(|person| person.hostile() || person.prop)?;
        Some(Actor { ordinal: row.ordinal, maximum: person.maximum, position: row.at, key: person.key })
    });
    fixed.chain(alive).collect()
}

/// The city's: the enemies of the hero's side and the things missions want destroyed, near the hero and not down.
pub fn city(store: &Store, script: &Script) -> Vec<Actor> {
    let hero = city::hero(store);
    let rows = store.rows::<(i64, f64, f64, f64, Option<i64>)>(
        "SELECT npc,x,y,z,current FROM city_npc n LEFT JOIN tutorial_actor a ON a.slot=n.slot AND a.actor=n.npc WHERE n.slot=? AND n.state=?",
        [store.slot(), ALIVE],
    );
    rows.into_iter().filter(|row| row.4 != Some(0)).filter_map(|(ordinal, x, y, z, _)| {
        let person = script.person(ordinal).filter(|person| if person.prop { person.target } else { person.fights(city::friendly(person, hero)) })?;
        Some(Actor { ordinal, maximum: person.maximum, position: [x, y, z], key: person.key })
    }).collect()
}
