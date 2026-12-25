//! The powers this server runs by rules of its own, each from its list in the world folder: `rage.json`, `hope.json`
//! and `ice.json`, next to Fire's `fire-numbers.json` and the game's own rows for Fire and Ice. The lists are what a
//! person changes; here is how the rows the game looks up are made from them, and the files the server reads its
//! rules from: `powers.json`, `combat-hope.json`, `combat-ice.json`, `learned.json` and `roster.json`.
use crate::bake::Bake;
use crate::lists;
use crate::rows::{Ability, Page, Trait};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use server::character::Label;
use server::wire::{Wire, S};

const RAGE: &str = "rage.json";
const HOPE: &str = "hope.json";
const ICE: &str = "ice.json";
const FIRE_ROWS: &str = "fire-ability-definitions.json";
const ICE_ROWS: &str = "ice-ability-definitions.json";
const FIRE_NUMBERS: &str = "fire-numbers.json";
/// Fire's number in the hero creator. "You learned ..." for Fire and for Ice both come under it.
const FIRE: u32 = 2666;
/// How far an ability made here reaches at least, and the move a hero makes for one of Rage's.
const REACH: f32 = 6.0;
const RAGE_MOVE: u32 = 666_073;

#[derive(Deserialize)]
pub struct RagePower {
    pub identifier: u32,
    pub name: String,
    pub icon: String,
    pub description: String,
    pub level: i32,
    pub cost: u16,
    pub cooldown_ms: u32,
    pub cost_type: String,
    pub asset: String,
    pub duration: f64,
}

#[derive(Deserialize)]
pub struct RageTraits {
    first: u32,
    category: u32,
    title: String,
    about: String,
    icon: String,
}

#[derive(Deserialize)]
pub struct Rage {
    pub creator: u32,
    effects: String,
    traits: RageTraits,
    pub powers: Vec<RagePower>,
}

#[derive(Deserialize)]
pub struct Layer {
    pub after: f64,
    pub on: String,
    pub effect: String,
}

/// An ability of Hope, or a move of a combo.
#[derive(Deserialize)]
pub struct HopePower {
    pub identifier: u32,
    pub name: String,
    /// A move of a combo has the icon of the ability it follows.
    icon: Option<String>,
    cost: u16,
    cooldown_ms: u32,
    reach: f32,
    animation_key: u32,
    pub caster_fx: Vec<String>,
    pub target_fx: Vec<String>,
    text: String,
    pub effect_seconds: f64,
    pub effect_delay: f64,
    pub layers: Vec<Layer>,
    pub aura: String,
    #[serde(default)]
    combo: Vec<HopePower>,
}

#[derive(Deserialize)]
pub struct HopeCreator {
    pub id: u32,
    pub runs_as: u32,
    pub styled_on: String,
    pub name: String,
    pub description: String,
    pub order: u32,
    pub preview_animation: String,
    pub preview_effect: String,
    pub react_animation: String,
    pub select_effect: String,
}

#[derive(Deserialize)]
pub struct Hope {
    pub creator: HopeCreator,
    pub ring: String,
    pub hint: String,
    pub powers: Vec<HopePower>,
}

#[derive(Deserialize)]
struct IcePower {
    id: u32,
    damage: Value,
    area: Value,
    stand_in_effect: Option<String>,
}

#[derive(Deserialize)]
struct Ice {
    starter: Value,
    range: Value,
    reflection: Value,
    powers: Vec<IcePower>,
}

#[derive(Deserialize)]
pub struct Effects {
    pub caster: String,
    pub target: String,
}

#[derive(Deserialize)]
pub struct FireNumbers {
    pub id: u32,
    pub name: String,
    pub effects: Effects,
}

#[derive(Deserialize)]
struct FireFile {
    abilities: Vec<FireNumbers>,
}

#[derive(Deserialize)]
struct RowLine {
    id: u32,
    wire: String,
}

#[derive(Deserialize)]
struct RowsFile {
    definitions: Vec<RowLine>,
}

