//! The sounds of a VAB bank (the music streams are read by `ok_converter_common::psx`).

use crate::{bytes, u16_at};
use anyhow::{Context, Result};
use ok_converter_common::psx::Pcm;

/// The SPU's filters: weights of the last sample and the one before it, of 64.
const FILTERS: [(i32, i32); 5] = [(0, 0), (60, 0), (115, -52), (98, -55), (122, -60)];

/// The first tone of each program of a bank: every sound of this game is a program of one tone.
pub fn vab(head: &[u8], body: &[u8]) -> Result<Vec<Pcm>> {
    let programs = usize::from(u16_at(head, 18)?);
    let tones = 32 + 128 * 16;
    let sizes = tones + programs * 512;
    let size = |i: usize| -> Result<usize> { Ok(usize::from(u16_at(head, sizes + i * 2)?) * 8) };
    let sound = |i: usize| -> Result<Pcm> {
        let tone = bytes(head, tones + i * 512, 32)?;
        let [centre, fine] = crate::array(tone, 4)?.map(f64::from);
        let wave = usize::from(u16_at(tone, 22)?);
        let from = (0..wave).map(size).sum::<Result<usize>>()?;
        // the game plays every sound at note 60
        let rate = 44100.0 * libm::exp2((60.0 - centre - fine / 128.0) / 12.0);
        Ok(Pcm { rate: rate.round() as u32, channels: 1, samples: vag(bytes(body, from, size(wave)?)?) })
    };
    (0..programs).map(|i| sound(i).with_context(|| format!("sound {i}"))).collect()
}

/// SPU ADPCM: blocks of 16 bytes (filter and shift, flags, 28 samples of 4 bits), up to the one flagged as the end.
fn vag(b: &[u8]) -> Vec<i16> {
    let mut out = Vec::new();
    let (mut last, mut before) = (0i32, 0i32);
    for [head, flags, data @ ..] in b.as_chunks::<16>().0 {
        let (k0, k1) = FILTERS.get(usize::from(head >> 4)).copied().unwrap_or((122, -60));
        for nibble in data.iter().flat_map(|d| [d & 15, d >> 4]) {
            let s = i32::from((u16::from(nibble) << 12) as i16) >> (head & 15).min(12);
            let v = (s + ((last * k0 + before * k1 + 32) >> 6)).clamp(-32768, 32767);
            (before, last) = (last, v);
            out.push(v as i16);
        }
        if flags & 1 != 0 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vag_block_and_its_end() {
        let mut b = [0u8; 48];
        b[..3].copy_from_slice(&[0x10 | 12, 0, 0xf1]); // filter 1, shift 12: samples 1, -1, then 0
        b[17] = 1; // the second block is the last
        let s = vag(&b);
        assert_eq!(s.len(), 56);
        assert!(s.starts_with(&[1, 0, 0, 0]));
    }
}
