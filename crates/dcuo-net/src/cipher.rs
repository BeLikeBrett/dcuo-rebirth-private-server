//! Message encryption: AES-256, one block at a time, one fixed key per game build.
//!
//! The key is never shipped with this code. It is read from the player's own `DCGAME.EXE`.
use aes::cipher::{generic_array::GenericArray, BlockDecrypt, BlockEncrypt, KeyInit};
use aes::Aes256;

/// The game keeps its key right after this text.
const ANCHOR: &[u8] = b"Encryption[state=%s key=%s]";

pub struct Cipher(Aes256);

impl Cipher {
    pub fn new(key: &[u8; 32]) -> Self {
        Self(Aes256::new(GenericArray::from_slice(key)))
    }

    /// Finds the key in the bytes of a game executable: the only 32-character word right beside its label.
    /// Versions of the game differ in which side of the label it is on.
    pub fn from_game(exe: &[u8]) -> Option<Self> {
        let at = exe.windows(ANCHOR.len()).position(|w| w == ANCHOR)?;
        let end = at + ANCHOR.len();
        let sides = [&exe[at.saturating_sub(96)..at], &exe[end..exe.len().min(end + 96)]];
        let mut found: Option<&[u8; 32]> = None;
        for word in sides.iter().flat_map(|side| side.split(|&b| b == 0)) {
            let Ok(word) = <&[u8; 32]>::try_from(word) else { continue };
            if word.iter().all(u8::is_ascii_graphic) && found.replace(word).is_some_and(|other| other != word) {
                return None;
            }
        }
        found.map(Self::new)
    }

    /// Decrypts one message and removes its padding (zeros, then a count byte).
    pub fn open(&self, message: &[u8]) -> Option<Vec<u8>> {
        if message.is_empty() || !message.len().is_multiple_of(16) {
            return None;
        }
        let mut data = message.to_vec();
        for block in data.chunks_exact_mut(16) {
            self.0.decrypt_block(GenericArray::from_mut_slice(block));
        }
        let pad = *data.last()? as usize;
        let body = data.len().checked_sub(pad)?;
        let padding_ok = (1..=16).contains(&pad) && data[body..data.len() - 1].iter().all(|&b| b == 0);
        data.truncate(body);
        padding_ok.then_some(data)
    }

    pub fn seal(&self, plain: &[u8]) -> Vec<u8> {
        let pad = 16 - plain.len() % 16;
        let mut data = plain.to_vec();
        data.resize(plain.len() + pad - 1, 0);
        data.push(pad as u8);
        for block in data.chunks_exact_mut(16) {
            self.0.encrypt_block(GenericArray::from_mut_slice(block));
        }
        data
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_key_search() {
        let key = b"0123456789abcdefghijklmnopqrstuv";
        let exe = [&b"junk"[..], ANCHOR, &[0; 5], key, b"\0more"].concat();
        let cipher = Cipher::from_game(&exe).unwrap();
        for n in [0, 1, 15, 16, 17, 100] {
            let plain = vec![7u8; n];
            assert_eq!(cipher.open(&cipher.seal(&plain)).unwrap(), plain);
        }
        assert!(cipher.open(&[1; 15]).is_none());
        assert!(Cipher::from_game(b"nothing here").is_none());
        let before = [&b"junk\0"[..], key, b"\0\0\0", ANCHOR, b"\0more"].concat();
        assert_eq!(Cipher::from_game(&before).unwrap().seal(b"hi"), cipher.seal(b"hi"));
    }
}
