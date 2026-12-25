//! The hero creator: what the game asks while a hero is made, and what the choices mean. The lists it shows are the
//! official ones (`baked/create-data.bin.gz`); `baked/creator.json` says what each number in them stands for.
use crate::character::{Appearance, Character, Label, Piece};
use crate::powers;
use crate::store::{no, Choices, Maybe};
use crate::wire::{Text, Wire, S, U};
use serde::Deserialize;
use std::collections::HashMap;

pub const LISTS_REQUEST: u32 = 0x1036_0009;
pub const NAME_REQUEST: u32 = 0x1036_002b;
pub const NAME: u32 = 0x1036_002c;
pub const CREATE_REQUEST: u32 = 0x1036_0007;
pub const CREATE: u32 = 0x1036_0008;
pub const DELETE_REQUEST: u32 = 0x1036_0013;
pub const DELETE: u32 = 0x1036_0014;
/// A style that fits every build is listed under this instead of a build.
const ANY: u32 = u32::MAX;

wire! {
    /// What every login message starts with. Only the last is ever used: the game wants it back.
    #[derive(Default)]
    pub struct Base { u64_9c: u64, raw_a4: Text, echo: U }

    pub struct NameRequest { base: Base, name: Text, u32: u32, other: Text }
    pub struct NameAnswer { base: Base, name: Text, ok: S, suggestion: Text }

    pub struct CreateRequest {
        base: Base,
        /// Build, side, personality, mentor, power, weapon style and movement, each as a number of its list.
        picks: [u32; 8],
        name: Text,
        u8_100: u8,
        /// A style for each place on the body, the colours, and which colours each place uses.
        styles: Vec<u32>,
        palette: Vec<[u32; 3]>,
        colours: Vec<[S; 3]>,
        bytes_164: Vec<u8>,
        set_184: Vec<u32>,
        set_1ac: Vec<u32>,
        raw_1d4: Text,
        u8_1f0: u8,
    }
    pub struct CreateAnswer { base: Base, ok: u8, character: Character, text: Label }

    pub struct DeleteRequest { base: Base, u32_c4: u32, world: U, number: u32, u32_d0: U, name: Text }
    pub struct DeleteAnswer { base: Base, ok: u8, world: U, number: u32, u32_d0: U, text: Label, raw_128: Text }
}

#[derive(Deserialize)]
struct Body {
    id: u32,
    tree: String,
    family: u32,
    upper: u32,
    lower: u32,
    height: u32,
}

#[derive(Deserialize)]
struct Mentor {
    id: u32,
    name: String,
    origin: u32,
}

#[derive(Deserialize)]
struct Weapon {
    id: u32,
    name: String,
    style: u32,
    idle: String,
}

#[derive(Deserialize)]
struct Style {
    id: u32,
    slot: i32,
    meshes: Vec<(u32, String)>,
}

#[derive(Deserialize)]
struct File {
    powers: Vec<(u32, String)>,
    movement: Vec<(u32, String)>,
    factions: Vec<(u32, String)>,
    personalities: Vec<(u32, String)>,
    bodies: Vec<Body>,
    mentors: Vec<Mentor>,
    weapons: Vec<Weapon>,
    styles: Vec<Style>,
}

world! {
    static LISTS: File = "baked/creator.json";
}

fn named(list: &'static [(u32, String)], id: u32) -> Option<&'static str> {
    list.iter().rev().find(|row| row.0 == id).map(|row| row.1.as_str())
}

/// The game's texts are bytes, one per letter.
fn text(s: &str) -> Vec<u8> {
    s.chars().map(|c| c as u8).collect()
}

/// What a request from the creator asks for: the choices, and the hero without a name or number yet.
/// Each pick is found by the list it is in, not by its place: the places were only ever seen from one version of the game.
pub fn resolve(request: &CreateRequest) -> Maybe<(Choices, Character)> {
    let l = &*LISTS;
    let (mut faction, mut body, mut mentor, mut power, mut weapon, mut movement, mut personality) = (None, None, None, None, None, None, None);
    for &pick in &request.picks {
        faction = named(&l.factions, pick).map(|name| (pick, name)).or(faction);
        body = l.bodies.iter().rev().find(|b| b.id == pick).or(body);
        mentor = l.mentors.iter().rev().find(|m| m.id == pick).or(mentor);
        power = named(&l.powers, pick).map(|name| (pick, name)).or(power);
        movement = named(&l.movement, pick).map(|name| (pick, name)).or(movement);
        personality = named(&l.personalities, pick).map(|_| pick).or(personality);
        weapon = l.weapons.iter().rev().find(|w| w.style == pick).or(weapon);
    }
    let (Some(faction), Some(body), Some(mentor), Some(power), Some(weapon), Some(movement)) = (faction, body, mentor, power, weapon, movement) else {
        return no("a pick that is in none of the creator's lists");
    };
    let choices = Choices {
        faction: faction.0, body: body.id, mentor: mentor.id, origin: mentor.origin, power: power.0, weapon: weapon.id, weapon_style: weapon.style,
        movement: movement.0, personality: personality.unwrap_or(0), height_bits: body.height,
    };
    let styles: HashMap<u32, &Style> = l.styles.iter().map(|style| (style.id, style)).collect();
    let mut pieces = vec![Piece::default(); 20];
    for id in [body.upper, body.lower].iter().chain(&request.styles) {
        let Some(style) = styles.get(id) else { continue };
        let mesh = |family| style.meshes.iter().rev().find(|m| m.0 == family).map(|m| m.1.as_str());
        if let (Some(mesh), 0..20) = (mesh(body.family).or_else(|| mesh(ANY)).filter(|m| !m.is_empty()), style.slot) {
            pieces[style.slot as usize] = Piece { style: *id, slot: S(style.slot), mesh: text(mesh), flags: [0, 0, (style.slot == 19) as u8, 1], ..Piece::default() };
        }
    }
    let appearance = Appearance {
        pieces, palette: request.palette.clone(), colours: request.colours.clone(), bytes_60: request.bytes_164.clone(), bytes_80: vec![0; 20], integers_a0: vec![S(0); 20],
        strings_c0: vec![(u32::MAX, Vec::new()); 3], ..Appearance::default()
    };
    // Hope is this server's own: the game is told it is the power whose animations it borrows.
    let shown = if power.0 == powers::SETS.hope.creator { powers::SETS.hope.runs_as } else { power.0 };
    let character = Character {
        name: request.name.clone(), labels: [faction.1, power.1, weapon.name.as_str(), movement.1, mentor.name.as_str()].map(|label| Label::new(&text(label))), u8_1cd: 1, tree: text(&body.tree),
        height: body.height, idle: text(&weapon.idle), power: shown, i32_360: S(-1), appearance, ..Character::default()
    };
    Ok((choices, character))
}

/// The creator's lists, with the game's own number put back in so it takes them as the answer to its request.
pub fn lists(recorded: &[u8], request: &[u8]) -> Option<Vec<u8>> {
    let echo = crate::wire::open::<Base>(LISTS_REQUEST, request)?.echo;
    let mut r = crate::codec::Read::new(recorded.get(4..)?);
    Base::take(&mut r)?;
    let mut out = crate::wire::message(crate::wire::kind(recorded), &Base { u64_9c: echo.0 as u64, raw_a4: b"LOCALTESTSESSION".to_vec(), echo });
    out.extend_from_slice(r.rest());
    Some(out)
}
