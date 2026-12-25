//! The objectives of a story: what the game shows under "what to do now", and the markers on the map. The game keeps
//! two lists by number (objectives, markers) and a title, and is told changes to them. A story's steps are such
//! changes, written out readably in a list of the world folder or as the recorded bytes in the story's script. From
//! them comes, for every step, the change itself and the whole state after it, for a game that joins in the middle.
use serde::Deserialize;
use serde_json::Value;
use server::codec::{Read, Write};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// The game's own limits for a text and for the words filled into one.
const LONGEST_TEXT: usize = 0x1000;
const MOST_WORDS: usize = 0x100;
/// How the game numbers the two kinds of entries.
const OBJECTIVE: u16 = 50;
const MARKER: u16 = 52;

/// A word to fill into a text.
#[derive(Clone, Deserialize)]
struct Word {
    key: String,
    value: String,
    u8_5d: u8,
    u32_50: u32,
    i32_54: i32,
    i32_58: i32,
    u8_5c: u8,
}

#[derive(Clone, Deserialize)]
struct More {
    ref_u64: u64,
    params: Vec<Word>,
}

/// A text as the game is told one. Fields named by a number are carried as they were recorded.
#[derive(Clone, Deserialize)]
struct Text {
    u8_0: u8,
    u8_1: u8,
    category: i32,
    text: String,
    has_ext: u8,
    ext: Option<More>,
}

#[derive(Clone, Deserialize)]
struct Objective {
    #[serde(flatten)]
    text: Text,
    progress: u32,
    goal: u32,
    flag: u8,
    tail_signed: i32,
}

#[derive(Clone, Deserialize)]
struct Marker {
    u32_0: u32,
    u32_4: u32,
    u8_8: u8,
    u8_9: u8,
    i32_c: i32,
    text: String,
    has_ext: u8,
    ext: Option<More>,
    position: [f32; 3],
    f_70: f32,
    f_74: f32,
    u8_78: u8,
}

#[derive(Clone)]
enum Entry {
    Objective(Objective),
    Marker(Marker),
}

#[derive(Clone)]
enum Change {
    Set(u64, Entry),
    Erase(u64),
    Clear,
    /// Starts the counting of changes anew. Nothing in the lists changes.
    Reset,
}

#[derive(Clone)]
enum Property {
    Title(Text),
    /// 1: the objectives, 2: the markers.
    List { index: u8, sequence: u16, changes: Vec<Change> },
}

#[derive(Clone)]
pub struct Message(Vec<Property>);

// ---- as a list of the world folder holds them

#[derive(Deserialize)]
struct ChangeLine {
    #[serde(rename = "type")]
    kind: u8,
    key: Option<u64>,
    value_type: Option<u16>,
    value: Option<Value>,
    raw: Option<Value>,
    raw_value: Option<Value>,
}

#[derive(Deserialize)]
struct PropertyLine {
    index: u8,
    title: Option<Text>,
    sequence: Option<u16>,
    changes: Option<Vec<ChangeLine>>,
    raw: Option<Value>,
}

#[derive(Deserialize)]
struct MessageLine {
    properties: Vec<PropertyLine>,
}

fn entry_type(index: u8) -> u16 {
    if index == 1 { OBJECTIVE } else { MARKER }
}

fn checked_words(has: u8, more: &Option<More>) -> Result<(), String> {
    let fits = |text: &String| text.len() <= LONGEST_TEXT;
    let right = has <= 1 && (has == 1) == more.is_some() && more.as_ref().is_none_or(|more| more.params.len() <= MOST_WORDS && more.params.iter().all(|word| fits(&word.key) && fits(&word.value)));
    if right { Ok(()) } else { Err("an objective's extra words are not as the game takes them".to_string()) }
}

fn checked_text(text: &Text) -> Result<(), String> {
    if text.text.len() > LONGEST_TEXT {
        return Err("an objective's text is longer than the game takes".to_string());
    }
    checked_words(text.has_ext, &text.ext)
}

fn checked(entry: Entry) -> Result<Entry, String> {
    match &entry {
        Entry::Objective(objective) => {
            checked_text(&objective.text)?;
            if objective.goal != 0 && objective.progress > objective.goal {
                return Err("an objective is further than its goal".to_string());
            }
        }
        Entry::Marker(marker) => {
            checked_words(marker.has_ext, &marker.ext)?;
            if marker.text.len() > LONGEST_TEXT || ![marker.position[0], marker.position[1], marker.position[2], marker.f_70, marker.f_74].iter().all(|v| v.is_finite()) {
                return Err("a marker's text or place is not as the game takes it".to_string());
            }
        }
    }
    Ok(entry)
}

