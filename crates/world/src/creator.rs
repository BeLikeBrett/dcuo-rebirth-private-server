//! The hero creator: `create-data.bin.gz` is the official list of everything a hero can be made of, with nothing in
//! it left to buy; `create-data-hope.bin.gz` is the same with Hope added to the powers; `creator.json` says what
//! each number in those lists stands for. The official list is one recorded message, `live-create-data.bin`.
use crate::bake::Bake;
use crate::lists::text;
use crate::sets::{HopeCreator, Sets};
use serde_json::{json, Value};
use server::character::{Label, Piece};
use server::codec::{Read, Write};
use server::wire::{Text, Wire, S, U};

const RECORDED: &str = "live-create-data.bin";
const CREATE_DATA: [u8; 4] = [0x10, 0x36, 0x00, 0x0a];
/// Where a line says what has to be bought for it, this says: nothing.
const FREE: u32 = u32::MAX;
/// No text of the game's lists is longer.
const LONGEST: usize = 0x1000;

/// Preview animation and effect, the animation when it is picked, and the effect of picking it.
type Looks = [Text; 4];

server::wire! {
    pub struct Power { id: u32, looks: Looks, order: u32, name: Label, description: Label, villain_effect: Text, u32_14c: u32, buy: u32 }
    pub struct Movement { id: u32, looks: Looks, order: u32, name: Label, description: Label, buy: u32 }
    pub struct Body {
        id: u32, u32_04: u32, height: u32, tree: Text, gender: u8, upper: u32, lower: u32, looks: Looks, order: u32, name: Label, description: Label, u8_last: u8,
        /// The body whose meshes it wears, when it has none of its own.
        family: u32,
    }
    pub struct Faction { id: u32, looks: Looks, order: u32, name: Label, description: Label }
    pub struct Mentor { id: u32, looks: Looks, order: u32, name: Label, description: Label, origin: u32, faction: u32 }
    pub struct Style {
        id: u32, piece: Piece, u32_a: u32, u8_a: u8, integers: [S; 3], raw: Text, label: Label, u8_b: u8, u32_b: u32, name: Label, u8_c: u8,
        /// A mesh for each family of bodies.
        meshes: Vec<(u32, Text)>,
        u8_d: u8,
    }
    pub struct Personality { id: u32, looks: Looks, order: u32, name: Label, description: Label, integer: S, u8_last: u8, raw: Text }
    pub struct Weapon { id: u32, style: u32, integer: S, looks: Looks, order: u32, name: Label, description: Label, idle: Text, u32_a: u32, buy: u32 }
}

/// The lists the server needs, and where in the message each "has to be bought" number is.
struct Tables {
    /// Where the list of powers starts and ends.
    powers_at: (usize, usize),
    powers: Vec<Power>,
    movement: Vec<Movement>,
    bodies: Vec<Body>,
    factions: Vec<Faction>,
    mentors: Vec<Mentor>,
    styles: Vec<Style>,
    personalities: Vec<Personality>,
    weapons: Vec<Weapon>,
    gates: Vec<usize>,
}

/// A list whose every line ends with its "has to be bought" number: the lines, and where those numbers are.
fn gated<T: Wire>(data: &[u8], r: &mut Read, gates: &mut Vec<usize>) -> Option<Vec<T>> {
    let count = r.unsigned()? as usize;
    let mut rows = Vec::new();
    for _ in 0..count {
        rows.push(T::take(r)?);
        gates.push(data.len() - r.rest.len() - 4);
    }
    Some(rows)
}

fn readable(name: &Label) -> bool {
    !name.text.is_empty() && name.text.len() <= 40 && name.text.iter().all(|letter| (32..127).contains(letter))
}

fn short(looks: &Looks, labels: [&Label; 2], more: &Text) -> bool {
    looks.iter().chain([more, &labels[0].text, &labels[1].text]).all(|text| text.len() <= LONGEST)
}

/// The personalities and then the weapons, if both lists start here. Between the styles and them are three lists
/// nobody can read yet, so they are found by trying: the first place where both read through to plausible names.
fn last_lists(data: &[u8], at: usize) -> Option<(Vec<Personality>, Vec<Weapon>, Vec<usize>)> {
    let mut r = Read::new(&data[at..]);
    let personalities = Vec::<Personality>::take(&mut r)?;
    let mut gates = Vec::new();
    let weapons = gated::<Weapon>(data, &mut r, &mut gates)?;
    let plausible = (3..=64).contains(&personalities.len())
        && (3..=64).contains(&weapons.len())
        && personalities.iter().all(|row| readable(&row.name) && short(&row.looks, [&row.name, &row.description], &row.raw))
        && weapons.iter().all(|row| readable(&row.name) && short(&row.looks, [&row.name, &row.description], &row.idle));
    plausible.then_some((personalities, weapons, gates))
}

