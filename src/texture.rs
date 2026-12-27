//! TIM pictures, the console's video memory they are loaded into, and PNG.

use crate::archive::{Table, is_unused, lz};
use crate::{bytes, u16_at, u32_at};
use anyhow::{Result, bail, ensure};

/// A palette row: where it goes in video memory, and its colours.
pub struct Clut {
    pub x: usize,
    pub y: usize,
    pub colours: Vec<u16>,
}

pub struct Tim {
    /// 0: 4-bit, 1: 8-bit, 2: 16-bit pixels
    mode: u8,
    pub clut: Option<Clut>,
    x: usize,
    y: usize,
    /// in 16-bit words of video memory
    pub words: usize,
    pub height: usize,
    pub data: Vec<u16>,
}

pub(crate) fn words(b: &[u8]) -> Vec<u16> {
    b.as_chunks().0.iter().map(|&c| u16::from_le_bytes(c)).collect()
}

/// A block of a TIM: size, x, y, width, height, and its data.
fn block(b: &[u8], at: usize) -> Result<(usize, [usize; 4], Vec<u16>)> {
    let v = |i| u16_at(b, at + i).map(usize::from);
    let [x, y, w, h] = [v(4)?, v(6)?, v(8)?, v(10)?];
    Ok((u32_at(b, at)?, [x, y, w, h], words(bytes(b, at + 12, w * h * 2)?)))
}

impl Tim {
    pub fn parse(b: &[u8]) -> Result<Tim> {
        let flags = u32_at(b, 4)?;
        ensure!(u32_at(b, 0)? == 0x10 && matches!(flags, 2 | 8 | 9), "not a TIM picture");
        let (mut at, mut clut) = (8, None);
        if flags & 8 != 0 {
            // the game uploads every palette as one row, those stored as 16x16 too
            let (size, [x, y, ..], colours) = block(b, at)?;
            clut = Some(Clut { x, y, colours });
            at = at.saturating_add(size);
        }
        let (_, [x, y, words, height], data) = block(b, at)?;
        Ok(Tim { mode: (flags & 7) as u8, clut, x, y, words, height, data })
    }

    /// Unpacks and parses.
    pub fn packed(b: &[u8]) -> Result<Tim> {
        Tim::parse(&lz(b)?)
    }

    pub fn width(&self) -> usize {
        self.words << (2 - self.mode)
    }

    /// The pictures it makes: one for each of its 16-colour palettes that is used and differs from the others.
    pub fn pictures(&self) -> Vec<Vec<u8>> {
        let colours = self.clut.as_ref().map_or(&[][..], |c| &c.colours);
        if self.mode != 0 {
            return vec![self.rgba(colours)];
        }
        let mut out: Vec<Vec<u8>> = Vec::new();
        for palette in colours.chunks(16) {
            let px = self.rgba(palette);
            let plain = px.chunks(4).all(|p| px.starts_with(p));
            if !plain && !out.contains(&px) {
                out.push(px);
            }
        }
        if out.is_empty() {
            out.push(self.rgba(colours));
        }
        out
    }

    fn rgba(&self, palette: &[u16]) -> Vec<u8> {
        let colour = |i: u16| rgba(palette.get(usize::from(i)).copied().unwrap_or(0), false);
        let one = |&w: &u16| match self.mode {
            0 => [w & 15, w >> 4 & 15, w >> 8 & 15, w >> 12].map(colour).concat(),
            1 => [w & 255, w >> 8].map(colour).concat(),
            _ => opaque(w).to_vec(),
        };
        self.data.iter().flat_map(one).collect()
    }
}

fn opaque(c: u16) -> [u8; 4] {
    let wide = |v: u16| ((v & 31) << 3 | (v & 31) >> 2) as u8;
    [wide(c), wide(c >> 5), wide(c >> 10), 255]
}

/// Colour 0 is transparent; on blended faces the top bit marks the half-transparent pixels.
fn rgba(c: u16, blend: bool) -> [u8; 4] {
    let [r, g, b, _] = opaque(c);
    let a = match c {
        0 => 0,
        _ if blend && c & 0x8000 != 0 => 128,
        _ => 255,
    };
    [r, g, b, a]
}

/// The console's video memory, 1024 x 512 words of 16 bits: where models find their textures.
pub struct Vram(Vec<u16>);

impl Default for Vram {
    fn default() -> Vram {
        Vram(vec![0; 1024 * 512])
    }
}