pub struct Sets {
    pub rage: Rage,
    pub hope: Hope,
    ice: Ice,
    /// The lists as they are written, for what goes to the server unchanged.
    rage_list: Map<String, Value>,
    hope_list: Map<String, Value>,
    /// The game's own rows of every Fire ability, and of the Ice abilities that were recorded.
    pub fire_rows: Vec<Ability>,
    pub ice_rows: Vec<Ability>,
    pub fire: Vec<FireNumbers>,
}

/// The game's own rows of a power, as they were recorded. A line that does not read back to its own bytes is not a row.
fn rows(bake: &Bake, name: &str) -> Result<Vec<Ability>, String> {
    let file: RowsFile = lists::read(&bake.world, name)?;
    file.definitions.iter().map(|line| {
        let wire = lists::hex(name, &line.wire)?;
        Ability::read(&wire).filter(|row| row.bytes() == wire && row.identifier == line.id).ok_or_else(|| format!("{name}: the row of {} is not one the game would read.", line.id))
    }).collect()
}

fn text(label: &str) -> Label {
    Label::new(label.as_bytes())
}

/// An ability made here, on the cast every hero can play: its name, text, icon and effect. What it costs comes after.
fn cast(identifier: u32, name: &str, about: &str, icon: &str, effect: &str) -> Ability {
    let mut row = Ability::empty();
    row.shown.name = text(name);
    row.shown.description = text(about);
    row.shown.halves = [0, 65436];
    row.shown.icon = icon.as_bytes().to_vec();
    row.identifier = identifier;
    row.effect = effect.as_bytes().to_vec();
    row.reach = REACH.to_bits();
    row.animation = RAGE_MOVE;
    // The rest is what the game's own active abilities of weapons and movement have in common.
    row.word_10 = 52;
    row.integer_74 = S(3);
    row.word_7c = 0;
    row.integer_b0 = S(0);
    row.word_b4 = 1f32.to_bits();
    row.integer_b8 = S(0);
    row.word_bc = 0;
    row.set_2f0 = vec![0];
    row.word_6c = 328_497;
    row.word_70 = 819_689;
    row.set_114 = vec![18_076, 598_365];
    row
}

impl Rage {
    pub fn rows(&self) -> Vec<Ability> {
        self.powers.iter().map(|power| {
            let about = format!("{}. Unlocks at level {}. Private server mechanics; costs {} {}.", power.name, power.level, power.cost, power.cost_type);
            let mut row = cast(power.identifier, &power.name, &about, &power.icon, &format!("{}.{}", self.effects, power.asset));
            (row.cost, row.supercharge) = if power.cost_type == "supercharge" { (0, power.cost) } else { (power.cost, 0) };
            row.cooldown_ms = power.cooldown_ms;
            row
        }).collect()
    }

    /// The lines of the Traits menu: one for each ability, numbered from the list's first.
    pub fn traits(&self) -> Vec<Trait> {
        self.powers.iter().zip(self.traits.first..).map(|(power, identifier)| Trait {
            identifier, page: self.traits.category, rank_min: 0, rank_max: 1, point_cost: 0, word_14: u32::MAX, word_18: u32::MAX, integer_1c: 0, level: power.level, integer_24: 0,
            word_28: 0, overrides: crate::rows::Empty, abilities: vec![power.identifier], integer_74: 0,
            text: (text(&power.name), text(&format!("{} - private Rage power", power.name)), power.icon.as_bytes().to_vec()),
            references: crate::rows::Empty, prerequisites: crate::rows::Empty, literal: 1,
        }).collect()
    }

    /// The page of the Traits menu they are on. The game's own pages write their texts with a zero where ours have a one.
    pub fn page(&self) -> Page {
        let plain = |words: &str| Label { u8_01: 0, ..text(words) };
        Page {
            identifier: self.traits.category, integer_04: S(1), integer_08: S(1), word_0c: 0, group_10: 1, name: plain(&self.traits.title), description: plain(&self.traits.about),
            icon: self.traits.icon.as_bytes().to_vec(), raw_d8: b"Power".to_vec(), raw_f4: b"Power".to_vec(), overrides: crate::rows::Empty, predicate: u32::MAX,
        }
    }

    pub fn numbers(&self) -> Vec<u32> {
        let traits = (self.traits.first..).take(self.powers.len());
        self.powers.iter().map(|power| power.identifier).chain(traits).chain([self.traits.category, self.creator]).collect()
    }
}