fn checked_message(properties: Vec<Property>) -> Result<Message, String> {
    let indexes: Vec<u8> = properties.iter().map(|property| if let Property::List { index, .. } = property { *index } else { 0 }).collect();
    if properties.len() > 3 || indexes.iter().enumerate().any(|(at, index)| indexes[..at].contains(index)) {
        return Err("an objective step names a list twice".to_string());
    }
    if properties.iter().any(|property| matches!(property, Property::List { changes, .. } if changes.len() > 0xffff)) {
        return Err("an objective step has more changes than the game takes".to_string());
    }
    Ok(Message(properties))
}

impl Message {
    /// A step as `ship-objectives.json` writes it.
    pub fn from_list(step: Value) -> Result<Self, String> {
        let unreadable = |why: serde_json::Error| format!("an objective step can't be read: {why}");
        let step: MessageLine = serde_json::from_value(step).map_err(unreadable)?;
        let mut properties = Vec::new();
        for line in step.properties {
            let property = match (line.index, line.title, line.sequence, line.changes, line.raw) {
                (0, Some(title), _, _, None) => {
                    checked_text(&title)?;
                    Property::Title(title)
                }
                (index @ (1 | 2), None, Some(sequence), Some(lines), None) => {
                    let mut changes = Vec::new();
                    for line in lines {
                        changes.push(match (line.kind, line.key, line.value, line.raw.or(line.raw_value)) {
                            (3, Some(key), Some(value), None) if line.value_type == Some(entry_type(index)) => {
                                let entry = if index == 1 { serde_json::from_value(value).map(Entry::Objective) } else { serde_json::from_value(value).map(Entry::Marker) };
                                Change::Set(key, checked(entry.map_err(unreadable)?)?)
                            }
                            (4, Some(key), _, None) => Change::Erase(key),
                            (5, ..) => Change::Clear,
                            (6, ..) => Change::Reset,
                            _ => return Err("an objective step has a change nobody knows".to_string()),
                        });
                    }
                    Property::List { index, sequence, changes }
                }
                _ => return Err("an objective step has a list nobody knows".to_string()),
            };
            properties.push(property);
        }
        checked_message(properties)
    }

    /// A step as it was recorded. None: it is not made as every step seen so far was.
    pub fn from_bytes(payload: &[u8]) -> Option<Self> {
        let mut r = Read::new(payload);
        let mut properties = Vec::new();
        for _ in 0..r.u8()? {
            let index = r.u8()?;
            if index == 0 {
                properties.push(Property::Title(text(&mut r)?));
                continue;
            }
            if index > 2 {
                return None;
            }
            let (count, sequence) = (r.u16()?, r.u16()?);
            let mut changes = Vec::new();
            for _ in 0..count {
                let (kind, mut body) = r.blob()?.split_first().map(|(kind, body)| (*kind, Read::new(body)))?;
                let change = match kind {
                    3 => {
                        let (key, entry_type) = (u64(&mut body)?, body.u16()?);
                        let entry = match (index, entry_type) {
                            (1, OBJECTIVE) => Entry::Objective(Objective { text: text(&mut body)?, progress: body.u32()?, goal: body.u32()?, flag: body.u8()?, tail_signed: body.signed()? }),
                            (2, MARKER) => {
                                let (u32_0, u32_4, u8_8, u8_9, i32_c, words) = (body.u32()?, body.u32()?, body.u8()?, body.u8()?, body.signed()?, body.text()?);
                                let (has_ext, ext) = more(&mut body)?;
                                let mut float = || body.u32().map(f32::from_bits);
                                let (position, f_70, f_74) = ([float()?, float()?, float()?], float()?, float()?);
                                Entry::Marker(Marker { u32_0, u32_4, u8_8, u8_9, i32_c, text: String::from_utf8(words.to_vec()).ok()?, has_ext, ext, position, f_70, f_74, u8_78: body.u8()? })
                            }
                            _ => return None,
                        };
                        Change::Set(key, checked(entry).ok()?)
                    }
                    4 => Change::Erase(u64(&mut body)?),
                    5 => Change::Clear,
                    6 => Change::Reset,
                    _ => return None,
                };
                if !body.rest.is_empty() {
                    return None;
                }
                changes.push(change);
            }
            properties.push(Property::List { index, sequence, changes });
        }
        if !r.rest.is_empty() {
            return None;
        }
        checked_message(properties).ok()
    }