impl Vram {
    /// The memory with these pictures loaded.
    pub fn with<'a>(tims: impl IntoIterator<Item = &'a Tim>) -> Vram {
        let mut v = Vram::default();
        tims.into_iter().for_each(|t| v.load(t));
        v
    }

    /// Rows of `width` words at (x, y); what falls outside is left out.
    pub fn put(&mut self, x: usize, y: usize, width: usize, data: &[u16]) {
        for (row, line) in data.chunks(width.max(1)).enumerate() {
            let at = (y + row) * 1024 + x;
            let room = 1024usize.saturating_sub(x);
            self.0.iter_mut().skip(at).take(room).zip(line).for_each(|(to, &c)| *to = c);
        }
    }

    pub fn load(&mut self, t: &Tim) {
        self.put(t.x, t.y, t.words, &t.data);
        if let Some(c) = &t.clut {
            self.put(c.x, c.y, c.colours.len(), &c.colours);
        }
    }

    fn at(&self, i: usize) -> u16 {
        self.0.get(i).copied().unwrap_or(0)
    }

    /// The 256x256 texture page `tpage` seen through the palette `clut`, as RGBA.
    pub fn page(&self, tpage: u16, clut: u16, blend: bool) -> Vec<u8> {
        let [tpage, clut] = [tpage, clut].map(usize::from);
        let (left, top, mode) = ((tpage & 15) * 64, (tpage >> 4 & 1) * 256, tpage >> 7 & 3);
        let palette = (clut >> 6) * 1024 + (clut & 63) * 16;
        let mut out = Vec::with_capacity(256 * 256 * 4);
        for y in top..top + 256 {
            for x in 0..256 {
                let column = left + (x >> (2 - mode.min(2)));
                let w = if column < 1024 { self.at(y * 1024 + column) } else { 0 };
                let c = match mode {
                    0 => self.at(palette + usize::from(w >> (4 * (x & 3)) & 15)),
                    1 => self.at(palette + usize::from(w >> (8 * (x & 1)) & 255)),
                    _ => w,
                };
                out.extend(rgba(c, blend));
            }
        }
        out
    }
}

/// Every TIM of a file with its name (`name`, and the sections it lies in), inside tables and LZ streams too.
pub fn find_tims(b: &[u8], name: &str) -> Vec<(String, Tim)> {
    fn walk(b: &[u8], name: String, depth: u8, out: &mut Vec<(String, Tim)>) {
        if is_unused(b) || depth > 6 {
            return;
        }
        if let Ok(t) = Tim::parse(b) {
            out.push((name, t));
        } else if let Ok(d) = lz(b) {
            walk(&d, name, depth + 1, out);
        } else if let Ok(t) = Table::parse(b) {
            t.iter().enumerate().for_each(|(i, s)| walk(s, format!("{name}_{i:02}"), depth + 1, out));
        }
    }
    let mut out = Vec::new();
    walk(b, name.into(), 0, &mut out);
    out
}

pub fn png(width: usize, height: usize, rgba: &[u8]) -> Result<Vec<u8>> {
    if width == 0 || height == 0 {
        bail!("a picture of {width}x{height}");
    }
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, u32::try_from(width)?, u32::try_from(height)?);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    let mut w = e.write_header()?;
    w.write_image_data(rgba)?;
    w.finish()?;
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn a_4_bit_tim() {
        let mut b = [0x10u32, 8, 12 + 64].map(u32::to_le_bytes).concat();
        // two palettes (the second one unused), then 4x1 pixels: colours 0, 1, 2, 1
        let mut colours = [0u16; 32];
        (colours[1], colours[2]) = (0x1f, 0x7c00);
        let block = [&[0, 480, 32, 1][..], &colours, &[14, 0, 512, 0, 1, 1, 0x1210]].concat();
        b.extend(block.iter().flat_map(|v| v.to_le_bytes()));
        let t = Tim::parse(&b).unwrap();
        let picture = [[0, 0, 0, 0], [255, 0, 0, 255], [0, 0, 255, 255], [255, 0, 0, 255]].concat();
        assert_eq!((t.width(), t.height, t.pictures()), (4, 1, vec![picture.clone()]));
        // the same through video memory: page 8, palette row 480
        assert_eq!(Vram::with([&t]).page(8, 480 << 6, false)[..16], picture);
        for n in 0..b.len() {
            assert!(Tim::parse(&b[..n]).is_err());
        }
    }
}
