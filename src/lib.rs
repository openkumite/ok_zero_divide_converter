//! Zero Divide (PlayStation, USA, SLUS-00183) converted into a pack: the disc's files (`disc`), their containers
//! (`archive`), textures (`texture`), models (`tmd`), skeletons and motions (`skeleton`, `motion`) and sounds
//! (`audio`), put together as glTF (`gltf`) by `fighter`, `arena` and `extras`, and written through
//! `ok_converter_common::io::Vfs` (`pack`); `main` is the command line. The formats: docs/FORMATS.md.
//!
//! Everything on the disc is little-endian and untrusted: a read outside the data is an error, never a panic.

pub mod archive;
pub mod arena;
pub mod audio;
pub mod disc;
pub mod extras;
pub mod fighter;
pub mod gltf;
pub mod motion;
pub mod pack;
pub mod skeleton;
pub mod texture;
pub mod tmd;

use anyhow::{Context, Result};

/// `n` bytes at `o`.
pub(crate) fn bytes(b: &[u8], o: usize, n: usize) -> Result<&[u8]> {
    o.checked_add(n)
        .and_then(|end| b.get(o..end))
        .with_context(|| format!("{n} bytes at {o:#x} are outside the data ({:#x} bytes)", b.len()))
}

pub(crate) fn array<const N: usize>(b: &[u8], o: usize) -> Result<[u8; N]> {
    Ok(bytes(b, o, N)?.try_into()?)
}

pub(crate) fn u16_at(b: &[u8], o: usize) -> Result<u16> {
    array(b, o).map(u16::from_le_bytes)
}

pub(crate) fn i16_at(b: &[u8], o: usize) -> Result<i16> {
    array(b, o).map(i16::from_le_bytes)
}

/// A u32 used as an offset, a count or an index.
pub(crate) fn u32_at(b: &[u8], o: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(array(b, o)?) as usize)
}

pub(crate) fn i32_at(b: &[u8], o: usize) -> Result<i32> {
    array(b, o).map(i32::from_le_bytes)
}

/// Three i16 (a vertex, a rotation, a position).
pub(crate) fn vec3_at(b: &[u8], o: usize) -> Result<[i16; 3]> {
    let [a, b, c, d, e, f] = array(b, o)?;
    Ok([i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d]), i16::from_le_bytes([e, f])])
}

/// `a` and `b` joined component by component.
pub(crate) fn zip3<A: Copy, B: Copy, C>(a: [A; 3], b: [B; 3], f: impl Fn(A, B) -> C) -> [C; 3] {
    [f(a[0], b[0]), f(a[1], b[1]), f(a[2], b[2])]
}
