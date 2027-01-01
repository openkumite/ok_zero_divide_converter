# The disc's formats

What the converter knows of the files of Zero Divide (PlayStation, USA, SLUS-00183), worked out from the data and from
`ZERO.EXE` (loaded at 0x80010000, after a header of 0x800 bytes). Everything is little-endian. Offsets are in bytes.

| File | Content |
|---|---|
| `UNIT/<NAME><1 or 2>.DAT` | a fighter's costume (`fighter.rs`) |
| `STAGE/STAGE<01 to 10>.DAT` | an arena (`arena.rs`) |
| `SYS/*.DAT`, `SYS/*.TIM` | menus, sounds, the bonus game, the endings (`extras.rs`) |
| `DNM/NM_<001 to 013>.CMP` | LZ: 512x240 pictures |
| `ZEROBGM<0 to 3>.STR` | music: XA ADPCM, stereo, 37.8 kHz, a track a channel |

## Containers (`archive.rs`)

**Table of sections**: u32 offsets, ascending and multiples of 4; the first is also the table's size. An unused section holds
`PSX\x1a`.

**LZ**: u32 the unpacked size, then tokens. Their flag bits come from bytes, highest first, each read when a flag is needed.

| Flags | Token |
|---|---|
| `1` | a byte as it is |
| `01` | byte n: 0 is the end, else the last byte n + 1 times more |
| `00` + 2 bits n, not 0 | byte b: n + 1 bytes from b - 256 |
| `00` `00` | i16 v: (v & 15) + 1 bytes from (v >> 4) \| -4096 |

## Fighters: `UNIT/*.DAT` (`fighter.rs`)

| Section | Content |
|---|---|
| 3 | motions |
| 4, 5, 6 | skeletons: hung from the body, from one foot, from the other |
| 7 | the model (TMD); some objects are for the skeletons of sections 5 and 6, some for none |
| 8 | an untextured model of few faces (taken for the shadow) |
| 15 | a model mostly of half-transparent faces |
| 16 | LZ: its texture (TIM, 4-bit) |
| 19 | LZ: 8 sets of 256 colours; the game loads one at (0, 480), the first by default |

**Skeleton** (`skeleton.rs`): records of eight i32 (0, bone, parent, object, x, y, z, 0) up to one that starts with -1. The
root comes first, but parents do not always come before their children. Positions are the character's, at rest.

**Motions** (`motion.rs`): u32 the number of bones, u32 0, 256 u32 offsets (0: unused; several may be the same) of LZ
streams. A motion starts with the i16 offsets of its frames (the first says how many). A frame:

| Offset | Content |
|---|---|
| 0 | u16 flags: bits 0-3 the easing curve, bits 4-7 the skeleton, bit 15 only the root has a position |
| 2 | u16: ticks (30 a second) to the next frame |
| 4 | a bone after the other, in the skeleton's order: rotation (3 i16) and, where it has one, position (3 i16) |

A rotation is the matrix Rx * Ry * Rz, 4096 a full turn. The weight of the next frame at tick t is
`curve[(0x800000 / ticks * t) >> 16]` of 4096; six curves of 128 i32 are named by the pointers at 0x800ae7ec. The last frame
is only where the one before it leads.

## Arenas: `STAGE/*.DAT` (`arena.rs`)

`SYS/SYSTIM.DAT` is loaded into video memory before the arena's own pictures.

| Section | Content |
|---|---|
| 0 | the backdrop: u32 kind (bit 0: 8-bit; 0x20 a 512x128 panorama in two halves, 0x40 a height of its own), i32 top, i32 height |
| 3 | palette cycling (not converted) |
| 6 | the ring (TMD); arena 10 has none, the game draws 13x13 cells of lines |
| 10 | the props' places |
| 11 | the props (TMD) |
| 14 | arena 2: vertex animation of the first prop |
| 15 | arena 2: the flying creature; arena 6: the birds, arena 7: the candles' fire (sprites, not converted) |
| 16 | arena 6: the long neck behind the trees (sprites, not converted) |
| 17 | arena 6: a hidden object |
| 19 | LZ: the backdrop's picture, at (640, 256), its palette at (0, 490) |
| 21-24 | LZ: textures (TIM) |

**Places**: u32 0, u32 count, then 21 i32 each: flags, object, attribute, position (3), rotation (3), six the game writes,
velocity (3, all 0), rotation a tick (3). Flags: bit 0 moves; bits 4, 5, 6 sway around x, y, z, every fourth tick by
`sin(k * tick) * 4096 / 2048` with k the 0x78 bits of flags >> 5, >> 9, >> 13.

**Vertex animation**: LZ vertices and normals that replace the model's, a script, then steps: i32 1, 0, first vertex, count,
and the vertices' i16 x, y, z, 0. Each step fades in over 32 ticks and stays; all of them add up to nothing.

**Arena 10**: section 23 is a sheet of 4x4 video tiles the game copies to (640, 256), the page of its two cubes, and shuffles.

## Models: TMD (`tmd.rs`)

Sony's format, with modes 0x20 to 0x3f only. The field `scale` is not used by the game. A texture page is four times as many
pixels wide in 4 bits as in 16, its colour 0 is transparent, and the top bit of a colour marks the half-transparent pixels of
a blended face.

## Sounds (`audio.rs`)

`SYS/SYS_SE.DAT` (effects) and `SYS/DJ2000.DAT` (the announcer): sections 2 and 3 are the head and body of a VAB bank. Each
sound is a program of one tone, played at note 60: 44100 * 2^((60 - centre - fine / 128) / 12) Hz. `SYS/IMAGE.DAT` repeats
the bank of `SYS_SE.DAT`.

## Endings: `SYS/XTALED.DAT`, `SYS/ZULUED.DAT`

Section 0 holds texts: LZ streams of 4-bit grey pixels, 256 to a row (128 rows for the story, 32 for the credits), and
pictures (TIM).