    /// As the game is told it.
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = vec![self.0.len() as u8];
        for property in &self.0 {
            match property {
                Property::Title(title) => write_text(out.raw(&[0]), title),
                Property::List { index, sequence, changes } => {
                    out.raw(&[*index]).raw(&(changes.len() as u16).to_be_bytes()).raw(&sequence.to_be_bytes());
                    for change in changes {
                        let mut body = Vec::new();
                        match change {
                            Change::Set(key, entry) => {
                                body.raw(&[3]).raw(&key.to_be_bytes()).raw(&entry_type(*index).to_be_bytes());
                                match entry {
                                    Entry::Objective(objective) => {
                                        write_text(&mut body, &objective.text);
                                        body.raw(&objective.progress.to_be_bytes()).raw(&objective.goal.to_be_bytes()).raw(&[objective.flag]).signed(objective.tail_signed);
                                    }
                                    Entry::Marker(marker) => {
                                        body.raw(&marker.u32_0.to_be_bytes()).raw(&marker.u32_4.to_be_bytes()).raw(&[marker.u8_8, marker.u8_9]).signed(marker.i32_c).text(marker.text.as_bytes());
                                        write_more(&mut body, marker.has_ext, &marker.ext);
                                        for float in [marker.position[0], marker.position[1], marker.position[2], marker.f_70, marker.f_74] {
                                            body.raw(&float.to_bits().to_be_bytes());
                                        }
                                        body.raw(&[marker.u8_78]);
                                    }
                                }
                            }
                            Change::Erase(key) => {
                                body.raw(&[4]).raw(&key.to_be_bytes());
                            }
                            Change::Clear => body.push(5),
                            Change::Reset => body.push(6),
                        }
                        out.blob(&body);
                    }
                }
            }
        }
        out
    }
}

fn u64(r: &mut Read) -> Option<u64> {
    Some(u64::from_be_bytes(r.raw(8)?.try_into().ok()?))
}

fn more(r: &mut Read) -> Option<(u8, Option<More>)> {
    let has = r.u8()?;
    if has == 0 {
        return Some((0, None));
    }
    let (ref_u64, count) = (u64(r)?, r.unsigned()? as usize);
    if count > MOST_WORDS {
        return None;
    }
    let words = |r: &mut Read| String::from_utf8(r.text().filter(|text| text.len() <= LONGEST_TEXT)?.to_vec()).ok();
    let params = (0..count).map(|_| Some(Word { key: words(r)?, value: words(r)?, u8_5d: r.u8()?, u32_50: r.u32()?, i32_54: r.signed()?, i32_58: r.signed()?, u8_5c: r.u8()? })).collect::<Option<Vec<_>>>()?;
    Some((has, Some(More { ref_u64, params })))
}

fn text(r: &mut Read) -> Option<Text> {
    let (u8_0, u8_1, category, words) = (r.u8()?, r.u8()?, r.signed()?, r.text()?);
    let (has_ext, ext) = more(r)?;
    let text = Text { u8_0, u8_1, category, text: String::from_utf8(words.to_vec()).ok()?, has_ext, ext };
    checked_text(&text).ok().map(|()| text)
}

fn write_more(out: &mut Vec<u8>, has: u8, more: &Option<More>) {
    out.push(has);
    if let Some(more) = more {
        out.raw(&more.ref_u64.to_be_bytes()).unsigned(more.params.len() as u32);
        for word in &more.params {
            out.text(word.key.as_bytes()).text(word.value.as_bytes()).raw(&[word.u8_5d]).raw(&word.u32_50.to_be_bytes()).signed(word.i32_54).signed(word.i32_58).raw(&[word.u8_5c]);
        }
    }
}

fn write_text(out: &mut Vec<u8>, text: &Text) {
    out.raw(&[text.u8_0, text.u8_1]).signed(text.category).text(text.text.as_bytes());
    write_more(out, text.has_ext, &text.ext);
}

/// The steps of a story, and what the lists hold after each.
pub struct Timeline {
    steps: Vec<Message>,
    after: Vec<Message>,
}