impl Tables {
    fn read(data: &[u8]) -> Option<Self> {
        let mut r = Read::new(data.strip_prefix(&CREATE_DATA)?);
        // What every message of the login server starts with, then whether the lists came, and a text for when not.
        <(u64, Text, U, u8, Label, u8)>::take(&mut r)?;
        let start = data.len() - r.rest.len();
        let mut gates = Vec::new();
        let powers = gated::<Power>(data, &mut r, &mut gates)?;
        let end = data.len() - r.rest.len();
        let movement = gated::<Movement>(data, &mut r, &mut gates)?;
        let (bodies, factions, mentors, styles) = <(Vec<Body>, Vec<Faction>, Vec<Mentor>, Vec<Style>)>::take(&mut r)?;
        let (personalities, weapons, more) = (data.len() - r.rest.len()..data.len()).find_map(|at| last_lists(data, at))?;
        gates.extend(more);
        Some(Self { powers_at: (start, end), powers, movement, bodies, factions, mentors, styles, personalities, weapons, gates })
    }

    fn json(&self) -> Value {
        let named = |id: u32, name: &Label| json!([id, text(&name.text)]);
        let bodies: Vec<Value> = self.bodies.iter().map(|row| {
            json!({ "id": row.id, "tree": text(&row.tree), "family": if row.family == FREE { row.id } else { row.family }, "upper": row.upper, "lower": row.lower, "height": row.height })
        }).collect();
        let styles: Vec<Value> = self.styles.iter().map(|row| {
            json!({ "id": row.id, "slot": row.piece.slot.0, "meshes": row.meshes.iter().map(|(family, mesh)| json!([family, text(mesh)])).collect::<Vec<_>>() })
        }).collect();
        json!({
            "powers": self.powers.iter().map(|row| named(row.id, &row.name)).collect::<Vec<_>>(),
            "movement": self.movement.iter().map(|row| named(row.id, &row.name)).collect::<Vec<_>>(),
            "factions": self.factions.iter().map(|row| named(row.id, &row.name)).collect::<Vec<_>>(),
            "personalities": self.personalities.iter().map(|row| named(row.id, &row.name)).collect::<Vec<_>>(),
            "bodies": bodies,
            "mentors": self.mentors.iter().map(|row| json!({ "id": row.id, "name": text(&row.name.text), "origin": row.origin })).collect::<Vec<_>>(),
            "weapons": self.weapons.iter().map(|row| json!({ "id": row.id, "name": text(&row.name.text), "style": row.style, "idle": text(&row.idle) })).collect::<Vec<_>>(),
            "styles": styles,
        })
    }
}

fn tables(data: &[u8], name: &str) -> Result<Tables, String> {
    Tables::read(data).ok_or_else(|| format!("{name} is not the hero creator's lists as the official server sends them."))
}

/// The lists with one more power: Hope, which looks like the power the list says it is styled on.
fn with_hope(data: &[u8], hope: &HopeCreator) -> Result<Vec<u8>, String> {
    let found = tables(data, "create-data.bin.gz")?;
    if found.powers.iter().any(|row| row.id == hope.id) {
        return Err(format!("hope.json: the hero creator has a power {} already.", hope.id));
    }
    let like = found.powers.iter().find(|row| row.name.text == hope.styled_on.as_bytes()).ok_or_else(|| format!("hope.json: the hero creator has no power {} to style Hope on.", hope.styled_on))?;
    let row = Power {
        id: hope.id,
        looks: [&hope.preview_animation, &hope.preview_effect, &hope.react_animation, &hope.select_effect].map(|look| look.as_bytes().to_vec()),
        order: hope.order,
        name: Label { text: hope.name.as_bytes().to_vec(), ..like.name.clone() },
        description: Label { text: hope.description.as_bytes().to_vec(), ..like.description.clone() },
        villain_effect: hope.preview_effect.as_bytes().to_vec(),
        u32_14c: 0,
        buy: FREE,
    };
    let (start, end) = found.powers_at;
    let mut out = data[..start].to_vec();
    out.unsigned(found.powers.len() as u32 + 1);
    found.powers.iter().chain([&row]).for_each(|row| row.put(&mut out));
    out.extend_from_slice(&data[end..]);
    Ok(out)
}

pub fn bake(bake: &Bake) -> Result<(), String> {
    let mut data = std::fs::read(bake.world.join(RECORDED)).map_err(|why| format!("{RECORDED}: {why}"))?;
    // Powers, ways to move and weapons the official game sells are free here. The number has a fixed width, so it is
    // written over in place.
    for at in tables(&data, RECORDED)?.gates {
        data[at..at + 4].copy_from_slice(&FREE.to_be_bytes());
    }
    bake.write("create-data.bin.gz", &data)?;
    let data = with_hope(&data, &Sets::read(bake)?.hope.creator)?;
    bake.write("create-data-hope.bin.gz", &data)?;
    // With Hope in it: nobody can pick it unless the creator offers it.
    bake.write("creator.json", tables(&data, "create-data-hope.bin.gz")?.json().to_string().as_bytes())
}
