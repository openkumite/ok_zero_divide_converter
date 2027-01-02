# ok_zero_divide_converter

Converts your own Zero Divide disc (PlayStation, USA, SLUS-00183) into a pack of its fighters, arenas, motions, pictures
and sounds in modern formats (glTF, PNG, FLAC), for OpenKumite (an open-source 3D fighting game engine, a separate
project), with an offline three.js gallery to look at them.

> **Unofficial.** ok_zero_divide_converter is not affiliated with, endorsed or sponsored by ZOOM Inc. or the game's
> publishers. Zero Divide is a trademark of its owner. This repository contains no game data: you need your own legally
> obtained disc, which the converter reads on your computer. Do not ask for, or share, game files here.

## Use

```sh
cargo run --release -- pack "Zero Divide (USA).zip" out                  # the whole disc
cargo run --release -- pack "Zero Divide (USA).zip" out fighters arenas  # these parts only
cargo run --release -- gallery out                                       # adds the viewer to the pack
```

Then open `out/index.html`: it needs no server and no connection.

DISC is any image `ok_converter_common` reads: `.cue` / `.bin`, `.chd`, or one in a `.zip` or `.7z`. An `.iso` keeps no XA
sound: its pack has no music. The output folder is emptied first; one that holds anything but a finished pack of this game
is refused.

## The pack

| Path | Content |
|---|---|
| `manifest.json` | `{"pack": "zd", "format", "source", "fingerprint", ...}` and a list for each part, written last |
| `fighters/<name>_<costume>.glb` | a fighter with its skeleton and motions; `_translucent`, `_shadow`: its other bodies; `_parts`: objects no skeleton uses |
| `arenas/arena_<number>.glb` | an arena with its props' animation and its backdrop |
| `models/<name>.glb` | the select screen's busts, the bonus game, the name entry |
| `images/<name>.png` | a picture, one file for each of its palettes |
| `sounds/<name>.flac`, `music/<name>.flac` | effects, the announcer, the music |

The USA disc gives 11 fighters in 2 costumes, 10 arenas, 15 other models, 216 pictures, 65 sounds and 26 tracks. The fields
are in [src/pack.rs](src/pack.rs), the disc's formats in [docs/FORMATS.md](docs/FORMATS.md).

The pack is the same bytes with any number of threads. Float maths beyond the basic operations goes through a pinned
`libm`, so that it is the same on every platform too.

## As a library

```toml
ok_zero_divide_converter = { git = "https://github.com/openkumite/ok_zero_divide_converter", branch = "main" }
```

```rust
pack::convert(&ctx, disc.data()?, &[])?; // or only &["fighters", "arenas"]
```

It writes through `ok_converter_common::io::Vfs`, starts no thread when `Ctx::jobs` is 1, and compiles for
`wasm32-unknown-unknown`.

## Not done yet

- Move data (damage, frames, cancels), hit volumes, AI and rules: not decoded.
- The names of motions and arenas: the disc files read so far have none, so they are numbered.
- The seven other colour sets of each costume, the arenas' palette cycling, the sprite animations of arenas 6 and 7, the
  shuffling video tiles of arena 10.
- 16 raw pictures of XTAL's ending (`SYS/XTALED.DAT`, section 4): strips of 32 x 256 that make one picture; not exported.
- By eye: the backdrops' height, the place of arena 2's creature and of arena 6's hidden object.
- Other releases of the game (Japan, Europe).

## Checks

`sh check.sh` runs formatting, clippy, the tests and `cargo deny`; the git hooks and CI run it. The library has no
`unsafe`, and clippy denies `unwrap`, `expect`, `panic!` and unchecked indexing in it: the disc is untrusted data. The
tests that need the disc do nothing without it:

```sh
ZD_DISC=/path/to/disc.cue sh check.sh   # also: the whole disc converted, its counts, the same bytes with 1 thread
```

## Releases

A tag `vX.Y.Z` (Cargo.toml's version) publishes a release: `zd_convert` for Linux (amd64, arm64), Windows and macOS
(universal), with SHA256SUMS (`.github/workflows/release.yml`).

## License

MIT ([LICENSE](LICENSE)). `gallery/three/three.bundle.js` is [three.js](https://threejs.org) 0.188 with its GLTFLoader and
OrbitControls, bundled by esbuild, MIT ([its licence](gallery/three/LICENSE)). The repository contains no data from Zero
Divide.