impl Hope {
    /// The abilities, then the moves of their combos.
    pub fn all(&self) -> impl Iterator<Item = &HopePower> {
        self.powers.iter().chain(self.powers.iter().flat_map(|power| &power.combo))
    }

    pub fn rows(&self) -> Result<Vec<Ability>, String> {
        let roots = self.powers.iter().map(|power| (power, power));
        let moves = self.powers.iter().flat_map(|power| power.combo.iter().map(move |part| (part, power)));
        roots.chain(moves).map(|(power, root)| {
            let icon = power.icon.as_ref().or(root.icon.as_ref()).ok_or_else(|| format!("{HOPE}: {} has no icon.", root.name))?;
            let effect = power.caster_fx.first().ok_or_else(|| format!("{HOPE}: {} has no caster_fx.", power.name))?;
            let mut row = cast(power.identifier, &power.name, &power.text, icon, effect);
            (row.cost, row.cooldown_ms) = (power.cost, power.cooldown_ms);
            row.animation = power.animation_key;
            row.reach = power.reach.max(REACH).to_bits();
            Ok(row)
        }).collect()
    }
}

impl Sets {
    pub fn read(bake: &Bake) -> Result<Self, String> {
        let rage_list: Map<String, Value> = lists::read(&bake.world, RAGE)?;
        let hope_list: Map<String, Value> = lists::read(&bake.world, HOPE)?;
        let rage: Rage = serde_json::from_value(Value::Object(rage_list.clone())).map_err(|why| format!("{RAGE}: {why}"))?;
        let hope: Hope = serde_json::from_value(Value::Object(hope_list.clone())).map_err(|why| format!("{HOPE}: {why}"))?;
        let ice: Ice = lists::read(&bake.world, ICE)?;
        let (fire_rows, ice_rows) = (rows(bake, FIRE_ROWS)?, rows(bake, ICE_ROWS)?);
        if let Some(missing) = ice.powers.iter().find(|power| !ice_rows.iter().any(|row| row.identifier == power.id)) {
            return Err(format!("{ICE} has the ability {}, and {ICE_ROWS} has no row for it.", missing.id));
        }
        let fire: FireFile = lists::read(&bake.world, FIRE_NUMBERS)?;
        Ok(Self { rage, hope, ice, rage_list, hope_list, fire_rows, ice_rows, fire: fire.abilities })
    }

    /// The Ice abilities this server plays, in the list's order, each with the game's row of it.
    fn ice(&self) -> impl Iterator<Item = (&IcePower, &Ability)> {
        self.ice.powers.iter().filter_map(|power| Some((power, self.ice_rows.iter().find(|row| row.identifier == power.id)?)))
    }

    /// Every number that is an ability, a trait or a power of ours: lookups of these the server answers itself.
    pub fn numbers(&self) -> Vec<u32> {
        let rows = self.fire_rows.iter().chain(&self.ice_rows).map(|row| row.identifier);
        self.rage.numbers().into_iter().chain(rows).chain(self.hope.all().map(|power| power.identifier)).collect()
    }
}

/// An entry of a list without the names that are only for the bake.
fn without(entry: &Value, names: &[&str]) -> Map<String, Value> {
    entry.as_object().map(|entry| entry.iter().filter(|(name, _)| !names.contains(&name.as_str())).map(|(name, value)| (name.clone(), value.clone())).collect()).unwrap_or_default()
}

/// An ability of Hope as the server reads it: all of its entry but its icon and its combo, the further effects in
/// the short form.
fn hope_rules(entry: &Value) -> Value {
    let mut out = without(entry, &["icon", "combo", "button"]);
    let layers = entry["layers"].as_array().map(|layers| layers.iter().map(|layer| json!([layer["after"], layer["on"], layer["effect"]])).collect::<Vec<_>>());
    out.insert("layers".to_string(), json!(layers.unwrap_or_default()));
    Value::Object(out)
}

fn entries<'a>(list: &'a Map<String, Value>, name: &str) -> impl Iterator<Item = &'a Value> {
    list.get(name).and_then(Value::as_array).into_iter().flatten()
}