impl Timeline {
    pub fn new(steps: Vec<Message>) -> Self {
        let (mut title, mut lists) = (None, [BTreeMap::new(), BTreeMap::new()]);
        let mut after = Vec::new();
        for step in &steps {
            for property in &step.0 {
                match property {
                    Property::Title(now) => title = Some(now.clone()),
                    Property::List { index, changes, .. } => {
                        let list = &mut lists[usize::from(*index) - 1];
                        for change in changes {
                            match change {
                                Change::Set(key, entry) => drop(list.insert(*key, entry.clone())),
                                Change::Erase(key) => drop(list.remove(key)),
                                Change::Clear => list.clear(),
                                Change::Reset => {}
                            }
                        }
                    }
                }
            }
            // For a game that just came: the title, then both lists emptied and filled again, so nothing old stays.
            let mut whole: Vec<Property> = title.iter().cloned().map(Property::Title).collect();
            for (index, list) in lists.iter().enumerate() {
                let entries = list.iter().map(|(key, entry)| Change::Set(*key, entry.clone()));
                whole.push(Property::List { index: index as u8 + 1, sequence: 0, changes: std::iter::once(Change::Clear).chain(entries).collect() });
            }
            after.push(Message(whole));
        }
        Self { steps, after }
    }

    /// What the game is told when the story reaches this step.
    pub fn change(&self, step: usize) -> Vec<u8> {
        self.steps[step].bytes()
    }

    /// Everything a game needs that joins at this step.
    pub fn whole(&self, step: usize) -> Vec<u8> {
        self.after[step].bytes()
    }
}

/// A fingerprint of the recorded steps. A readable list of objectives names the one it was written from, so a list
/// that belongs to another script is noticed.
pub fn fingerprint(payloads: &[Vec<u8>]) -> String {
    let mut digest = Sha256::new();
    for payload in payloads {
        digest.update((payload.len() as u32).to_be_bytes());
        digest.update(payload);
    }
    digest.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One step: the objective `key` is set to `words`.
    fn set(key: u64, words: &[u8]) -> Vec<u8> {
        let mut entry = vec![3];
        entry.raw(&key.to_be_bytes()).raw(&OBJECTIVE.to_be_bytes()).raw(&[0, 0]).signed(2).text(words).raw(&[0]).raw(&[0, 0, 0, 0, 0, 0, 0, 1, 1]).signed(0);
        let mut out = vec![1, 1, 0, 1, 0, 0];
        out.blob(&entry);
        out
    }

    #[test]
    fn a_recorded_step_goes_both_ways() {
        let step = set(4, b"Clear Debris from Door");
        assert_eq!(Message::from_bytes(&step).map(|message| message.bytes()), Some(step.clone()));
        // Cut off anywhere, or with something behind it, it is nothing.
        assert!((0..step.len()).all(|size| Message::from_bytes(&step[..size]).is_none()));
        assert!(Message::from_bytes(&[&step[..], &[0]].concat()).is_none());
    }

    #[test]
    fn the_same_step_from_a_list() {
        let line = serde_json::json!({"properties": [{"index": 1, "sequence": 0, "changes": [{"type": 3, "key": 4, "value_type": 50, "value":
            {"u8_0": 0, "u8_1": 0, "category": 2, "text": "Clear Debris from Door", "has_ext": 0, "ext": null, "progress": 0, "goal": 1, "flag": 1, "tail_signed": 0}}]}]});
        assert_eq!(Message::from_list(line.clone()).map(|message| message.bytes()), Ok(set(4, b"Clear Debris from Door")));
        let mut further = line;
        further["properties"][0]["changes"][0]["value"]["progress"] = 2.into();
        assert!(Message::from_list(further).is_err(), "further than its goal");
    }

    #[test]
    fn a_game_that_joins_late_gets_what_is_left() {
        let erase = [&[1, 1, 0, 1, 0, 0][..], &[0, 0, 0, 9, 4, 0, 0, 0, 0, 0, 0, 0, 4]].concat();
        let steps = [set(4, b"first"), erase, set(5, b"second")].iter().map(|step| Message::from_bytes(step)).collect::<Option<Vec<_>>>().unwrap();
        let story = Timeline::new(steps);
        // Both lists emptied, and the objectives filled with the only one that is left.
        let only = Message::from_bytes(&set(5, b"second")).unwrap();
        let Property::List { changes, .. } = &only.0[0] else { panic!() };
        let whole = Message(vec![Property::List { index: 1, sequence: 0, changes: [vec![Change::Clear], changes.clone()].concat() }, Property::List { index: 2, sequence: 0, changes: vec![Change::Clear] }]);
        assert_eq!(story.whole(2), whole.bytes());
        assert_eq!(story.change(2), set(5, b"second"));
    }
}
