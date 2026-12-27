//! The containers of the disc's files: LZ streams and tables of sections.

use crate::u32_at;
use anyhow::{Context, Result};

/// The largest stream on the disc is under 256 KiB.
const MAX: usize = 1 << 21;

/// Unpacks an LZ stream (ZERO.EXE 0x8006684c); an error when `b` does not hold one.
pub fn lz(b: &[u8]) -> Result<Vec<u8>> {
    unpack(b).context("not an LZ stream")
}

fn unpack(b: &[u8]) -> Option<Vec<u8>> {
    let size = u32_at(b, 0).ok().filter(|s| (5..=MAX).contains(s))?;
    let mut src = b.get(4..)?.iter().copied();
    let mut out: Vec<u8> = Vec::with_capacity(size);
    let (mut bits, mut left) = (0u8, 0u8);
    // (the next flag byte is read when a flag is needed, not when the last one is used up)
    let mut bit = |src: &mut dyn Iterator<Item = u8>| {
        if left == 0 {
            (bits, left) = (src.next()?, 8);
        }
        left -= 1;
        Some(bits >> left & 1)
    };
    while out.len() <= size {
        if bit(&mut src)? == 1 {
            out.push(src.next()?);
        } else if bit(&mut src)? == 1 {
            let n = src.next()?;
            if n == 0 {
                return (size.abs_diff(out.len()) < 4).then_some(out);
            }
            let last = *out.last()?;
            out.resize(out.len() + usize::from(n) + 1, last);
        } else {
            let n = bit(&mut src)? * 2 + bit(&mut src)?;
            let low = src.next()?;
            let (back, len) = if n == 0 {
                let v = u16::from_le_bytes([low, src.next()?]);
                (4096 - usize::from(v >> 4), usize::from(v & 15) + 1)
            } else {
                (256 - usize::from(low), usize::from(n) + 1)
            };
            for _ in 0..len {
                out.push(*out.get(out.len().checked_sub(back)?)?);
            }
        }
    }
    None
}

/// The sections of a file that starts with the table of their offsets.
pub struct Table<'a>(Vec<&'a [u8]>);

impl<'a> Table<'a> {
    pub fn parse(b: &'a [u8]) -> Result<Table<'a>> {
        Self::read(b).context("not a table of sections")
    }

    fn read(b: &'a [u8]) -> Option<Table<'a>> {
        let head = u32_at(b, 0).ok().filter(|h| h % 4 == 0 && (4..=4096).contains(h) && b.len() >= 8)?;
        let mut at = (0..head / 4).map(|i| u32_at(b, i * 4).ok()).collect::<Option<Vec<_>>>()?;
        if at.iter().any(|x| x % 4 != 0) {
            return None;
        }
        at.push(b.len());
        // (an offset below the one before it gives no range)
        let sections = at.iter().zip(at.iter().skip(1)).map(|(&from, &to)| b.get(from..to));
        sections.collect::<Option<Vec<_>>>().map(Table)
    }

    /// Section `i`; an error when the file has none.
    pub fn get(&self, i: usize) -> Result<&'a [u8]> {
        self.used(i).with_context(|| format!("section {i} is missing"))
    }

    /// Section `i`, or `None` for an unused one (it holds the marker `PSX\x1a`).
    pub fn used(&self, i: usize) -> Option<&'a [u8]> {
        self.0.get(i).copied().filter(|s| !is_unused(s))
    }

    pub fn iter(&self) -> impl Iterator<Item = &'a [u8]> {
        self.0.iter().copied()
    }
}

pub fn is_unused(b: &[u8]) -> bool {
    b.starts_with(b"PSX")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn lz_covers_every_token() {
        // literals a, b | 2 bytes from -2 | a run of 3 more | 5 bytes from -6 | the end
        // flags: 1 1 00 01 01 | 00 00 01 (padded)
        let src = [14, 0, 0, 0, 0b1100_0101, b'a', b'b', 0xfe, 2, 0b0000_0100, 0xa4, 0xff, 0];
        assert_eq!(lz(&src).unwrap(), b"ababbbbbabbb");
        for n in 0..src.len() {
            assert!(lz(&src[..n]).is_err());
        }
    }

    #[test]
    fn table_offsets_ascend() {
        let t = Table::parse(&[8, 0, 0, 0, 12, 0, 0, 0, 1, 1, 1, 1, 2]).unwrap();
        assert_eq!((t.get(0).unwrap(), t.get(1).unwrap()), (&[1u8; 4][..], &[2u8][..]));
        assert!(t.get(2).is_err());
        assert!(Table::parse(&[8, 0, 0, 0, 4, 0, 0, 0, 1]).is_err());
    }
}
