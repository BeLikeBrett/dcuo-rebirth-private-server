//! How the game writes things down: short numbers, blocks and packed blocks. Reading never trusts the length it is told.
pub use dcuo_net::spawn::unpack;

/// A number in as few bytes as it needs. The first half byte says how many follow.
fn short(out: &mut Vec<u8>, size: u32, negative: bool) {
    let halves = (u32::BITS - size.leading_zeros()).div_ceil(4).max(1);
    let tag = u64::from(halves / 2 + 1 + if negative { 5 } else { 0 });
    if halves == 8 {
        out.push(tag as u8);
        out.extend(size.to_be_bytes());
    } else {
        let all = (u64::from(size) | tag << (4 * halves)).to_be_bytes();
        out.extend(&all[8 - (halves as usize / 2 + 1)..]);
    }
}

pub trait Write {
    fn unsigned(&mut self, value: u32) -> &mut Self;
    fn signed(&mut self, value: i32) -> &mut Self;
    /// Who or what in the world: 64 bits as two numbers.
    fn key(&mut self, value: u64) -> &mut Self;
    fn blob(&mut self, data: &[u8]) -> &mut Self;
    fn text(&mut self, text: &[u8]) -> &mut Self;
    fn raw(&mut self, data: &[u8]) -> &mut Self;
}

impl Write for Vec<u8> {
    fn unsigned(&mut self, value: u32) -> &mut Self {
        short(self, value, false);
        self
    }
    fn signed(&mut self, value: i32) -> &mut Self {
        short(self, value.unsigned_abs(), value < 0);
        self
    }
    fn key(&mut self, value: u64) -> &mut Self {
        self.signed((value >> 32) as i32).signed(value as i32)
    }
    fn blob(&mut self, data: &[u8]) -> &mut Self {
        self.raw(&(data.len() as u32).to_be_bytes()).raw(data)
    }
    fn text(&mut self, text: &[u8]) -> &mut Self {
        self.unsigned(text.len() as u32).raw(text)
    }
    fn raw(&mut self, data: &[u8]) -> &mut Self {
        self.extend_from_slice(data);
        self
    }
}

/// Reads from the front. Every read is `None` when there isn't enough or it makes no sense.
#[derive(Clone, Copy)]
pub struct Read<'a> {
    pub rest: &'a [u8],
}

impl<'a> Read<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { rest: data }
    }

    /// What has not been read yet.
    pub fn rest(&self) -> &'a [u8] {
        self.rest
    }

    pub fn raw(&mut self, size: usize) -> Option<&'a [u8]> {
        let (now, rest) = self.rest.split_at_checked(size)?;
        self.rest = rest;
        Some(now)
    }

    pub fn u8(&mut self) -> Option<u8> {
        Some(self.raw(1)?[0])
    }

    pub fn u16(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes(self.raw(2)?.try_into().ok()?))
    }

    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.raw(4)?.try_into().ok()?))
    }

    fn short(&mut self, may_be_negative: bool) -> Option<i64> {
        let first = self.u8()?;
        let (mut tag, value) = if first >> 4 != 0 { (first >> 4, first & 15) } else { (first, 0) };
        let negative = may_be_negative && tag > 5;
        if negative {
            tag -= 5;
        }
        if tag > 5 {
            return None;
        }
        let value = self.raw(usize::from(tag.saturating_sub(1)))?.iter().fold(i64::from(value), |v, &b| v << 8 | i64::from(b));
        Some(if negative { -value } else { value })
    }

    pub fn unsigned(&mut self) -> Option<u32> {
        self.short(false)?.try_into().ok()
    }

    pub fn signed(&mut self) -> Option<i32> {
        self.short(true)?.try_into().ok()
    }

    pub fn key(&mut self) -> Option<u64> {
        Some(u64::from(self.signed()? as u32) << 32 | u64::from(self.signed()? as u32))
    }

    pub fn blob(&mut self) -> Option<&'a [u8]> {
        let size = self.u32()? as usize;
        self.raw(size)
    }

    pub fn text(&mut self) -> Option<&'a [u8]> {
        let size = self.unsigned()? as usize;
        self.raw(size)
    }
}

/// Runs of zeros become one byte; other bytes go in groups of seven behind a mask of which aren't zero.
pub fn pack(data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_le_bytes().to_vec();
    let mut rest = data;
    while !rest.is_empty() {
        let zeros = rest.iter().take(127).take_while(|&&b| b == 0).count();
        if zeros > 0 {
            out.push(zeros as u8);
            rest = &rest[zeros..];
        } else {
            let (group, after) = rest.split_at(rest.len().min(7));
            out.push(group.iter().enumerate().fold(0x80, |mask, (i, &b)| mask | u8::from(b != 0) << i));
            out.extend(group.iter().filter(|&&b| b != 0));
            rest = after;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the Python server writes for the same numbers.
    #[test]
    fn numbers_are_written_like_the_game_writes_them() {
        for (value, bytes) in [(0, "10"), (1, "11"), (15, "1f"), (16, "0210"), (255, "02ff"), (256, "2100"), (4095, "2fff"), (4096, "031000"), (65535, "03ffff"),
            (0x12345, "312345"), (0x123456, "04123456"), (0x1234567, "41234567"), (0x12345678, "0512345678"), (-1, "61"), (-16, "0710"), (-300, "712c"), (-65536, "810000"), (i32::MIN, "0a80000000")] {
            let mut out = Vec::new();
            out.signed(value);
            assert_eq!(out.iter().map(|b| format!("{b:02x}")).collect::<String>(), bytes, "{value}");
            assert_eq!(Read::new(&out).signed(), Some(value));
        }
        let mut out = Vec::new();
        out.unsigned(u32::MAX).key(u64::MAX).key(0x8000_0001_0000_0002).text(b"Grodd").blob(b"banana");
        let mut r = Read::new(&out);
        assert_eq!((r.unsigned(), r.key(), r.key()), (Some(u32::MAX), Some(u64::MAX), Some(0x8000_0001_0000_0002)));
        assert_eq!((r.text(), r.blob(), r.rest.len()), (Some(&b"Grodd"[..]), Some(&b"banana"[..]), 0));
    }

    #[test]
    fn short_or_wrong_data_is_none() {
        for bad in [&[][..], &[0x05, 1, 2], &[0xb0], &[0x0b], &[0x0f]] {
            assert_eq!((Read::new(bad).signed(), Read::new(bad).unsigned()), (None, None));
        }
        assert_eq!(Read::new(&[0x61]).unsigned(), None, "a negative number where there can't be one");
        assert_eq!(Read::new(&[255, 255, 255, 255, 1]).blob(), None);
    }

    #[test]
    fn packing_goes_both_ways() {
        let mut data = vec![0; 300];
        data.extend((0..500u32).map(|i| (i * i % 7) as u8 * (i % 3) as u8));
        data.extend([0; 5]);
        for size in [0, 1, 126, 127, 128, 299, 301, 307, 308, 805] {
            let packed = pack(&data[..size]);
            assert_eq!(unpack(&packed), Some((data[..size].to_vec(), packed.len())));
        }
        assert_eq!(pack(&[0, 0, 5, 0, 6]), [5, 0, 0, 0, 2, 0x85, 5, 6]);
    }
}
