//! `area-casts.json.gz`: what an area tells everybody when a hero uses an ability. The fields of the ability's row
//! that the announcement carries, and what burns, glows or flies with it.
use crate::bake::Bake;
use crate::lists::{exact, text};
use crate::rows::Ability;
use crate::sets::Sets;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// A Rage effect stays at least this long, however short the ability's own time is.
const RAGE_LEAST_SECONDS: f64 = 2.0;

fn row(row: &Ability) -> Value {
    json!({
        "first": text(&row.effect), "second": text(&row.effect_2), "words": [row.animation, row.word_64, row.word_68], "i32_40": row.integer_74.0, "u32_44": row.word_7c,
        "i32_48": row.word_10 as i32, "i32_54": row.integer_b0.0, "halves": row.shown.halves, "impact": row.effects.first().map(|effect| text(effect)),
    })
}

fn or_none(effect: &str) -> Option<&str> {
    Some(effect).filter(|effect| !effect.is_empty())
}

pub fn bake(bake: &Bake) -> Result<(), String> {
    let sets = Sets::read(bake)?;
    let (rage_rows, hope_rows) = (sets.rage.rows(), sets.hope.rows()?);
    let rows: BTreeMap<u32, &Ability> = sets.fire_rows.iter().chain(&rage_rows).chain(&hope_rows).map(|row| (row.identifier, row)).collect();
    let mut numbers: Vec<u32> = rows.keys().copied().chain(sets.fire.iter().map(|ability| ability.id)).collect();
    numbers.sort_unstable();
    numbers.dedup();
    let mut abilities = Map::new();
    for number in numbers {
        let mut one = Map::new();
        if let Some(found) = rows.get(&number) {
            one.insert("definition".to_string(), row(found));
        }
        if let Some(power) = sets.hope.all().find(|power| power.identifier == number) {
            let layers: Vec<Value> = power.layers.iter().map(|layer| json!({ "delay": exact(layer.after), "on_target": layer.on == "target", "effect": layer.effect })).collect();
            one.insert("hope".to_string(), json!({
                "aura": or_none(&power.aura), "seconds": exact(power.effect_seconds), "delay": exact(power.effect_delay), "layers": layers, "caster": power.caster_fx,
                "target": power.target_fx,
            }));
        } else if let Some(power) = sets.rage.powers.iter().find(|power| power.identifier == number) {
            one.insert("rage".to_string(), exact(power.duration.max(RAGE_LEAST_SECONDS)));
        } else if let Some(ability) = sets.fire.iter().find(|ability| ability.id == number) {
            one.insert("fire".to_string(), json!({ "caster": or_none(&ability.effects.caster), "target": or_none(&ability.effects.target) }));
        }
        abilities.insert(number.to_string(), Value::Object(one));
    }
    bake.write("area-casts.json.gz", json!({ "ring": sets.hope.ring, "abilities": abilities }).to_string().as_bytes())
}