fn powers(sets: &Sets) -> Value {
    let (rage, hope) = (&sets.rage_list, &sets.hope_list);
    let rage_powers: Vec<Value> = entries(rage, "powers").map(|entry| Value::Object(without(entry, &["icon", "description"]))).collect();
    let hope_powers: Vec<Value> = entries(hope, "powers").map(hope_rules).collect();
    json!({
        "Rage": { "creator": rage.get("creator"), "starter": rage.get("starter"), "first": rage.get("first"), "bar": rage.get("bar"), "powers": rage_powers },
        "Ice": { "starter": sets.ice.starter },
        "Hope": { "creator": sets.hope.creator.id, "runs_as": sets.hope.creator.runs_as, "starter": hope.get("starter"), "powers": hope_powers },
    })
}

fn combat_hope(sets: &Sets) -> Value {
    let hope = &sets.hope_list;
    let rules = hope.get("combo_rules").cloned().unwrap_or(Value::Null);
    let combos: Vec<Value> = entries(hope, "powers").filter_map(|power| {
        let moves = power["combo"].as_array().filter(|moves| !moves.is_empty())?;
        Some(json!({ "root": power["identifier"], "buttons": moves.iter().map(|part| part["button"].clone()).collect::<Vec<_>>(), "moves": moves.iter().map(hope_rules).collect::<Vec<_>>() }))
    }).collect();
    json!({
        "window": rules["window"], "least_between": rules["least_between"], "mark_seconds": hope.get("mark_seconds"), "taps": rules["taps"], "holds": rules["holds"],
        "ranged": rules["ranged"], "combos": combos,
    })
}

/// Ice costs, rests and looks as the game's own rows say; the damage and the reach are ours.
fn combat_ice(sets: &Sets) -> Result<Value, String> {
    let powers = sets.ice().map(|(power, row)| {
        let primary = match (&power.stand_in_effect, row.effect.is_empty()) {
            (_, false) => lists::text(&row.effect),
            (Some(effect), true) => effect.clone(),
            (None, true) => return Err(format!("{ICE}: the game names no effect for {}, so it needs a stand_in_effect.", power.id)),
        };
        Ok(json!({ "id": power.id, "cost": row.cost, "cooldown_ms": row.cooldown_ms, "damage": power.damage, "area": power.area, "primary": primary, "secondary": lists::text(&row.effect_2) }))
    }).collect::<Result<Vec<_>, String>>()?;
    Ok(json!({ "range": sets.ice.range, "reflection": sets.ice.reflection, "powers": powers }))
}

/// "You learned ...": the name and icon of each ability, set by set in the order the server asks them.
fn learned(sets: &Sets) -> Result<Value, String> {
    let set = |power: u32, rows: &[Ability]| json!([power, rows.iter().map(|row| (row.identifier.to_string(), json!([row.name(), row.icon()]))).collect::<Map<String, Value>>()]);
    Ok(json!([set(sets.rage.creator, &sets.rage.rows()), set(sets.hope.creator.runs_as, &sets.hope.rows()?), set(FIRE, &sets.fire_rows), set(FIRE, &sets.ice_rows)]))
}

/// What the launcher's list of heroes needs besides the player file: the names of abilities, and how long the ship is.
fn roster(bake: &Bake, sets: &Sets) -> Result<Value, String> {
    let mut names = Map::new();
    names.extend(sets.fire.iter().map(|ability| (ability.id.to_string(), json!(ability.name))));
    names.extend(sets.rage.powers.iter().map(|power| (power.identifier.to_string(), json!(power.name))));
    names.extend(sets.ice().map(|(power, row)| (power.id.to_string(), json!(row.name()))));
    let ship: crate::script::File = lists::read(&bake.world, "ship-script.json")?;
    Ok(json!({ "names": names, "ship_steps": ship.steps.len() }))
}

pub fn bake(bake: &Bake) -> Result<(), String> {
    let sets = Sets::read(bake)?;
    let write = |name: &str, value: Value| bake.write(name, value.to_string().as_bytes());
    write("powers.json", powers(&sets))?;
    write("combat-hope.json", combat_hope(&sets))?;
    write("combat-ice.json", combat_ice(&sets)?)?;
    write("learned.json", learned(&sets)?)?;
    write("roster.json", roster(bake, &sets)?)
}
