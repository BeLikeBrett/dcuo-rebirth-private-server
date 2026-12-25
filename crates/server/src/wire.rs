//! Messages with their fields in a fixed order. `wire!` makes the reader and the writer from the list of fields.
use crate::codec::{Read, Write};

pub trait Wire: Sized {
    fn put(&self, out: &mut Vec<u8>);
    fn take(r: &mut Read) -> Option<Self>;

    fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.put(&mut out);
        out
    }

    /// All of `data`, or nothing.
    fn read(data: &[u8]) -> Option<Self> {
        let mut r = Read::new(data);
        Self::take(&mut r).filter(|_| r.rest.is_empty())
    }
}

/// A message to or from the game: its number, then its fields.
pub fn message(kind: u32, body: &impl Wire) -> Vec<u8> {
    let mut out = kind.to_be_bytes().to_vec();
    body.put(&mut out);
    out
}

/// The fields of a message of this kind.
pub fn open<T: Wire>(kind: u32, message: &[u8]) -> Option<T> {
    T::read(message.strip_prefix(&kind.to_be_bytes())?)
}

/// The number a message starts with.
pub fn kind(message: &[u8]) -> u32 {
    dcuo_net::wire::be32(message, 0).unwrap_or(0)
}

/// A number written as short as possible, never negative.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct U(pub u32);
/// The same, but it may be negative.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct S(pub i32);
/// Who or what in the world.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(pub u64);
/// Entries by name. Written in the order of their names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map<K, V>(pub Vec<(K, V)>);

pub type Text = Vec<u8>;

macro_rules! fixed {
    ($($t:ty)*) => { $(impl Wire for $t {
        fn put(&self, out: &mut Vec<u8>) {
            out.extend(self.to_be_bytes());
        }
        fn take(r: &mut Read) -> Option<Self> {
            Some(Self::from_be_bytes(r.raw(size_of::<Self>())?.try_into().ok()?))
        }
    })* };
}
fixed!(u8 u16 u32 u64 i32 i64);

impl Wire for U {
    fn put(&self, out: &mut Vec<u8>) {
        out.unsigned(self.0);
    }
    fn take(r: &mut Read) -> Option<Self> {
        r.unsigned().map(Self)
    }
}

impl Wire for S {
    fn put(&self, out: &mut Vec<u8>) {
        out.signed(self.0);
    }
    fn take(r: &mut Read) -> Option<Self> {
        r.signed().map(Self)
    }
}

impl Wire for Key {
    fn put(&self, out: &mut Vec<u8>) {
        out.key(self.0);
    }
    fn take(r: &mut Read) -> Option<Self> {
        r.key().map(Self)
    }
}

impl<T: Wire> Wire for Vec<T> {
    fn put(&self, out: &mut Vec<u8>) {
        out.unsigned(self.len() as u32);
        self.iter().for_each(|x| x.put(out));
    }
    fn take(r: &mut Read) -> Option<Self> {
        let count = r.unsigned()? as usize;
        // Everything takes at least a byte, so a wrong count can't make us reserve gigabytes.
        (count <= r.rest.len()).then(|| (0..count).map(|_| T::take(r)).collect())?
    }
}

impl<K: Wire + Ord, V: Wire> Wire for Map<K, V> {
    fn put(&self, out: &mut Vec<u8>) {
        let mut order: Vec<_> = self.0.iter().collect();
        order.sort_by(|a, b| a.0.cmp(&b.0));
        out.unsigned(order.len() as u32);
        order.into_iter().for_each(|e| {
            e.0.put(out);
            e.1.put(out);
        });
    }
    fn take(r: &mut Read) -> Option<Self> {
        Wire::take(r).map(Self)
    }
}

impl<T: Wire, const N: usize> Wire for [T; N] {
    fn put(&self, out: &mut Vec<u8>) {
        self.iter().for_each(|x| x.put(out));
    }
    fn take(r: &mut Read) -> Option<Self> {
        (0..N).map(|_| T::take(r)).collect::<Option<Vec<_>>>()?.try_into().ok()
    }
}

impl<T: Wire> Wire for Box<T> {
    fn put(&self, out: &mut Vec<u8>) {
        (**self).put(out);
    }
    fn take(r: &mut Read) -> Option<Self> {
        T::take(r).map(Self::new)
    }
}

macro_rules! tuples {
    ($(($($t:ident $i:tt)+))*) => { $(impl<$($t: Wire),+> Wire for ($($t,)+) {
        fn put(&self, out: &mut Vec<u8>) {
            $(self.$i.put(out);)+
        }
        fn take(r: &mut Read) -> Option<Self> {
            Some(($($t::take(r)?,)+))
        }
    })* };
}
tuples! { (A 0 B 1) (A 0 B 1 C 2) (A 0 B 1 C 2 D 3) (A 0 B 1 C 2 D 3 E 4) (A 0 B 1 C 2 D 3 E 4 F 5) }

/// `wire! { pub struct Name { field: Type, ... } }`, with the fields in the order they are written.
#[macro_export]
macro_rules! wire {
    ($($(#[$about:meta])* pub struct $name:ident { $($(#[$field_about:meta])* $field:ident: $t:ty),* $(,)? })*) => { $(
        $(#[$about])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name { $($(#[$field_about])* pub $field: $t),* }

        impl $crate::wire::Wire for $name {
            fn put(&self, out: &mut Vec<u8>) {
                $($crate::wire::Wire::put(&self.$field, out);)*
            }
            fn take(r: &mut $crate::codec::Read) -> Option<Self> {
                Some(Self { $($field: $crate::wire::Wire::take(r)?),* })
            }
        }
    )* };
}

#[cfg(test)]
mod tests {
    use super::*;

    wire! {
        #[derive(Default)]
        pub struct Banana { ripe: u8, weight: S, names: Vec<Text>, spots: Map<u32, (U, [u16; 2])> }
    }

    #[test]
    fn fields_go_both_ways_and_nothing_may_be_left() {
        let b = Banana { ripe: 1, weight: S(-300), names: vec![b"Grodd".to_vec(), vec![]], spots: Map(vec![(9, (U(1), [2, 3])), (4, (U(300), [0, 1]))]) };
        let bytes = message(0x100e_0001, &b);
        let again: Banana = open(0x100e_0001, &bytes).unwrap();
        assert_eq!((again.names, again.spots.0[0].0), (b.names.clone(), 4), "maps are written in order");
        assert!((0..bytes.len()).all(|n| open::<Banana>(0x100e_0001, &bytes[..n]).is_none()));
        assert_eq!(open::<Banana>(0x100e_0001, &[&bytes[..], &[0]].concat()), None);
        assert_eq!(open::<Banana>(0x100e_0002, &bytes), None);
        assert_eq!(Vec::<u8>::read(&[5, 255, 255, 255, 255]), None, "a count of four billion");
    }
}
