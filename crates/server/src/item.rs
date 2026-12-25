//! An item as the game keeps it in a bag, on a hero or in a shop. The record is big and mostly empty for everything this server
//! gives out; what the fields with a number in their name do is not known.
use crate::character::Label;
use crate::wire::{Map, Text, S};

type Labels = Vec<Label>;
type Numbers = Map<S, u64>;
type Assets = Map<u32, (u8, Label, Labels)>;

wire! {
    pub struct Sub74 {
        a: S, b: S, c: u32, d: Label, e: Label, f: Labels, g: Assets, h: Numbers, i: Numbers, words: [u32; 6], list: Vec<u32>, y: u32, z: u32,
    }

    /// Which item this is, and whose.
    pub struct Pile {
        /// What it is.
        kind: u32,
        /// Its own number in the bag.
        serial: u32,
        count: u32,
        words_0c: [u32; 3],
        i32_18: S,
        u8_1c: u8,
        /// Never lies on a pile with others of its kind.
        alone: u8,
        u8_1e: u8,
        owner: u64,
    }

    /// The first part of an item: what a shop tells about its stock.
    pub struct Head {
        /// Its name.
        asset_08: Label,
        words_5c: [u32; 6],
        coll_74: Vec<Sub74>,
        raw_94: Text,
        /// What it costs in something else than cash.
        coll_b0: Vec<(u32, u32, u32, Label, Text)>,
        /// Lines of its description.
        coll_d8: Map<u32, Labels>,
        coll_100: Map<u32, Map<u32, (Vec<S>, Labels, Labels, Labels, Labels)>>,
        coll_128: Map<S, u32>,
        coll_150: Numbers,
        coll_178: Numbers,
        coll_1a0: Numbers,
        coll_1c8: Numbers,
        asset_1f0: Label,
        asset_244: Label,
        pile: Pile,
    }

    pub struct Item {
        head: Head,
        assets_2c8: Assets,
        /// The name of its model.
        raw_2f0: Text,
        coll_30c: Numbers,
        coll_334: Numbers,
        coll_35c: Numbers,
        asset_384: Label,
        asset_3d8: Label,
        asset_42c: Label,
        fields_480: ((u64, [u32; 8], S, S), (u16, [u8; 12], u32)),
    }
}

impl Default for Item {
    fn default() -> Self {
        let none = || Map(Vec::new());
        let head = Head {
            asset_08: Label::default(), words_5c: [0; 6], coll_74: Vec::new(), raw_94: Vec::new(), coll_b0: Vec::new(), coll_d8: Map(Vec::new()), coll_100: Map(Vec::new()),
            coll_128: Map(Vec::new()), coll_150: none(), coll_178: none(), coll_1a0: none(), coll_1c8: none(), asset_1f0: Label::default(), asset_244: Label::default(),
            pile: Pile { kind: 0, serial: 0, count: 0, words_0c: [0; 3], i32_18: S(0), u8_1c: 0, alone: 0, u8_1e: 0, owner: 0 },
        };
        Self {
            head, assets_2c8: Map(Vec::new()), raw_2f0: Vec::new(), coll_30c: none(), coll_334: none(), coll_35c: none(),
            asset_384: Label::default(), asset_3d8: Label::default(), asset_42c: Label::default(), fields_480: ((0, [0; 8], S(0), S(0)), (0, [0; 12], 0x8000_0000)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Wire;

    #[test]
    fn an_empty_item_is_what_python_wrote() {
        let hex = "000112100000000000000000000000000000000000000000000000000010101010101010101010000112100000011210000000000000000000000000000000000000000000000000001000000000000000000000001010101010000112100000011210000001121000000000000000000000000000000000000000000000000000000000000000000000000000000000001010000000000000000000000000000080000000";
        assert_eq!(Item::default().bytes(), crate::data::hex(hex));
        assert_eq!(Item::read(&crate::data::hex(hex)), Some(Item::default()));
    }
}
