//! The game's disc: its files, and the sectors of its music streams.

use anyhow::{Context, Result, ensure};
use ok_converter_common::disc::Iso;
use ok_converter_common::io::DiscFile;

const RAW: usize = 2352;

pub struct Game {
    iso: Iso,
}

impl Game {
    /// The disc's files; another disc is an error.
    pub fn open(disc: &dyn DiscFile) -> Result<Game> {
        const OTHER: &str = "not Zero Divide USA (SLUS-00183)";
        let mut iso = Iso::open(disc).context(OTHER)?;
        let (lba, size) = iso.find("SYSTEM.CNF").context(OTHER)?;
        let cnf = iso.read_file(lba, size.min(2048))?;
        ensure!(String::from_utf8_lossy(&cnf).contains("SLUS_001.83"), OTHER);
        Ok(Game { iso })
    }

    /// The paths of the disc's files.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.iso.files.iter().map(|f| f.0.as_str())
    }

    fn find(&self, path: &str) -> Result<(u32, u32)> {
        self.iso.find(path).with_context(|| format!("the disc has no {path}"))
    }

    pub fn read(&mut self, path: &str) -> Result<Vec<u8>> {
        let (lba, size) = self.find(path)?;
        let data = self.iso.read_file(lba, size)?;
        ensure!(data.len() == size as usize, "the disc image ends inside {path}");
        Ok(data)
    }

    /// The channels of a stream: those of its first sectors.
    pub fn channels(&mut self, path: &str) -> Result<Vec<u8>> {
        let (lba, _) = self.find(path)?;
        let raw = self.iso.raw(lba.into(), 32)?;
        let mut c: Vec<u8> = raw.as_chunks::<RAW>().0.iter().filter_map(|s| audio_channel(s)).collect();
        c.sort();
        c.dedup();
        Ok(c)
    }

    /// The raw audio sectors of one channel of a stream.
    pub fn stream(&mut self, path: &str, channel: u8) -> Result<Vec<Vec<u8>>> {
        const STEP: u64 = 512;
        let (lba, size) = self.find(path)?;
        let (mut at, end) = (u64::from(lba), u64::from(lba) + u64::from(size / 2048));
        let mut out = Vec::new();
        while at < end {
            let raw = self.iso.raw(at, STEP.min(end - at))?;
            let mine = raw.as_chunks::<RAW>().0.iter().filter(|s| audio_channel(*s) == Some(channel));
            out.extend(mine.map(|s| s.to_vec()));
            at += STEP;
        }
        Ok(out)
    }
}

/// The channel (subheader byte 1) of a raw sector flagged as audio (byte 2, bit 2).
fn audio_channel(sector: &[u8]) -> Option<u8> {
    match sector.get(16..19)? {
        [_, channel, mode] if mode & 4 != 0 => Some(*channel),
        _ => None,
    }
}
